//! The Strata adapter: the launch command of the Strata runtime, a Python HTTP server over a native
//! engine that serves a model from a pack directory (`--pack`), with an MTP directory (`--mtp`) if any.
//!
//! The command runs the embedded `strata_adapter.py` (`include_str!`) with paths in the runtime
//! directory that `common::strata_launch` resolves. The row's typed knobs, its arguments, the
//! preset and the request, in that order, may carry only the options the Strata knob rows declare
//! (`backend_kind::strata_knobs`), each value judged by the rule of its row; any other option, and
//! those the adapter sets itself (the spec's `reserved`), is refused with a typed `LaunchError`.
//! `--pack` is required; `--mtp` is optional (without it the adapter drops `--spec-min-p`, as upstream), and a folder it names that is not complete leaves the line with `--spec-min-p` (`strata_mtp`), so it never fails the start. `--ple-shard` selects the PLE table's model shard;
//! without it, a split model whose table is in a later shard gets that shard (`strata_ple`).
//! `--ple-file` and `--embd-file` come as a pair for separate tables. `--vision` needs the
//! row's projector, `--image-max-tokens` and `--vram-reserve-mib`. `--expert-profile-kind` and the
//! vision paths the adapter adds come before the policy. A launch whose sources state no
//! `--vram-reserve-mib` ends with the setup's floor of 2717 MiB (`least_reserve`), and every launch
//! keeps the per-layer table off the RAM (`STRATA_PLE_AUTO_RAM=0`, `strata_ple`).
//!
//! With the prompt cache enabled it adds the slot save path and a per-model expert-profile save
//! file. It leaves the engine's kernel switches (`STRATA_SM120_PERF` and six more) to the engine,
//! which picks them per card, unless the catalog's `env` sets one; on an RTX 5090 the engine's own
//! choice decodes Swift 1.5 about a fifth faster than all of them off, in the same memory. Start at
//! `build_command`.

use crate::backend_kind::BackendKind;
use crate::backend_kind::engine::EngineSpec;
use crate::backend_kind::fit_rules::STRATA_LAUNCH_RESERVE_MIB;
use crate::backend_kind::strata_knobs::{ENGINE_BUILD_PATH, ENGINE_BUILD_POINTER};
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

pub(crate) use crate::backend_kind::artifacts::{
    STRATA_MTP_FILES as MTP_FILES, STRATA_PACK_FILES as PACK_FILES,
    STRATA_TOKENIZER_FILES as TOKENIZER_FILES,
};

const PYTHON_ENTRYPOINT: &str = include_str!("strata_adapter.py");

/// The interpreter of the Python environment Strata is installed in (`.venv/bin/python` of its
/// checkout). The checkout, the folder that holds the environment, is the runtime directory: the engine, its sources and the build record
/// the feature rules read are below it. Strata is used from its checkout and installs no package of
/// its own, so the interpreter is not asked: the version is the one the build record states
/// (`engine/BUILD.json`, the rule of `ENGINE_BUILD`), read from the file, else the commit of the
/// checkout.
const PROGRAM: ProgramSpec = ProgramSpec {
    names: &["python"],
    hosting: Hosting::PythonEnvironment,
    runtime_dir: RuntimeDir::EnvironmentHolder,
    files: &[
        VersionFile::Record {
            path: ENGINE_BUILD_PATH,
            pointer: ENGINE_BUILD_POINTER,
        },
        VersionFile::GitCheckout,
    ],
    version: VersionRead::Unread,
};

/// The adapter of the Strata runtime's Python HTTP server.
pub(crate) struct StrataAdapter;

impl EngineAdapter for StrataAdapter {
    fn spec(&self) -> &'static EngineSpec {
        BackendKind::Strata.spec()
    }

    fn program(&self) -> &'static ProgramSpec {
        &PROGRAM
    }

    fn render(&self, input: &RenderInput<'_>) -> Result<LaunchCommand, LaunchError> {
        let (row, typed) = input.typed(self.spec())?;
        let resolve = &input.resolve;
        build_command(resolve.config, resolve.request, &row, &typed)
    }

    /// The typed knobs of the row are a source of their own (`Row`), below the row's raw
    /// arguments; every argument of the three sources is passed on whole.
    fn passed_on(&self, input: &ResolveInput<'_>) -> PassedOn {
        typed_passed_on(self.spec(), input)
    }
}

/// How a row that another engine of the runtime serves is launched: one Strata set up by itself, or
/// one of the shapes with an engine of its own. `None` is a row of the main engine.
fn shape_command(config: &Config, model: &ModelConfig) -> Option<ShapeCommand> {
    if super::strata_setup::row(&model.args) {
        return Some(super::strata_setup::command);
    }
    if super::strata_qwen4::local_pack(&config.settings.model_dir.join(&model.file))
        || super::strata_qwen4::gguf_row(&model.args)
    {
        return Some(super::strata_qwen4::command);
    }
    if super::strata_glimmer::row(&model.args) {
        return Some(super::strata_glimmer::command);
    }
    super::strata_inkling::row(&model.args).then_some(super::strata_inkling::command)
}

type ShapeCommand =
    fn(&Config, &LaunchRequest, &ModelConfig, &TypedRow) -> Result<LaunchCommand, LaunchError>;

/// The launch of the row `model` (as it is rendered: its profile, arguments and context): the
/// typed knobs first, then the raw arguments, the preset's and the request's, all through the
/// option parser of the Strata rows.
fn build_command(
    config: &Config,
    request: &LaunchRequest,
    model: &ModelConfig,
    typed: &TypedRow,
) -> Result<LaunchCommand, LaunchError> {
    if let Some(engine) = shape_command(config, model) {
        return engine(config, request, model, typed);
    }
    let context = model.context;
    let preset_args = resolve_preset(config, request)?;
    let spec = BackendKind::Strata.spec();
    let mut policy = Vec::new();
    let mut values = BTreeMap::new();
    let mut vision = false;
    for (source, arguments) in
        typed_launch_sources((&typed.args, &model.args), preset_args, request)
    {
        let flags = parse_policy(spec, source, arguments, &mut values, context)?;
        vision |= flags.contains("--vision");
        policy.extend(filter_options(arguments, &["--expert-profile-kind"]));
    }
    let pack = required_value("Strata", &values, crate::backend_kind::STRATA_PACK_FLAG)?;
    // A ready-made pack (NVFP4) keeps its n-gram table and token embedding in
    // files of their own; the adapter needs both or neither.
    if values.contains_key("--ple-file") != values.contains_key("--embd-file") {
        return Err(LaunchError::PleWithoutEmbedding);
    }
    if values.contains_key("--ple-shard") && values.contains_key("--ple-file") {
        return Err(LaunchError::PleShardWithSeparateTables);
    }
    let launch = strata_launch("Strata", config, model, request)?;
    let root = launch.root;
    let coder = values.get("--expert-profile-kind") == Some(&"coder");
    let mut args = runtime_args(config, model, (root, pack), coder);
    if !coder && !values.contains_key("--ple-shard") && !values.contains_key("--ple-file") {
        args.extend(table_shard_args(config, model)?);
    }
    push_server_identity(&mut args, &launch, context);
    if config.prompt_cache_enabled(model) {
        args.extend(slot_cache_args(config, model));
    }
    if vision {
        args.extend(vision_args(config, model, root, &values)?);
    }
    args.extend(crate::backends::strata_mtp::usable_policy(
        policy,
        values.get("--mtp").copied(),
    ));
    args.extend(least_reserve(&values));
    assemble_command(
        config,
        model,
        BackendKind::Strata,
        CommandParts {
            port: launch.port,
            args,
            env: environment(model),
        },
    )
}

