//! Where an engine's server program is and how it names its version, as data an adapter declares
//! ([`ProgramSpec`], reached through `EngineAdapter::program`).
//!
//! A person who adopts an engine that is already on the PC picks its **folder**; the product looks
//! for the program in it (`product::locate_runtime`) by what the adapter says here: the file
//! names, whether the program is a native executable or the interpreter of a Python environment,
//! which folder the registration keeps as the engine's runtime directory, where the engine's files
//! state its version ([`VersionFile`], read first by `product::engine_version`) and whether the
//! program may be run once to read a version when the files state none (llama.cpp prints its build
//! for `--version`; the interpreter of FreeToken's Python environment is asked for the version of
//! its package; no other engine's program is ever started for this). Nothing in this module touches
//! the disk or starts a process; it is the vocabulary the search speaks.
//!
//! Start at [`ProgramSpec`]. A call site asks the adapter of the kind (`adapter(kind).program()`),
//! never the kind itself, so a new engine states its program where it states the rest of itself.

use std::path::Path;

/// Interpreter of the portable Windows Python layout shared by the adapters and installers.
pub(crate) const WINDOWS_PYTHON: &str = "python/python.exe";

/// What one engine declares about its server program.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ProgramSpec {
    /// The file names of the program, without the extension the platform adds (`.exe` on
    /// Windows). The first is the one a person is told to look for.
    pub(crate) names: &'static [&'static str],
    /// What the program is: a file that runs by itself, or the interpreter of a Python environment.
    pub(crate) hosting: Hosting,
    /// Which folder an adopted registration keeps as the engine's runtime directory.
    pub(crate) runtime_dir: RuntimeDir,
    /// Where the engine's files state its version, in the order they are tried. Read before any
    /// program is run (`product::engine_version`).
    pub(crate) files: &'static [VersionFile],
    /// How the program says which version it is, when no file does.
    pub(crate) version: VersionRead,
}

/// A place in an engine's files that states which version it is. Each is read with no process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VersionFile {
    /// The string at `pointer` (RFC 6901) of the JSON file `path` below the runtime directory, as
    /// the engine's own build rule reads it (Strata's `engine/BUILD.json`).
    Record {
        path: &'static str,
        pointer: &'static str,
    },
    /// The build number llama.cpp's CMake writes into `common/build-info.cpp` of a build tree.
    LlamaBuildInfo,
    /// The metadata of the package in the Python environment the program sits in
    /// (`site-packages/<distribution>-<version>.dist-info/METADATA`). `distribution` is the
    /// package's name on the package index.
    Package { distribution: &'static str },
    /// The `VERSION` of the `project(...)` call of the `CMakeLists.txt` of the source tree around
    /// the program.
    CmakeProject,
    /// The commit of the git checkout around the program, read from the files of `.git` (a tag
    /// that names the commit, else its short hash). `git` is never run.
    GitCheckout,
}

/// What kind of file the program is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hosting {
    /// An executable that is the engine itself (`llama-server`). It is accepted only when it stays
    /// inside the folder the person picked: a link out of that folder is not followed.
    Native,
    /// The interpreter of a Python environment the engine is installed in (`.venv/bin/python`).
    /// An environment's interpreter is a link to the system's by design, so it is accepted when it
    /// sits in an environment of the picked folder (`pyvenv.cfg` or `conda-meta` beside its `bin`
    /// folder). It is run to read a version only as [`VersionRead::PythonDistribution`] says.
    PythonEnvironment,
}

/// Which folder is the runtime directory of an adopted engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RuntimeDir {
    /// The folder the program is in: the engine's libraries sit beside it (llama.cpp).
    ProgramFolder,
    /// The folder that holds the Python environment the program is in: for
    /// `<folder>/.venv/bin/python` it is `<folder>` (a checkout, whose sources and engine sit
    /// beside the environment, as Strata and PolyStrata read them). It is the same wherever in the
    /// tree the person picked, so a pick one level above a checkout registers the checkout.
    /// The layout must be one the engine uses — an environment that is really there (`pyvenv.cfg`
    /// or `conda-meta` beside its `bin` folder), or a holder that carries the engine's build record
    /// (a managed bundle) — and the holder must be a folder of its own: never the top of the file
    /// system or the home folder.
    EnvironmentHolder,
    /// The Python environment the program is in, itself: for `<environment>/bin/<program>` it is
    /// `<environment>` (the venv the engine is installed in, as vLLM and FreeToken are). The
    /// environment is recognised by a `pyvenv.cfg` file or a `conda-meta` folder beside its `bin`
    /// folder; a program in none is registered with its own folder. The answer must be a folder of
    /// its own: never the top of the file system or the home folder.
    Environment,
}

