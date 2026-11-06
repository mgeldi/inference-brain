//! The functions that turn a request into a command and check that it can start. The supervisor
//! and `ib launch` call them; the adapters in `backends` do the work per backend.
//!
//! - `build_command` is the command of a `Preview` launch plan (module `plan`), which resolves the
//!   model in the catalog and hands it to the adapter of its backend kind. It is pure: it creates
//!   no directory and starts nothing. `ib dry-run`, `ib health` and `ib doctor` resolve the plan
//!   themselves, for the facts and the check it carries.
//! - `LaunchPlan::decorate` (module `decorate`) is what a start adds to and strips from the built
//!   command, as a function of the built command alone, so a restart decorates like the first
//!   start.
//! - `fallback_request` is the request for the catalog's fallback model with the default preset
//!   and port.
//! - `validate_launch` checks that the program is an executable file (a bare name is looked up on
//!   `PATH`) and that the artifacts the backend names exist (`backend_kind::artifacts`). It leaves
//!   the listener to spawn: the model being replaced may hold the port until the replacement is
//!   known to be startable. `LaunchPlan::check` is the same check on a plan.
//! - `LaunchPlan::profile_identity` (module `identity`) is the speed-history profile of a plan,
//!   hashed from its built command.
//! - `LaunchPlan::materialize` (module `materialize`) reads the credentials a plan names from a
//!   `CredentialSource`, into a `SecretEnv` that the spawn puts into the backend's environment.
//! - `model_summary` is the tab-separated line `ib models` prints for a model.
//!
//! The tests below pin the command lines of the llama.cpp, vLLM, NInfer and FreeToken adapters
//! through `build_command`, and the checks of `validate_launch`.

use crate::backends::builds::EngineBuilds;
use crate::config::{Config, ModelConfig};
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::launch::{LaunchCommand, LaunchError, LaunchRequest};

mod decorate;
pub(crate) mod fit;
#[cfg(test)]
mod fit_auto_tests;
#[cfg(test)]
mod fit_tests;
pub(crate) mod identity;
mod materialize;
pub(crate) mod plan;
pub(crate) mod preflight;
#[cfg(test)]
mod preflight_tests;
#[cfg(all(test, unix))]
pub(crate) use plan::resolved_plans;

/// The command `request` launches, as the adapter renders it: the built command of a `Preview`
/// plan on the static build. There is one path from a request to a command; this keeps the
/// callers that want nothing else from the plan.
pub(crate) fn build_command(
    config: &Config,
    request: &LaunchRequest,
) -> Result<LaunchCommand, LaunchError> {
    LaunchPlan::resolve(
        config,
        &EngineBuilds::static_only(),
        request,
        LaunchRole::Preview,
    )
    .map(|plan| plan.built().clone())
}

pub(crate) fn fallback_request(config: &Config) -> LaunchRequest {
    LaunchRequest {
        model: config.fallback_model_key().to_string(),
        preset: config.settings.default_preset.clone(),
        port: Some(config.settings.default_port),
        extra_args: Vec::new(),
    }
}

/// Check prerequisites before the supervisor stops the currently serving model.
/// Listener ownership is deliberately left to spawn: the old model may occupy
/// the same port until the replacement has been validated.
pub(crate) fn validate_launch(config: &Config, command: &LaunchCommand) -> Result<(), LaunchError> {
    // A start names a model, and an archived row is a kept card, not a model: the refusal is the
    // catalog's (`config::archive::launchable_model`), so the switch, the start, the routed switch
    // of the public port, the tray, the approval sidecar and the probe all answer the same words.
    // A reader of the catalog — the model list, the statistics, `ib dry-run` — asks `resolve_model`
    // and still sees the row.
    let model = config.launchable_model(&command.model_key)?;
    let executable = if command.program.components().count() == 1 {
        crate::platform::exec::find_executable_on_path(
            command.program.as_os_str(),
            std::env::var_os("PATH").as_deref(),
        )
        .is_some()
    } else {
        crate::platform::exec::is_executable_file(&command.program)
    };
    if !executable {
        return Err(LaunchError::ExecutableMissing {
            model: model.key.clone(),
            program: command.program.clone(),
        });
    }
    let capabilities = model.backend_kind().capabilities();
    capabilities.artifact_arguments.validate(
        &command.args,
        capabilities.artifact_policy,
        &model.key,
    )?;
    Ok(())
}