/// `--vram-reserve-mib` at the setup's floor ([`STRATA_LAUNCH_RESERVE_MIB`]) for a launch whose
/// sources state no reserve: the setup and the add of an own file write one into the row, but a
/// row of an older build, a hand-written row and an own file added while the card was unknown
/// carry none and left the card to the engine. A reserve any source states is its own.
fn least_reserve(values: &BTreeMap<&str, &str>) -> Vec<String> {
    const RESERVE: &str = "--vram-reserve-mib";
    if values.contains_key(RESERVE) {
        return Vec::new();
    }
    vec![RESERVE.to_owned(), STRATA_LAUNCH_RESERVE_MIB.to_string()]
}

/// The options that open the command: the adapter source, the runtime and the model, the
/// tokenizer of the pack and, for the coder profile, the family the adapter must carry on. They
/// are hoisted before the identity and the policy.
fn runtime_args(
    config: &Config,
    model: &ModelConfig,
    (root, pack): (&Path, &str),
    coder: bool,
) -> Vec<String> {
    let expert_profile = if coder {
        "data/expert-profile-coder.bin"
    } else {
        "data/expert-profile.bin"
    };
    let mut args = vec!["-c".to_string(), PYTHON_ENTRYPOINT.to_string()];
    push_path_options(
        &mut args,
        [
            ("--runtime-dir", root.to_path_buf()),
            ("--server-script", root.join("serve/server.py")),
            ("--engine-exe", native_engine(root, "strata")),
            ("--expert-profile", root.join(expert_profile)),
            ("--model", config.settings.model_dir.join(&model.file)),
            ("--tokenizer", Path::new(pack).join("tokenizer")),
        ],
    );
    if coder {
        // Coder's PLE table lives in shard 2. Carry the effective owned family
        // so the adapter can leave its selection to the native split loader.
        args.extend(["--expert-profile-kind".into(), "coder".into()]);
    }
    args
}

/// `--ple-shard` for a split model whose per-layer token-embedding table is not in its first
/// shard (`strata_ple`); nothing for a single file or a table in the first shard, which the
/// adapter passes as the model itself.
fn table_shard_args(config: &Config, model: &ModelConfig) -> Result<Vec<String>, LaunchError> {
    let first = config.settings.model_dir.join(&model.file);
    let shard = crate::backends::strata_ple::ple_shard(&model.key, &first)?;
    Ok(shard.map_or_else(Vec::new, |shard| {
        vec!["--ple-shard".into(), shard.display().to_string()]
    }))
}

/// The slot cache and the expert profile the engine learns, both owned by Inference Brain.
fn slot_cache_args(config: &Config, model: &ModelConfig) -> [String; 4] {
    let dir = &config.settings.prompt_cache_dir;
    [
        "--slot-save-path".into(),
        dir.display().to_string(),
        "--expert-profile-save".into(),
        dir.join("expert-profiles")
            .join(crate::identity::learned_profile_file_name(&model.key))
            .display()
            .to_string(),
    ]
}

fn vision_args(
    config: &Config,
    model: &ModelConfig,
    root: &Path,
    values: &BTreeMap<&str, &str>,
) -> Result<[String; 4], LaunchError> {
    let projector = model
        .mmproj_path(&config.settings.model_dir)
        .ok_or_else(|| LaunchError::VisionWithoutProjector {
            engine: "Strata",
            model: model.key.clone(),
        })?;
    required_value("Strata", values, "--image-max-tokens")?;
    required_value("Strata", values, "--vram-reserve-mib")?;
    Ok([
        "--vision-exe".into(),
        native_engine(root, "strata-vision").display().to_string(),
        "--mmproj".into(),
        projector.display().to_string(),
    ])
}

pub(crate) fn native_engine(root: &Path, name: &str) -> PathBuf {
    root.join("engine")
        .join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
}

/// The environment of a launch: the catalog's `env`, with saved engine presets blocked
/// (`strata_env`) and the per-layer table kept off the RAM (`strata_ple::keep_table_reads`). The
/// kernel switches are the engine's to choose per card; a catalog that wants one set states it in
/// `env`.
fn environment(model: &ModelConfig) -> Vec<(String, String)> {
    let mut env = strata_env(model);
    super::strata_ple::keep_table_reads(&mut env);
    env.into_iter().collect()
}

