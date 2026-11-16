//! `toolchain::resolve` against fake tools: a temporary `bin` folder holds scripts that print the
//! version lines the real `cmake` and `nvcc` print and answer `pkg-config` from a short list, so
//! the judgement of a PC is tested without a CMake, a CUDA Toolkit or a library on the machine.
//! Unix only: the tools are shell scripts.

use super::source_build::BuildError;
use super::toolchain::{Places, installed_toolkits, resolve};
use crate::product::types::{BuildLibrary, BuildNeeds, CudaSpan};
use crate::testkit::TempDir;
use crate::testkit::backend::write_fake_server;
use std::path::{Path, PathBuf};

/// A `cmake` that says which version it is, as the real one does.
fn cmake(version: &str) -> String {
    format!(
        "#!/bin/sh\necho 'cmake version {version}'\necho\necho 'CMake suite maintained and supported by Kitware'\n"
    )
}

/// An `nvcc` that prints the four lines of the real compiler driver.
pub(super) fn nvcc(release: &str, build: &str) -> String {
    format!(
        "#!/bin/sh\necho 'nvcc: NVIDIA (R) Cuda compiler driver'\n\
         echo 'Copyright (c) 2005-2026 NVIDIA Corporation'\n\
         echo 'Cuda compilation tools, release {release}, V{build}'\n\
         echo 'Build cuda_{release}.r{release}/compiler.0'\n"
    )
}

/// A `pkg-config` that knows `hwloc` 2.10.0 and `liburing` 2.4 and nothing else.
const PKG_CONFIG: &str = r#"#!/bin/sh
case "$2" in
  hwloc) have=2.10.0 ;;
  liburing) have=2.4 ;;
  *) exit 1 ;;
esac
case "$1" in
  --exists) exit 0 ;;
  --atleast-version=*)
    want=${1#--atleast-version=}
    [ "$(printf '%s\n%s\n' "$want" "$have" | sort -V | head -n 1)" = "$want" ] ;;
  *) exit 2 ;;
esac
"#;

const SUCCEED: &str = "#!/bin/sh\nexit 0\n";

/// A machine: its `bin` folder (on the `PATH` of the places it names) and a toolkit folder that is
/// not.
pub(super) struct Machine {
    pub(super) tmp: TempDir,
}

impl Machine {
    /// A PC with every tool, CMake 3.28.3 and CUDA 13.4.92, and the two libraries.
    pub(super) fn complete() -> Self {
        let machine = Self {
            tmp: TempDir::new("toolchain"),
        };
        machine.install("bin", "cmake", &cmake("3.28.3"));
        machine.install("bin", "ninja", SUCCEED);
        machine.install("bin", "c++", SUCCEED);
        machine.install("bin", "nvcc", &nvcc("13.4", "13.4.92"));
        machine.install("bin", "pkg-config", PKG_CONFIG);
        machine
    }

    pub(super) fn install(&self, folder: &str, name: &str, script: &str) {
        write_fake_server(&self.tmp.join(folder).join(name), script);
    }

    pub(super) fn remove(&self, name: &str) {
        std::fs::remove_file(self.tmp.join("bin").join(name)).unwrap();
    }

    pub(super) fn places(&self) -> Places {
        Places {
            path: vec![self.tmp.join("bin")],
            toolkits: vec![self.tmp.join("cuda-13.4/bin")],
        }
    }

    pub(super) fn found(&self, name: &str) -> PathBuf {
        self.tmp.join("bin").join(name)
    }
}

fn needs() -> BuildNeeds {
    BuildNeeds {
        cmake: "3.24".into(),
        cuda: "13.0".into(),
        cuda_refused: None,
        libraries: Vec::new(),
    }
}

fn library(module: &str, minimum: Option<&str>) -> BuildLibrary {
    BuildLibrary {
        module: module.into(),
        minimum: minimum.map(str::to_owned),
    }
}

fn refused_span() -> CudaSpan {
    CudaSpan {
        from: "13.2.0".into(),
        below: "13.2.86".into(),
    }
}

fn error_of(machine: &Machine, needs: &BuildNeeds) -> BuildError {
    resolve(needs, &machine.places()).unwrap_err()
}

