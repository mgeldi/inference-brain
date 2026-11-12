//! Finding an engine's server program in a folder a person picked, and reading its version.
//!
//! Adopting an engine that is already on the PC starts with the engine's **folder**: nobody
//! should have to know where the server program is inside it. [`locate_runtime`] looks for the
//! program by what the engine's adapter declares (`EngineAdapter::program`: file names, whether
//! the program is a native executable or the interpreter of a Python environment, which folder
//! becomes the runtime directory, how the version is read) and answers one [`RuntimeCandidate`]
//! per program it found, shallowest first. Start at [`locate_runtime`]; the tests drive
//! [`locate_with`] with a host that answers for the processes.
//!
//! The search reads only, and stays inside the picked folder:
//! - it lists at most [`MAX_LISTINGS`] directories, down to [`MAX_DEPTH`] levels below the folder
//!   (`build/bin/Release/` is three), and enters a directory only as a real directory: a link to a
//!   directory is not entered, so a tree of links cannot loop or lead out. A search that ran out of
//!   listings says so ([`LocatedRuntime::cut`]) instead of reading as "none";
//! - a native program (`Hosting::Native`) is offered only when the place its bytes are, after
//!   the operating system's own links, is inside the folder, and the current user may run it. A
//!   file of the program's name that fails this is left out and the answer says so
//!   ([`LocatedRuntime::blocked`]); a pip console script of the portable Windows layout
//!   (`python\Scripts\vllm.exe`) is offered as the interpreter beside it (`python\python.exe`), the
//!   program the product's installation runs, since the script names a staging folder by path;
//! - the interpreter of a Python environment (`Hosting::PythonEnvironment`) is a link to the
//!   system's by design. A folder search offers it when it sits in an environment of its own (a
//!   `pyvenv.cfg` file or a `conda-meta` folder beside its `bin` folder, or the portable Windows
//!   layout `python/python.exe` the product installs). A picked file is offered
//!   in an environment too, or — for an engine that keeps a checkout beside its environment — where
//!   the engine's build record is (a managed bundle). A program of such an engine that none of
//!   these holds (a system interpreter) is left out and the answer says so: `blocked` for both,
//!   and [`LocatedRuntime::outside_environment`] for a picked file, so it is never registered above
//!   itself.
//!
//! The version is read by `product::engine_version`, files first and a program second: the files the
//! engine's adapter names (Strata's `engine/BUILD.json`, llama.cpp's build info, the metadata of
//! the package in a Python environment, the `project(... VERSION)` of a CMake source tree, the
//! commit of a git checkout) with no process and so with no condition on a model that serves; and
//! only when they state none, the program is run once through [`ProbeHost`] (an owned child,
//! started without a shell, with a deadline of at most five seconds, its output capped and killed
//! with its group past the deadline), within a total budget of [`VERSION_BUDGET`]. llama.cpp's
//! server is asked for its build (`--version`); the interpreter of FreeToken's Python environment is
//! asked for the version of the engine's package (`python -I -c "import importlib.metadata as m;
//! print(m.version('<package>'))"`), and an environment the package is not installed in prints
//! nothing. No other engine's program is ever started for a version (`engine_version`: NInfer and
//! vLLM read their files or have none). Only a program **whose file name is the one the adapter declares** is ever run (and an
//! interpreter only when it sits in an environment of its own), in a folder or as a picked file:
//! any other file a person picks (an installer, a script, a program of another name) is offered
//! without a run and is never started. Nothing is run while a model serves, or while the
//! background service has not settled its state (the builds' rule, asked through [`ProbeCtx`]
//! right before each probe; the answer says the version was held back and why,
//! [`LocatedRuntime::version_held`]); a probe that fails or times out and a platform whose probes
//! are not enabled (`ProbeHost` is Unix-only today) leave the version empty, and the window says
//! so ("version not found") and still lets the person adopt.
//!
//! A picked file is offered as it is when it is a regular file the user may run, and left out
//! (`blocked`) otherwise; the interpreter of a Python engine is the one of an environment of its
//! own, and a file no environment of its own holds is left out too (`blocked`,
//! [`LocatedRuntime::outside_environment`]), never registered above it. The folders around a
//! picked file are read only for the version its engine's files state, never listed for other
//! programs. Nothing is created, changed or written.

