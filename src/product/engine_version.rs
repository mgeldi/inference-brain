//! Which version an engine that is already on the PC is: the one place that reads it, for the
//! engines a catalog defines (`configured_runtimes`) and for the folder a person picks to adopt
//! (`locate_runtime`).
//!
//! Start at [`detect`]. The order is **files first, a program second**:
//!
//! 1. The files the engine's adapter names (`ProgramSpec::files`, in its order): a build record
//!    (Strata's `engine/BUILD.json`), the build number llama.cpp's CMake writes, the metadata of
//!    the package in the program's Python environment (`dist-info/METADATA`), the `project(...
//!    VERSION)` of a CMake source tree, the commit of a git checkout read from the files of `.git`
//!    (`git` is never run). They are read by [`files`], with no process.
//! 2. Only when no file states a version, only when the caller allows it ([`Run::When`]), and only for
//!    the engines whose adapter declares a way (`ProgramSpec::version`): llama.cpp's server is run
//!    once with `--version`, and the interpreter of FreeToken's Python environment is asked for the
//!    version of its package. Every other program is **never** started for this: NInfer reads any
//!    first argument but `--help` as the model to serve (it binds its port and starts the CUDA
//!    runtime for it) and vLLM imports its GPU libraries, so their versions are the files' or
//!    unknown. That run goes through
//!    [`ProbeHost`]: an owned child (`platform::process`), started without a shell, with a deadline
//!    of at most [`MAX_RUN`], its output capped and the child killed with its group past the
//!    deadline. It never starts while a model serves ([`ProbeCtx`], asked right before the
//!    process), and `Detected::held` says so.
//!
//! A caller that must not start anything (the Engines screen, which reads the catalog's engines on
//! every refresh) passes [`Run::Never`] and gets what the files say, or nothing.
//!
//! Where the caller does not know the runtime directory (`Place`), it is derived from the layout
//! the program sits in (`runtime_dir_of`, the `RuntimeDir` of the adapter's spec). A program of a
//! Python engine sits in an environment that is really there (a `pyvenv.cfg` file or a
//! `conda-meta` folder beside its `bin` folder) or, for an engine that keeps a checkout, in a
//! folder that carries the engine's build record (a managed bundle). The answer is never the top of
//! the file system or the home folder; a system interpreter, which no environment and no build
//! record holds, has none (`RuntimeDirError`) and states no version.
//!
//! The text of a version is held to what a window may show and a registration may name
//! (`VersionRead::clean`: letters, digits, `.`, `-`, `_`, at most 64 characters). A version a file
//! states is completed by the runtime folder's own name when that name is the version and a `-` or
//! `+` suffix (`with_folder_suffix`): the product names an install's folder after its whole version
//! (`0.1.45-poly.7`), which the files inside state without the suffix.

mod files;

use crate::backends::builds::{PROBE_DEADLINE, ProbeCtx, ProbeHold, ProbeHost};
use crate::backends::program::{ProgramSpec, RuntimeDir, VersionFile};
use crate::platform::exec::is_executable_file;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The longest one run of a program may take, whatever the caller offers.
pub(crate) const MAX_RUN: Duration = PROBE_DEADLINE;

/// Where the engine is: its program, and the folder its registration keeps as its runtime
/// directory (`None` where the folder is not known).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Place<'a> {
    pub(crate) program: &'a Path,
    pub(crate) runtime_dir: Option<&'a Path>,
}

/// Whether the program may be run when the files state no version.
#[derive(Clone, Copy)]
pub(crate) enum Run<'a> {
    /// No: the files are all that is read.
    Never,
    /// Yes, through `host`, for at most `deadline` (never more than [`MAX_RUN`]), and not while
    /// `ctx` says a model serves.
    When {
        host: &'a dyn ProbeHost,
        ctx: &'a ProbeCtx,
        deadline: Duration,
    },
}

/// Where a version was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    /// A file the adapter names.
    File(VersionFile),
    /// What the program printed.
    Program,
}

/// A version, and where it was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Version {
    pub(crate) text: String,
    pub(crate) source: Source,
}

/// What [`detect`] came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Detected {
    /// The version, `None` when neither the files nor the program stated one.
    pub(crate) version: Option<Version>,
    /// The probe was held back: `None` when it ran or was never allowed, else the reason the
    /// window shows for it.
    pub(crate) held: Option<ProbeHold>,
}

impl Detected {
    fn found(text: String, source: Source) -> Self {
        Self {
            version: Some(Version { text, source }),
            held: None,
        }
    }

    const NONE: Self = Self {
        version: None,
        held: None,
    };
}