#[test]
fn a_pc_with_every_tool_is_found_whole() {
    let machine = Machine::complete();

    let tools = resolve(&needs(), &machine.places()).unwrap();

    assert_eq!(tools.cmake, machine.found("cmake"));
    assert_eq!(tools.ninja, machine.found("ninja"));
    assert_eq!(tools.cxx, machine.found("c++"));
    assert_eq!(tools.nvcc, machine.found("nvcc").canonicalize().unwrap());
    let line = tools.describe();
    assert!(
        line.contains("(3.28.3)") && line.contains("CUDA 13.4.92"),
        "{line}"
    );
}

#[test]
fn a_missing_tool_is_named_and_all_of_them_are_named_together() {
    for (gone, name) in [
        ("cmake", "cmake"),
        ("ninja", "ninja"),
        ("nvcc", "nvcc"),
        ("c++", "g++"),
    ] {
        let machine = Machine::complete();
        machine.remove(gone);

        let error = error_of(&machine, &needs());

        assert!(
            matches!(&error, BuildError::ToolsMissing { missing } if missing == &[name]),
            "{gone}: {error:?}"
        );
    }
    let machine = Machine::complete();
    machine.remove("ninja");
    machine.remove("nvcc");
    machine.remove("c++");

    let error = error_of(&machine, &needs());

    let BuildError::ToolsMissing { missing } = &error else {
        panic!("{error:?}");
    };
    assert_eq!(missing, &["nvcc", "ninja", "g++"]);
    assert_eq!(
        error.to_string(),
        "building this engine needs tools that are missing on this PC: nvcc, ninja, g++"
    );
    assert_eq!(error.fault_code(), Some("build_tools_missing"));
}

#[test]
fn g_plus_plus_stands_in_for_a_missing_c_plus_plus() {
    let machine = Machine::complete();
    machine.remove("c++");
    machine.install("bin", "g++", SUCCEED);

    let tools = resolve(&needs(), &machine.places()).unwrap();

    assert_eq!(tools.cxx, machine.found("g++"));
}

#[test]
fn a_file_that_cannot_be_run_is_no_tool() {
    let machine = Machine::complete();
    machine.remove("ninja");
    machine.tmp.write("bin/ninja", "not a program");

    let error = error_of(&machine, &needs());

    assert!(
        matches!(&error, BuildError::ToolsMissing { missing } if missing == &["ninja"]),
        "{error:?}"
    );
}

#[test]
fn pkg_config_is_needed_only_when_the_plan_names_a_library() {
    let machine = Machine::complete();
    machine.remove("pkg-config");

    resolve(&needs(), &machine.places()).unwrap();
    let wanting = BuildNeeds {
        libraries: vec![library("hwloc", None)],
        ..needs()
    };
    let error = error_of(&machine, &wanting);

    assert!(
        matches!(&error, BuildError::ToolsMissing { missing } if missing == &["pkg-config"]),
        "{error:?}"
    );
}

#[test]
fn nvcc_is_found_in_a_toolkit_folder_that_is_not_on_the_path() {
    let machine = Machine::complete();
    machine.remove("nvcc");
    machine.install("cuda-13.4/bin", "nvcc", &nvcc("13.4", "13.4.92"));

    let tools = resolve(&needs(), &machine.places()).unwrap();

    assert_eq!(
        tools.nvcc,
        machine
            .tmp
            .join("cuda-13.4/bin/nvcc")
            .canonicalize()
            .unwrap()
    );
    // its folder is what the build's PATH must name: nothing else would find `ptxas` by name
    assert_eq!(
        tools.toolkit_bin,
        Some(machine.tmp.join("cuda-13.4/bin").canonicalize().unwrap())
    );
}

#[test]
fn the_nvcc_on_the_path_wins_over_a_toolkit_folder() {
    let machine = Machine::complete();
    machine.install("cuda-13.4/bin", "nvcc", &nvcc("13.0", "13.0.48"));

    let tools = resolve(&needs(), &machine.places()).unwrap();

    assert!(tools.describe().contains("CUDA 13.4.92"));
    assert_eq!(tools.toolkit_bin, None, "PATH has nvcc, nothing to add");
}

