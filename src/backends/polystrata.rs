//! PolyStrata's `strata-poly` engine: single-file MoE models behind Strata's HTTP server. The
//! server, `/health`, `/metrics` and `/unload` are Strata's, so the capabilities mirror
//! `Strata`; what differs is the launch shape (a run config naming the engine instead of a
//! pack), the engine options, and the artifacts. The policy is the row's typed knobs, then its
//! arguments, the preset's and the request's, passed on as they are but for the seed.

use crate::backend_kind::BackendKind;
use crate::backend_kind::engine::EngineSpec;
use crate::backend_kind::strata_knobs::{
    ENGINE_BUILD_PATH, ENGINE_BUILD_POINTER, POLY_ENGINE_PATH as ENGINE,
};
use crate::backends::adapter::{
    EngineAdapter, PassedOn, RenderInput, ResolveInput, typed_passed_on,
};
use crate::backends::common::{
    CommandParts, assemble_command, parse_policy, push_path_options, push_server_identity,
    required_value, resolve_preset, strata_env, strata_launch, typed_launch_sources,
};
use crate::backends::program::{Hosting, ProgramSpec, RuntimeDir, VersionFile, VersionRead};
use crate::config::{Config, ModelConfig};
use crate::launch::argv::filter_options;
use crate::launch::resolve::TypedRow;
use crate::launch::{LaunchCommand, LaunchError, LaunchRequest};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const PYTHON_ENTRYPOINT: &str = include_str!("polystrata_adapter.py");
const SEED_OPTION: &str = "--expert-profile-seed";
/// The interpreter of the Python environment PolyStrata's server runs in (`.venv/bin/python` of its
/// checkout, which also holds `engine-poly/strata-poly`). The checkout is the runtime directory.
/// The interpreter is not run: no package name of PolyStrata is known to carry its version. The
/// build record of the Strata server it ships (`engine/BUILD.json`, which its own feature rules
/// read as well) states it, else the commit of the checkout; otherwise the person fills it in.
const PROGRAM: ProgramSpec = ProgramSpec {
    names: &["python"],
    hosting: Hosting::PythonEnvironment,
    runtime_dir: RuntimeDir::EnvironmentHolder,
    files: &[
        VersionFile::Record {
            path: "engine-poly/BUILD.json",
            pointer: ENGINE_BUILD_POINTER,
        },
        VersionFile::Record {
            path: ENGINE_BUILD_PATH,
            pointer: ENGINE_BUILD_POINTER,
        },
        VersionFile::GitCheckout,
    ],
    version: VersionRead::Unread,
};

/// The adapter of the PolyStrata engine behind Strata's server.
pub(crate) struct PolyStrataAdapter;

impl EngineAdapter for PolyStrataAdapter {
    fn spec(&self) -> &'static EngineSpec {
        BackendKind::PolyStrata.spec()
    }

    fn program(&self) -> &'static ProgramSpec {
        &PROGRAM
    }

    fn render(&self, input: &RenderInput<'_>) -> Result<LaunchCommand, LaunchError> {
        let (row, typed) = input.typed(self.spec())?;
        let resolve = &input.resolve;
        build_command(resolve.config, resolve.request, &row, &typed)
    }

    /// The typed knobs of the row, as a source of their own (`Row`), and the seed of each source
    /// as the command names it: the checkout's file, by its whole path, and written once
    /// (`--expert-profile-seed <path>`), however the source spelled it.
    fn passed_on(&self, input: &ResolveInput<'_>) -> PassedOn {
        let typed = typed_passed_on(self.spec(), input);
        let Some(root) = input
            .config
            .backend_runtime(input.model)
            .ok()
            .and_then(|runtime| runtime.runtime_dir.as_deref())
        else {
            return typed;
        };
        let terminal = server_root(root);
        PassedOn {
            row: Some(with_resolved_seed(&input.model.args, &terminal)),
            preset: Some(with_resolved_seed(input.preset(), &terminal)),
            request: Some(with_resolved_seed(&input.request.extra_args, &terminal)),
            ..typed
        }
    }
}