pub use super::engine_version::RuntimeDirError;
use super::engine_version::{self, Place, Run, in_environment, runtime_dir_of};
use crate::backend_kind::BackendKind;
use crate::backends::adapter::adapter;
use crate::backends::builds::{ProbeCtx, ProbeHold, ProbeHost, SystemProbeHost};
use crate::backends::program::{Hosting, ProgramSpec, RuntimeDir, WINDOWS_PYTHON, name_of};
use crate::platform::exec::is_executable_file;
use crate::platform::fs::canonical_path;
use serde::Serialize;
use std::collections::{HashSet, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Directory levels below the picked folder the search enters.
pub(crate) const MAX_DEPTH: usize = 3;

/// Directories the search lists in all, so that one pick of a full home cannot hang.
pub(crate) const MAX_LISTINGS: usize = 256;

/// The programs one answer offers; a folder with more says so ([`LocatedRuntime::more`]).
pub(crate) const MAX_CANDIDATES: usize = 8;

/// The time all version probes of one answer may take together.
const VERSION_BUDGET: Duration = Duration::from_secs(12);

/// Folders that hold no engine and a lot of entries.
const SKIPPED: [&str; 2] = [".git", "node_modules"];

/// Why the program of an engine could not be looked for. The `Display` is the words the window
/// shows.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum LocateError {
    /// The engine is none this build has an adapter for.
    #[error("`{name}` is not an engine this version of Inference Brain knows")]
    UnknownBackend {
        /// The id the window sent.
        name: String,
    },
    /// The folder or file cannot be looked at: it is gone, or this user may not read it.
    #[error("cannot look at {}: {source}", .path.display())]
    Unreadable {
        /// What was picked.
        path: PathBuf,
        #[source]
        /// The operating system's own reason.
        source: io::Error,
    },
}

impl LocateError {
    fn unreadable(path: &Path, source: io::Error) -> Self {
        Self::Unreadable {
            path: path.to_path_buf(),
            source,
        }
    }
}

/// What was picked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Picked {
    /// A folder, searched for the program.
    Folder,
    /// The program file itself.
    File,
}

/// What the engine's program is, so that the window can say what was expected in words that fit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Expects {
    /// A file that runs by itself, named `expected`.
    Program,
    /// A Python environment the engine is installed in; the program is its interpreter.
    Environment,
}

/// One server program the search found, and what the registration of it would hold.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RuntimeCandidate {
    /// The program, as a registration names it.
    pub program: PathBuf,
    /// The runtime directory the registration keeps (the adapter says which folder it is).
    pub runtime_dir: PathBuf,
    /// The version the program printed, in the words the list shows (`b6871`); `None` when it was
    /// not read.
    pub version: Option<String>,
}

/// The answer to one look in a folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LocatedRuntime {
    /// What was picked: a file as it was given, a folder as the operating system names it after its
    /// own links (the programs found are below it, and the window shows them relative to it).
    pub path: PathBuf,
    /// What it was.
    pub picked: Picked,
    /// What the engine's program is.
    pub expects: Expects,
    /// The file names the engine's program has on this platform, the first being the one to look
    /// for: what the window says is expected when it finds none.
    pub expected: Vec<String>,
    /// The programs found, shallowest first and then by path. Empty is a folder with none.
    pub candidates: Vec<RuntimeCandidate>,
    /// More programs were found than [`MAX_CANDIDATES`] shows.
    pub more: bool,
    /// The search ran out of listings ([`MAX_LISTINGS`]) before it reached the end of the folder:
    /// there may be programs it did not see.
    pub cut: bool,
    /// A file with the program's name is there and was left out because it cannot be used: it may
    /// not be run by this user, it is a link that leaves the folder, or it is not in an
    /// environment of its own.
    pub blocked: bool,
    /// The picked file is not in an environment of its own: the engine's program is refused
    /// rather than registered above it.
    pub outside_environment: bool,
    /// No program was run to read a version, and why: a model serves, or the background service
    /// has not settled its state yet. `None` when a version was read or none was owed.
    pub version_held: Option<VersionHeldReason>,
}

