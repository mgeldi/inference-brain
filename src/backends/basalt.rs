//! The Basalt adapter: the launch command of `basalt serve`.
//!
//! `serve` is the Python server of the release archive (`bin/basalt serve MODEL.basalt [options]`,
//! `docs/configuration/index.md`). It listens at once and loads the model behind its page, so the
//! command states everything the start needs and the readiness watch reads `loaded` from `/health`
//! (`backend_kind::basalt`). The command carries:
//!
//! - the model file, positional, below the models folder (`docs/model-file.md`: one file, read in
//!   place — the tokenizer, the template, the drafter and the vision projector are inside it);
//! - `--alias` with the row's served model id: a request that names another model is answered 404
//!   `model_not_found` (measured on a real 0.4.1 server), so the name is never left to the file's;
//! - `--host 127.0.0.1` and the port Inference Brain assigns (the server's own default 8080 is
//!   never used);
//! - `--max-context` with the row's context, which the server shares between its slots
//!   ("`max-context` … Longest context. Shared by `parallel` slots");
//! - `--python` with the interpreter of the install, because the server looks for a `.venv` of its
//!   own and the staged tree keeps its Python under `python/` beside `bin/`;
//! - on Linux, `LD_LIBRARY_PATH` with the install's `cuda/` folder in front of what the row's `env`
//!   states: `bin/basalt` is linked against `libcudart.so.13`, `libcublas.so.13` and
//!   `libcublasLt.so.13` and asks for them by `RUNPATH /usr/local/cuda-13.0/targets/…`, which the
//!   loader reads only after that variable. Nothing is set on Windows, where the plan unpacks the
//!   DLLs beside `bin/basalt.exe` and a DLL beside the program is found first;
//! - `--gpu <index>` when the host names a GPU and no source carries the option, the number
//!   `nvidia-smi` uses and the first of a list the main card (`docs/configuration/gpus.md`);
//! - `--vram-reserve-mib` with the reserve a card that drives the desktop is left with, unless a
//!   source states one: the engine's default is 700 MiB, and `docs/platforms.md` tells a person on
//!   such a card to raise it ("Pin `expert-cache` and raise `vram-reserve-mib` for reproducible
//!   output"), which is what `launcher::fit::screen_reserve` holds for every Pack engine's launch.
//!
//! The row's typed knobs follow, then its arguments, the preset's and the request's, as `serve`
//! spells them (`--kv int8`, `--parallel 4`, `--vision dynamic`, one word of the engine's own flags
//! after another: "the server passes them on in order and asks the engine which it accepts").
//!
//! A row reads images when its arguments state `--vision` with a word that is not `off`
//! (`backend_kind::vision::VisionSwitch::FlagWithValue`, written by `product::vision::edit_row`);
//! nothing else is added for it. There is no projector file, no reader program to name and no body
//! cap to raise: the encoder reads the projector out of the model file
//! (`docs/running.md`) and the server already reads a 256 MiB body (`max-payload-mib`).
//!
//! The adapter reserves its launch options in all three sources. It also reserves `--api-key`
//! and `--api-key-file` because the product's local backend client sends no authentication key.
//!
//! Start at `build_command`.

use crate::backend_kind::BackendKind;
use crate::backend_kind::basalt::RESERVE_MIN_MIB;
use crate::backend_kind::engine::EngineSpec;
use crate::backend_kind::fit_rules::STRATA_LAUNCH_RESERVE_MIB;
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

mod slots;

const FAMILY: &str = "Basalt";
/// The option that picks the cards (`docs/configuration/gpus.md`: "One setting picks the cards:
/// `gpu`"). Its value is a number `nvidia-smi` uses, a list of them, or `auto`.
const GPU_OPTION: &str = "--gpu";
/// The VRAM the engine leaves free on the main card.
const RESERVE_OPTION: &str = "--vram-reserve-mib";
/// What the adapter writes for a launch whose sources state no reserve: the floor every Pack
/// launch of a card that drives the desktop leaves ([`STRATA_LAUNCH_RESERVE_MIB`], the value the
/// desktop was steady at; the setup's `screen_reserve::LAUNCH_RESERVE_MIN_MIB` is the same figure),
/// which is above the engine's own 700 MiB default.
const LAUNCH_RESERVE_MIB: u64 = STRATA_LAUNCH_RESERVE_MIB;

/// What the adapter and the launcher write themselves, plus the key the server would ask a client
/// for. `--python` and the engine's own flags are not reserved: a row may name the Python the
/// server runs under (`bin/basalt serve MODEL.basalt [--python PY]`) and any flag of the engine
/// beside it.
const RESERVED_OPTIONS: [&str; 7] = [
    "--model",
    "--host",
    "--port",
    "--alias",
    "--max-context",
    "--api-key",
    "--api-key-file",
];
/// llama.cpp's spellings of what this command line states otherwise, refused so that a row written
/// for llama.cpp fails here instead of reaching `serve`, which would refuse it with less to say.
/// `--parallel` is not one of them: `serve` takes the very same word for its slots
/// (`docs/configuration/index.md`: "`parallel` … `--parallel`").
const LLAMA_ONLY_OPTIONS: [&str; 9] = [
    "-m",
    "-c",
    "--ctx-size",
    "-ngl",
    "--n-gpu-layers",
    "-np",
    "--slot-save-path",
    "--mmproj",
    "--no-context-shift",
];