#[cfg(test)]
pub(crate) fn install_test_runtime(config: &mut Config, target: &str, root: &std::path::Path) {
    use crate::config::BackendRuntime;
    let program = config
        .backend_program(config.model(target).unwrap())
        .unwrap();
    let mut runtime = BackendRuntime::declared(BackendKind::Strata, program);
    runtime.runtime_dir = Some(root.to_path_buf());
    config.backends.insert("strata".into(), runtime);
    let suffix = std::env::consts::EXE_SUFFIX;
    let engine = format!("engine/strata{suffix}");
    let vision = format!("engine/strata-vision{suffix}");
    for relative in crate::backend_kind::artifacts::STRATA_RUNTIME_FILES
        .iter()
        .copied()
        .chain([
            engine.as_str(),
            vision.as_str(),
            "data/expert-profile.bin",
            "pack/index.txt",
            "pack/dense.bin",
            "pack/native_experts.txt",
            "pack/tokenizer/vocab.json",
            "pack/tokenizer/merges.txt",
            "pack/tokenizer/token_type.json",
            "pack/tokenizer/chat_template.jinja",
            "mtp/dense.txt",
            "mtp/dense.bin",
            "mtp/experts.bin",
            "mtp/draft_vocab.bin",
        ])
    {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"fixture").unwrap();
        #[cfg(unix)]
        if relative.starts_with("engine/") {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    let artifact_dir = config.settings.model_dir.join("strata-fixture");
    std::fs::create_dir_all(&artifact_dir).unwrap();
    for file in [
        "model-00001-of-00002.gguf",
        "model-00002-of-00002.gguf",
        "mmproj.gguf",
    ] {
        std::fs::write(artifact_dir.join(file), b"gguf fixture").unwrap();
    }
    let model = config
        .models
        .iter_mut()
        .find(|model| model.key == target)
        .unwrap();
    model.backend_kind = BackendKind::Strata;
    model.backend_runtime = "strata".into();
    model.file = "strata-fixture/model-00001-of-00002.gguf".into();
    model.mmproj = Some("strata-fixture/mmproj.gguf".into());
    model.served_model_id = Some("inference-brain".into());
    model.context = 262_144;
    model.args = [
        "--pack".into(),
        root.join("pack").display().to_string(),
        "--mtp".into(),
        root.join("mtp").display().to_string(),
        "--expert-cache".into(),
        "auto".into(),
        "--prefill".into(),
        "auto".into(),
        "--spec".into(),
        "4".into(),
        "--spec-min-p".into(),
        "0.5".into(),
        "--kv".into(),
        "int8".into(),
        "--kv-resident".into(),
        "32768".into(),
        "--vision".into(),
        "--vram-reserve-mib".into(),
        "700".into(),
        "--image-max-tokens".into(),
        "1024".into(),
        "--temperature".into(),
        "1.0".into(),
        "--top-p".into(),
        "0.95".into(),
        "--top-k".into(),
        "20".into(),
        "--reasoning-effort".into(),
        "xhigh".into(),
        "--default-max-tokens".into(),
        "100000".into(),
    ]
    .to_vec();
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::launch::params::launch_params_json;
    use crate::launch::{ArgSource, LaunchRequest};
    use crate::launcher::{build_command, validate_launch};
    use crate::testkit::TempDir;
    use crate::testkit::backend::isolate_cache_dirs;
    use crate::units::Port;
    use std::path::PathBuf;

    struct Fixture {
        root: TempDir,
        config: Config,
        request: LaunchRequest,
    }
    impl Fixture {
        fn new() -> Self {
            let root = TempDir::new("strata-test");
            let mut config =
                crate::config::parse_config(include_str!("../../tests/fixtures/catalog.toml"))
                    .unwrap();
            config.settings.model_dir = root.join("models");
            isolate_cache_dirs(&mut config, &root);
            let target = "llama-test";
            config.backends.get_mut("llama-cpp").unwrap().program =
                PathBuf::from("/usr/bin/python3");
            install_test_runtime(&mut config, target, &root.join("runtime"));
            Self {
                root,
                config,
                request: LaunchRequest {
                    model: target.into(),
                    preset: "balanced".into(),
                    port: Some(Port::from(18082)),
                    extra_args: vec![],
                },
            }
        }
        fn model_mut(&mut self) -> &mut ModelConfig {
            self.config
                .models
                .iter_mut()
                .find(|m| m.key == self.request.model)
                .unwrap()
        }
    }
    #[test]
    fn strata_environment_blocks_saved_presets_and_leaves_the_kernels_to_the_engine() {
        let mut f = Fixture::new();
        f.model_mut().env.clear();
        let performance_flags = [
            "STRATA_SM120_PERF",
            "STRATA_PF_FUSED",
            "STRATA_GU_SWIGLU",
            "STRATA_SIDE_MIXER",
            "STRATA_ATTN_DAILY",
            "STRATA_GR_UP75",
            "STRATA_GR_DOWN_TG",
        ];
        let c = build_command(&f.config, &f.request).unwrap();
        let env: BTreeMap<_, _> = c.env.iter().cloned().collect();
        assert_eq!(env.get("STRATA_NO_PRESET").map(String::as_str), Some("1"));
        for name in performance_flags {
            assert_eq!(env.get(name), None, "{name}: the engine picks it per card");
        }
        std::fs::write(
            f.root.join("runtime/serve/server.py"),
            format!("import json, os\ndef main():\n    print(json.dumps({{name: os.environ[name] for name in ['STRATA_NO_PRESET'] + {}}}))\n", serde_json::to_string(&performance_flags).unwrap()),
        )
        .unwrap();
        let output = std::process::Command::new(&c.program)
            .args(&c.args)
            .env("STRATA_NO_PRESET", "0")
            .envs(performance_flags.iter().map(|name| (name, "1")))
            .env("STRATA_SIDE_MIXER", "2")
            .env("INFERENCE_BRAIN_LOG_DIR", f.root.join("logs"))
            .envs(c.env.iter().cloned())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        // A saved preset stays blocked; a switch set in the environment of the desktop is the
        // person's own and reaches the engine as it is.
        let observed: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let expected: BTreeMap<_, _> = performance_flags
            .iter()
            .map(|name| {
                (
                    *name,
                    if *name == "STRATA_SIDE_MIXER" {
                        "2"
                    } else {
                        "1"
                    },
                )
            })
            .chain([("STRATA_NO_PRESET", "1")])
            .collect();
        assert_eq!(observed, serde_json::to_value(expected).unwrap());
        f.model_mut().env.extend(
            performance_flags
                .iter()
                .map(|name| (name.to_string(), "1".into())),
        );
        f.model_mut().env.extend([
            ("STRATA_NO_PRESET".into(), "0".into()),
            ("STRATA_PREFILL_AUTO_MAX".into(), "16384".into()),
        ]);
        let c = build_command(&f.config, &f.request).unwrap();
        let env: BTreeMap<_, _> = c.env.iter().cloned().collect();
        assert_eq!(env["STRATA_NO_PRESET"], "1");
        for name in performance_flags {
            assert_eq!(env[name], "1", "{name}");
        }
        assert_eq!(env["STRATA_PREFILL_AUTO_MAX"], "16384");
    }

    #[test]
    fn qwen4_native_pack_launch_reads_its_conversion_and_sibling_lookup_table() {
        let mut f = Fixture::new();
        let model = f.model_mut();
        model.file = "Qwen4-35B-A3B-Compact.strata".into();
        model.args.clear();
        model.context = 131_072;
        // Nothing converted yet: the engine would stop at its own argument error, so the start
        // is refused before anything is stopped.
        let refused = build_command(&f.config, &f.request)
            .unwrap_err()
            .to_string();
        assert!(refused.contains("has not been converted"), "{refused}");
        assert!(refused.contains("main/compact"), "{refused}");
        for member in [
            "Compact.gguf",
            "profile.bin",
            "pack/native_experts.txt",
            "pack/tokenizer/vocab.json",
        ] {
            f.root
                .write(format!("models/main/compact/{member}"), b"fixture");
        }
        let c = build_command(&f.config, &f.request).unwrap();
        let component = f
            .root
            .join("runtime")
            .join(super::super::strata_qwen4::DIRECTORY);
        for (flag, expected) in [
            (
                "--engine-exe",
                super::super::strata_qwen4::program(&component),
            ),
            ("--models-folder", f.root.join("models")),
            (
                "--ple-gguf",
                f.root.join("models/Qwen4-35B-A3B-PLE-Q4.gguf"),
            ),
        ] {
            assert!(
                c.args
                    .windows(2)
                    .any(|p| p[0] == flag && Path::new(&p[1]) == expected),
                "{flag}"
            );
        }
        assert!(
            c.args
                .windows(2)
                .any(|p| p[0] == "--build" && p[1] == "Compact")
        );
        // The removed standalone host's dialect is gone: the engine is handed the conversion
        // and the folder it lives in, never the pack's own arguments or a tokenizer of the
        // component.
        for gone in ["--pack", "--tokenizer", "--qwen4-mtp"] {
            assert!(!c.args.iter().any(|arg| arg == gone), "{gone}");
        }
        let table = "Qwen4-35B-A3B-PLE-Q8_0.gguf";
        f.model_mut().args = vec!["--ple-file".into(), table.into()];
        let with_table = build_command(&f.config, &f.request).unwrap();
        assert!(
            with_table
                .args
                .windows(2)
                .any(|p| p[0] == "--ple-gguf"
                    && Path::new(&p[1]) == f.root.join("models").join(table))
        );
        f.request.extra_args = vec!["--slots".into(), "2".into()];
        assert!(build_command(&f.config, &f.request).is_err());
    }

    #[test]
    fn qwen4_derivatives_render_their_published_work_directory_and_distinct_cache_identity() {
        use crate::backends::builds::EngineBuilds;
        use crate::launch::plan::{LaunchPlan, LaunchRole};
        let mut f = Fixture::new();
        f.model_mut().file = "fine-00001-of-00002.gguf".into();
        f.model_mut().context = 1_048_576;
        let mut previous = None;
        for digest in ["1".repeat(64), "2".repeat(64)] {
            let work = f
                .root
                .join("models/fine.prepared")
                .join(format!("qwen4-0.1.75-{digest}"));
            f.model_mut().args = vec![
                super::super::strata_qwen4::GGUF_FLAG.into(),
                work.display().to_string(),
            ];
            let plan = LaunchPlan::resolve(
                &f.config,
                &EngineBuilds::static_only(),
                &f.request,
                LaunchRole::Preview,
            )
            .unwrap();
            let paths = [
                ("--pack", work.join("pack")),
                ("--qwen4-trunk", work.join("trunk.gguf")),
                ("--expert-profile", work.join("expert-profile.bin")),
                ("--ple-gguf", f.root.join("models/fine-00002-of-00002.gguf")),
            ];
            for (name, path) in paths {
                assert!(
                    plan.command()
                        .args
                        .windows(2)
                        .any(|p| p[0] == name && Path::new(&p[1]) == path)
                );
            }
            assert_ne!(previous.as_ref(), Some(&plan.cache_identity()));
            previous = Some(plan.cache_identity());
        }
    }

    #[test]
    fn qwen4_plan_validates_native_artifacts_and_declines_disk_session_exports() {
        use crate::backend_kind::capabilities::DISABLES_PROMPT_CACHE;
        use crate::backends::builds::EngineBuilds;
        use crate::launch::plan::{LaunchPlan, LaunchRole};
        use crate::launch::projector::ProjectorBytes;
        use crate::launcher::preflight::{MemoryFacts, PreflightVerdict};
        let mut f = Fixture::new();
        let qwen = super::super::strata_qwen4::DIRECTORY;
        let name = "Qwen4-35B-A3B-Compact.strata";
        let table = "Qwen4-35B-A3B-PLE-Q4.gguf";
        f.model_mut().file = name.into();
        f.model_mut().args = vec!["--ple-file".into(), table.into()];
        f.model_mut().context = 524_288;
        for file in [name, table, super::super::strata_qwen4::MTP_FILE] {
            f.root.write(format!("models/{file}"), b"fixture");
        }
        let component = f.root.join("runtime").join(qwen);
        for member in crate::backend_kind::artifacts::STRATA_TOKENIZER_FILES {
            f.root
                .write(component.join("tokenizer").join(member), b"fixture");
        }
        for member in [
            "Compact.gguf",
            "profile.bin",
            "pack/native_experts.txt",
            "pack/tokenizer/vocab.json",
        ] {
            f.root
                .write(format!("models/main/compact/{member}"), b"fixture");
        }
        // Copying the harmless synthetic engine preserves its executable mode.
        std::fs::copy(
            f.root.join("runtime/engine/strata"),
            super::super::strata_qwen4::program(&component),
        )
        .unwrap();
        for role in [LaunchRole::Preview, LaunchRole::Primary] {
            let plan =
                LaunchPlan::resolve(&f.config, &EngineBuilds::static_only(), &f.request, role)
                    .unwrap();
            plan.check(&f.config).unwrap();
            assert_eq!(plan.admission().hard_limit, Some(1));
            assert!(plan.admission().disables.contains(&DISABLES_PROMPT_CACHE));
            assert!(!plan.supports_conversations());
            let memory = MemoryFacts {
                vram_total_mib: Some(12_288),
                vram_free_mib: Some(11_500),
                ram_total_mib: Some(32_768),
                ..Default::default()
            };
            assert_eq!(
                plan.preflight(Some(11_489_329_152), ProjectorBytes::Absent, &memory)
                    .verdict,
                PreflightVerdict::Unknown
            );
        }
        std::fs::remove_file(f.root.join("models").join(table)).unwrap();
        let plan = LaunchPlan::resolve(
            &f.config,
            &EngineBuilds::static_only(),
            &f.request,
            LaunchRole::Primary,
        )
        .unwrap();
        assert!(
            plan.check(&f.config)
                .unwrap_err()
                .to_string()
                .contains(table)
        );
    }

    #[test]
    fn strata_command_owns_identity_context_vision_and_native_policy() {
        let f = Fixture::new();
        let c = build_command(&f.config, &f.request).unwrap();
        assert_eq!(c.backend, BackendKind::Strata);
        assert_eq!(c.args[0], "-c");
        assert!(c.args[1].contains("importlib.util.spec_from_file_location"));
        validate_launch(&f.config, &c).unwrap();
        let params = launch_params_json(&c.args);
        assert_eq!(params["context"], "262144");
        assert_eq!(params["default_max_tokens"], "100000");
        assert_eq!(params["reasoning_effort"], "xhigh");
        assert_eq!(params["vision"], true);
        assert_eq!(params["image_max_tokens"], "1024");
        assert_eq!(params["kv_resident"], "32768");
        let served = c
            .args
            .windows(2)
            .find(|p| p[0] == "--served-model-name")
            .unwrap();
        assert_eq!(served[1], "inference-brain");
    }

    #[test]
    fn strata_without_mtp_builds_a_command_with_no_mtp_option() {
        let mut f = Fixture::new();
        let with = build_command(&f.config, &f.request).unwrap();
        assert!(with.args.contains(&"--mtp".to_string()));
        let args = &mut f.model_mut().args;
        let at = args.iter().position(|a| a == "--mtp").unwrap();
        args.drain(at..at + 2);
        let without = build_command(&f.config, &f.request).unwrap();
        validate_launch(&f.config, &without).unwrap();
        assert!(!without.args.contains(&"--mtp".to_string()));
        assert_eq!(without.args.len(), with.args.len() - 2);
    }

    #[test]
    fn strata_expert_profile_kind_preserves_the_default_command_fixture() {
        let mut f = Fixture::new();
        f.config.settings.prompt_cache = false;
        f.config.presets.get_mut("balanced").unwrap().clear();
        let baseline = build_command(&f.config, &f.request).unwrap();
        let runtime = f.root.join("runtime");
        let model = f.config.model(&f.request.model).unwrap();
        let mut expected = vec!["-c".into(), PYTHON_ENTRYPOINT.into()];
        for (name, value) in [
            ("--runtime-dir", runtime.clone()),
            ("--server-script", runtime.join("serve/server.py")),
            ("--engine-exe", runtime.join("engine/strata")),
            ("--expert-profile", runtime.join("data/expert-profile.bin")),
            ("--model", f.config.settings.model_dir.join(&model.file)),
            ("--tokenizer", runtime.join("pack/tokenizer")),
        ] {
            expected.extend([name.into(), value.display().to_string()]);
        }
        expected.extend(
            [
                "--served-model-name",
                "inference-brain",
                "--host",
                "127.0.0.1",
                "--port",
                "18082",
                "--max-context",
                "262144",
            ]
            .map(str::to_string),
        );
        expected.extend([
            "--vision-exe".into(),
            runtime.join("engine/strata-vision").display().to_string(),
            "--mmproj".into(),
            f.config
                .settings
                .model_dir
                .join(model.mmproj.as_ref().unwrap())
                .display()
                .to_string(),
        ]);
        expected.extend(model.args.clone());
        assert_eq!(baseline.args, expected);
        f.request.extra_args = vec!["--expert-profile-kind=standard".into()];
        assert_eq!(
            build_command(&f.config, &f.request).unwrap().args,
            baseline.args
        );
    }

    #[test]
    fn strata_coder_profile_carries_only_its_effective_owned_ple_family() {
        let mut f = Fixture::new();
        f.model_mut()
            .args
            .push("--expert-profile-kind=coder".into());
        let coder = build_command(&f.config, &f.request).unwrap();
        assert_eq!(
            coder
                .args
                .windows(2)
                .find(|pair| pair[0] == "--expert-profile-kind")
                .map(|pair| pair[1].as_str()),
            Some("coder"),
            "the adapter needs the effective family to discover Coder's PLE shard",
        );
        f.request
            .extra_args
            .extend(["--expert-profile-kind".into(), "standard".into()]);
        let standard = build_command(&f.config, &f.request).unwrap();
        assert!(
            !standard
                .args
                .iter()
                .any(|arg| arg.starts_with("--expert-profile-kind"))
        );
        assert!(standard.args.windows(2).any(|pair| {
            pair[0] == "--expert-profile"
                && pair[1]
                    == f.root
                        .join("runtime/data/expert-profile.bin")
                        .display()
                        .to_string()
        }));
    }

    #[test]
    fn strata_expert_profile_kind_is_owned_and_available_from_every_policy_source() {
        for source in ["model", "preset", "request"] {
            for option in [
                vec!["--expert-profile-kind=coder"],
                vec!["--expert-profile-kind", "coder"],
            ] {
                let mut f = Fixture::new();
                let args = option.into_iter().map(str::to_string);
                match source {
                    "model" => f.model_mut().args.extend(args),
                    "preset" => f.config.presets.get_mut("balanced").unwrap().extend(args),
                    _ => f.request.extra_args.extend(args),
                }
                let command = build_command(&f.config, &f.request).unwrap();
                assert_eq!(
                    command
                        .args
                        .windows(2)
                        .find(|p| p[0] == "--expert-profile")
                        .unwrap()[1],
                    f.root
                        .join("runtime/data/expert-profile-coder.bin")
                        .display()
                        .to_string(),
                );
                assert_eq!(
                    command
                        .args
                        .windows(2)
                        .filter(|pair| pair[0] == "--expert-profile-kind")
                        .map(|pair| pair[1].as_str())
                        .collect::<Vec<_>>(),
                    ["coder"],
                    "only the final owned family reaches the adapter",
                );
            }
        }
        let mut f = Fixture::new();
        f.model_mut()
            .args
            .push("--expert-profile-kind=coder".into());
        f.config
            .presets
            .get_mut("balanced")
            .unwrap()
            .extend(["--expert-profile-kind".into(), "standard".into()]);
        let standard = build_command(&f.config, &f.request).unwrap();
        assert!(
            standard
                .args
                .iter()
                .any(|arg| arg.ends_with("/data/expert-profile.bin"))
        );
        f.request
            .extra_args
            .push("--expert-profile-kind=coder".into());
        let coder = build_command(&f.config, &f.request).unwrap();
        assert!(
            coder
                .args
                .iter()
                .any(|arg| arg.ends_with("/data/expert-profile-coder.bin"))
        );
    }

    #[test]
    fn strata_expert_profile_kind_rejects_unknown_choices_before_launch() {
        for option in [
            "--expert-profile-kind=unknown",
            "--expert-profile-kind=/tmp/profile",
            "--expert-profile-kind",
            "--expert-profile-kind=",
        ] {
            for source in ["model", "preset", "request"] {
                let mut f = Fixture::new();
                match source {
                    "model" => f.model_mut().args.push(option.into()),
                    "preset" => f
                        .config
                        .presets
                        .get_mut("balanced")
                        .unwrap()
                        .push(option.into()),
                    _ => f.request.extra_args.push(option.into()),
                }
                let error = build_command(&f.config, &f.request)
                    .unwrap_err()
                    .to_string();
                assert!(
                    error.contains("invalid Strata") || error.contains("requires a value"),
                    "{source}: {error}"
                );
            }
        }
    }

    #[test]
    fn strata_expert_profile_kind_validates_the_selected_file() {
        let mut f = Fixture::new();
        f.request
            .extra_args
            .push("--expert-profile-kind=coder".into());
        let command = build_command(&f.config, &f.request).unwrap();
        let path = f.root.join("runtime/data/expert-profile-coder.bin");
        let error = validate_launch(&f.config, &command)
            .unwrap_err()
            .to_string();
        assert!(error.contains("expert-profile-coder.bin"), "{error}");
        std::fs::write(path, b"coder ranking fixture").unwrap();
        std::fs::remove_file(f.root.join("runtime/data/expert-profile.bin")).unwrap();
        validate_launch(&f.config, &command).unwrap();
    }

    #[test]
    fn strata_expert_memory_flags_are_opt_in_and_compatible() {
        for source in ["model", "preset", "request"] {
            for flags in [
                vec!["--mmap-experts"],
                vec!["--resident-experts"],
                vec!["--mmap-experts", "--resident-experts"],
            ] {
                assert_expert_memory_flags_forwarded(source, &flags);
            }
        }
    }

    fn assert_expert_memory_flags_forwarded(source: &str, flags: &[&str]) {
        let mut f = Fixture::new();
        let baseline = build_command(&f.config, &f.request).unwrap();
        for flag in ["--mmap-experts", "--resident-experts"] {
            assert!(!baseline.args.iter().any(|arg| arg == flag));
        }
        let args = flags.iter().map(|flag| flag.to_string());
        match source {
            "model" => f.model_mut().args.extend(args),
            "preset" => f.config.presets.get_mut("balanced").unwrap().extend(args),
            _ => f.request.extra_args.extend(args),
        }
        let command = build_command(&f.config, &f.request).unwrap();
        validate_launch(&f.config, &command).unwrap();
        for flag in flags {
            assert!(command.args.iter().any(|arg| arg == flag));
        }
    }

    #[test]
    fn strata_slot_cache_is_owned_by_inference_and_requires_global_and_model_opt_in() {
        let mut f = Fixture::new();
        let directory = f.root.join("private-slot-cache");
        f.config.settings.prompt_cache_dir = directory.clone();
        f.config.settings.prompt_cache = true;
        f.model_mut().prompt_cache = Some(true);
        let command = build_command(&f.config, &f.request).unwrap();
        assert_eq!(
            command
                .args
                .windows(2)
                .find(|pair| pair[0] == "--slot-save-path")
                .unwrap()[1],
            directory.display().to_string()
        );
        let learned = command
            .args
            .windows(2)
            .find(|pair| pair[0] == "--expert-profile-save")
            .unwrap()[1]
            .clone();
        assert_eq!(
            std::path::Path::new(&learned).parent(),
            Some(directory.join("expert-profiles").as_path())
        );
        assert!(
            std::path::Path::new(&learned)
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("llama-test-")
        );
        assert!(learned.ends_with(".experts"));
        assert_eq!(
            command
                .args
                .windows(2)
                .find(|pair| pair[0] == "--expert-profile")
                .unwrap()[1],
            f.root
                .join("runtime/data/expert-profile.bin")
                .display()
                .to_string()
        );
        assert!(
            !directory.exists(),
            "building a launch must not mutate the filesystem"
        );
        for (global, model) in [(false, true), (true, false)] {
            f.config.settings.prompt_cache = global;
            f.model_mut().prompt_cache = Some(model);
            let command = build_command(&f.config, &f.request).unwrap();
            assert!(!command.args.iter().any(|arg| arg == "--slot-save-path"));
            assert!(
                !command
                    .args
                    .iter()
                    .any(|arg| arg == "--expert-profile-save")
            );
        }
        f.config.settings.prompt_cache = true;
        f.model_mut().prompt_cache = Some(true);
        f.model_mut().key = "another/../parent".into();
        f.request.model = "another/../parent".into();
        let command = build_command(&f.config, &f.request).unwrap();
        let other = command
            .args
            .windows(2)
            .find(|pair| pair[0] == "--expert-profile-save")
            .unwrap()[1]
            .clone();
        assert_ne!(
            learned, other,
            "model identities must not share native learned profiles"
        );
        assert_eq!(
            std::path::Path::new(&other).parent(),
            Some(directory.join("expert-profiles").as_path())
        );
    }

    #[test]
    fn strata_session_disk_reserve_preserves_native_default_and_validates_range() {
        let mut f = Fixture::new();
        assert!(
            !build_command(&f.config, &f.request)
                .unwrap()
                .args
                .iter()
                .any(|arg| arg == "--session-min-free-mib")
        );
        f.model_mut()
            .args
            .extend(["--session-min-free-mib".into(), "4096".into()]);
        let command = build_command(&f.config, &f.request).unwrap();
        assert_eq!(
            command
                .args
                .windows(2)
                .find(|pair| pair[0] == "--session-min-free-mib")
                .unwrap()[1],
            "4096"
        );
        for invalid in ["-1", "1.5", "oops", "8796093022208"] {
            assert!(
                parse_policy(
                    BackendKind::Strata.spec(),
                    ArgSource::Model,
                    &[format!("--session-min-free-mib={invalid}")],
                    &mut BTreeMap::new(),
                    262_144
                )
                .is_err()
            );
        }
    }

    #[test]
    fn strata_command_forwards_yarn_policy_for_extended_contexts() {
        for (context, scale) in [(524_288, "2"), (1_048_576, "4")] {
            let mut f = Fixture::new();
            f.model_mut().context = context;
            f.model_mut().args.extend(
                [
                    "--rope-scaling",
                    "yarn",
                    "--rope-scale",
                    scale,
                    "--yarn-orig-ctx",
                    "262144",
                ]
                .map(str::to_string),
            );
            let command = build_command(&f.config, &f.request).unwrap();
            validate_launch(&f.config, &command).unwrap();
            for (name, expected) in [
                ("--max-context", context.to_string()),
                ("--rope-scaling", "yarn".into()),
                ("--rope-scale", scale.into()),
                ("--yarn-orig-ctx", "262144".into()),
            ] {
                let value = command
                    .args
                    .windows(2)
                    .find(|pair| pair[0] == name)
                    .unwrap();
                assert_eq!(value[1], expected);
            }
        }
    }

    #[test]
    fn strata_rope_policy_accepts_native_modes_and_rejects_invalid_values() {
        for mode in ["none", "linear", "yarn"] {
            let mut values = BTreeMap::new();
            parse_policy(
                BackendKind::Strata.spec(),
                ArgSource::Model,
                &[
                    format!("--rope-scaling={mode}"),
                    "--rope-scale=1".into(),
                    "--yarn-orig-ctx=262144".into(),
                ],
                &mut values,
                262_144,
            )
            .unwrap();
        }
        for (name, invalid) in [
            ("--rope-scaling", "dynamic"),
            ("--rope-scale", "0.5"),
            ("--rope-scale", "0"),
            ("--rope-scale", "-1"),
            ("--rope-scale", "NaN"),
            ("--rope-scale", "inf"),
            ("--rope-scale", "-inf"),
            ("--rope-scale", "oops"),
            ("--yarn-orig-ctx", "0"),
            ("--yarn-orig-ctx", "-1"),
            ("--yarn-orig-ctx", "oops"),
        ] {
            let args = [format!("{name}={invalid}")];
            let error = parse_policy(
                BackendKind::Strata.spec(),
                ArgSource::Model,
                &args,
                &mut BTreeMap::new(),
                262_144,
            )
            .unwrap_err()
            .to_string();
            assert!(
                error.contains("invalid Strata"),
                "{name}={invalid}: {error}"
            );
        }
        for name in ["--rope-scaling", "--rope-scale", "--yarn-orig-ctx"] {
            let error = parse_policy(
                BackendKind::Strata.spec(),
                ArgSource::Model,
                &[name.into()],
                &mut BTreeMap::new(),
                262_144,
            )
            .unwrap_err()
            .to_string();
            assert!(error.contains("requires a value"), "{name}: {error}");
        }
    }

    #[test]
    fn strata_rejects_reserved_unknown_abbreviated_and_malformed_arguments_before_launch() {
        for option in [
            "--max-context=32",
            "--host=0.0.0.0",
            "--served-model-name=other",
            "--model=other",
            "--expert-profile=/tmp/operator-profile",
            "--mmap-experts=true",
            "--resident-experts=1",
            "--slot-save-path=/tmp/operator-cache",
            "--slot-save-stage-path=/tmp/operator-stage",
            "--expert-profile-save=/tmp/operator-experts",
            "--max-cont=32",
            "--before-load=exec",
            "--idle-unload=5",
            "--fit-max-tokens",
        ] {
            for source in ["model", "preset", "request"] {
                let mut f = Fixture::new();
                match source {
                    "model" => f.model_mut().args.push(option.into()),
                    "preset" => f
                        .config
                        .presets
                        .get_mut("balanced")
                        .unwrap()
                        .push(option.into()),
                    _ => f.request.extra_args.push(option.into()),
                }
                let error = build_command(&f.config, &f.request)
                    .unwrap_err()
                    .to_string();
                assert!(error.contains(source), "{source}: {error}");
            }
        }
        for pair in [
            ["--spec", "oops"],
            ["--image-max-tokens", "0"],
            ["--top-p", "NaN"],
            ["--kv", "bogus"],
            ["--default-max-tokens", "262144"],
        ] {
            let mut f = Fixture::new();
            f.model_mut().args.extend(pair.map(str::to_string));
            assert!(
                build_command(&f.config, &f.request)
                    .unwrap_err()
                    .to_string()
                    .contains("invalid Strata")
            );
        }
        let mut f = Fixture::new();
        f.model_mut()
            .args
            .extend(["--spec".into(), "oops".into(), "--spec".into(), "4".into()]);
        assert!(
            build_command(&f.config, &f.request).is_err(),
            "earlier invalid int must fail even if a later value is valid"
        );
    }

    #[test]
    fn strata_preflight_covers_old_and_beta_server_dependency_trees() {
        let f = Fixture::new();
        let c = build_command(&f.config, &f.request).unwrap();
        let runtime = f.root.join("runtime");
        let common = [
            "serve/cache_drop.py",
            "serve/cpu_affinity.py",
            "serve/images.py",
            "serve/keepawake.py",
            "serve/logit_bias.py",
            "serve/prometheus.py",
            "serve/replicas.py",
            "serve/responses.py",
            "serve/runconfig.py",
            "serve/session_save_retry.py",
            "serve/structured.py",
            "serve/telemetry.py",
        ];
        let beta = [
            "serve/launch_identity.py",
            "serve/lifeline.py",
            "serve/loader_diag.py",
            "serve/owner_guard.py",
            "serve/ready.py",
            "strata_control/acquisition.py",
            "strata_control/engine_component.py",
            "strata_control/offline.py",
            "strata_control/paths.py",
            "strata_control/private_files.py",
            "strata_control/procs.py",
            "strata_control/targets.py",
            "strata_control/vision_reader.py",
            "strata_cli/client.py",
        ];
        for member in common.iter().chain(&beta) {
            let path = runtime.join(member);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "# dependency fixture").unwrap();
        }
        // The old server must remain valid with no beta-only modules installed.
        std::fs::write(
            runtime.join("serve/server.py"),
            "from serve.winjob import contain\n",
        )
        .unwrap();
        for member in beta {
            std::fs::remove_file(runtime.join(member)).unwrap();
        }
        validate_launch(&f.config, &c).unwrap();
        for member in common {
            let path = runtime.join(member);
            std::fs::remove_file(&path).unwrap();
            assert!(
                validate_launch(&f.config, &c).is_err(),
                "old server needs {member}"
            );
            std::fs::write(path, "# dependency fixture").unwrap();
        }
        std::fs::write(
            runtime.join("serve/server.py"),
            "from strata_control import engine_component\n",
        )
        .unwrap();
        for member in beta {
            std::fs::write(runtime.join(member), "# beta dependency fixture").unwrap();
        }
        validate_launch(&f.config, &c).unwrap();
        for member in beta {
            let path = runtime.join(member);
            std::fs::remove_file(&path).unwrap();
            assert!(
                validate_launch(&f.config, &c).is_err(),
                "beta server needs {member}"
            );
            std::fs::write(path, "# beta dependency fixture").unwrap();
        }
    }

    #[test]
    fn strata_preflight_requires_split_weights_complete_pack_mtp_tokenizer_and_runtime() {
        let f = Fixture::new();
        let c = build_command(&f.config, &f.request).unwrap();
        for path in [
            f.config
                .settings
                .model_dir
                .join("strata-fixture/model-00002-of-00002.gguf"),
            f.config
                .settings
                .model_dir
                .join("strata-fixture/mmproj.gguf"),
            f.root.join("runtime/pack/dense.bin"),
            f.root.join("runtime/mtp/draft_vocab.bin"),
            f.root.join("runtime/pack/tokenizer/chat_template.jinja"),
            f.root.join("runtime/engine/strata-vision"),
            f.root.join("runtime/serve/server.py"),
            f.root.join("runtime/data/expert-profile.bin"),
        ] {
            let hidden = path.with_extension("hidden");
            crate::platform::fs::replace(&path, &hidden).unwrap();
            assert!(
                validate_launch(&f.config, &c).is_err(),
                "{} must be required",
                path.display()
            );
            crate::platform::fs::replace(&hidden, &path).unwrap();
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(
                f.root.join("runtime/engine/strata"),
                std::fs::Permissions::from_mode(0o644),
            )
            .unwrap();
            assert!(
                validate_launch(&f.config, &c)
                    .unwrap_err()
                    .to_string()
                    .contains("not executable")
            );
        }
    }

    #[test]
    fn strata_pack_and_mtp_members_change_launch_fingerprints() {
        let f = Fixture::new();
        let c = build_command(&f.config, &f.request).unwrap();
        let model = f.config.model(&f.request.model).unwrap();
        let artifact = f.config.settings.model_dir.join(&model.file);
        let before = crate::model_profile::from_launch(&c, &artifact, None);
        std::fs::write(
            f.root.join("runtime/mtp/dense.bin"),
            b"changed fixture length",
        )
        .unwrap();
        let after = crate::model_profile::from_launch(&c, &artifact, None);
        assert_ne!(before.id, after.id);
    }

    fn ready_made_pack(f: &mut Fixture) -> (PathBuf, PathBuf) {
        let table = f.root.join("models/ple-fp8.gguf");
        let embedding = f.root.join("models/token-embd-bf16.gguf");
        std::fs::create_dir_all(table.parent().unwrap()).unwrap();
        for path in [&table, &embedding, &f.root.join("runtime/pack/experts.bin")] {
            std::fs::write(path, b"ready-made fixture").unwrap();
        }
        f.model_mut().args.extend([
            "--ple-file".into(),
            table.display().to_string(),
            "--embd-file".into(),
            embedding.display().to_string(),
            "--resident-experts".into(),
        ]);
        (table, embedding)
    }

    #[test]
    fn strata_ready_made_pack_forwards_its_table_and_embedding_and_validates_both() {
        let mut f = Fixture::new();
        let (table, embedding) = ready_made_pack(&mut f);
        let c = build_command(&f.config, &f.request).unwrap();
        validate_launch(&f.config, &c).unwrap();
        for (name, path) in [("--ple-file", &table), ("--embd-file", &embedding)] {
            assert_eq!(
                c.args.iter().filter(|arg| *arg == name).count(),
                1,
                "{name} reaches the adapter once"
            );
            assert!(
                c.args
                    .windows(2)
                    .any(|pair| pair[0] == name && pair[1] == path.display().to_string())
            );
            crate::platform::fs::replace(path, &path.with_extension("hidden")).unwrap();
            let label = if name == "--ple-file" {
                "n-gram table"
            } else {
                "token embedding"
            };
            assert!(
                validate_launch(&f.config, &c)
                    .unwrap_err()
                    .to_string()
                    .contains(label),
                "{name} must be required"
            );
            crate::platform::fs::replace(&path.with_extension("hidden"), path).unwrap();
        }
    }

    #[test]
    fn strata_ready_made_pack_options_come_as_a_pair_and_reject_empty_values() {
        for option in ["--ple-file", "--embd-file"] {
            for source in ["model", "preset", "request"] {
                let mut f = Fixture::new();
                let args = [option.to_string(), "/models/file.gguf".to_string()];
                match source {
                    "model" => f.model_mut().args.extend(args),
                    "preset" => f.config.presets.get_mut("balanced").unwrap().extend(args),
                    _ => f.request.extra_args.extend(args),
                }
                let error = build_command(&f.config, &f.request)
                    .unwrap_err()
                    .to_string();
                assert!(error.contains("together"), "{source}: {error}");
            }
            let mut f = Fixture::new();
            f.model_mut().args.push(format!("{option}="));
            assert!(
                build_command(&f.config, &f.request)
                    .unwrap_err()
                    .to_string()
                    .contains("requires a value")
            );
        }
    }

    #[test]
    fn strata_pack_identity_names_experts_bin_only_when_the_pack_has_one() {
        let f = Fixture::new();
        let artifact = f
            .config
            .settings
            .model_dir
            .join(&f.config.model(&f.request.model).unwrap().file);
        let command = build_command(&f.config, &f.request).unwrap();
        let before = crate::model_profile::from_launch(&command, &artifact, None);
        let experts = f.root.join("runtime/pack/experts.bin");
        std::fs::write(&experts, b"first experts").unwrap();
        let first = crate::model_profile::from_launch(&command, &artifact, None);
        assert_ne!(
            before.id, first.id,
            "an experts.bin the pack gained is identity"
        );
        std::fs::write(&experts, b"second experts, longer").unwrap();
        let second = crate::model_profile::from_launch(&command, &artifact, None);
        assert_ne!(first.id, second.id, "a changed experts.bin is identity");
        std::fs::remove_file(&experts).unwrap();
        let after = crate::model_profile::from_launch(&command, &artifact, None);
        assert_eq!(
            before.id, after.id,
            "packs without experts.bin keep their identity"
        );
    }

    #[test]
    fn embedded_strata_adapter_cpu_contracts() {
        let output = std::process::Command::new("python3")
            .args(["-B", "src/backends/test_strata_adapter.py"])
            .output()
            .expect("Python3 is required for Strata adapter tests");
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