/// What keeps the runtime directory from being derived for the program of a Python engine. It is
/// why the look leaves the program out (a `blocked` answer with `outside_environment` for a picked
/// file, a `blocked` answer for a folder search) and why a catalog entry states no version. Nothing
/// logs the words; the window shows a sentence of its own in both languages.
#[derive(Debug, thiserror::Error)]
pub enum RuntimeDirError {
    /// The file is not in a layout the engine's adapter uses: no `pyvenv.cfg` file or
    /// `conda-meta` folder beside its `bin` folder, and — for an engine that keeps a checkout
    /// beside its environment — no build record (the `VersionFile::Record` of its adapter, for
    /// Strata `engine/BUILD.json`) in the folder that holds it.
    #[error(
        "{path} is not the program of a Python engine in an environment of its own: the engine's program sits in an environment (a folder with a pyvenv.cfg file or a conda-meta folder), and no such environment — or the build record of a checkout — holds this file",
        path = .path.display()
    )]
    NoEnvironment {
        /// The file the person picked, or that the search found.
        path: PathBuf,
    },
    /// The environment (or the folder that would hold it) is the top of the file system or the
    /// home folder: neither is a folder of the engine's own.
    #[error(
        "the Python environment {environment} has no folder of its own above it: it sits at the top of the file system or directly in the home folder",
        environment = .environment.display()
    )]
    AtTop {
        /// The environment the program is in.
        environment: PathBuf,
    },
}

/// The Python environment of `program`, when it sits in one: the folder above its `bin` folder
/// that carries a marker of an environment — a `pyvenv.cfg` file (a venv or uv environment) or a
/// `conda-meta` folder (a conda environment), where `<environment>/bin/<program>` lives.
fn environment_of(program: &Path) -> Option<PathBuf> {
    let environment = program.parent()?.parent()?;
    if environment.as_os_str().is_empty() {
        return None;
    }
    let environment = environment.to_path_buf();
    (environment.join("pyvenv.cfg").is_file() || environment.join("conda-meta").is_dir())
        .then_some(environment)
}

/// Whether `program` sits in a Python environment: a `pyvenv.cfg` file or a `conda-meta` folder
/// beside its `bin` folder.
pub(super) fn in_environment(program: &Path) -> bool {
    environment_of(program).is_some()
}

/// The top of the file system (the root, and on Windows a drive root) and the home folder:
/// neither holds an engine.
fn at_top(folder: &Path) -> bool {
    folder.parent().is_none()
        || ["HOME", "USERPROFILE"]
            .iter()
            .find_map(std::env::var_os)
            .is_some_and(|home| folder == Path::new(&home))
}

/// Whether `folder` carries the build record the engine's adapter names (a `VersionFile::Record`,
/// Strata's `engine/BUILD.json`): the mark of a checkout or a managed bundle.
fn holds_build_record(spec: &ProgramSpec, folder: &Path) -> bool {
    spec.files
        .iter()
        .any(|file| matches!(file, VersionFile::Record { path, .. } if folder.join(path).is_file()))
}

/// The folder that holds the checkout of an engine that keeps one beside its environment: the
/// folder above the environment (`<holder>/.venv/bin/python`). The layout must be one the engine
/// uses — an environment that is really there (a marker beside its `bin` folder), or a folder that
/// carries the engine's build record (the managed bundle, whose `python/bin/python3` has no marker)
/// or `python/python.exe` on Windows) and the folder must be of its own: never the top of the
/// file system or the home folder. A system interpreter states none.
fn environment_holder_of(spec: &ProgramSpec, program: &Path) -> Result<PathBuf, RuntimeDirError> {
    let windows_bundle = program.ends_with("python/python.exe");
    let parent = program.parent().and_then(Path::parent);
    let holder = if windows_bundle {
        parent
    } else {
        parent.and_then(Path::parent)
    }
    .filter(|holder| !holder.as_os_str().is_empty())
    .ok_or_else(|| RuntimeDirError::NoEnvironment {
        path: program.to_path_buf(),
    })?;
    if at_top(holder) {
        return Err(RuntimeDirError::AtTop {
            environment: holder.to_path_buf(),
        });
    }
    if !holds_build_record(spec, holder) && (windows_bundle || environment_of(program).is_none()) {
        return Err(RuntimeDirError::NoEnvironment {
            path: program.to_path_buf(),
        });
    }
    Ok(holder.to_path_buf())
}

/// The runtime directory of an engine that keeps its program in an environment: the environment
/// itself, when the layout says so (a marker in it), else the program's own folder — never above
/// the environment, and never the top of the file system or the home folder.
fn environment_dir_of(program: &Path, folder: &Path) -> Result<PathBuf, RuntimeDirError> {
    if let Some(environment) = environment_of(program) {
        if at_top(&environment) {
            return Err(RuntimeDirError::AtTop { environment });
        }
        return Ok(environment);
    }
    if at_top(folder) {
        return Err(RuntimeDirError::AtTop {
            environment: folder.to_path_buf(),
        });
    }
    Ok(folder.to_path_buf())
}