const COMPATIBILITY: ArgPolicy = ArgPolicy {
    family: FAMILY,
    reserved: &RESERVED_OPTIONS,
    reserved_match: ReservedMatch::Exact,
    llama_only: &LLAMA_ONLY_OPTIONS,
};

/// `bin/basalt` of the release archive (`basalt.exe` on Windows), beside the `serve/`, `tools/`,
/// `data/` and `.venv` of the archive's top directory, where `bin/basalt serve` looks for them
/// (`docs/platforms.md`). The archive states its version in no file a launcher reads and the
/// program is never run to ask — `basalt` takes a subcommand and starts work on anything it
/// recognises — so the version of an install is the one the recipe pinned.
const PROGRAM: ProgramSpec = ProgramSpec {
    names: &["basalt"],
    hosting: Hosting::Native,
    runtime_dir: RuntimeDir::ProgramFolder,
    files: &[VersionFile::CmakeProject, VersionFile::GitCheckout],
    version: VersionRead::Unread,
};

/// The adapter of `basalt serve`.
pub(crate) struct BasaltAdapter;

impl EngineAdapter for BasaltAdapter {
    fn spec(&self) -> &'static EngineSpec {
        BackendKind::Basalt.spec()
    }

    fn program(&self) -> &'static ProgramSpec {
        &PROGRAM
    }

    fn render(&self, input: &RenderInput<'_>) -> Result<LaunchCommand, LaunchError> {
        let (row, typed) = input.typed(self.spec())?;
        let resolve = &input.resolve;
        build_command(resolve.config, resolve.request, &row, &typed)
    }

    /// The typed knobs of the row (the memory, the slots, the cache precision, the cards, the
    /// thinking level) are a source of their own, and every other source is passed on as written.
    fn passed_on(&self, input: &ResolveInput<'_>) -> PassedOn {
        typed_passed_on(self.spec(), input)
    }
}

/// `--gpu <index>` when the host names a GPU and no source of the launch carries the option. The
/// index is the number `nvidia-smi` uses, which is what `--gpu` takes.
fn host_gpu_args(config: &Config, sources: [&[String]; 3]) -> Vec<String> {
    let carried = sources
        .iter()
        .any(|args| args.iter().any(|arg| matches_option(arg, GPU_OPTION)));
    match config.host.gpu {
        Some(gpu) if !carried => vec![GPU_OPTION.to_owned(), gpu.to_string()],
        _ => Vec::new(),
    }
}

/// The Python of the install, in the folder this product unpacks beside the archive's `bin/`: the
/// portable layout the adapters and installers share (`backends::program::WINDOWS_PYTHON` on
/// Windows, `python/bin/python3` on Linux).
pub(crate) const fn interpreter() -> &'static str {
    if cfg!(windows) {
        super::program::WINDOWS_PYTHON
    } else {
        "python/bin/python3"
    }
}

/// The folder of the install that holds the CUDA 13 runtime libraries `bin/basalt` is linked
/// against: `cuda/` beside `bin/`, which the Linux plan unpacks out of NVIDIA's two wheels
/// (`product::recipes::basalt`, whose parts name this constant so the two cannot drift). On
/// Windows the same libraries are unpacked beside `bin/basalt.exe` and Windows finds a DLL beside
/// the program first, so the folder is named to no one there.
pub(crate) const CUDA_LIBRARIES_FOLDER: &str = "cuda";

/// The variable a Linux process reads its library folders from. It is Linux's own name and is
/// always separated by `:`, whatever system this is compiled for (`product::glibcxx` states the
/// same rule); on Windows the libraries sit beside the program instead and nothing is added.
const LIBRARY_PATH: &str = "LD_LIBRARY_PATH";
const LIBRARY_PATH_SEPARATOR: char = ':';

/// The install root of a row's program: the folder above the `bin/` it sits in ("the install root
/// is the directory above the executable's own", `docs/changelog/0.3.2.md`). A program a
/// registration states as a bare name has none, and nothing derived from the install is named then.
fn install_root(config: &Config, model: &ModelConfig) -> Option<std::path::PathBuf> {
    config.backend_program(model).ok().and_then(|program| {
        program
            .parent()
            .and_then(std::path::Path::parent)
            .map(std::path::PathBuf::from)
    })
}

