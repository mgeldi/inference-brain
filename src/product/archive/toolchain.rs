//! What this PC has to build an engine from source, judged before a byte is downloaded.
//!
//! A `SourceBuild` plan is compiled with the CMake, Ninja, C++ compiler and CUDA Toolkit the PC
//! already has: Inference Brain installs none of them and never asks for administrator rights.
//! [`resolve`] looks for each tool as a file (`PATH` first; `nvcc` then in the folders a CUDA
//! Toolkit installs into, because a daemon started from the desktop session has no `/opt/cuda/bin`
//! on its `PATH`; the folder of such an `nvcc` is [`Toolchain::toolkit_bin`], for the `PATH` the build
//! runs with), asks `cmake` and `nvcc` which version they are, and asks `pkg-config` for each
//! development library the plan names. Everything that is missing is named in one error, so a
//! person installs it once.
//!
//! The folders are a [`Places`] value: [`Places::host`] reads the real ones, a test names its own.
//! Each version question is one owned child with a deadline (`OwnedProcess::output_within`), the
//! way `python_env` asks an interpreter. Start at [`resolve`]. Nothing here writes a file, holds a
//! lock or reaches the network.
use super::source_build::BuildError;
use crate::platform::process::{OwnedProcess, spawn_owned};
use crate::product::glibcxx::Version;
use crate::product::types::{BuildLibrary, BuildNeeds};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// How long one question to a tool may take.
const ASK: Duration = Duration::from_secs(30);

/// Where the tools are looked for.
#[derive(Clone, Debug, Default)]
pub(super) struct Places {
    /// The folders of `PATH`, in order.
    pub(super) path: Vec<PathBuf>,
    /// The `bin` folders of CUDA Toolkits, in the order they are tried when `PATH` has no `nvcc`.
    pub(super) toolkits: Vec<PathBuf>,
}

/// The folders a CUDA Toolkit installs into, below which each toolkit has a `bin`.
const TOOLKIT_PARENTS: [&str; 2] = ["/usr/local", "/opt"];

impl Places {
    /// The places of this host: its `PATH`, then `$CUDA_HOME/bin`, `$CUDA_PATH/bin`, the toolkits
    /// below `/usr/local` and below `/opt` (a folder named `cuda` or `cuda-<version>`), the newest
    /// of each parent first.
    pub(super) fn host() -> Self {
        let path = std::env::var_os("PATH")
            .map(|path| std::env::split_paths(&path).collect())
            .unwrap_or_default();
        let named = ["CUDA_HOME", "CUDA_PATH"]
            .into_iter()
            .filter_map(std::env::var_os)
            .filter(|root| !root.is_empty())
            .map(|root| PathBuf::from(root).join("bin"));
        let installed = TOOLKIT_PARENTS
            .into_iter()
            .flat_map(|parent| installed_toolkits(Path::new(parent)));
        Self {
            path,
            toolkits: named.chain(installed).collect(),
        }
    }
}

/// The `bin` folder of every `cuda*` folder directly below `parent`, newest version first. A name
/// that states no version (`cuda`, a link to the one the system chose) comes after those that do.
pub(super) fn installed_toolkits(parent: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(parent) else {
        return Vec::new();
    };
    let mut found = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let tail = name.strip_prefix("cuda")?;
            let tail = tail.strip_prefix('-').unwrap_or(tail);
            entry
                .path()
                .is_dir()
                .then_some((tail.parse::<Version>().ok(), name))
        })
        .collect::<Vec<_>>();
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    found
        .into_iter()
        .map(|(_, name)| parent.join(name).join("bin"))
        .collect()
}

/// The tools a build runs, found, and the versions that were asked of them.
#[derive(Clone, Debug)]
pub(super) struct Toolchain {
    pub(super) cmake: PathBuf,
    pub(super) ninja: PathBuf,
    pub(super) nvcc: PathBuf,
    pub(super) cxx: PathBuf,
    /// The folder of `nvcc` when it was found outside `PATH`: what the build's `PATH` must name for
    /// a script that calls `nvcc`, `ptxas` or `fatbinary` by name. `None` when `PATH` has `nvcc`.
    pub(super) toolkit_bin: Option<PathBuf>,
    cmake_version: Version,
    cuda_version: Version,
}

