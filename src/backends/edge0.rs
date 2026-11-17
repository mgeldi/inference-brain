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
//! The row's typed knobs follow the engine's own words: the memory is the `context` the command
//! already carries (the page's slider edits the row's `context`), and the thinking level of
//! `reasoning.mode` is `--reasoning-effort <level>`, one more word of edge0-strata's command line,
//! so it is written behind `--strata-arg` as every such word is (`KnobDecl::wrapper`); `serve`
//! rejects its own `--thinking` for a delegated model.
//!
//! Every launch carries the settings that keep a full card steady (`steady_defaults`): `du=q8`,
//! `ple-io=direct` and a 4096 MiB reserve, each unless a source states it (the row wins). They
//! were the released model's row arguments alone, so a row made from an own folder ran without them.
//!
//! A row reads images when its arguments state `--strata-arg --vision` (the engine's own word, behind
//! the wrapper; a bare `--vision` is `serve`'s, which has none) and the row names the reader file
//! (`mmproj`, refused when missing). The command then also carries `--max-body-bytes 268435456`
//! unless a source states it (`image_args`). The reader program and the `vision` object that
//! starts it are not in this command: `edge0-infer` takes no word for them, so the launcher writes
//! them into the engine's launch template right before the start (`launcher::reader_template`).
//!
//! The options the adapter owns (`RESERVED_OPTIONS`) are refused in all three sources; so is
//! `--api-key-file`, which only a listener beyond the loopback needs. Before a start the launcher
//! asks `edge0-infer inspect --json` whether the folder is complete for the launch's options
//! (`launcher::inspect`).
//!
//! Start at `build_command`.

use crate::backend_kind::BackendKind;
use crate::backend_kind::edge0::FIT_EDGE0;
use crate::backend_kind::engine::EngineSpec;
use crate::backend_kind::vision::VisionSwitch;
use crate::backends::adapter::{
    EngineAdapter, PassedOn, RenderInput, ResolveInput, typed_passed_on,
};
use crate::backends::common::{
    ArgPolicy, CommandParts, ReservedMatch, assemble_command, listen_port, resolve_preset,
    served_model_id, validate_compatible_args,
};
use crate::backends::program::{Hosting, ProgramSpec, RuntimeDir, VersionFile, VersionRead};
use crate::config::{Config, ModelConfig};
use crate::launch::argv::{self, matches_option};
use crate::launch::resolve::TypedRow;
use crate::launch::vision::states_images;
use crate::launch::{LaunchCommand, LaunchError, LaunchRequest};

const FAMILY: &str = "Edge0";
const DEVICE_OPTION: &str = "--device";
/// `serve`'s cap on the size of a request body (16 MiB unless stated).
const BODY_OPTION: &str = "--max-body-bytes";
/// The engine's own cap on a request body, 256 MiB: what a launch that states images lets `serve`
/// pass on.
const ENGINE_BODY_BYTES: u64 = 256 * 1024 * 1024;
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

    /// The typed knobs of the row (the card, the memory, the thinking level behind `--strata-arg`)
    /// are a source of their own (`Row`), and every other source is passed on as it is written.
    fn passed_on(&self, input: &ResolveInput<'_>) -> PassedOn {
        typed_passed_on(self.spec(), input)
    }
}

/// The model options of every launch whose sources do not state the key: the D/U projections in
/// Q8 (upstream's default, stated) and the per-layer table read from the disk, never locked in RAM.
const STEADY_OPTIONS: [(&str, &str); 2] = [("du", "du=q8"), ("ple-io", "ple-io=direct")];

/// The card memory every launch leaves free unless a source states a reserve, MiB: at 2717 MiB the
/// engine still filled an RTX 5090 to 97.1 % while it answered (31.7 of 31.8 GiB, 2026-11-14), and
/// 4096 cost no measured speed. The released model's row states the same.
pub(crate) const EDGE0_RESERVE_MIB: u64 = 4_096;

/// The settings that keep a full card steady, for a launch whose sources do not state them
/// ([`STEADY_OPTIONS`] and the reserve of [`EDGE0_RESERVE_MIB`] as a `--strata-arg` pair). A key or
/// a reserve any source states is left to that source.
fn steady_defaults(sources: [&[String]; 3]) -> Vec<String> {
    let rule = FIT_EDGE0;
    let stated = |option: &str| -> Vec<String> {
        sources
            .iter()
            .flat_map(|args| argv::option_occurrences(args, &[option]))
            .filter_map(|(_, value)| value.map(str::to_owned))
            .collect()
    };
    let options = stated(rule.model_options);
    let mut args = Vec::new();
    for (key, option) in STEADY_OPTIONS {
        let named = options.iter().any(|word| {
            word.split_once('=')
                .is_some_and(|(stated, _)| stated == key)
        });
        if !named {
            args.extend([rule.model_options.to_owned(), option.to_owned()]);
        }
    }
    if !argv::has_option(&stated(rule.engine_word), rule.reserve_word) {
        let reserve = EDGE0_RESERVE_MIB.to_string();
        let words = [rule.engine_word, rule.reserve_word, rule.engine_word];
        args.extend(words.map(str::to_owned));
        args.push(reserve);
    }
    args
}

/// What a launch that states images adds: the request body size the engine itself takes. `serve`
/// caps a body at 16 MiB unless `--max-body-bytes` says more, and a conversation that resends
/// three photos is past that; the engine's own cap is 256 MiB. A source that states the option
/// keeps its value, and a launch that states no images adds nothing. Refused: images stated and
/// the row names no reader file (`mmproj`), the file the launcher writes into the engine's launch
/// template (`launcher::reader_template`). The flag is read off the assembled `args`, whichever
/// source it came from, so that a launch that renders is one `launch::vision::reads` answers
/// exactly.
fn image_args(
    config: &Config,
    model: &ModelConfig,
    args: &[String],
) -> Result<Vec<String>, LaunchError> {
    let VisionSwitch::ProjectorInTemplate(reader) = BackendKind::Edge0.capabilities().vision else {
        return Ok(Vec::new());
    };
    if !states_images(reader, args) {
        return Ok(Vec::new());
    }
    if model.mmproj_path(&config.settings.model_dir).is_none() {
        return Err(LaunchError::VisionWithoutProjector {
            engine: FAMILY,
            model: model.key.clone(),
        });
    }
    if argv::has_option(args, BODY_OPTION) {
        return Ok(Vec::new());
    }
    Ok(vec![BODY_OPTION.to_owned(), ENGINE_BODY_BYTES.to_string()])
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
    let sources = [&model.args[..], preset_args, &request.extra_args[..]];
    args.extend(host_device_args(config, sources));
    args.extend(steady_defaults(sources));
    args.extend(typed.args.iter().cloned());
    args.extend(model.args.iter().cloned());
    args.extend(preset_args.iter().cloned());
    args.extend(request.extra_args.iter().cloned());
    args.extend(image_args(config, model, &args)?);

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