/// PolyStrata 0.2 packages the server and its data under `terminal/`; older trees keep them at the root.
pub(crate) fn has_terminal_directory(runtime: &Path) -> bool {
    runtime.join("terminal/serve/server.py").is_file()
}

fn server_root(runtime: &Path) -> PathBuf {
    if has_terminal_directory(runtime) {
        runtime.join("terminal")
    } else {
        runtime.to_path_buf()
    }
}

/// A seed is the checkout's own file when it is relative; the adapter copies it, never edits it.
fn resolved_seed(root: &Path, seed: &str) -> String {
    let seed = Path::new(seed);
    let resolved = if seed.is_absolute() {
        seed.to_path_buf()
    } else {
        root.join(seed)
    };
    resolved.display().to_string()
}

/// `args` with every `--expert-profile-seed` written as the option and the path the command names.
fn with_resolved_seed(args: &[String], root: &Path) -> Vec<String> {
    let mut out = Vec::with_capacity(args.len());
    let mut rest = args.iter();
    while let Some(argument) = rest.next() {
        let value = match argument.split_once('=') {
            Some((SEED_OPTION, value)) => Some(value),
            _ if argument == SEED_OPTION => rest.next().map(String::as_str),
            _ => None,
        };
        match value {
            Some(seed) => out.extend([SEED_OPTION.to_owned(), resolved_seed(root, seed)]),
            None => out.push(argument.clone()),
        }
    }
    out
}