impl Toolchain {
    /// One line for the job's log: which tools the build is made with.
    pub(super) fn describe(&self) -> String {
        format!(
            "Building with cmake {} ({}), ninja {}, nvcc {} (CUDA {}), c++ {}",
            self.cmake.display(),
            self.cmake_version,
            self.ninja.display(),
            self.nvcc.display(),
            self.cuda_version,
            self.cxx.display(),
        )
    }
}

/// What a plan's `needs` ask of the PC, found or refused. Presence is judged first and all at
/// once (`ToolsMissing`), then the versions of CMake and `nvcc`, then the libraries.
pub(super) fn resolve(needs: &BuildNeeds, places: &Places) -> Result<Toolchain, BuildError> {
    let wanted_cmake = needs.cmake.parse::<Version>()?;
    let wanted_cuda = needs.cuda.parse::<Version>()?;
    let found = locate(needs, places)?;
    let cmake_version = version_of("cmake", &found.cmake, &["version "])?;
    refuse_older("CMake", &cmake_version, &wanted_cmake, &needs.cmake)?;
    let cuda_version = version_of("nvcc", &found.nvcc, &[", V", "release "])?;
    refuse_older("CUDA Toolkit", &cuda_version, &wanted_cuda, &needs.cuda)?;
    refuse_span(needs, &cuda_version)?;
    if let Some(pkg_config) = &found.pkg_config {
        check_libraries(pkg_config, &needs.libraries)?;
    }
    Ok(Toolchain {
        cmake: found.cmake,
        ninja: found.ninja,
        toolkit_bin: found
            .nvcc_off_path
            .then(|| found.nvcc.parent().map(Path::to_path_buf))
            .flatten(),
        nvcc: found.nvcc,
        cxx: found.cxx,
        cmake_version,
        cuda_version,
    })
}

/// The tools of a plan, every one found.
struct Located {
    cmake: PathBuf,
    ninja: PathBuf,
    nvcc: PathBuf,
    /// `nvcc` is not in a folder of `PATH`: it was found in a toolkit's own folder.
    nvcc_off_path: bool,
    cxx: PathBuf,
    /// `Some` when the plan names libraries, which `pkg-config` is asked about.
    pkg_config: Option<PathBuf>,
}

/// Looks for each tool as a file. Anything missing is named, all of it in one error.
fn locate(needs: &BuildNeeds, places: &Places) -> Result<Located, BuildError> {
    let on_path = |name: &str| find_in(&places.path, name);
    let nvcc_on_path = on_path("nvcc");
    let nvcc_off_path = nvcc_on_path.is_none();
    let nvcc = nvcc_on_path
        .or_else(|| find_in(&places.toolkits, "nvcc"))
        .map(|nvcc| nvcc.canonicalize().unwrap_or(nvcc));
    let cmake = on_path("cmake");
    let ninja = on_path("ninja");
    let cxx = on_path("c++").or_else(|| on_path("g++"));
    let wants_pkg_config = !needs.libraries.is_empty();
    let pkg_config = on_path("pkg-config");
    match (nvcc, cmake, ninja, cxx) {
        (Some(nvcc), Some(cmake), Some(ninja), Some(cxx))
            if pkg_config.is_some() || !wants_pkg_config =>
        {
            Ok(Located {
                cmake,
                ninja,
                nvcc,
                nvcc_off_path,
                cxx,
                pkg_config: pkg_config.filter(|_| wants_pkg_config),
            })
        }
        (nvcc, cmake, ninja, cxx) => {
            let gone = [
                ("nvcc", nvcc.is_none()),
                ("cmake", cmake.is_none()),
                ("ninja", ninja.is_none()),
                ("g++", cxx.is_none()),
                ("pkg-config", wants_pkg_config && pkg_config.is_none()),
            ];
            Err(BuildError::ToolsMissing {
                missing: gone
                    .into_iter()
                    .filter(|(_, gone)| *gone)
                    .map(|(name, _)| name.to_owned())
                    .collect(),
            })
        }
    }
}

/// The version `program` states in its answer to `--version`: the dotted number right after the
/// first of `markers` that a line of the answer has.
fn version_of(tool: &'static str, program: &Path, markers: &[&str]) -> Result<Version, BuildError> {
    let output = ask(tool, program, &["--version"])?;
    let text = String::from_utf8_lossy(&output.stdout);
    let found = markers
        .iter()
        .find_map(|marker| text.lines().find_map(|line| leading_version(line, marker)));
    match found {
        Some(version) if output.status.success() => Ok(version),
        _ => Err(BuildError::VersionUnreadable { tool }),
    }
}