/// The runtime directory of the registration of `program`: the folder it is in, the Python
/// environment that holds it, or — for an engine that keeps a checkout beside its environment —
/// the folder that holds the environment (`<holder>/.venv/bin/python`).
///
/// # Errors
///
/// The answer is never the top of the file system or the home folder. An engine that keeps a
/// checkout beside its environment (Strata, PolyStrata) also needs the layout it uses: an
/// environment that is really there, or a folder with its build record. A system interpreter
/// has neither and is refused; for an engine installed in its environment (vLLM, FreeToken) a
/// program outside any environment registers its own folder instead.
pub(crate) fn runtime_dir_of(
    spec: &ProgramSpec,
    program: &Path,
) -> Result<PathBuf, RuntimeDirError> {
    let folder = program.parent().unwrap_or(program);
    match spec.runtime_dir {
        RuntimeDir::ProgramFolder => Ok(folder.to_path_buf()),
        RuntimeDir::EnvironmentHolder => environment_holder_of(spec, program),
        RuntimeDir::Environment => environment_dir_of(program, folder),
    }
}

/// The version of the engine at `place`, from its files, else (when `run` allows) from the
/// program. See the module header for the order and the limits.
pub(crate) fn detect(spec: &ProgramSpec, place: &Place<'_>, run: Run<'_>) -> Detected {
    let derived;
    let place = if place.runtime_dir.is_some() {
        *place
    } else {
        // Where the runtime directory cannot be derived (a system interpreter for an
        // environment-holder engine, or an environment at the top), the files that need no
        // runtime directory are still read: the package metadata and the build info sit beside
        // the program, and only the build record is skipped.
        // best effort: a version a program states in its files is read even when its environment is not known
        derived = runtime_dir_of(spec, place.program).ok();
        Place {
            program: place.program,
            runtime_dir: derived.as_deref(),
        }
    };
    if let Some(found) = spec
        .files
        .iter()
        .find_map(|file| files::read(*file, &place).map(|text| (*file, text)))
    {
        let text = with_folder_suffix(found.1, place.runtime_dir);
        return Detected::found(text, Source::File(found.0));
    }
    match run {
        Run::Never => Detected::NONE,
        Run::When {
            host,
            ctx,
            deadline,
        } => ask_program(spec, place.program, host, ctx, deadline),
    }
}

/// The version a file stated, with the suffix the runtime folder's own name adds to it (WIN-160).
/// The product installs an engine into a folder named after its whole version
/// (`polystrata/0.1.45-poly.7`, `freetoken/0.2.2+g9866a699f`), while the files inside state the
/// release alone (`engine-poly/BUILD.json` says `0.1.45`, a package's `+local` part is dropped):
/// adopted from that folder, the engine was "0.1.45", untested, beside an offer to install the
/// tested 0.1.45-poly.7 it already was. A folder whose name is the version, a `-` or `+`, and more
/// characters a version may have names the whole version; any other folder leaves the text alone.
fn with_folder_suffix(text: String, runtime_dir: Option<&Path>) -> String {
    let Some(name) = runtime_dir
        .and_then(Path::file_name)
        .and_then(|name| name.to_str())
    else {
        return text;
    };
    let suffixed = name
        .strip_prefix(text.as_str())
        .and_then(|rest| rest.strip_prefix(['-', '+']))
        .is_some_and(|suffix| {
            !suffix.is_empty()
                && suffix.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_' | b'+')
                })
        });
    if suffixed && name.len() <= 64 {
        name.to_owned()
    } else {
        text
    }
}

/// Runs the program once with the arguments the adapter declares and reads what it prints.
fn ask_program(
    spec: &ProgramSpec,
    program: &Path,
    host: &dyn ProbeHost,
    ctx: &ProbeCtx,
    deadline: Duration,
) -> Detected {
    let Some(args) = spec.version.args() else {
        return Detected::NONE;
    };
    if deadline.is_zero() || !is_executable_file(program) {
        return Detected::NONE;
    }
    // The model question comes last, right before the process, as the builds' probes ask it: a
    // model may have started while an earlier look ran.
    let hold = ctx.probe_hold();
    if hold.holds() {
        return Detected {
            version: None,
            held: Some(hold),
        };
    }
    let args = args.iter().map(String::as_str).collect::<Vec<_>>();
    host.run(program, &args, deadline.min(MAX_RUN))
        .ok()
        .filter(|output| output.success)
        .and_then(|output| spec.version.read(&output.text))
        .map_or(Detected::NONE, |text| {
            Detected::found(text, Source::Program)
        })
}

#[cfg(test)]
mod suffix_tests;
#[cfg(test)]
mod tests;