/// The launch of the row `model` (as it is rendered: its profile, arguments and context): the
/// typed knobs first, then the raw arguments, the preset's and the request's, passed on as they are
/// (the seed apart), after the identity.
fn build_command(
    config: &Config,
    request: &LaunchRequest,
    model: &ModelConfig,
    typed: &TypedRow,
) -> Result<LaunchCommand, LaunchError> {
    let context = model.context;
    let preset_args = resolve_preset(config, request)?;
    let spec = BackendKind::PolyStrata.spec();
    let mut policy = Vec::new();
    let mut values = BTreeMap::new();
    for (source, arguments) in
        typed_launch_sources((&typed.args, &model.args), preset_args, request)
    {
        parse_policy(spec, source, arguments, &mut values, context)?;
        policy.extend(arguments.iter().cloned());
    }
    required_value("PolyStrata", &values, "--tokenizer")?;
    let launch = strata_launch("PolyStrata", config, model, request)?;
    let root = launch.root;
    let terminal = server_root(root);
    let learned_profile = config
        .settings
        .prompt_cache_dir
        .join("expert-profiles")
        .join(crate::identity::learned_profile_file_name(&model.key));
    let mut args = vec!["-c".to_string(), PYTHON_ENTRYPOINT.to_string()];
    push_path_options(
        &mut args,
        [
            ("--runtime-dir", terminal.clone()),
            ("--server-script", terminal.join("serve/server.py")),
            ("--engine-exe", root.join(ENGINE)),
            ("--expert-profile", learned_profile),
            ("--model", config.settings.model_dir.join(&model.file)),
        ],
    );
    push_server_identity(&mut args, &launch, context);
    // A relative seed is the checkout's own file; the adapter copies it, never edits it.
    if let Some(seed) = values.get(SEED_OPTION) {
        args.extend([SEED_OPTION.into(), resolved_seed(&terminal, seed)]);
    }
    // The seed is passed once and resolved rather than twice and raw.
    args.extend(filter_options(&policy, &[SEED_OPTION]));
    // The catalog owns policy; an inherited desktop preset must not overlay it.
    assemble_command(
        config,
        model,
        BackendKind::PolyStrata,
        CommandParts {
            port: launch.port,
            args,
            env: strata_env(model).into_iter().collect(),
        },
    )
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::backend_kind::knobs::{Knob, KnobDecl, ValueRule};
    use crate::config::{BackendRuntime, Config, ModelConfig};
    use crate::launch::LaunchRequest;
    use crate::launcher::{build_command, validate_launch};
    use crate::testkit::TempDir;
    use crate::units::Port;
    use std::path::PathBuf;

    const KEY: &str = "polystrata-test";
    const TOKENIZER_DIR: &str = "models/polystrata-test/tokenizer";
    const SEED: &str = "data/expert-profile-test.txt";

    struct Fixture {
        root: TempDir,
        config: Config,
        request: LaunchRequest,
    }

    fn write_fixture_files(files: &[PathBuf]) {
        use std::os::unix::fs::PermissionsExt;
        for path in files {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"fixture").unwrap();
            if path.ends_with(ENGINE) {
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
        }
    }

    impl Fixture {
        fn new() -> Self {
            let root = TempDir::new("polystrata-test");
            let mut config = crate::config::parse_config(include_str!(
                "../../tests/fixtures/polystrata-catalog.toml"
            ))
            .unwrap();
            config.settings.model_dir = root.join("models");
            config.settings.prompt_cache_dir = root.join("slot-cache");
            config.settings.prompt_cache_stage_dir = root.join("cache-staging");
            let runtime_dir = root.join("runtime");
            let runtime: &mut BackendRuntime = config.backends.get_mut("polystrata").unwrap();
            assert_eq!(runtime.kind, BackendKind::PolyStrata);
            runtime.runtime_dir = Some(runtime_dir.clone());
            // The catalog keeps `${model_dir}` until a host overlay expands it; the fixture
            // moved the directory after parsing.
            let model_dir = config.settings.model_dir.display().to_string();
            for arg in &mut config
                .models
                .iter_mut()
                .find(|model| model.key == KEY)
                .unwrap()
                .args
            {
                *arg = arg.replace("${model_dir}", &model_dir);
            }
            let model = config.model(KEY).unwrap().clone();
            let mut files: Vec<PathBuf> = crate::backend_kind::artifacts::STRATA_RUNTIME_FILES
                .iter()
                .map(|file| runtime_dir.join(file))
                .collect();
            files.push(runtime_dir.join(ENGINE));
            files.push(runtime_dir.join(SEED));
            for name in crate::backend_kind::artifacts::STRATA_TOKENIZER_FILES {
                files.push(root.join(TOKENIZER_DIR).join(name));
            }
            for shard in 1..=3 {
                files.push(
                    config.settings.model_dir.join(
                        model
                            .file
                            .replace("00001-of-00003", &format!("0000{shard}-of-00003")),
                    ),
                );
            }
            write_fixture_files(&files);
            Self {
                root,
                config,
                request: LaunchRequest {
                    model: KEY.into(),
                    preset: "balanced".into(),
                    port: Some(Port::from(18083)),
                    extra_args: vec![],
                },
            }
        }

        fn model_mut(&mut self) -> &mut ModelConfig {
            self.config
                .models
                .iter_mut()
                .find(|model| model.key == KEY)
                .unwrap()
        }
    }

    fn value<'a>(args: &'a [String], name: &str) -> &'a str {
        &args.windows(2).find(|pair| pair[0] == name).unwrap()[1]
    }

    #[test]
    fn nested_terminal_supplies_the_server_and_seed_beside_the_release_engine() {
        let f = Fixture::new();
        let runtime = f.root.join("runtime");
        let terminal = runtime.join("terminal");
        std::fs::create_dir(&terminal).unwrap();
        for directory in ["serve", "tools", "data"] {
            std::fs::rename(runtime.join(directory), terminal.join(directory)).unwrap();
        }
        let command = build_command(&f.config, &f.request).unwrap();
        for (option, path) in [
            ("--runtime-dir", terminal.clone()),
            ("--server-script", terminal.join("serve/server.py")),
            (super::SEED_OPTION, terminal.join(SEED)),
            ("--engine-exe", runtime.join(ENGINE)),
        ] {
            assert_eq!(std::path::Path::new(value(&command.args, option)), path);
        }
    }

    #[test]
    fn launch_names_the_engine_the_learned_profile_and_the_model_shard() {
        let f = Fixture::new();
        let command = build_command(&f.config, &f.request).unwrap();
        let runtime = f.root.join("runtime");
        assert_eq!(command.backend, BackendKind::PolyStrata);
        assert_eq!(command.port, Port::from(18083));
        assert_eq!(command.args[0], "-c");
        assert_eq!(
            value(&command.args, "--engine-exe"),
            runtime.join(ENGINE).to_str().unwrap()
        );
        assert_eq!(
            value(&command.args, "--server-script"),
            runtime.join("serve/server.py").to_str().unwrap()
        );
        assert_eq!(value(&command.args, "--max-context"), "131072");
        assert_eq!(
            value(&command.args, "--served-model-name"),
            "polystrata-test"
        );
        assert!(value(&command.args, "--model").ends_with("model-00001-of-00003.gguf"));
        // The shipped counts seed an Inference Brain-owned file and are never edited in place.
        let learned = std::path::Path::new(value(&command.args, "--expert-profile"));
        assert_eq!(
            learned.parent().unwrap(),
            f.root.join("slot-cache/expert-profiles")
        );
        assert_eq!(
            value(&command.args, "--expert-profile-seed"),
            runtime.join(SEED).to_str().unwrap()
        );
        assert_eq!(
            command
                .args
                .iter()
                .filter(|arg| arg.as_str() == "--expert-profile-seed")
                .count(),
            1,
            "the raw relative seed must not be forwarded beside the resolved one"
        );
        let env: BTreeMap<_, _> = command.env.iter().cloned().collect();
        assert_eq!(env.get("STRATA_NO_PRESET").map(String::as_str), Some("1"));
    }

    #[test]
    fn restarting_after_the_engine_rewrote_its_profile_keeps_the_model_profile() {
        let f = Fixture::new();
        let model = f.config.model(KEY).unwrap();
        let artifact = f.config.settings.model_dir.join(&model.file);
        let command = build_command(&f.config, &f.request).unwrap();
        let profile = |command: &LaunchCommand| {
            crate::model_profile::from_launch(command, &artifact, None).id
        };
        let learned = PathBuf::from(value(&command.args, "--expert-profile"));
        std::fs::create_dir_all(learned.parent().unwrap()).unwrap();
        let first_start = profile(&command);

        // The first stop creates the learned profile, later stops grow and re-date it.
        std::fs::write(&learned, b"counts after one session").unwrap();
        assert_eq!(first_start, profile(&command));
        std::fs::write(&learned, b"counts after a second, longer session").unwrap();
        let file = std::fs::File::options().write(true).open(&learned).unwrap();
        file.set_modified(std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1))
            .unwrap();
        drop(file);
        let restarted = build_command(&f.config, &f.request).unwrap();
        assert_eq!(first_start, profile(&restarted));

        // Control: a replaced engine binary or model shard is a real change.
        let engine = f.root.join("runtime").join(ENGINE);
        std::fs::write(&engine, b"a different engine build").unwrap();
        let new_engine = profile(&restarted);
        assert_ne!(first_start, new_engine, "engine");
        std::fs::write(&artifact, b"a different model shard, longer").unwrap();
        assert_ne!(new_engine, profile(&restarted), "model shard");
    }

    #[test]
    fn a_catalog_environment_cannot_re_enable_saved_presets() {
        let mut f = Fixture::new();
        f.model_mut().env.extend([
            ("STRATA_NO_PRESET".into(), "0".into()),
            ("STRATA_PREFILL_AUTO_MAX".into(), "16384".into()),
        ]);
        let command = build_command(&f.config, &f.request).unwrap();
        let env: BTreeMap<_, _> = command.env.iter().cloned().collect();
        assert_eq!(env["STRATA_NO_PRESET"], "1");
        assert_eq!(env["STRATA_PREFILL_AUTO_MAX"], "16384");
    }

    #[test]
    fn a_complete_install_validates_and_a_missing_tokenizer_or_shard_does_not() {
        let f = Fixture::new();
        let command = build_command(&f.config, &f.request).unwrap();
        validate_launch(&f.config, &command).unwrap();
        std::fs::remove_file(f.root.join(TOKENIZER_DIR).join("merges.txt")).unwrap();
        assert!(
            validate_launch(&f.config, &command)
                .unwrap_err()
                .to_string()
                .contains("merges.txt")
        );
        let f = Fixture::new();
        let command = build_command(&f.config, &f.request).unwrap();
        std::fs::remove_file(
            f.root
                .join("models/polystrata-test/weights/model-00003-of-00003.gguf"),
        )
        .unwrap();
        assert!(
            validate_launch(&f.config, &command)
                .unwrap_err()
                .to_string()
                .contains("00003-of-00003"),
            "a split GGUF is usable only with every shard"
        );
    }

    #[test]
    fn tuning_options_are_forwarded_from_every_source_and_the_last_value_reaches_the_engine() {
        let mut f = Fixture::new();
        f.model_mut().args.extend(["--threads".into(), "8".into()]);
        f.config
            .presets
            .get_mut("balanced")
            .unwrap()
            .extend(["--prompt-batch=2048".into()]);
        f.request.extra_args = vec![
            "--threads".into(),
            "6".into(),
            "--cpu-share".into(),
            "0.5".into(),
        ];
        let command = build_command(&f.config, &f.request).unwrap();
        let threads: Vec<_> = command
            .args
            .windows(2)
            .filter(|pair| pair[0] == "--threads")
            .map(|pair| pair[1].as_str())
            .collect();
        assert_eq!(
            threads,
            ["8", "6"],
            "argparse in the engine launcher takes the last"
        );
        assert!(command.args.iter().any(|arg| arg == "--no-draft"));
        assert!(command.args.iter().any(|arg| arg == "--prompt-batch=2048"));
        assert_eq!(value(&command.args, "--cpu-share"), "0.5");
    }

    #[test]
    fn output_changing_and_reserved_options_are_refused() {
        for (arguments, expected) in [
            (
                vec!["--skip-weight", "0.095"],
                "reserved PolyStrata option `--skip-weight`",
            ),
            (
                vec!["--tail-skip", "2"],
                "reserved PolyStrata option `--tail-skip`",
            ),
            (
                vec!["--skip-weight=0.095"],
                "reserved PolyStrata option `--skip-weight`",
            ),
            (
                vec!["--model", "/tmp/x.gguf"],
                "reserved PolyStrata option `--model`",
            ),
            (
                vec!["--engine=strata"],
                "reserved PolyStrata option `--engine`",
            ),
            (
                vec!["--spec", "4"],
                "not supported by supervised PolyStrata",
            ),
            (
                vec!["--threads", "0"],
                "invalid PolyStrata option `--threads`",
            ),
            (
                vec!["--prompt-batch", "8192"],
                "invalid PolyStrata option `--prompt-batch`",
            ),
            (
                vec!["--cpu-share", "1.5"],
                "invalid PolyStrata option `--cpu-share`",
            ),
            (
                vec!["--expert-swaps", "128"],
                "invalid PolyStrata option `--expert-swaps`",
            ),
            (vec!["--threads"], "requires a value"),
        ] {
            for source in ["model", "preset", "request"] {
                let mut f = Fixture::new();
                let args = arguments.iter().map(|arg| arg.to_string());
                match source {
                    "model" => f.model_mut().args.extend(args),
                    "preset" => f.config.presets.get_mut("balanced").unwrap().extend(args),
                    _ => f.request.extra_args.extend(args),
                }
                let error = build_command(&f.config, &f.request)
                    .unwrap_err()
                    .to_string();
                assert!(error.contains(expected), "{source} {arguments:?}: {error}");
            }
        }
    }

    #[test]
    fn expert_swaps_stop_at_the_engines_limit_of_64() {
        for (swaps, accepted) in [("0", true), ("1", true), ("64", true), ("65", false)] {
            let mut f = Fixture::new();
            f.request.extra_args = vec!["--expert-swaps".into(), swaps.into()];
            let result = build_command(&f.config, &f.request);
            assert_eq!(result.is_ok(), accepted, "--expert-swaps {swaps}");
            if let Ok(command) = result {
                assert_eq!(value(&command.args, "--expert-swaps"), swaps);
            }
        }
    }

    #[test]
    fn the_whitelist_forwards_every_supported_engine_option_with_a_valid_value() {
        let valued = [
            ("--tokenizer", "tokenizer-dir"),
            ("--expert-profile-seed", "data/other-seed.txt"),
            ("--draft-model", "draft.gguf"),
            ("--threads", "16"),
            ("--prompt-batch", "1024"),
            ("--vram-reserve-mib", "512"),
            ("--stage-mib", "256"),
            ("--stage-ahead", "2"),
            ("--cpu-share", "0.25"),
            ("--expert-swaps", "8"),
            ("--window", "4"),
            ("--lookup", "3"),
            ("--prompt-cache", "4"),
            ("--prompt-cache-every", "2048"),
            ("--conversation-cache-mib", "1024"),
            ("--conversation-cache-slots", "2"),
            ("--conversation-cache-min-tokens", "512"),
            ("--conversation-cache-min-free-mib", "2048"),
            ("--temperature", "0.7"),
            ("--top-p", "0.9"),
            ("--top-k", "20"),
            ("--min-p", "0.05"),
            ("--reasoning-effort", "xhigh"),
            ("--default-max-tokens", "4096"),
        ];
        let rows = BackendKind::PolyStrata.spec().knobs;
        let options = |wanted: fn(&KnobDecl) -> bool| -> Vec<&'static str> {
            rows.iter()
                .filter(|row| wanted(row))
                .flat_map(|row| row.flags.iter().copied())
                .collect()
        };
        let value_options = options(|row| row.value != ValueRule::Flag && row.knob != Knob::Slots);
        let flag_options = options(|row| row.value == ValueRule::Flag);
        assert_eq!(
            valued.len(),
            value_options.len(),
            "a new value option needs a case here"
        );
        for (name, _) in valued {
            assert!(value_options.contains(&name), "{name}");
        }
        let mut f = Fixture::new();
        // The fixture's own tokenizer is the one the launch requires; override it last.
        let tokenizer = f.root.join(TOKENIZER_DIR).display().to_string();
        f.request.extra_args = valued
            .iter()
            .flat_map(|(name, value)| {
                let value = if *name == "--tokenizer" {
                    tokenizer.as_str()
                } else {
                    value
                };
                [name.to_string(), value.to_string()]
            })
            .chain(flag_options.iter().map(|flag| flag.to_string()))
            .collect();
        let command = build_command(&f.config, &f.request).unwrap();
        for flag in flag_options {
            assert!(command.args.iter().any(|arg| arg == flag), "{flag}");
        }
        for (name, expected) in valued {
            if matches!(name, "--tokenizer" | "--expert-profile-seed") {
                continue;
            }
            assert_eq!(value(&command.args, name), expected, "{name}");
        }
    }

    #[test]
    fn a_launch_without_a_tokenizer_or_runtime_directory_is_refused() {
        let mut f = Fixture::new();
        f.model_mut().args.clear();
        assert!(
            build_command(&f.config, &f.request)
                .unwrap_err()
                .to_string()
                .contains("requires `--tokenizer`")
        );
        let mut f = Fixture::new();
        f.config.backends.get_mut("polystrata").unwrap().runtime_dir = None;
        assert!(
            build_command(&f.config, &f.request)
                .unwrap_err()
                .to_string()
                .contains("requires runtime_dir")
        );
    }

    #[test]
    fn the_adapter_writes_the_run_config_seeds_the_profile_and_hands_over_to_the_server() {
        let f = Fixture::new();
        let runtime = f.root.join("runtime");
        std::fs::write(runtime.join(SEED), b"counts 1 2 3\n").unwrap();
        std::fs::write(
            runtime.join("serve/server.py"),
            "import json, sys\n\
             def main():\n    \
                 config = json.load(open(sys.argv[sys.argv.index('--config') + 1]))\n    \
                 shared = json.load(open(sys.argv[sys.argv.index('--config') + 1].replace('.json', '.shared-settings.json')))\n    \
                 print(json.dumps({'argv': sys.argv[1:], 'config': config, 'shared': shared}))\n",
        )
        .unwrap();
        let mut f = f;
        f.model_mut().args.extend([
            "--threads".into(),
            "8".into(),
            "--window".into(),
            "4".into(),
            "--temperature".into(),
            "0.7".into(),
            "--top-k".into(),
            "20".into(),
            "--reasoning-effort".into(),
            "xhigh".into(),
            "--default-max-tokens".into(),
            "4096".into(),
        ]);
        let command = build_command(&f.config, &f.request).unwrap();
        let output = std::process::Command::new(&command.program)
            .args(&command.args)
            .env("INFERENCE_BRAIN_LOG_DIR", f.root.join("logs"))
            .envs(command.env.iter().cloned())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let seen: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(seen["argv"][0], "--engine");
        assert_eq!(seen["argv"][1], "strata");
        assert_eq!(seen["argv"][5], "127.0.0.1");
        let config = &seen["config"];
        assert_eq!(config["exe"], runtime.join(ENGINE).to_str().unwrap());
        assert_eq!(config["port"], 18083);
        assert_eq!(config["model_name"], "polystrata-test");
        assert_eq!(config["sampling"]["temperature"], 0.7);
        assert_eq!(config["sampling"]["top_k"], 20);
        assert_eq!(seen["shared"]["reasoning_effort"], "high");
        assert_eq!(seen["shared"]["max_tokens"], 4096);
        let engine: Vec<&str> = config["args"]
            .as_array()
            .unwrap()
            .iter()
            .map(|arg| arg.as_str().unwrap())
            .collect();
        assert_eq!(engine[0], "--model");
        assert!(engine[1].ends_with("model-00001-of-00003.gguf"));
        assert_eq!(&engine[2..4], ["--max-context", "131072"]);
        assert_eq!(engine[4], "--expert-profile");
        // The catalog's own `--no-draft` comes first, then the options this test added.
        assert_eq!(
            &engine[6..],
            ["--no-draft", "--threads", "8", "--window", "4"]
        );
        // The learned profile is a private copy of the seed; the checkout keeps its own.
        let learned = std::path::Path::new(engine[5]);
        assert_eq!(std::fs::read(learned).unwrap(), b"counts 1 2 3\n");
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                learned.metadata().unwrap().permissions().mode() & 0o777,
                0o600
            );
            assert_eq!(
                learned
                    .parent()
                    .unwrap()
                    .metadata()
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o700
            );
        }
        assert_eq!(
            std::fs::read(runtime.join(SEED)).unwrap(),
            b"counts 1 2 3\n"
        );
        // A learned profile survives the next start instead of being reseeded.
        std::fs::write(learned, b"learned 9\n").unwrap();
        let again = std::process::Command::new(&command.program)
            .args(&command.args)
            .env("INFERENCE_BRAIN_LOG_DIR", f.root.join("logs"))
            .output()
            .unwrap();
        assert!(again.status.success());
        assert_eq!(std::fs::read(learned).unwrap(), b"learned 9\n");
    }

    #[test]
    fn capabilities_share_the_strata_server_and_keep_slot_state_off() {
        let c = BackendKind::PolyStrata.capabilities();
        let r = BackendKind::PolyStrata.spec().readiness.http().unwrap();
        assert_eq!(r.path, "/health");
        assert_eq!(r.required_json_bool_fields, &[("loaded", true)]);
        assert!(!c.prompt_cache && !c.conversation_cache && !c.prompt_cache_writeback);
        // The engine's `--batch` is the slot count (`polystrata_knobs` pins its declaration); it
        // gives every slot the whole context and keeps no slot state to save.
        assert!(c.parallel_slots.is_some());
        assert_eq!(
            c.slot_context,
            crate::backend_kind::capabilities::SlotContext::Replicated
        );
        assert!(c.single_slot_flags.is_empty());
        assert_eq!(
            c.telemetry,
            crate::backend_kind::capabilities::TelemetryStrategy::StrataMetrics
        );
        assert_eq!(BackendKind::PolyStrata.as_str(), "polystrata");
        assert_eq!(BackendKind::PolyStrata.default_runtime_id(), "polystrata");
        // `--expert-profile` is always on the command line, so every stop flushes the counts.
        assert_eq!(c.http_shutdown.unwrap().enabling_option, "--expert-profile");
    }
}