/// How a program says which version it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VersionRead {
    /// Nothing is run: the engine has no flag known to print a version without starting its
    /// runtime (NInfer and vLLM bind a port and load the GPU libraries for any argument they do not
    /// know), so the version is the files' when they state one, and left for the person to fill in
    /// when they do not.
    Unread,
    /// Run with `args`; the output holds llama.cpp's `version: 6871 (abc1234)` line, which reads
    /// as the build `b6871` (or, from a build with a release number,
    /// `version: 1.0.0-dev (build 12359, commit ...)`, which reads as `b12359`).
    LlamaBuild { args: &'static [&'static str] },
    /// The program is the interpreter of a Python environment, run once as
    /// `python -I -c "import importlib.metadata as m; print(m.version('<distribution>'))"`: the
    /// version of the engine's package as the environment's metadata states it. `-I` keeps the
    /// person's Python variables, user site and working directory out of the run. An environment
    /// the package is not installed in (an engine used from its checkout) prints nothing and the
    /// version stays empty.
    PythonDistribution {
        /// The package's name on the package index (`freetoken`); letters, digits, `.`, `-` and
        /// `_` only, because it is put into the program text.
        distribution: &'static str,
    },
}

impl VersionRead {
    /// The arguments to run the program with, `None` for an engine whose version is not read.
    pub(crate) fn args(self) -> Option<Vec<String>> {
        match self {
            Self::Unread => None,
            Self::LlamaBuild { args } => Some(args.iter().map(|arg| (*arg).to_owned()).collect()),
            Self::PythonDistribution { distribution } => is_name(distribution).then(|| {
                vec![
                    "-I".to_owned(),
                    "-c".to_owned(),
                    format!("import importlib.metadata as m; print(m.version('{distribution}'))"),
                ]
            }),
        }
    }

    /// The version `output` states, `None` when it states none this reading understands.
    pub(crate) fn read(self, output: &str) -> Option<String> {
        match self {
            Self::Unread => None,
            Self::LlamaBuild { .. } => llama_build(output),
            Self::PythonDistribution { .. } => package_version(output),
        }
    }

    /// `text` as the version it states, `None` when it is none the window can use (see
    /// [`package_version`]): what a build record's string is held to.
    pub(crate) fn clean(text: &str) -> Option<String> {
        package_version(text)
    }
}

/// Whether `name` is a package name safe to put between quotes in a program text.
fn is_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
}

/// The version a package printed: the first line that is one word of letters, digits, `.`, `-`
/// and `_` (the characters a runtime's version may have) and starts with a digit, at most 64
/// characters. A warning of the interpreter or a traceback has spaces or starts otherwise.
fn package_version(output: &str) -> Option<String> {
    output
        .lines()
        .map(str::trim)
        .find(|line| {
            line.len() <= 64
                && line.starts_with(|first: char| first.is_ascii_digit())
                && is_name(line)
        })
        .map(str::to_owned)
}

/// `b6871` out of a line `version: 6871 (abc1234)`, and `b12359` out of the line builds print
/// since they carry a release number, `version: 1.0.0-dev (build 12359, commit b1b770d90)` (read
/// from `b11960` and `b12359` themselves). A build made without its git history says
/// `version: 0 (unknown)` or `(build 0, ...)`, which names no build.
fn llama_build(output: &str) -> Option<String> {
    let line = output
        .lines()
        .find_map(|line| line.trim().strip_prefix("version:"))?;
    let stated = line
        .split_once("(build ")
        .map_or(line, |(_, rest)| rest.trim_start());
    let number = stated
        .split(|c: char| c.is_whitespace() || c == ',' || c == ')')
        .find(|word| !word.is_empty())?
        .parse::<u64>()
        .ok()?;
    (number > 0).then(|| format!("b{number}"))
}

impl ProgramSpec {
    /// The file names of the program on this platform, as a person sees them in a folder.
    pub(crate) fn file_names(&self) -> Vec<String> {
        self.names.iter().map(|name| file_name(name)).collect()
    }

    /// Whether `name` is one of the program's file names on this platform.
    pub(crate) fn names_file(&self, name: &str) -> bool {
        self.names
            .iter()
            .any(|candidate| same_file_name(&file_name(candidate), name))
    }
}

/// `name` with the extension an executable has on this platform.
fn file_name(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    }
}

/// Whether two file names are the same file: Windows ignores case, Unix does not.
fn same_file_name(left: &str, right: &str) -> bool {
    if cfg!(windows) {
        left.eq_ignore_ascii_case(right)
    } else {
        left == right
    }
}