#[test]
fn a_cmake_older_than_the_plan_wants_is_refused_with_its_version() {
    let machine = Machine::complete();
    machine.install("bin", "cmake", &cmake("3.22.1"));
    let wanting = BuildNeeds {
        cmake: "3.28".into(),
        ..needs()
    };

    let error = error_of(&machine, &wanting);

    assert!(
        matches!(
            &error,
            BuildError::ToolTooOld { found, wanted } if found == "CMake 3.22.1" && wanted == "3.28"
        ),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        "CMake 3.22.1 is too old to build this engine; version 3.28 or newer is needed"
    );
    assert_eq!(error.fault_code(), Some("build_tool_old"));
    let enough = BuildNeeds {
        cmake: "3.22".into(),
        ..needs()
    };
    resolve(&enough, &machine.places()).unwrap();
}

#[test]
fn a_cuda_toolkit_older_than_the_plan_wants_is_refused() {
    let machine = Machine::complete();
    machine.install("bin", "nvcc", &nvcc("12.8", "12.8.93"));

    let error = error_of(&machine, &needs());

    assert!(
        matches!(
            &error,
            BuildError::ToolTooOld { found, wanted }
                if found == "CUDA Toolkit 12.8.93" && wanted == "13.0"
        ),
        "{error:?}"
    );
}

#[test]
fn a_compiler_inside_the_refused_span_is_refused_and_one_outside_it_is_not() {
    let machine = Machine::complete();
    let guarded = BuildNeeds {
        cuda_refused: Some(refused_span()),
        ..needs()
    };
    let verdict = |release: &str, build: &str| {
        machine.install("bin", "nvcc", &nvcc(release, build));
        resolve(&guarded, &machine.places()).map(|_| ())
    };

    let inside = verdict("13.2", "13.2.51").unwrap_err();
    let first = verdict("13.2", "13.2.0").unwrap_err();
    let fixed = verdict("13.2", "13.2.86");
    let older = verdict("13.1", "13.1.115");
    let newer = verdict("13.4", "13.4.92");

    assert!(
        matches!(
            &inside,
            BuildError::CompilerRefused { found, wanted } if found == "13.2.51" && wanted == "13.2.86"
        ),
        "{inside:?}"
    );
    assert!(matches!(first, BuildError::CompilerRefused { .. }));
    assert_eq!(inside.fault_code(), Some("build_compiler_refused"));
    assert!(fixed.is_ok() && older.is_ok() && newer.is_ok());
    machine.install("bin", "nvcc", &nvcc("13.2", "13.2.51"));
    resolve(&needs(), &machine.places()).unwrap();
}

#[test]
fn a_version_that_is_not_stated_is_not_guessed() {
    let machine = Machine::complete();
    machine.install("bin", "nvcc", "#!/bin/sh\necho 'nvcc: some compiler'\n");

    let error = error_of(&machine, &needs());

    assert!(
        matches!(error, BuildError::VersionUnreadable { tool: "nvcc" }),
        "{error:?}"
    );
}

#[test]
fn a_library_pkg_config_does_not_know_or_knows_too_old_is_named() {
    let machine = Machine::complete();
    let wanting = BuildNeeds {
        libraries: vec![
            library("hwloc", Some("2.5")),
            library("liburing", Some("2.5")),
            library("libcurl", None),
            library("liburing", None),
        ],
        ..needs()
    };

    let error = error_of(&machine, &wanting);

    let BuildError::LibrariesMissing { missing } = &error else {
        panic!("{error:?}");
    };
    assert_eq!(missing, &["liburing >= 2.5", "libcurl"]);
    assert_eq!(error.fault_code(), Some("build_libraries_missing"));
    let fine = BuildNeeds {
        libraries: vec![library("hwloc", Some("2.5")), library("liburing", None)],
        ..needs()
    };
    resolve(&fine, &machine.places()).unwrap();
}

#[test]
fn the_toolkits_of_a_folder_are_listed_newest_first_and_the_unversioned_one_last() {
    let parent = TempDir::new("toolkits");
    for name in ["cuda", "cuda-9.0", "cuda-13.4", "cuda-12.8", "other"] {
        std::fs::create_dir(parent.join(name)).unwrap();
    }
    parent.write("cuda-99.0", "a file, not a toolkit");

    let listed = installed_toolkits(parent.path());

    let expected = ["cuda-13.4", "cuda-12.8", "cuda-9.0", "cuda"]
        .map(|name| Path::new(parent.path()).join(name).join("bin"));
    assert_eq!(listed, expected);
    assert!(installed_toolkits(&parent.join("missing")).is_empty());
}