/// The dotted number that starts right after the first `marker` in `line`.
fn leading_version(line: &str, marker: &str) -> Option<Version> {
    let (_, after) = line.split_once(marker)?;
    let end = after
        .find(|ch: char| !(ch.is_ascii_digit() || ch == '.'))
        .unwrap_or(after.len());
    after[..end].trim_end_matches('.').parse().ok()
}

/// `found` older than `wanted` is refused; `named` is the plan's own text of the minimum.
fn refuse_older(
    tool: &str,
    found: &Version,
    wanted: &Version,
    named: &str,
) -> Result<(), BuildError> {
    if found < wanted {
        return Err(BuildError::ToolTooOld {
            found: format!("{tool} {found}"),
            wanted: named.to_owned(),
        });
    }
    Ok(())
}

/// A compiler inside the plan's refused span makes faulty code for this PC's card.
fn refuse_span(needs: &BuildNeeds, found: &Version) -> Result<(), BuildError> {
    let Some(span) = &needs.cuda_refused else {
        return Ok(());
    };
    let (from, below) = (
        span.from.parse::<Version>()?,
        span.below.parse::<Version>()?,
    );
    if &from <= found && found < &below {
        return Err(BuildError::CompilerRefused {
            found: found.to_string(),
            wanted: span.below.clone(),
        });
    }
    Ok(())
}

/// Asks `pkg-config` for every library; the ones it does not know, or knows too old, are named
/// together.
fn check_libraries(pkg_config: &Path, libraries: &[BuildLibrary]) -> Result<(), BuildError> {
    let mut missing = Vec::new();
    for library in libraries {
        if !has_library(pkg_config, library)? {
            missing.push(match &library.minimum {
                Some(minimum) => format!("{} >= {minimum}", library.module),
                None => library.module.clone(),
            });
        }
    }
    if missing.is_empty() {
        Ok(())
    } else {
        Err(BuildError::LibrariesMissing { missing })
    }
}

fn has_library(pkg_config: &Path, library: &BuildLibrary) -> Result<bool, BuildError> {
    let wanted = library
        .minimum
        .as_ref()
        .map(|minimum| format!("--atleast-version={minimum}"));
    let args = [
        wanted.as_deref().unwrap_or("--exists"),
        library.module.as_str(),
    ];
    Ok(ask("pkg-config", pkg_config, &args)?.status.success())
}

/// Runs `program` with `args` as an owned child that is given [`ASK`], and returns what it wrote.
fn ask(
    tool: &'static str,
    program: &Path,
    args: &[&str],
) -> Result<std::process::Output, BuildError> {
    let probe = |source| BuildError::Probe { tool, source };
    spawn_probe(program, args)
        .map_err(probe)?
        .output_within(&[], ASK)
        .map_err(probe)
}

/// Starts `program` as an owned child. A file that was written a moment ago can be "busy" while a
/// thread that forks holds its descriptor, so the start is tried again after the delays of every
/// other tool of the installer (`BUSY_RETRY_DELAYS`).
fn spawn_probe(program: &Path, args: &[&str]) -> io::Result<OwnedProcess> {
    let attempt = || {
        let mut command = Command::new(program);
        command
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        spawn_owned(&mut command)
    };
    for delay in super::BUSY_RETRY_DELAYS {
        match attempt() {
            Err(error) if error.kind() == io::ErrorKind::ExecutableFileBusy => {
                std::thread::sleep(delay);
            }
            other => return other,
        }
    }
    attempt()
}

/// The file `name` in the first of `dirs` that has one a person could run.
fn find_in(dirs: &[PathBuf], name: &str) -> Option<PathBuf> {
    dirs.iter().find_map(|dir| {
        let candidate = dir.join(name);
        if is_program(&candidate) {
            return Some(candidate);
        }
        let with_extension = dir.join(format!("{name}.exe"));
        (cfg!(windows) && is_program(&with_extension)).then_some(with_extension)
    })
}

/// A file, and on Unix one its owner may execute.
fn is_program(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        metadata.is_file()
    }
}