/// Why no program was run to read a version: the words the window shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum VersionHeldReason {
    /// A model serves.
    Model,
    /// The background service has not settled its state yet: the probe waits for it.
    Waiting,
}

/// The programs of engine `backend` (an id of the catalog, `llama-cpp`) below or at `path`.
/// `hold` is asked right before each version probe: while it answers [`ProbeHold::Model`] or
/// [`ProbeHold::Waiting`] no program is run, and the reason is what the answer carries
/// ([`LocatedRuntime::version_held`]).
///
/// # Errors
///
/// An engine this build does not know, a path that is not there, a folder that cannot be listed.
pub fn locate_runtime(
    backend: &str,
    path: &Path,
    hold: impl Fn() -> ProbeHold + Send + Sync + 'static,
) -> Result<LocatedRuntime, LocateError> {
    let kind = backend
        .parse::<BackendKind>()
        .map_err(|unknown| LocateError::UnknownBackend { name: unknown.0 })?;
    let ctx = ProbeCtx::holding(hold);
    locate_with(&SystemProbeHost, &ctx, adapter(kind).program(), path)
}

/// [`locate_runtime`] for a program spec, a host that runs the version probes and the question
/// whether a model serves.
pub(crate) fn locate_with(
    host: &dyn ProbeHost,
    ctx: &ProbeCtx,
    spec: &ProgramSpec,
    path: &Path,
) -> Result<LocatedRuntime, LocateError> {
    let metadata =
        std::fs::metadata(path).map_err(|source| LocateError::unreadable(path, source))?;
    let (picked, mut searched) = if metadata.is_dir() {
        (Picked::Folder, in_folder(spec, path)?)
    } else {
        (Picked::File, in_file(spec, path))
    };
    let more = searched.found.len() > MAX_CANDIDATES;
    searched.found.truncate(MAX_CANDIDATES);
    let versions = read_versions(host, ctx, spec, &searched.found);
    let candidates = searched
        .found
        .into_iter()
        .zip(versions.read)
        .map(|(candidate, version)| candidate.with_version(version))
        .collect();
    Ok(LocatedRuntime {
        path: searched.root,
        picked,
        expects: match spec.hosting {
            Hosting::Native => Expects::Program,
            Hosting::PythonEnvironment => Expects::Environment,
        },
        expected: spec.file_names(),
        candidates,
        more,
        cut: searched.cut,
        blocked: searched.blocked,
        outside_environment: searched.outside_environment,
        version_held: match versions.held {
            Some(ProbeHold::Model) => Some(VersionHeldReason::Model),
            Some(ProbeHold::Waiting) => Some(VersionHeldReason::Waiting),
            _ => None,
        },
    })
}

/// A program the search found, before its version is read.
struct Found {
    program: PathBuf,
    runtime_dir: PathBuf,
    depth: usize,
    /// It may be run to read its version: a program with the name the adapter declares, and an
    /// interpreter only in an environment of its own.
    may_run: bool,
}

impl Found {
    fn with_version(self, version: Option<String>) -> RuntimeCandidate {
        RuntimeCandidate {
            program: self.program,
            runtime_dir: self.runtime_dir,
            version,
        }
    }
}

/// What a look at the picked folder or file came to.
struct Searched {
    /// The folder as the system names it, or the file as it was given.
    root: PathBuf,
    found: Vec<Found>,
    cut: bool,
    blocked: bool,
    /// The picked file is not in an environment of its own (a file pick only).
    outside_environment: bool,
}

