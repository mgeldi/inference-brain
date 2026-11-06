//! The FreeToken adapter: the launch command of the Python `freetoken` server.
//!
//! The command is `python -c` on an entry point that calls `freetoken.cli.main`. It passes the
//! model artifact, the served model id, the loopback host, the port and the context (twice, as the
//! server names it: `--max-seq-len-override` and `--num-tokens`), then `--gpu <index>` when the
//! overlay names a GPU and no source carries `--gpu` (in full, `=value` or an abbreviation
//! `argparse` accepts). The row's typed knobs, its raw arguments, the preset's and the request's
//! follow; the knob rows are in `backend_kind/capabilities.rs`.
//!
//! The options the adapter owns (`RESERVED_OPTIONS`) are refused in all three sources, matched as
//! an argparse CLI matches them, so an unambiguous abbreviation counts; `--shell-mode` is refused
//! as a way out of the process group; llama.cpp-only options are refused too.
//!
//! Start at `build_command`.

use crate::backend_kind::BackendKind;
use crate::backend_kind::engine::EngineSpec;
use crate::backends::adapter::{
    EngineAdapter, PassedOn, RenderInput, ResolveInput, typed_passed_on,
};
use crate::backends::common::{
    ArgPolicy, CommandParts, ReservedMatch, assemble_command, listen_port,
    names_option_abbreviated, resolve_preset, served_model_id, validate_compatible_args,
};
use crate::backends::program::{Hosting, ProgramSpec, RuntimeDir, VersionFile, VersionRead};
use crate::config::{Config, ModelConfig};
use crate::launch::resolve::TypedRow;
use crate::launch::{LaunchCommand, LaunchError, LaunchRequest};

const GPU_OPTION: &str = "--gpu";
pub(crate) const PYTHON_ENTRYPOINT: &str =
    "from freetoken.cli import main; raise SystemExit(main())";
const RESERVED_OPTIONS: [&str; 7] = [
    "--model",
    "--model-path",
    "--host",
    "--port",
    "--served-model-name",
    "--max-seq-len-override",
    "--num-tokens",
];
const PROCESS_GROUP_ESCAPE_OPTIONS: [&str; 1] = ["--shell-mode"];
const LLAMA_ONLY_OPTIONS: [&str; 21] = [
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
    "--alias",
    "--parallel",
    "-np",
    "--slots",
    "--slot-save-path",
    "--cache-idle-slots",
    "--cache-ram",
    "--cache-reuse",
    "--kv-unified",
    "--no-context-shift",
];

const COMPATIBILITY: ArgPolicy = ArgPolicy {
    family: "FreeToken",
    reserved: &RESERVED_OPTIONS,
    reserved_match: ReservedMatch::Abbreviated {
        process_group_escapes: &PROCESS_GROUP_ESCAPE_OPTIONS,
    },
    llama_only: &LLAMA_ONLY_OPTIONS,
};

/// The interpreter of the Python environment FreeToken is installed in (`bin/python` of the
/// environment, the folder with its `pyvenv.cfg`): the adapter starts the server with `python -c`.
/// The environment is found by its `pyvenv.cfg`; the metadata of its `freetoken` package states
/// the version, and the interpreter is run once to ask for it only when the metadata cannot be
/// read.
const PROGRAM: ProgramSpec = ProgramSpec {
    names: &["python"],
    hosting: Hosting::PythonEnvironment,
    runtime_dir: RuntimeDir::Environment,
    files: &[VersionFile::Package {
        distribution: "freetoken",
    }],
    version: VersionRead::PythonDistribution {
        distribution: "freetoken",
    },
};

/// The adapter of the Python `freetoken` server.
pub(crate) struct FreeTokenAdapter;

impl EngineAdapter for FreeTokenAdapter {
    fn spec(&self) -> &'static EngineSpec {
        BackendKind::FreeToken.spec()
    }

    fn program(&self) -> &'static ProgramSpec {
        &PROGRAM
    }

    fn render(&self, input: &RenderInput<'_>) -> Result<LaunchCommand, LaunchError> {
        let (row, typed) = input.typed(self.spec())?;
        let resolve = &input.resolve;
        build_command(resolve.config, resolve.request, &row, &typed)
    }

    /// The typed knobs of the row are a source of their own (`Row`), below its raw arguments.
    fn passed_on(&self, input: &ResolveInput<'_>) -> PassedOn {
        typed_passed_on(self.spec(), input)
    }
}

/// `--gpu <index>` when the host names a GPU and no source of the launch carries the option.
fn host_gpu_args(config: &Config, sources: [&[String]; 3]) -> Vec<String> {
    let carried = sources
        .iter()
        .any(|args| names_option_abbreviated(args, GPU_OPTION));
    match config.host.gpu {
        Some(gpu) if !carried => vec![GPU_OPTION.to_string(), gpu.to_string()],
        _ => Vec::new(),
    }
}

fn build_command(
    config: &Config,
    request: &LaunchRequest,
    model: &ModelConfig,
    typed: &TypedRow,
) -> Result<LaunchCommand, LaunchError> {
    let preset_args = resolve_preset(config, request)?;
    validate_compatible_args(&COMPATIBILITY, model, preset_args, request)?;
    let served_model_id = served_model_id("FreeToken", model)?;
    let port = listen_port("FreeToken", config, request)?;
    let artifact = config.settings.model_dir.join(&model.file);

    let mut args = vec![
        "-c".to_string(),
        PYTHON_ENTRYPOINT.to_string(),
        "serve".to_string(),
        "--model".to_string(),
        artifact.display().to_string(),
        "--served-model-name".to_string(),
        served_model_id.to_string(),
        "--host".to_string(),
        "127.0.0.1".to_string(),
        "--port".to_string(),
        port.to_string(),
        "--max-seq-len-override".to_string(),
        model.context.to_string(),
        "--num-tokens".to_string(),
        model.context.to_string(),
    ];
    args.extend(host_gpu_args(
        config,
        [&model.args, preset_args, &request.extra_args],
    ));
    args.extend(typed.args.iter().cloned());
    args.extend(model.args.clone());
    args.extend(preset_args.iter().cloned());
    args.extend(request.extra_args.clone());

    assemble_command(
        config,
        model,
        BackendKind::FreeToken,
        CommandParts {
            port,
            args,
            env: model.env.clone(),
        },
    )
}