pub(crate) fn model_summary(model: &ModelConfig) -> String {
    let source = model.model_ref.as_deref().unwrap_or(&model.file);
    format!(
        "{}\t{}\t{}\t{}\tctx={}\t{}\t{}",
        model.key, source, model.backend, model.purpose, model.context, model.kv, model.hint
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend_kind::BackendKind;
    use crate::config::parse_config;
    use crate::launch::argv::{last_option_value, matches_option, option_value};
    use crate::launch::params::launch_params_json;
    use crate::testkit::TempDir;
    use crate::units::Port;
    use std::fs;
    use std::path::PathBuf;

    fn config() -> Config {
        parse_config(include_str!("../tests/fixtures/catalog.toml")).unwrap()
    }

    /// llama.cpp validates `--slot-save-path` while parsing arguments and
    /// refuses to start when it names something that is not a directory. The
    /// default path lives under /tmp, so every reboot removes it.
    #[test]
    fn building_a_command_does_not_create_the_prompt_cache_directory() {
        let mut config = config();
        let temp = TempDir::new("launcher-missing-cache");
        let dir = temp.join("cache");
        config.settings.prompt_cache_dir = dir.clone();
        assert!(!dir.exists(), "precondition: the directory is absent");

        let command = build_command(
            &config,
            &LaunchRequest {
                model: "llama-test".to_string(),
                preset: "balanced".to_string(),
                port: None,
                extra_args: Vec::new(),
            },
        )
        .unwrap();

        assert!(
            !dir.exists(),
            "building a reviewable command must not mutate the filesystem"
        );
        let index = command
            .args
            .iter()
            .position(|arg| arg == "--slot-save-path")
            .expect("the flag is passed once the directory exists");
        assert_eq!(command.args[index + 1], dir.display().to_string());
    }

    /// A prompt cache is an optimization. It must never be the reason a model
    /// cannot start.
    #[test]
    fn building_a_command_defers_cache_directory_preparation_until_spawn() {
        let mut config = config();
        let temp = TempDir::new("launcher-blocked-cache");
        let blocker = temp.write("blocker", b"not a directory");
        config.settings.prompt_cache_dir = blocker;

        let command = build_command(
            &config,
            &LaunchRequest {
                model: "llama-test".to_string(),
                preset: "balanced".to_string(),
                port: None,
                extra_args: Vec::new(),
            },
        )
        .unwrap();

        assert!(
            command.args.iter().any(|arg| arg == "--slot-save-path"),
            "cache preparation happens only before spawning: {:?}",
            command.args
        );
    }

    #[test]
    fn llama_cpp_launch_receives_the_prompt_cache_directory() {
        let mut config = config();
        let temp = TempDir::new("launcher-receives-cache");
        config.settings.prompt_cache_dir = temp.join("cache");
        let command = build_command(
            &config,
            &LaunchRequest {
                model: "llama-test".to_string(),
                preset: "balanced".to_string(),
                port: None,
                extra_args: Vec::new(),
            },
        )
        .unwrap();

        let index = command
            .args
            .iter()
            .position(|arg| arg == "--slot-save-path")
            .expect("llama.cpp launches carry a slot save path");
        assert_eq!(
            command.args[index + 1],
            config.settings.prompt_cache_dir.display().to_string()
        );
    }

    #[test]
    fn disabled_prompt_cache_leaves_the_launch_untouched() {
        let mut config = config();
        config.settings.prompt_cache = false;
        let command = build_command(
            &config,
            &LaunchRequest {
                model: "llama-test".to_string(),
                preset: "balanced".to_string(),
                port: None,
                extra_args: Vec::new(),
            },
        )
        .unwrap();

        assert!(!command.args.iter().any(|arg| arg == "--slot-save-path"));
    }

    #[test]
    fn a_requested_slot_save_path_is_not_overridden() {
        let mut config = config();
        let temp = TempDir::new("launcher-requested-cache");
        config.settings.prompt_cache_dir = temp.join("cache");
        let command = build_command(
            &config,
            &LaunchRequest {
                model: "llama-test".to_string(),
                preset: "balanced".to_string(),
                port: None,
                extra_args: vec!["--slot-save-path".to_string(), "/tmp/elsewhere".to_string()],
            },
        )
        .unwrap();

        assert_eq!(
            command
                .args
                .iter()
                .filter(|arg| *arg == "--slot-save-path")
                .count(),
            1
        );
        assert!(command.args.iter().any(|arg| arg == "/tmp/elsewhere"));
    }

    #[test]
    fn ninfer_launch_has_no_slot_save_path() {
        let mut config = config();
        let temp = TempDir::new("launcher-ninfer-cache");
        config.settings.prompt_cache_dir = temp.join("cache");
        let command = build_command(
            &config,
            &LaunchRequest {
                model: "ninfer-test".to_string(),
                preset: "balanced".to_string(),
                port: None,
                extra_args: Vec::new(),
            },
        )
        .unwrap();

        assert!(!command.args.iter().any(|arg| arg == "--slot-save-path"));
    }

    fn vllm_config() -> Config {
        parse_config(
            r#"
[settings]
default_model = "vllm-primary"
default_preset = "balanced"
default_port = 8081
llama_cpp_dir = "/tmp/llama"
model_dir = "/tmp/models"

[presets.balanced]
args = []

[[models]]
key = "vllm-primary"
file = "primary-gptq"
model_ref = "example/primary-gptq"
alias = "inference-brain,vllm-primary"
purpose = "test"
context = 153600
quant = "GPTQ-4bit"
kv = "K=q8_0,V=q4_0"
backend = "vllm-nightly-gptq-4bit-k8v4"
hint = "test vllm model"
args = [
  "--enable-auto-tool-choice",
  "--reasoning-parser", "qwen3",
  "--tool-call-parser", "qwen3_coder",
  "--kv-cache-dtype", "turboquant_k8v4",
  "--gpu-memory-utilization", "0.90",
  "--dtype", "float16",
  "--max-cudagraph-capture-size", "64",
  "--max-num-seqs", "128",
  "--max-num-batched-tokens", "128",
  "--language-model-only",
]

[[models]]
key = "vllm-secondary"
file = "secondary-gptq"
model_ref = "example/secondary-gptq"
alias = "secondary-served,vllm-secondary"
purpose = "test"
context = 153600
quant = "GPTQ-4bit"
kv = "K=q8_0,V=q4_0"
backend = "vllm-nightly-gptq-4bit-k8v4"
hint = "test vllm model"
args = [
  "--enable-auto-tool-choice",
  "--reasoning-parser", "qwen3",
  "--tool-call-parser", "qwen3_coder",
  "--kv-cache-dtype", "turboquant_k8v4",
  "--gpu-memory-utilization", "0.90",
  "--dtype", "float16",
  "--max-cudagraph-capture-size", "64",
  "--max-num-seqs", "128",
  "--max-num-batched-tokens", "128",
  "--language-model-only",
]
"#,
        )
        .unwrap()
    }

    struct NInferConfigFixture {
        config: Config,
        artifact: PathBuf,
        _directory: TempDir,
    }

    struct FreeTokenConfigFixture {
        config: Config,
        artifact: PathBuf,
        _directory: TempDir,
    }

    fn freetoken_config() -> FreeTokenConfigFixture {
        let directory = TempDir::new("launcher");
        let artifact = directory.join("model.ftw");
        fs::create_dir(&artifact).unwrap();
        let model_dir = serde_json::to_string(&directory.path().display().to_string()).unwrap();
        let config = parse_config(&format!(
            r#"
[settings]
default_model = "freetoken-fixture"
default_preset = "balanced"
default_port = 8081
model_dir = {model_dir}

[backends.freetoken]
kind = "freetoken"
program = "/opt/freetoken/.venv/bin/python"

[presets.balanced]
args = ["--preset-marker", "balanced"]

[[models]]
key = "freetoken-fixture"
file = "model.ftw"
alias = "freetoken-fixture,freetoken-alias"
served_model_id = "inference-brain"
purpose = "test"
context = 262144
quant = "NVFP4 FTW b12x"
kv = "native"
backend = "FreeToken b12x"
backend_kind = "freetoken"
backend_runtime = "freetoken"
hint = "test model"
prompt_cache = false
env = ["FREETOKEN_TEST=1"]
args = [
  "--gpu", "0",
  "--max-running-requests", "1",
  "--cuda-graph-max-bs", "1",
  "--max-prefill-length", "16384",
  "--memory-ratio", "0.85",
  "--moe-strategy", "offload",
  "--moe-cache-size", "2048",
  "--ple-backend", "disk",
  "--quant-backend", "moe.nvfp4=b12x",
  "--enable-cache-report",
  "--reasoning-parser", "qwen3",
  "--tool-call-parser", "qwen3_coder",
  "--model-marker", "model",
]
"#,
        ))
        .unwrap();
        FreeTokenConfigFixture {
            config,
            artifact,
            _directory: directory,
        }
    }

    fn ninfer_config() -> NInferConfigFixture {
        ninfer_config_with(
            "ninfer-primary,ninfer-alias",
            r#"["--max-concurrency", "1", "--lm-head-draft"]"#,
        )
    }

    fn ninfer_config_with(alias: &str, model_args: &str) -> NInferConfigFixture {
        ninfer_config_with_context(alias, model_args, 200000)
    }

    fn ninfer_config_with_context(
        alias: &str,
        model_args: &str,
        context: u32,
    ) -> NInferConfigFixture {
        ninfer_config_with_context_and_served_model_id(alias, None, model_args, context)
    }

    fn ninfer_config_with_served_model_id(
        alias: &str,
        served_model_id: &str,
        model_args: &str,
    ) -> NInferConfigFixture {
        ninfer_config_with_context_and_served_model_id(
            alias,
            Some(served_model_id),
            model_args,
            200000,
        )
    }

    fn ninfer_config_with_context_and_served_model_id(
        alias: &str,
        served_model_id: Option<&str>,
        model_args: &str,
        context: u32,
    ) -> NInferConfigFixture {
        let directory = TempDir::new("launcher");
        let artifact = directory.join("model.ninfer");
        fs::write(&artifact, b"test NInfer artifact").unwrap();
        let model_dir = serde_json::to_string(&directory.path().display().to_string()).unwrap();
        let served_model_id_line = served_model_id
            .map(|value| {
                format!(
                    "served_model_id = {}",
                    serde_json::to_string(value).unwrap()
                )
            })
            .unwrap_or_default();
        let config = parse_config(&format!(
            r#"
[settings]
default_model = "ninfer-fixture"
default_preset = "balanced"
default_port = 8081
model_dir = {model_dir}

[backends.ninfer]
kind = "ninfer"
program = "/opt/ninfer/ninfer-serve"

[presets.balanced]
args = []

[presets.native]
args = ["--prefill-chunk", "2048"]

[presets.llama-fast]
args = ["-b", "2048", "-ub=1024"]

[[models]]
key = "ninfer-fixture"
file = "model.ninfer"
alias = "{alias}"
{served_model_id_line}
purpose = "test"
context = {context}
quant = "NVFP4"
kv = "FP8"
backend = "NInfer"
backend_kind = "ninfer"
backend_runtime = "ninfer"
hint = "test model"
env = ["NINFER_TEST=1"]
args = {model_args}
"#,
        ))
        .unwrap();
        NInferConfigFixture {
            config,
            artifact,
            _directory: directory,
        }
    }

    fn vision_config(mmproj: &str) -> Config {
        parse_config(&format!(
            r#"
[settings]
default_model = "vision"
default_preset = "balanced"
default_port = 8081
llama_cpp_dir = "/tmp/llama"
model_dir = "/"

[presets.balanced]
args = []

[[models]]
key = "vision"
file = "tmp/vision.gguf"
mmproj = "{mmproj}"
alias = "vision"
purpose = "test"
context = 4096
quant = "Q4"
kv = "K=q8_0,V=q8_0"
backend = "raw llama.cpp"
hint = "test"
args = []
"#
        ))
        .unwrap()
    }

    #[test]
    fn llama_command_injects_existing_mmproj() {
        let config = vision_config("etc/hosts");
        let command = build_command(
            &config,
            &LaunchRequest {
                model: "vision".to_string(),
                preset: "balanced".to_string(),
                port: None,
                extra_args: Vec::new(),
            },
        )
        .unwrap();

        assert!(
            command
                .args
                .windows(2)
                .any(|pair| pair == ["--mmproj", "/etc/hosts"])
        );
    }

    #[test]
    fn llama_command_builds_with_missing_mmproj_for_review() {
        let config = vision_config("definitely-missing/mmproj.gguf");
        let command = build_command(
            &config,
            &LaunchRequest {
                model: "vision".to_string(),
                preset: "balanced".to_string(),
                port: None,
                extra_args: Vec::new(),
            },
        )
        .unwrap();

        assert!(
            command
                .args
                .iter()
                .any(|arg| arg.ends_with("/definitely-missing/mmproj.gguf"))
        );
    }

    #[test]
    fn balanced_command_keeps_model_context() {
        let config = config();
        let command = build_command(
            &config,
            &LaunchRequest {
                model: "llama-test".to_string(),
                preset: "balanced".to_string(),
                port: None,
                extra_args: Vec::new(),
            },
        )
        .unwrap();
        assert!(command.args.windows(2).any(|pair| pair == ["-c", "153600"]));
        assert!(
            command
                .args
                .windows(2)
                .any(|pair| pair == ["--port", "8081"])
        );
        assert!(
            command
                .args
                .windows(2)
                .any(|pair| pair == ["--alias", "llama-test"])
        );
    }

    #[test]
    fn balanced_command_injects_context_from_model_field() {
        let config = parse_config(
            r#"
[settings]
default_model = "test"
default_preset = "balanced"
default_port = 8081
llama_cpp_dir = "/tmp/llama"
model_dir = "/tmp/models"

[presets.balanced]
args = []

[[models]]
key = "test"
file = "test.gguf"
alias = "test"
purpose = "test"
context = 4242
quant = "Q5"
kv = "K=q8_0,V=turbo4"
backend = "raw turboquant"
hint = "test model"
args = ["--host", "0.0.0.0", "-n", "128"]
"#,
        )
        .unwrap();
        let command = build_command(
            &config,
            &LaunchRequest {
                model: "test".to_string(),
                preset: "balanced".to_string(),
                port: None,
                extra_args: Vec::new(),
            },
        )
        .unwrap();

        assert!(command.args.windows(2).any(|pair| pair == ["-c", "4242"]));
        assert_eq!(count_option(&command.args, "-c"), 1);
    }

    #[test]
    fn fast_preset_replaces_context_batch_and_predict() {
        let config = config();
        let command = build_command(
            &config,
            &LaunchRequest {
                model: "llama-test".to_string(),
                preset: "fast".to_string(),
                port: Some(Port::from(9000)),
                extra_args: Vec::new(),
            },
        )
        .unwrap();
        assert!(!command.args.windows(2).any(|pair| pair == ["-c", "153600"]));
        assert!(command.args.windows(2).any(|pair| pair == ["-c", "65536"]));
        assert!(
            command
                .args
                .windows(2)
                .any(|pair| pair == ["--port", "9000"])
        );
    }

    #[test]
    fn user_context_extra_arg_replaces_default_context_without_duplicate() {
        let config = config();
        let command = build_command(
            &config,
            &LaunchRequest {
                model: "llama-test".to_string(),
                preset: "balanced".to_string(),
                port: None,
                extra_args: vec!["-c".to_string(), "262144".to_string()],
            },
        )
        .unwrap();

        assert!(!command.args.windows(2).any(|pair| pair == ["-c", "153600"]));
        assert!(command.args.windows(2).any(|pair| pair == ["-c", "262144"]));
        assert_eq!(count_option(&command.args, "-c"), 1);
    }

    #[test]
    fn user_port_extra_arg_overrides_default_port_in_command() {
        let config = config();
        let command = build_command(
            &config,
            &LaunchRequest {
                model: "llama-test".to_string(),
                preset: "balanced".to_string(),
                port: None,
                extra_args: vec!["--port".to_string(), "7777".to_string()],
            },
        )
        .unwrap();

        assert!(
            !command
                .args
                .windows(2)
                .any(|pair| pair == ["--port", "8081"])
        );
        assert!(
            command
                .args
                .windows(2)
                .any(|pair| pair == ["--port", "7777"])
        );
    }

    #[test]
    fn command_takes_a_thread_per_physical_core_when_the_host_sets_none() {
        let config = config();
        let command = crate::platform::machine::with_physical_cores(Some(12), || {
            build_command(
                &config,
                &LaunchRequest {
                    model: "llama-test".to_string(),
                    preset: "balanced".to_string(),
                    port: None,
                    extra_args: Vec::new(),
                },
            )
            .unwrap()
        });

        assert!(command.args.windows(2).any(|pair| pair == ["-t", "12"]));
        assert!(command.args.windows(2).any(|pair| pair == ["-tb", "12"]));
    }

    #[test]
    fn model_output_and_thinking_budgets_are_preserved() {
        for (output, reasoning, budget) in [("256", "off", "0"), ("1024", "on", "128")] {
            let mut config = config();
            config.models[0].args = [
                "-n",
                output,
                "--reasoning",
                reasoning,
                "--reasoning-budget",
                budget,
                "--chat-template-kwargs",
                "{\"preserve_thinking\":true}",
            ]
            .into_iter()
            .map(str::to_string)
            .collect();
            let command = build_command(
                &config,
                &LaunchRequest {
                    model: "llama-test".into(),
                    preset: "balanced".into(),
                    port: None,
                    extra_args: Vec::new(),
                },
            )
            .unwrap();
            assert_eq!(
                last_option_value(&command.args, &["-n"]).as_deref(),
                Some(output)
            );
            assert_eq!(
                last_option_value(&command.args, &["--reasoning"]).as_deref(),
                Some(reasoning)
            );
            assert_eq!(
                last_option_value(&command.args, &["--reasoning-budget"]).as_deref(),
                Some(budget)
            );
            assert_eq!(
                last_option_value(&command.args, &["--chat-template-kwargs"]).as_deref(),
                Some("{\"preserve_thinking\":true}")
            );
        }
    }

    #[test]
    fn model_batch_and_cache_arguments_reach_the_launch_command() {
        for (batch, ubatch, cache_v) in [("128", "64", "q8_0"), ("256", "128", "q4_0")] {
            let mut config = config();
            config.models[0].args = [
                "-b",
                batch,
                "-ub",
                ubatch,
                "-ctk",
                "q8_0",
                "-ctv",
                cache_v,
                "--spec-type",
                "draft-mtp",
                "--spec-draft-n-max",
                "3",
            ]
            .into_iter()
            .map(str::to_string)
            .collect();
            let command = build_command(
                &config,
                &LaunchRequest {
                    model: "llama-test".into(),
                    preset: "balanced".into(),
                    port: None,
                    extra_args: Vec::new(),
                },
            )
            .unwrap();
            for (option, value) in [
                ("-b", batch),
                ("-ub", ubatch),
                ("-ctk", "q8_0"),
                ("-ctv", cache_v),
                ("--spec-type", "draft-mtp"),
                ("--spec-draft-n-max", "3"),
            ] {
                assert_eq!(
                    last_option_value(&command.args, &[option]).as_deref(),
                    Some(value)
                );
            }
            assert!(last_option_value(&command.args, &["-ngl", "--n-gpu-layers"]).is_none());
        }
    }

    #[test]
    fn llama_model_can_override_llama_cpp_dir() {
        let config = parse_config(
            r#"
[settings]
default_model = "test"
default_preset = "balanced"
default_port = 8081
llama_cpp_dir = "/tmp/default-llama"
model_dir = "/tmp/models"

[presets.balanced]
args = []

[[models]]
key = "test"
file = "test.gguf"
llama_cpp_dir = "/tmp/atomic-llama"
alias = "test"
purpose = "test"
context = 4242
quant = "Q5"
kv = "K=q8_0,V=turbo4"
backend = "atomic turboquant"
hint = "test model"
args = []
"#,
        )
        .unwrap();

        let command = build_command(
            &config,
            &LaunchRequest {
                model: "test".to_string(),
                preset: "balanced".to_string(),
                port: None,
                extra_args: Vec::new(),
            },
        )
        .unwrap();

        assert_eq!(
            command.program,
            PathBuf::from("/tmp/atomic-llama/build/bin/llama-server")
        );
    }

    #[test]
    #[cfg_attr(
        windows,
        ignore = "T-061: Windows joins path parts with a backslash, which the shell quoting of the command line quotes"
    )]
    fn model_env_is_attached_to_launch_command_and_dry_run() {
        let config = parse_config(
            r#"
[settings]
default_model = "test"
default_preset = "balanced"
default_port = 8081
llama_cpp_dir = "/tmp/llama"
model_dir = "/tmp/models"

[presets.balanced]
args = []

[[models]]
key = "test"
file = "test.gguf"
alias = "test"
purpose = "test"
context = 4242
quant = "TQ4_1S"
kv = "K=turbo3,V=turbo3"
backend = "atomic turboquant"
hint = "test model"
env = ["GGML_TQ_NATIVE=1"]
args = []
"#,
        )
        .unwrap();

        let command = build_command(
            &config,
            &LaunchRequest {
                model: "test".to_string(),
                preset: "balanced".to_string(),
                port: None,
                extra_args: Vec::new(),
            },
        )
        .unwrap();

        assert_eq!(
            command.env,
            vec![("GGML_TQ_NATIVE".to_string(), "1".to_string())]
        );
        assert!(
            command
                .to_string()
                .starts_with("GGML_TQ_NATIVE=1 /tmp/llama/build/bin/llama-server ")
        );
    }

    #[test]
    fn vllm_command_uses_vllm_serve_shape_and_model_context() {
        let config = vllm_config();
        let command = build_command(
            &config,
            &LaunchRequest {
                model: "vllm-primary".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(9001)),
                extra_args: Vec::new(),
            },
        )
        .unwrap();

        assert_eq!(command.program, PathBuf::from("vllm"));
        assert_eq!(command.backend, crate::backend_kind::BackendKind::Vllm);
        assert_eq!(command.args[0], "serve");
        assert_eq!(command.args[1], "example/primary-gptq");
        assert_eq!(
            option_value(&command.args, &["--host"]).as_deref(),
            Some("127.0.0.1")
        );
        assert!(
            command
                .args
                .windows(2)
                .any(|pair| pair == ["--port", "9001"])
        );
        assert!(
            command
                .args
                .windows(2)
                .any(|pair| pair == ["--max-model-len", "153600"])
        );
        assert!(
            command
                .args
                .windows(3)
                .any(|window| window == ["--served-model-name", "inference-brain", "vllm-primary"])
        );
        assert!(
            command
                .args
                .windows(2)
                .any(|pair| pair == ["--reasoning-parser", "qwen3"])
        );
        assert!(
            command
                .args
                .windows(2)
                .any(|pair| pair == ["--tool-call-parser", "qwen3_coder"])
        );
        assert!(
            command
                .args
                .iter()
                .any(|arg| arg == "--enable-auto-tool-choice")
        );
        assert!(!command.args.iter().any(|arg| arg == "--enable-turboquant"));
        assert!(
            command
                .args
                .windows(2)
                .any(|pair| pair == ["--kv-cache-dtype", "turboquant_k8v4"])
        );
        assert!(
            command
                .args
                .windows(2)
                .any(|pair| pair == ["--gpu-memory-utilization", "0.90"])
        );
        assert!(
            command
                .args
                .windows(2)
                .any(|pair| pair == ["--dtype", "float16"])
        );
        assert!(
            command
                .args
                .windows(2)
                .any(|pair| pair == ["--max-cudagraph-capture-size", "64"])
        );
        assert!(
            command
                .args
                .windows(2)
                .any(|pair| pair == ["--max-num-seqs", "128"])
        );
        assert!(
            command
                .args
                .windows(2)
                .any(|pair| pair == ["--max-num-batched-tokens", "128"])
        );
        assert!(!command.args.iter().any(|arg| arg == "--offload-backend"));
        assert!(!command.args.iter().any(|arg| arg == "--cpu-offload-gb"));
        assert!(!command.args.iter().any(|arg| arg == "--enforce-eager"));
        assert!(
            command
                .args
                .iter()
                .any(|arg| arg == "--language-model-only")
        );
        assert!(
            !command
                .args
                .iter()
                .any(|arg| arg == "-m" || arg == "-c" || arg == "-t" || arg == "-tb")
        );
    }

    #[test]
    fn vllm_secondary_gptq_profile_uses_hf_model_without_gguf_or_cpu_offload() {
        let config = vllm_config();
        let command = build_command(
            &config,
            &LaunchRequest {
                model: "vllm-secondary".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(9001)),
                extra_args: Vec::new(),
            },
        )
        .unwrap();

        assert_eq!(command.backend, crate::backend_kind::BackendKind::Vllm);
        assert_eq!(command.args[0], "serve");
        assert_eq!(command.args[1], "example/secondary-gptq");
        assert!(
            command
                .args
                .windows(2)
                .any(|pair| pair == ["--max-model-len", "153600"])
        );
        assert!(
            command
                .args
                .windows(3)
                .any(|window| window
                    == ["--served-model-name", "secondary-served", "vllm-secondary"])
        );
        assert!(
            !command
                .args
                .iter()
                .any(|arg| arg == "--load-format" || arg == "gguf" || arg == "--hf-config-path")
        );
        assert!(
            command
                .args
                .windows(2)
                .any(|pair| pair == ["--kv-cache-dtype", "turboquant_k8v4"])
        );
        assert!(
            command
                .args
                .windows(2)
                .any(|pair| pair == ["--gpu-memory-utilization", "0.90"])
        );
        assert!(
            command
                .args
                .windows(2)
                .any(|pair| pair == ["--dtype", "float16"])
        );
        assert!(
            command
                .args
                .windows(2)
                .any(|pair| pair == ["--max-cudagraph-capture-size", "64"])
        );
        assert!(
            command
                .args
                .windows(2)
                .any(|pair| pair == ["--max-num-seqs", "128"])
        );
        assert!(
            command
                .args
                .windows(2)
                .any(|pair| pair == ["--max-num-batched-tokens", "128"])
        );
        assert!(!command.args.iter().any(|arg| arg == "--offload-backend"));
        assert!(!command.args.iter().any(|arg| arg == "--cpu-offload-gb"));
        assert!(!command.args.iter().any(|arg| arg == "--enforce-eager"));
    }

    #[test]
    fn ninfer_command_uses_native_server_shape_and_structured_context() {
        let fixture = ninfer_config();
        let command = build_command(
            &fixture.config,
            &LaunchRequest {
                model: "ninfer-fixture".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(18080)),
                extra_args: Vec::new(),
            },
        )
        .unwrap();

        assert_eq!(command.backend, BackendKind::NInfer);
        assert_eq!(command.program, PathBuf::from("/opt/ninfer/ninfer-serve"));
        assert_eq!(PathBuf::from(&command.args[0]), fixture.artifact);
        assert!(fixture.artifact.is_file());
        assert_eq!(
            &command.args[1..11],
            [
                "--host",
                "127.0.0.1",
                "--port",
                "18080",
                "--model-id",
                "ninfer-primary",
                "--max-context",
                "200000",
                "--kv-capacity",
                "200000",
            ]
        );
        assert_eq!(
            &command.args[11..],
            ["--max-concurrency", "1", "--lm-head-draft"]
        );
        assert_eq!(command.port, Port::from(18080));
        assert_eq!(command.model_key, "ninfer-fixture");
        assert_eq!(command.backend_label, "NInfer");
        assert_eq!(command.env, [("NINFER_TEST".to_string(), "1".to_string())]);
        assert!(!command.args.iter().any(|arg| arg == "-t" || arg == "-tb"));
    }

    #[test]
    fn freetoken_command_uses_python_cli_and_one_owned_server_shape() {
        let fixture = freetoken_config();
        let command = build_command(
            &fixture.config,
            &LaunchRequest {
                model: "freetoken-fixture".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(18081)),
                extra_args: vec!["--request-marker".to_string(), "request".to_string()],
            },
        )
        .unwrap();

        assert_eq!(command.backend, BackendKind::FreeToken);
        assert_eq!(
            command.program,
            PathBuf::from("/opt/freetoken/.venv/bin/python")
        );
        assert_eq!(
            &command.args[..3],
            [
                "-c",
                "from freetoken.cli import main; raise SystemExit(main())",
                "serve",
            ]
        );
        for (option, value) in [
            ("--model", fixture.artifact.display().to_string()),
            ("--served-model-name", "inference-brain".to_string()),
            ("--host", "127.0.0.1".to_string()),
            ("--port", "18081".to_string()),
            ("--max-seq-len-override", "262144".to_string()),
            ("--num-tokens", "262144".to_string()),
        ] {
            assert_eq!(
                command
                    .args
                    .windows(2)
                    .filter(|pair| pair[0] == option && pair[1] == value)
                    .count(),
                1,
                "expected exactly one {option} {value:?} in {:?}",
                command.args
            );
        }
        let model_marker = command
            .args
            .iter()
            .position(|arg| arg == "--model-marker")
            .unwrap();
        let preset_marker = command
            .args
            .iter()
            .position(|arg| arg == "--preset-marker")
            .unwrap();
        let request_marker = command
            .args
            .iter()
            .position(|arg| arg == "--request-marker")
            .unwrap();
        assert!(model_marker < preset_marker && preset_marker < request_marker);
        assert_eq!(command.port, Port::from(18081));
        assert_eq!(
            command.env,
            [("FREETOKEN_TEST".to_string(), "1".to_string())]
        );
        let launch_params = launch_params_json(&command.args);
        assert_eq!(launch_params["context"], "262144");
        assert_eq!(launch_params["max_seq_len_override"], "262144");
        assert_ne!(
            launch_params["context"],
            "from freetoken.cli import main; raise SystemExit(main())"
        );
    }

    #[test]
    fn freetoken_rejects_reserved_overrides_from_every_argument_source() {
        for option in [
            "--model=/tmp/other",
            "--host=0.0.0.0",
            "--port=9000",
            "--served-model-name=other",
            "--max-seq-len-override=4096",
            "--num-tokens=4096",
        ] {
            for source in ["model", "preset", "request"] {
                let mut fixture = freetoken_config();
                let mut request = LaunchRequest {
                    model: "freetoken-fixture".to_string(),
                    preset: "balanced".to_string(),
                    port: Some(Port::from(18081)),
                    extra_args: Vec::new(),
                };
                match source {
                    "model" => fixture.config.models[0].args.push(option.to_string()),
                    "preset" => fixture
                        .config
                        .presets
                        .get_mut("balanced")
                        .unwrap()
                        .push(option.to_string()),
                    "request" => request.extra_args.push(option.to_string()),
                    _ => unreachable!(),
                }
                let error = build_command(&fixture.config, &request)
                    .unwrap_err()
                    .to_string();
                assert!(error.contains(source), "{source} {option}: {error}");
                assert!(
                    error.contains("reserved FreeToken option"),
                    "{source} {option}: {error}"
                );
            }
        }
    }

    #[test]
    fn freetoken_rejects_llama_only_options() {
        for option in [
            "-c",
            "--ctx-size",
            "--ctx_size",
            "-b",
            "--batch-size",
            "-ub",
            "--ubatch-size",
            "-t",
            "--threads",
            "-tb",
            "--threads-batch",
            "--parallel",
            "-np",
            "--slots",
            "--slot-save-path",
            "--cache-idle-slots",
            "--cache-ram",
            "--cache-reuse",
            "--kv-unified",
            "--no-context-shift",
        ] {
            let fixture = freetoken_config();
            let error = build_command(
                &fixture.config,
                &LaunchRequest {
                    model: "freetoken-fixture".to_string(),
                    preset: "balanced".to_string(),
                    port: Some(Port::from(18081)),
                    extra_args: vec![option.to_string(), "4096".to_string()],
                },
            )
            .unwrap_err()
            .to_string();
            assert!(error.contains(option), "{option}: {error}");
            assert!(
                error.contains("not compatible with FreeToken"),
                "{option}: {error}"
            );
        }
    }

    #[test]
    fn freetoken_rejects_model_aliases_and_argparse_abbreviations() {
        for option in [
            "--model-path=/tmp/other",
            "--model-p=/tmp/other",
            "--hos=0.0.0.0",
            "--por=9000",
            "--served=other",
            "--max-seq=4096",
            "--num-tok=4096",
        ] {
            for source in ["model", "preset", "request"] {
                let mut fixture = freetoken_config();
                let mut request = LaunchRequest {
                    model: "freetoken-fixture".to_string(),
                    preset: "balanced".to_string(),
                    port: Some(Port::from(18081)),
                    extra_args: Vec::new(),
                };
                match source {
                    "model" => fixture.config.models[0].args.push(option.to_string()),
                    "preset" => fixture
                        .config
                        .presets
                        .get_mut("balanced")
                        .unwrap()
                        .push(option.to_string()),
                    "request" => request.extra_args.push(option.to_string()),
                    _ => unreachable!(),
                }
                let error = build_command(&fixture.config, &request)
                    .unwrap_err()
                    .to_string();
                assert!(error.contains(source), "{source} {option}: {error}");
                assert!(
                    error.contains("reserved FreeToken option"),
                    "{source} {option}: {error}"
                );
            }
        }
    }

    #[test]
    fn freetoken_rejects_shell_mode_process_group_escape_and_abbreviation() {
        for option in ["--shell-mode", "--shell", "--sh", "--shell-mode=1"] {
            for source in ["model", "preset", "request"] {
                let mut fixture = freetoken_config();
                let mut request = LaunchRequest {
                    model: "freetoken-fixture".to_string(),
                    preset: "balanced".to_string(),
                    port: Some(Port::from(18081)),
                    extra_args: Vec::new(),
                };
                match source {
                    "model" => fixture.config.models[0].args.push(option.to_string()),
                    "preset" => fixture
                        .config
                        .presets
                        .get_mut("balanced")
                        .unwrap()
                        .push(option.to_string()),
                    "request" => request.extra_args.push(option.to_string()),
                    _ => unreachable!(),
                }

                let error = build_command(&fixture.config, &request)
                    .unwrap_err()
                    .to_string();
                assert!(error.contains(source), "{source} {option}: {error}");
                assert!(
                    error.contains("escapes the Inference Brain process group"),
                    "{source} {option}: {error}"
                );
            }
        }
    }

    #[test]
    fn freetoken_rejects_invalid_identity_port_and_validates_artifacts_separately() {
        let mut fixture = freetoken_config();
        let zero_port = build_command(
            &fixture.config,
            &LaunchRequest {
                model: "freetoken-fixture".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(0)),
                extra_args: Vec::new(),
            },
        )
        .unwrap_err()
        .to_string();
        assert!(zero_port.contains("--port"));
        assert!(zero_port.contains("1..=65535"));

        fixture.config.models[0].served_model_id = Some("  ".to_string());
        let empty_identity = build_command(
            &fixture.config,
            &LaunchRequest {
                model: "freetoken-fixture".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(18081)),
                extra_args: Vec::new(),
            },
        )
        .unwrap_err()
        .to_string();
        assert!(empty_identity.contains("non-empty served_model_id"));

        fixture.config.models[0].served_model_id = Some("inference-brain".to_string());
        fixture
            .config
            .backends
            .get_mut("freetoken")
            .unwrap()
            .program = PathBuf::from("/bin/true");
        fs::remove_dir(&fixture.artifact).unwrap();
        fs::write(&fixture.artifact, b"not a directory").unwrap();
        let file_artifact = build_command(
            &fixture.config,
            &LaunchRequest {
                model: "freetoken-fixture".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(18081)),
                extra_args: Vec::new(),
            },
        )
        .unwrap();
        assert!(
            validate_launch(&fixture.config, &file_artifact)
                .unwrap_err()
                .to_string()
                .contains("requires a model directory")
        );

        fs::remove_file(&fixture.artifact).unwrap();
        let missing_artifact = build_command(
            &fixture.config,
            &LaunchRequest {
                model: "freetoken-fixture".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(18081)),
                extra_args: Vec::new(),
            },
        )
        .unwrap();
        assert!(
            validate_launch(&fixture.config, &missing_artifact)
                .unwrap_err()
                .to_string()
                .contains("requires a model directory")
        );
    }

    #[test]
    fn ninfer_command_prefers_stable_served_model_id_over_lookup_alias() {
        let fixture = ninfer_config_with_served_model_id(
            "supervisor-only-model,supervisor-alt",
            "inference-brain",
            r#"["--max-concurrency", "1", "--lm-head-draft"]"#,
        );
        let command = build_command(
            &fixture.config,
            &LaunchRequest {
                model: "supervisor-only-model".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(18080)),
                extra_args: Vec::new(),
            },
        )
        .unwrap();

        assert!(
            command
                .args
                .windows(2)
                .any(|pair| pair == ["--model-id", "inference-brain"])
        );
        assert!(fixture.config.model("supervisor-only-model").is_some());
        assert!(fixture.config.model("supervisor-alt").is_some());
        assert!(fixture.config.model("inference-brain").is_none());
    }

    #[test]
    fn ninfer_rejects_an_empty_explicit_served_model_id() {
        let fixture = ninfer_config_with_served_model_id(
            "supervisor-only-model",
            "   ",
            r#"["--max-concurrency", "1"]"#,
        );
        let error = build_command(
            &fixture.config,
            &LaunchRequest {
                model: "supervisor-only-model".to_string(),
                preset: "balanced".to_string(),
                port: None,
                extra_args: Vec::new(),
            },
        )
        .unwrap_err()
        .to_string();

        assert!(error.contains("served_model_id"), "{error}");
        assert!(error.contains("non-empty"), "{error}");
    }

    #[test]
    fn ninfer_request_context_override_updates_context_and_default_kv_once() {
        let fixture = ninfer_config();
        for extra_args in [
            vec!["--max-context".to_string(), "262144".to_string()],
            vec!["--max-context=262144".to_string()],
        ] {
            let command = build_command(
                &fixture.config,
                &LaunchRequest {
                    model: "ninfer-fixture".to_string(),
                    preset: "balanced".to_string(),
                    port: None,
                    extra_args,
                },
            )
            .unwrap();

            assert_eq!(
                last_option_value(&command.args, &["--max-context"]).as_deref(),
                Some("262144")
            );
            assert_eq!(
                last_option_value(&command.args, &["--kv-capacity"]).as_deref(),
                Some("262144")
            );
            assert_eq!(count_any_option(&command.args, "--max-context"), 1);
            assert_eq!(count_any_option(&command.args, "--kv-capacity"), 1);
        }
    }

    #[test]
    fn ninfer_explicit_kv_capacity_is_preserved_and_validated() {
        let fixture = ninfer_config();
        let request = |capacity: &str| LaunchRequest {
            model: "ninfer-fixture".to_string(),
            preset: "balanced".to_string(),
            port: None,
            extra_args: vec!["--kv-capacity".to_string(), capacity.to_string()],
        };

        let command = build_command(&fixture.config, &request("225000")).unwrap();
        assert_eq!(
            last_option_value(&command.args, &["--kv-capacity"]).as_deref(),
            Some("225000")
        );
        assert_eq!(count_any_option(&command.args, "--kv-capacity"), 1);

        let auto = build_command(&fixture.config, &request("auto")).unwrap();
        assert_eq!(
            last_option_value(&auto.args, &["--kv-capacity"]).as_deref(),
            Some("auto")
        );

        let error = build_command(&fixture.config, &request("199999"))
            .unwrap_err()
            .to_string();
        assert!(error.contains("--kv-capacity"));
        assert!(error.contains("200000"));
    }

    #[test]
    fn ninfer_rejects_effective_values_outside_server_integer_domain() {
        struct InvalidCase {
            name: &'static str,
            model_context: u32,
            port: Option<u16>,
            extra_args: Vec<String>,
            expected_option: &'static str,
        }

        let cases = [
            InvalidCase {
                name: "zero model context fallback",
                model_context: 0,
                port: None,
                extra_args: Vec::new(),
                expected_option: "--max-context",
            },
            InvalidCase {
                name: "zero effective port",
                model_context: 200000,
                port: Some(0),
                extra_args: Vec::new(),
                expected_option: "--port",
            },
            InvalidCase {
                name: "context above signed server maximum",
                model_context: 200000,
                port: None,
                extra_args: vec!["--max-context=2147483648".to_string()],
                expected_option: "--max-context",
            },
            InvalidCase {
                name: "kv capacity above signed server maximum",
                model_context: 200000,
                port: None,
                extra_args: vec!["--kv-capacity=2147483648".to_string()],
                expected_option: "--kv-capacity",
            },
        ];

        for case in cases {
            let fixture = ninfer_config_with_context("native-model", "[]", case.model_context);
            let error = build_command(
                &fixture.config,
                &LaunchRequest {
                    model: "ninfer-fixture".to_string(),
                    preset: "balanced".to_string(),
                    port: case.port.map(Port::from),
                    extra_args: case.extra_args,
                },
            )
            .unwrap_err()
            .to_string();
            assert!(
                error.contains(case.expected_option),
                "{} returned unexpected error: {error}",
                case.name
            );
        }
    }

    #[test]
    fn ninfer_accepts_server_integer_maximum_and_auto_kv() {
        let fixture = ninfer_config();
        for kv_capacity in ["2147483647", "auto"] {
            let command = build_command(
                &fixture.config,
                &LaunchRequest {
                    model: "ninfer-fixture".to_string(),
                    preset: "balanced".to_string(),
                    port: Some(Port::from(u16::MAX)),
                    extra_args: vec![
                        "--max-context=2147483647".to_string(),
                        format!("--kv-capacity={kv_capacity}"),
                    ],
                },
            )
            .unwrap();

            assert_eq!(command.port, Port::from(u16::MAX));
            assert_eq!(
                last_option_value(&command.args, &["--max-context"]).as_deref(),
                Some("2147483647")
            );
            assert_eq!(
                last_option_value(&command.args, &["--kv-capacity"]).as_deref(),
                Some(kv_capacity)
            );
        }
    }

    #[test]
    fn ninfer_structured_model_options_are_deduplicated_with_request_precedence() {
        let fixture = ninfer_config_with(
            "ninfer-primary",
            r#"["--max-context=210000", "--kv-capacity", "220000", "--spec", "mtp"]"#,
        );
        let command = build_command(
            &fixture.config,
            &LaunchRequest {
                model: "ninfer-fixture".to_string(),
                preset: "native".to_string(),
                port: None,
                extra_args: vec![
                    "--max-context".to_string(),
                    "215000".to_string(),
                    "--kv-capacity=230000".to_string(),
                    "--future-option".to_string(),
                    "enabled".to_string(),
                ],
            },
        )
        .unwrap();

        assert_eq!(
            last_option_value(&command.args, &["--max-context"]).as_deref(),
            Some("215000")
        );
        assert_eq!(
            last_option_value(&command.args, &["--kv-capacity"]).as_deref(),
            Some("230000")
        );
        assert_eq!(count_any_option(&command.args, "--max-context"), 1);
        assert_eq!(count_any_option(&command.args, "--kv-capacity"), 1);
        assert!(
            command
                .args
                .windows(2)
                .any(|pair| pair == ["--spec", "mtp"])
        );
        assert!(
            command
                .args
                .windows(2)
                .any(|pair| pair == ["--prefill-chunk", "2048"])
        );
        assert!(
            command
                .args
                .windows(2)
                .any(|pair| pair == ["--future-option", "enabled"])
        );
    }

    #[test]
    fn ninfer_rejects_missing_alias_and_llama_only_presets() {
        let missing_alias = ninfer_config_with(" , ", "[]");
        let error = build_command(
            &missing_alias.config,
            &LaunchRequest {
                model: "ninfer-fixture".to_string(),
                preset: "balanced".to_string(),
                port: None,
                extra_args: Vec::new(),
            },
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("non-empty alias"));

        let fixture = ninfer_config();
        let error = build_command(
            &fixture.config,
            &LaunchRequest {
                model: "ninfer-fixture".to_string(),
                preset: "llama-fast".to_string(),
                port: None,
                extra_args: Vec::new(),
            },
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("not compatible with NInfer"));
        assert!(error.contains("-b"));
    }

    #[test]
    fn ninfer_rejects_reserved_identity_and_listener_overrides() {
        for model_args in [
            r#"["--host", "0.0.0.0"]"#,
            r#"["--port=9999"]"#,
            r#"["--model-id", "other"]"#,
        ] {
            let fixture = ninfer_config_with("native-model", model_args);
            let error = build_command(
                &fixture.config,
                &LaunchRequest {
                    model: "ninfer-fixture".to_string(),
                    preset: "balanced".to_string(),
                    port: None,
                    extra_args: Vec::new(),
                },
            )
            .unwrap_err()
            .to_string();
            assert!(error.contains("reserved NInfer option"));
        }

        let fixture = ninfer_config();
        for extra_args in [
            vec!["--host=0.0.0.0".to_string()],
            vec!["--port".to_string(), "9999".to_string()],
            vec!["--model-id=other".to_string()],
        ] {
            let error = build_command(
                &fixture.config,
                &LaunchRequest {
                    model: "ninfer-fixture".to_string(),
                    preset: "balanced".to_string(),
                    port: None,
                    extra_args,
                },
            )
            .unwrap_err()
            .to_string();
            assert!(error.contains("reserved NInfer option"));
        }
    }

    #[test]
    fn ninfer_rejects_supervisor_managed_request_log_in_every_argument_source() {
        let model = ninfer_config_with(
            "native-model",
            r#"["--request-log-jsonl", "/tmp/model-owned.jsonl"]"#,
        );
        let model_error = build_command(
            &model.config,
            &LaunchRequest {
                model: "ninfer-fixture".to_string(),
                preset: "balanced".to_string(),
                port: None,
                extra_args: Vec::new(),
            },
        )
        .unwrap_err()
        .to_string();
        assert!(model_error.contains("--request-log-jsonl"), "{model_error}");
        assert!(
            model_error.contains("reserved NInfer option"),
            "{model_error}"
        );

        let mut preset = ninfer_config();
        preset
            .config
            .presets
            .get_mut("native")
            .unwrap()
            .push("--request-log-jsonl=/tmp/preset-owned.jsonl".to_string());
        let preset_error = build_command(
            &preset.config,
            &LaunchRequest {
                model: "ninfer-fixture".to_string(),
                preset: "native".to_string(),
                port: None,
                extra_args: Vec::new(),
            },
        )
        .unwrap_err()
        .to_string();
        assert!(
            preset_error.contains("--request-log-jsonl"),
            "{preset_error}"
        );
        assert!(
            preset_error.contains("reserved NInfer option"),
            "{preset_error}"
        );

        let request = ninfer_config();
        let request_error = build_command(
            &request.config,
            &LaunchRequest {
                model: "ninfer-fixture".to_string(),
                preset: "balanced".to_string(),
                port: None,
                extra_args: vec![
                    "--request-log-jsonl".to_string(),
                    "/tmp/request-owned.jsonl".to_string(),
                ],
            },
        )
        .unwrap_err()
        .to_string();
        assert!(
            request_error.contains("--request-log-jsonl"),
            "{request_error}"
        );
        assert!(
            request_error.contains("reserved NInfer option"),
            "{request_error}"
        );
    }

    #[test]
    fn explicit_thread_args_override_defaults() {
        let config = config();
        let command = build_command(
            &config,
            &LaunchRequest {
                model: "llama-test".to_string(),
                preset: "balanced".to_string(),
                port: None,
                extra_args: vec![
                    "-t".to_string(),
                    "8".to_string(),
                    "-tb".to_string(),
                    "12".to_string(),
                ],
            },
        )
        .unwrap();

        assert!(!command.args.windows(2).any(|pair| pair == ["-t", "16"]));
        assert!(!command.args.windows(2).any(|pair| pair == ["-tb", "16"]));
        assert!(command.args.windows(2).any(|pair| pair == ["-t", "8"]));
        assert!(command.args.windows(2).any(|pair| pair == ["-tb", "12"]));
    }

    #[test]
    fn fallback_request_uses_configured_safe_default() {
        let config = config();
        let request = fallback_request(&config);

        assert_eq!(request.model, "llama-test");
        assert_eq!(request.preset, "balanced");
        assert_eq!(request.port, Some(Port::from(8081)));
    }

    #[test]
    fn fallback_request_uses_independent_model_when_configured() {
        let mut config = config();
        config.settings.fallback_model = Some("ninfer-test".to_string());
        assert_eq!(fallback_request(&config).model, "ninfer-test");
        assert_eq!(config.default_model().unwrap().key, "llama-test");
    }

    #[test]
    #[cfg_attr(
        windows,
        ignore = "T-061: Windows has no executable bit, so validate_launch accepts a plain file as the server"
    )]
    fn launch_validation_checks_executable_and_backend_artifact_policy() {
        let directory = TempDir::new("launcher");
        let mut config = config();
        config.settings.model_dir = directory.path().to_path_buf();
        let request = LaunchRequest {
            model: "llama-test".to_string(),
            preset: "balanced".to_string(),
            port: Some(Port::from(8081)),
            extra_args: Vec::new(),
        };
        let mut command = build_command(&config, &request).unwrap();
        assert!(
            validate_launch(&config, &command)
                .unwrap_err()
                .to_string()
                .contains("requires a model file")
        );
        fs::write(directory.join("test.gguf"), b"weights").unwrap();
        validate_launch(&config, &command).unwrap();
        command.program = directory.join("missing-server");
        assert!(
            validate_launch(&config, &command)
                .unwrap_err()
                .to_string()
                .contains("executable")
        );
        fs::write(&command.program, b"not executable").unwrap();
        assert!(
            validate_launch(&config, &command)
                .unwrap_err()
                .to_string()
                .contains("executable")
        );

        for model in ["vllm-test", "freetoken-test", "ninfer-test"] {
            let command = build_command(
                &config,
                &LaunchRequest {
                    model: model.to_string(),
                    ..request.clone()
                },
            )
            .unwrap();
            if model == "vllm-test" {
                validate_launch(&config, &command).unwrap();
            } else {
                assert!(validate_launch(&config, &command).is_err());
            }
        }
        fs::create_dir(directory.join("test.ftw")).unwrap();
        let command = build_command(
            &config,
            &LaunchRequest {
                model: "freetoken-test".to_string(),
                ..request
            },
        )
        .unwrap();
        validate_launch(&config, &command).unwrap();
    }

    fn available_launch() -> (TempDir, Config, LaunchRequest) {
        let directory = TempDir::new("launcher");
        let mut config = config();
        config.settings.model_dir = directory.path().to_path_buf();
        fs::write(directory.join("test.gguf"), b"weights").unwrap();
        let request = fallback_request(&config);
        (directory, config, request)
    }

    #[test]
    fn launch_validation_rejects_missing_effective_artifact_arguments() {
        for option in [
            "-m",
            "--model",
            "--mmproj",
            "-mm",
            "-md",
            "--model-draft",
            "--lora",
            "--control-vector",
            "--chat-template-file",
            "--grammar-file",
        ] {
            for inline in [false, true] {
                assert_missing_artifact_refused(option, inline);
            }
        }
    }

    fn assert_missing_artifact_refused(option: &str, inline: bool) {
        let (directory, config, mut request) = available_launch();
        let missing = directory.join("missing.gguf").display().to_string();
        request.extra_args = if inline {
            vec![format!("{option}={missing}")]
        } else {
            vec![option.to_string(), missing.clone()]
        };
        let command = build_command(&config, &request).unwrap();
        let error = validate_launch(&config, &command)
            .expect_err(&format!("accepted missing {option}, inline={inline}"))
            .to_string();
        assert!(error.contains(&missing), "{error}");
    }

    #[test]
    fn launch_validation_uses_last_single_artifact_and_every_adapter() {
        let (directory, mut config, mut request) = available_launch();
        let available = directory.join("test.gguf").display().to_string();
        config.models[0].file = "unused-missing.gguf".to_string();
        config.models[0].mmproj = Some("unused-missing-projector.gguf".to_string());
        request.extra_args = vec![
            format!("--model={available}"),
            "--mmproj".to_string(),
            available.clone(),
        ];
        validate_launch(&config, &build_command(&config, &request).unwrap()).unwrap();
        request.extra_args.extend([
            "--lora".to_string(),
            "missing-adapter.gguf".to_string(),
            format!("--lora={available}"),
        ]);
        assert!(
            validate_launch(&config, &build_command(&config, &request).unwrap())
                .unwrap_err()
                .to_string()
                .contains("missing-adapter.gguf")
        );
    }

    #[test]
    fn launch_validation_rejects_missing_artifact_option_values() {
        for args in [
            vec!["--model"],
            vec!["--mmproj="],
            vec!["--model-draft", "--metrics"],
        ] {
            let (_directory, config, mut request) = available_launch();
            request.extra_args = args.iter().map(|value| value.to_string()).collect();
            let error = validate_launch(&config, &build_command(&config, &request).unwrap())
                .unwrap_err()
                .to_string();
            assert!(error.contains("requires a value"), "{error}");
        }
    }

    #[test]
    fn launch_validation_checks_all_split_model_shards() {
        let (directory, mut config, request) = available_launch();
        config.models[0].file = "model-00001-of-00002.gguf".to_string();
        fs::write(directory.join(&config.models[0].file), b"first shard").unwrap();
        let command = build_command(&config, &request).unwrap();
        assert!(
            validate_launch(&config, &command)
                .unwrap_err()
                .to_string()
                .contains("model-00002-of-00002.gguf")
        );
        fs::write(directory.join("model-00002-of-00002.gguf"), b"second shard").unwrap();
        validate_launch(&config, &command).unwrap();
    }

    #[test]
    fn launch_validation_checks_local_vllm_references_and_tokenizers() {
        let (directory, mut config, mut request) = available_launch();
        request.model = "vllm-test".to_string();
        let model = config
            .models
            .iter_mut()
            .find(|model| model.key == request.model)
            .unwrap();
        model.model_ref = Some(directory.join("local-model").display().to_string());
        assert!(validate_launch(&config, &build_command(&config, &request).unwrap()).is_err());
        fs::create_dir(directory.join("local-model")).unwrap();
        validate_launch(&config, &build_command(&config, &request).unwrap()).unwrap();
        request.extra_args = vec![format!(
            "--tokenizer={}/missing-tokenizer",
            directory.path().display()
        )];
        assert!(
            validate_launch(&config, &build_command(&config, &request).unwrap())
                .unwrap_err()
                .to_string()
                .contains("missing-tokenizer")
        );
        request.extra_args = vec!["--tokenizer=example/tokenizer".to_string()];
        validate_launch(&config, &build_command(&config, &request).unwrap()).unwrap();
    }

    #[test]
    fn launch_validation_checks_the_configured_projector() {
        let mut config = config();
        config.models[0].file = "/etc/hosts".to_string();
        config.models[0].mmproj = Some("/definitely-missing/mmproj.gguf".to_string());
        let command = build_command(&config, &fallback_request(&config)).unwrap();
        assert!(
            validate_launch(&config, &command)
                .unwrap_err()
                .to_string()
                .contains("missing mmproj")
        );
    }

    #[test]
    fn vllm_preserves_explicit_host_in_split_and_inline_forms() {
        for args in [
            vec!["--host".to_string(), "0.0.0.0".to_string()],
            vec!["--host=192.0.2.1".to_string()],
        ] {
            let config = config();
            let command = build_command(
                &config,
                &LaunchRequest {
                    model: "vllm-test".to_string(),
                    preset: "balanced".to_string(),
                    port: None,
                    extra_args: args.clone(),
                },
            )
            .unwrap();
            assert_eq!(count_any_option(&command.args, "--host"), 1);
            assert_eq!(
                option_value(&command.args, &["--host"]),
                option_value(&args, &["--host"])
            );
        }
    }

    fn count_option(args: &[String], option: &str) -> usize {
        args.iter().filter(|arg| *arg == option).count()
    }

    fn count_any_option(args: &[String], option: &str) -> usize {
        args.iter()
            .filter(|arg| matches_option(arg, option))
            .count()
    }
}