/// Whether a program of this spec is one that may be run to read its version: a file of the name
/// the adapter declares, and for an interpreter one that sits in an environment of its own.
fn may_run(spec: &ProgramSpec, program: &Path) -> bool {
    spec.names_file(name_of(program))
        && match spec.hosting {
            Hosting::Native => true,
            Hosting::PythonEnvironment => in_environment(program),
        }
}

/// The file the person picked: offered whatever it is called when it is a regular file the user may
/// run, and left out (`blocked`) when it is not, or when it is the program of a Python engine that
/// does not sit in an environment of its own (`outside_environment`), instead of being registered
/// above it. It is read for its version only when it has the name the adapter declares.
fn in_file(spec: &ProgramSpec, path: &Path) -> Searched {
    let runnable = std::fs::metadata(path).is_ok_and(|metadata| metadata.is_file())
        && is_executable_file(path);
    let (found, blocked, outside_environment) = if runnable {
        match runtime_dir_of(spec, path) {
            Ok(runtime_dir) => (
                vec![Found {
                    program: path.to_path_buf(),
                    runtime_dir,
                    depth: 0,
                    may_run: may_run(spec, path),
                }],
                false,
                false,
            ),
            Err(_) => (Vec::new(), true, true),
        }
    } else {
        (Vec::new(), true, false)
    };
    Searched {
        root: path.to_path_buf(),
        found,
        cut: false,
        blocked,
        outside_environment,
    }
}

/// The programs below `picked`, shallowest first.
fn in_folder(spec: &ProgramSpec, picked: &Path) -> Result<Searched, LocateError> {
    let root = canonical_path(picked).map_err(|source| LocateError::unreadable(picked, source))?;
    let mut search = Search {
        spec,
        root: root.clone(),
        found: Vec::new(),
        seen: HashSet::new(),
        listings: MAX_LISTINGS,
        blocked: false,
    };
    let mut cut = false;
    let mut queue = VecDeque::from([(root.clone(), 0_usize)]);
    while let Some((dir, depth)) = queue.pop_front() {
        if search.listings == 0 {
            cut = true;
            break;
        }
        search.listings -= 1;
        // An unreadable folder below the root is a folder with nothing found; the root itself must
        // be listable, or the person is told.
        match search.list(&dir, depth, &mut queue) {
            Err(source) if depth == 0 => return Err(LocateError::unreadable(picked, source)),
            Err(_) | Ok(()) => {}
        }
    }
    let mut found = search.found;
    found.sort_by(|left, right| (left.depth, &left.program).cmp(&(right.depth, &right.program)));
    Ok(Searched {
        root,
        found,
        cut,
        blocked: search.blocked,
        outside_environment: false,
    })
}

/// The state of one walk through the picked folder.
struct Search<'a> {
    spec: &'a ProgramSpec,
    /// The picked folder after the operating system's own links.
    root: PathBuf,
    found: Vec<Found>,
    /// What the programs found are, after links, so that two names for one file offer it once.
    seen: HashSet<PathBuf>,
    listings: usize,
    /// A file with the program's name was left out: it cannot be used from here.
    blocked: bool,
}