/// The file name of `path` as text, empty when it has none or is not text.
pub(crate) fn name_of(path: &Path) -> &str {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LLAMA: ProgramSpec = ProgramSpec {
        names: &["llama-server"],
        hosting: Hosting::Native,
        runtime_dir: RuntimeDir::ProgramFolder,
        files: &[],
        version: VersionRead::LlamaBuild {
            args: &["--version"],
        },
    };

    #[test]
    fn a_llama_cpp_version_line_reads_as_its_build_number() {
        let output = "ggml_cuda_init: found 1 CUDA devices\nversion: 6871 (e4e915912)\nbuilt with gcc for x86_64-linux-gnu\n";
        assert_eq!(LLAMA.version.read(output), Some("b6871".to_owned()));
        assert_eq!(
            LLAMA.version.read("  version: 11574 (abc)"),
            Some("b11574".to_owned())
        );
    }

    #[test]
    fn a_version_line_with_a_release_number_reads_as_the_build_it_names() {
        // What the Windows `llama-server.exe --version` of `b11960` and of `b12359` print.
        for (output, build) in [
            (
                "version: 0.8.0-dev (build 11960, commit 8642541b2)\nbuilt with Clang 20.1.8 for Windows x86_64\n",
                "b11960",
            ),
            (
                "version: 1.0.0-dev (build 12359, commit b1b770d90)\nbuilt with Clang 20.1.8 for Windows x86_64\n",
                "b12359",
            ),
        ] {
            assert_eq!(LLAMA.version.read(output), Some(build.to_owned()));
        }
    }

    #[test]
    fn output_that_names_no_build_reads_as_no_version() {
        for output in [
            "",
            "usage: llama-server [options]",
            "version: 0 (unknown)",
            "version: 1.0.0-dev (build 0, commit unknown)",
            "version: 1.0.0-dev (unknown)",
            "version: (abc)",
            "version: six (abc)",
            "version: -3 (abc)",
        ] {
            assert_eq!(LLAMA.version.read(output), None, "{output:?}");
        }
        assert_eq!(VersionRead::Unread.read("version: 6871 (abc)"), None);
        assert_eq!(VersionRead::Unread.args(), None);
    }

    const PYTHON: VersionRead = VersionRead::PythonDistribution {
        distribution: "freetoken",
    };

    #[test]
    fn a_python_environment_is_asked_for_its_package_in_isolated_mode() {
        assert_eq!(
            PYTHON.args(),
            Some(vec![
                "-I".to_owned(),
                "-c".to_owned(),
                "import importlib.metadata as m; print(m.version('freetoken'))".to_owned(),
            ])
        );
        // A name that could end the quotes is never put into the program text.
        for name in ["", "a'b", "a b", "a;b", "a\"b", "ä"] {
            let read = VersionRead::PythonDistribution { distribution: name };
            assert_eq!(read.args(), None, "{name:?}");
        }
    }

    #[test]
    fn the_version_of_a_package_is_the_first_line_that_looks_like_one() {
        assert_eq!(PYTHON.read("0.2.9\n"), Some("0.2.9".to_owned()));
        assert_eq!(PYTHON.read("1.0.0rc1\n\n"), Some("1.0.0rc1".to_owned()));
        assert_eq!(
            PYTHON.read("0.29.0\n\nDeprecationWarning: something old\n"),
            Some("0.29.0".to_owned())
        );
        assert_eq!(
            PYTHON.read("warning: a note\n2.1.0.dev3\n"),
            Some("2.1.0.dev3".to_owned()),
            "a warning that comes first is skipped"
        );
    }

    #[test]
    fn a_version_text_is_held_to_what_a_window_may_show() {
        assert_eq!(VersionRead::clean("0.1.55"), Some("0.1.55".to_owned()));
        assert_eq!(VersionRead::clean("0.1.55 beta"), None);
        assert_eq!(VersionRead::clean(""), None);
    }

    #[test]
    fn output_that_is_no_version_reads_as_none() {
        let too_long = format!("1.{}", "0".repeat(70));
        for output in [
            "",
            "\n",
            "Traceback (most recent call last):\n  File \"<string>\", line 1\nimportlib.metadata.PackageNotFoundError: No package metadata was found for strata\n",
            "None",
            "v1.2",
            "1.2.3 extra",
            "2.1.0+cu121",
            "1!2.0",
            "a1.2",
            &too_long,
        ] {
            assert_eq!(PYTHON.read(output), None, "{output:?}");
        }
    }

    #[test]
    fn the_file_names_carry_the_extension_of_the_platform() {
        let expected = if cfg!(windows) {
            "llama-server.exe"
        } else {
            "llama-server"
        };
        assert_eq!(LLAMA.file_names(), [expected]);
        assert!(LLAMA.names_file(expected));
        assert!(!LLAMA.names_file("llama-server-old"));
        assert!(!LLAMA.names_file("llama-cli"));
    }
}