/// `LD_LIBRARY_PATH` for the engine process: the install's `cuda/` folder first, then what the row's
/// own `env` states for the variable. `bin/basalt` asks for its libraries by `RUNPATH
/// /usr/local/cuda-13.0/targets/x86_64-linux/lib`, which the loader searches after this variable, so
/// the folder of the install is the one that answers first.
///
/// What the daemon itself carries in the variable is not read here: `build_command` stays pure and
/// its tests do not depend on the machine they run on. A launch's pairs are set on the child over
/// the inherited environment, so the engine's path is the install's folder with the row's own value
/// after it.
///
/// A row that keeps its value behind `@credential:` is left exactly as it is and no folder is
/// added: joining a path in front of it would stop the value from reading as a credential, and a
/// library path kept as a secret is the row's choice, not this adapter's to rewrite.
fn library_path(root: Option<&std::path::Path>, stated: Option<&str>) -> Option<String> {
    let names_credential =
        stated.is_some_and(|value| crate::credentials::marker_name(value).is_some());
    if cfg!(windows) || names_credential {
        return None;
    }
    let folder = root?.join(CUDA_LIBRARIES_FOLDER);
    let Some(value) = stated.filter(|value| !value.is_empty()) else {
        return Some(folder.display().to_string());
    };
    Some(format!(
        "{}{LIBRARY_PATH_SEPARATOR}{value}",
        folder.display()
    ))
}

/// The environment of the launch: the row's own, with the install's CUDA folder put in front of
/// whatever the row states for the loader's path.
fn launch_env(config: &Config, model: &ModelConfig) -> Vec<(String, String)> {
    let mut env = model.env.clone();
    let stated = env
        .iter()
        .find(|(name, _)| name == LIBRARY_PATH)
        .map(|(_, value)| value.as_str());
    let Some(value) = library_path(install_root(config, model).as_deref(), stated) else {
        return env;
    };
    match env.iter_mut().find(|(name, _)| name == LIBRARY_PATH) {
        Some(pair) => pair.1 = value,
        None => env.push((LIBRARY_PATH.to_owned(), value)),
    }
    env
}

/// `--python <interpreter>` of the install root, which is the folder above the `bin/` the program
/// sits in ("the install root is the directory above the executable's own",
/// `docs/changelog/0.3.2.md`). The server looks for a `.venv` there on its own
/// (`docs/platforms.md`) and this product's stage keeps its interpreter under `python/`, so the
/// launch names it with the documented option (`bin/basalt serve MODEL.basalt [--python PY]`).
/// A program the registration states as a bare name has no install root to name, and nothing is
/// added. A row, a preset or a request that states `--python` wins, as every later source does.
fn python_args(config: &Config, model: &ModelConfig) -> Vec<String> {
    match install_root(config, model) {
        Some(root) => vec![
            "--python".to_owned(),
            root.join(interpreter()).display().to_string(),
        ],
        None => Vec::new(),
    }
}

/// The reserve the launch leaves on a card that drives the desktop, unless a source states one. The
/// engine's own default (700 MiB) is sized for a card nobody sits in front of.
fn reserve_args(sources: [&[String]; 3]) -> Vec<String> {
    let carried = sources
        .iter()
        .any(|args| args.iter().any(|arg| matches_option(arg, RESERVE_OPTION)));
    if carried {
        return Vec::new();
    }
    vec![
        RESERVE_OPTION.to_owned(),
        LAUNCH_RESERVE_MIB.max(RESERVE_MIN_MIB).to_string(),
    ]
}

/// The raw sources follow typed options, in increasing precedence. Older Basalt profiles used
/// the spelling `shared_pool` for granting every slot the full context.
fn engine_options(
    model: &ModelConfig,
    typed: &TypedRow,
    sources: [&[String]; 3],
    current: bool,
) -> Vec<String> {
    use crate::backend_kind::basalt::FULL_CONTEXT;
    use crate::config::schema_v2::SlotPolicy;
    let mut options = typed.args.clone();
    let policy = model
        .profile
        .as_ref()
        .and_then(|profile| profile.slot_policy);
    let full = matches!(
        policy,
        Some(SlotPolicy::Replicated | SlotPolicy::SharedPool)
    );
    if !current
        && full
        && !sources
            .iter()
            .any(|source| source.iter().any(|arg| arg == FULL_CONTEXT))
    {
        options.push(FULL_CONTEXT.to_owned());
    }
    for source in sources {
        options.extend_from_slice(source);
    }
    options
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
    let pack = config.settings.model_dir.join(&model.file);

    let sources = [&model.args[..], preset_args, &request.extra_args[..]];
    let current = slots::per_request(&config.backend_program(model)?);
    let mut engine_args = engine_options(model, typed, sources, current);
    let context = match &model.profile {
        _ if current => slots::adapt(&mut engine_args, model)?,
        Some(profile) if profile.context_per_slot.is_some() => profile
            .v1_context(BackendKind::Basalt, &engine_args)
            .ok_or_else(|| crate::config::ConfigError::ProfileContextOverflow {
                key: model.key.clone(),
            })?,
        _ => model.context,
    };
    let mut args = vec![
        "serve".to_owned(),
        pack.display().to_string(),
        "--alias".to_owned(),
        served_model_id.to_owned(),
        "--host".to_owned(),
        "127.0.0.1".to_owned(),
        "--port".to_owned(),
        port.to_string(),
        "--max-context".to_owned(),
        context.to_string(),
    ];
    args.extend(python_args(config, model));
    args.extend(host_gpu_args(config, sources));
    args.extend(reserve_args(sources));
    args.extend(engine_args);

    assemble_command(
        config,
        model,
        BackendKind::Basalt,
        CommandParts {
            port,
            args,
            env: launch_env(config, model),
        },
    )
}