impl Search<'_> {
    /// Lists `dir`: the programs in it are found, the real directories below it are queued.
    fn list(
        &mut self,
        dir: &Path,
        depth: usize,
        queue: &mut VecDeque<(PathBuf, usize)>,
    ) -> io::Result<()> {
        let mut entries = std::fs::read_dir(dir)?.flatten().collect::<Vec<_>>();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_dir() {
                queue_below(path, depth, queue);
            } else if self.spec.names_file(name_of(&path)) {
                self.consider(path, depth);
            }
        }
        Ok(())
    }

    /// Offers `path` when it is a program this engine's spec accepts.
    fn consider(&mut self, path: PathBuf, depth: usize) {
        if path.to_str().is_none() {
            return;
        }
        let path = interpreter_of_launcher(path);
        let Some(identity) = self.accepted(&path) else {
            self.blocked = true;
            return;
        };
        // A program of a Python engine is offered only when its runtime directory can be derived:
        // one the search found outside an environment is left out, like one that cannot be used.
        let Ok(runtime_dir) = runtime_dir_of(self.spec, &path) else {
            self.blocked = true;
            return;
        };
        if !self.seen.insert(identity) {
            return;
        }
        self.found.push(Found {
            runtime_dir,
            may_run: may_run(self.spec, &path),
            program: path,
            depth,
        });
    }

    /// What `path` is when it may be offered: the place its bytes are for a native program, its own
    /// name for the interpreter of an environment. `None` when it may not be offered.
    fn accepted(&self, path: &Path) -> Option<PathBuf> {
        match self.spec.hosting {
            Hosting::Native => {
                let real = canonical_path(path).ok()?;
                (real.starts_with(&self.root) && is_executable_file(&real)).then_some(real)
            }
            Hosting::PythonEnvironment => {
                // The portable Windows layout the product installs (`python/python.exe`) is the
                // environment of its engine as well: a picked file of it is offered, and so is the
                // folder that holds it (WIN-111).
                let in_runtime = match self.spec.runtime_dir {
                    RuntimeDir::EnvironmentHolder => runtime_dir_of(self.spec, path).is_ok(),
                    _ => in_environment(path) || path.ends_with(WINDOWS_PYTHON),
                };
                (in_runtime && is_executable_file(path)).then(|| path.to_path_buf())
            }
        }
    }
}

/// The portable interpreter beside a pip console script of the Windows layout the product installs
/// (`python\Scripts\vllm.exe` beside `python\python.exe`), else `path` as it is. A console script
/// carries the absolute path of the interpreter it was installed with, and one copied or installed
/// through a staging folder points at a folder that is gone: it exits at once (WIN-134). The
/// product's own installation runs the interpreter, and the adapter puts the engine's entry point
/// on its command (`backends::vllm`).
fn interpreter_of_launcher(path: PathBuf) -> PathBuf {
    let interpreter = path
        .parent()
        .filter(|scripts| name_of(scripts) == "Scripts")
        .and_then(Path::parent)
        .filter(|environment| name_of(environment) == "python")
        .map(|environment| environment.join("python.exe"))
        .filter(|interpreter| interpreter.is_file());
    interpreter.unwrap_or(path)
}

/// Queues the real directory `path`, one level below `depth`, unless the walk is as deep as it
/// goes or the folder is one that holds no engine.
fn queue_below(path: PathBuf, depth: usize, queue: &mut VecDeque<(PathBuf, usize)>) {
    if depth < MAX_DEPTH && !SKIPPED.contains(&name_of(&path)) {
        queue.push_back((path, depth + 1));
    }
}

/// The versions the programs printed, in the order of the programs, and why the probes were held
/// back, when they were.
struct Versions {
    read: Vec<Option<String>>,
    held: Option<ProbeHold>,
}

/// The version of each of `found`: what the engine's files state, else what the program printed
/// (`engine_version::detect`). A program is run only when it is of the name the adapter declares,
/// and an interpreter only in an environment of its own; nothing is run for an engine that declares
/// no way to ask, within the time left of [`VERSION_BUDGET`], or while a model serves.
fn read_versions(
    host: &dyn ProbeHost,
    ctx: &ProbeCtx,
    spec: &ProgramSpec,
    found: &[Found],
) -> Versions {
    let mut versions = Versions {
        read: Vec::with_capacity(found.len()),
        held: None,
    };
    let started = Instant::now();
    for candidate in found {
        let left = VERSION_BUDGET.saturating_sub(started.elapsed());
        let run = if candidate.may_run && versions.held.is_none() {
            Run::When {
                host,
                ctx,
                deadline: left,
            }
        } else {
            Run::Never
        };
        let place = Place {
            program: &candidate.program,
            runtime_dir: Some(&candidate.runtime_dir),
        };
        let detected = engine_version::detect(spec, &place, run);
        versions.held = versions.held.or(detected.held);
        versions
            .read
            .push(detected.version.map(|version| version.text));
    }
    versions
}
