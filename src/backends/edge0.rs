//! The Edge0 adapter: the launch command of `edge0-infer serve`.
//!
//! `serve` reads the released model folder, starts its `edge0-strata` engine on a loopback port of
//! its own, waits until it has loaded the model and only then listens. The command passes the
//! folder (`--model`), the served model id (`--alias`), the loopback host and the port Inference
//! Brain assigns (the engine's default 8000 is never used), the row's context (`--context`, which
//! `serve` passes on as edge0-strata's `--max-context`), and `--device cuda:<index>` when the host
//! names a GPU and no source carries `--device`. The row's arguments, the preset's and the
//! request's follow as `edge0-infer` spells them: `--model-option du=q8`, `--model-option
//! ple-io=direct`, and one `--strata-arg` per word of edge0-strata's own command line
//! (`--strata-arg --vram-reserve-mib --strata-arg 2048`). The launch template of the engine
//! (`edge0-strata/edge0/models/edge0-145b.json`) keeps its own speculative decoding, KV type and
//! pack arguments; `serve` refuses a `--strata-arg` that repeats one of them before anything starts.
//!
//! The options the adapter owns (`RESERVED_OPTIONS`) are refused in all three sources; so is
//! `--api-key-file`, which only a listener beyond the loopback needs. Before a start the launcher
//! asks `edge0-infer inspect --json` whether the folder is complete for the launch's options
//! (`launcher::inspect`).
//!
//! Start at `build_command`.

use crate::backend_kind::BackendKind;
use crate::backend_kind::engine::EngineSpec;
use crate::backends::adapter::{
    EngineAdapter, PassedOn, RenderInput, ResolveInput, typed_passed_on,
};
use crate::backends::common::{
    ArgPolicy, CommandParts, ReservedMatch, assemble_command, listen_port, resolve_preset,
    served_model_id, validate_compatible_args,
};
use crate::backends::program::{Hosting, ProgramSpec, RuntimeDir, VersionFile, VersionRead};
use crate::config::{Config, ModelConfig};
use crate::launch::argv::matches_option;
use crate::launch::resolve::TypedRow;
use crate::launch::{LaunchCommand, LaunchError, LaunchRequest};

const FAMILY: &str = "Edge0";
const DEVICE_OPTION: &str = "--device";
const RESERVED_OPTIONS: [&str; 7] = [
    "--model",
    "--host",
    "--port",
    "--alias",
    "--context",
    "--api-key-file",
    "--prefill-device",
];
/// llama.cpp's spellings of what this command line states otherwise, refused so that a row written
/// for llama.cpp fails here instead of reaching `serve`, which would refuse it with less to say.
const LLAMA_ONLY_OPTIONS: [&str; 10] = [
    "-c",
    "--ctx-size",
    "-ngl",
    "--n-gpu-layers",
    "-np",
    "--parallel",
    "--slot-save-path",
    "-m",
    "--mmproj",
    "--no-context-shift",
];

const COMPATIBILITY: ArgPolicy = ArgPolicy {
    family: FAMILY,
    reserved: &RESERVED_OPTIONS,
    reserved_match: ReservedMatch::Exact,
    llama_only: &LLAMA_ONLY_OPTIONS,
};

/// `edge0-infer` itself (`edge0-infer.exe` on Windows): in the Windows release it sits beside its
/// `edge0-strata` folder, and a source build puts it in `edge0-infer/build/<preset>/bin/`, from
/// where `serve` finds the `edge0-strata/` beside an ancestor. The version is the CMake project's
/// of a source tree, else the commit of the checkout; the release folder states neither, and the
/// install records its version.
const PROGRAM: ProgramSpec = ProgramSpec {
    names: &["edge0-infer"],
    hosting: Hosting::Native,
    runtime_dir: RuntimeDir::ProgramFolder,
    files: &[VersionFile::CmakeProject, VersionFile::GitCheckout],
    version: VersionRead::Unread,
};

/// The adapter of `edge0-infer serve`.
pub(crate) struct Edge0Adapter;

impl EngineAdapter for Edge0Adapter {
    fn spec(&self) -> &'static EngineSpec {
        BackendKind::Edge0.spec()
    }

    fn program(&self) -> &'static ProgramSpec {
        &PROGRAM
    }

    fn render(&self, input: &RenderInput<'_>) -> Result<LaunchCommand, LaunchError> {
        let (row, typed) = input.typed(self.spec())?;
        let resolve = &input.resolve;
        build_command(resolve.config, resolve.request, &row, &typed)
    }

    /// The spec declares no knob, so the typed source is empty and every other source is passed
    /// on as it is written.
    fn passed_on(&self, input: &ResolveInput<'_>) -> PassedOn {
        typed_passed_on(self.spec(), input)
    }
}

/// `--device cuda:<index>` when the host names a GPU and no source of the launch carries the option.
fn host_device_args(config: &Config, sources: [&[String]; 3]) -> Vec<String> {
    let carried = sources
        .iter()
        .any(|args| args.iter().any(|arg| matches_option(arg, DEVICE_OPTION)));
    match config.host.gpu {
        Some(gpu) if !carried => vec![DEVICE_OPTION.to_owned(), format!("cuda:{gpu}")],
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
    let served_model_id = served_model_id(FAMILY, model)?;
    let port = listen_port(FAMILY, config, request)?;
    let folder = config.settings.model_dir.join(&model.file);

    let mut args = vec![
        "serve".to_owned(),
        "--model".to_owned(),
        folder.display().to_string(),
        "--alias".to_owned(),
        served_model_id.to_owned(),
        "--host".to_owned(),
        "127.0.0.1".to_owned(),
        "--port".to_owned(),
        port.to_string(),
        "--context".to_owned(),
        model.context.to_string(),
    ];
    args.extend(host_device_args(
        config,
        [&model.args, preset_args, &request.extra_args],
    ));
    args.extend(typed.args.iter().cloned());
    args.extend(model.args.iter().cloned());
    args.extend(preset_args.iter().cloned());
    args.extend(request.extra_args.iter().cloned());

    assemble_command(
        config,
        model,
        BackendKind::Edge0,
        CommandParts {
            port,
            args,
            env: model.env.clone(),
        },
    )
}
