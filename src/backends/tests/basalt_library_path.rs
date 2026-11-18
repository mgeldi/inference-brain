//! The loader's path of a Basalt launch on Linux: `bin/basalt` is linked against
//! `libcudart.so.13`, `libcublas.so.13` and `libcublasLt.so.13` and asks for them by a `RUNPATH`
//! into `/usr/local/cuda-13.0`, so the install's own `cuda/` folder goes in front of whatever
//! `LD_LIBRARY_PATH` the row states. Windows finds the DLLs beside the program and gets no such
//! variable. Synthetic: the program is a placeholder path and nothing is started.

use super::basalt_command::catalog;
use super::request;
use crate::backends::basalt::CUDA_LIBRARIES_FOLDER;
use crate::config::Config;
use crate::launcher::build_command;
use crate::testkit::TempDir;
use std::path::Path;

const KEY: &str = "basalt-test";
const PROGRAM: &str = "/synthetic/runtimes/basalt-v0.4.1-linux-x64/bin/basalt";
const VARIABLE: &str = "LD_LIBRARY_PATH";

/// The `cuda/` folder beside the `bin/` the program sits in, as the launch states it.
fn install_folder() -> String {
    Path::new(PROGRAM)
        .parent()
        .and_then(Path::parent)
        .map(|root| root.join(CUDA_LIBRARIES_FOLDER).display().to_string())
        .expect("a program with an install root")
}

/// The fixture row with `env` as its own environment.
#[cfg(not(windows))]
fn row_with_env(root: &TempDir, env: &[(&str, &str)]) -> Config {
    let mut config = catalog(root);
    let model = config
        .models
        .iter_mut()
        .find(|model| model.key == KEY)
        .expect("fixture row");
    model.env = env
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect();
    config
}

/// The values the launch carries for `LD_LIBRARY_PATH`: one per pair of that name.
fn library_paths(config: &Config) -> Vec<String> {
    let command = build_command(config, &request(KEY, "balanced", Some(18123), &[])).unwrap();
    command
        .env
        .iter()
        .filter(|(name, _)| name == VARIABLE)
        .map(|(_, value)| value.clone())
        .collect()
}

/// A row that states no loader path gets the folder of the install and nothing else; on Windows it
/// gets nothing, because the DLLs sit beside the program.
#[test]
fn the_install_folder_is_the_loader_path_on_linux_and_nothing_on_windows() {
    let root = TempDir::new("basalt-library-path");
    let paths = library_paths(&catalog(&root));
    if cfg!(windows) {
        assert!(paths.is_empty(), "{paths:?}");
    } else {
        assert_eq!(paths, [install_folder()]);
    }
}

/// What the row states stays, behind the install's folder, and the row's other variables are
/// untouched, in their order.
#[cfg(not(windows))]
#[test]
fn the_row_s_own_loader_path_follows_the_install_folder() {
    let root = TempDir::new("basalt-library-path-row");
    let config = row_with_env(
        &root,
        &[
            ("CUDA_DEVICE_ORDER", "PCI_BUS_ID"),
            (VARIABLE, "/opt/other/lib"),
            ("OMP_NUM_THREADS", "4"),
        ],
    );
    assert_eq!(
        library_paths(&config),
        [format!("{}:/opt/other/lib", install_folder())]
    );
    let command = build_command(&config, &request(KEY, "balanced", None, &[])).unwrap();
    let others: Vec<&str> = command
        .env
        .iter()
        .filter(|(name, _)| name != VARIABLE)
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(others, ["CUDA_DEVICE_ORDER", "OMP_NUM_THREADS"]);
}

/// A variable the row keeps behind `@credential:` is the row's secret, and joining a path in front
/// of it would stop it reading as one: it is left exactly as it is, and the folder is not added.
#[cfg(not(windows))]
#[test]
fn a_loader_path_kept_as_a_credential_is_left_as_it_is() {
    let root = TempDir::new("basalt-library-path-secret");
    let config = row_with_env(&root, &[(VARIABLE, "@credential:basalt-libs")]);
    assert_eq!(library_paths(&config), ["@credential:basalt-libs"]);
}

/// An empty value is no folder to keep: the install's folder stands alone, with no trailing colon
/// that the loader would read as the current directory.
#[cfg(not(windows))]
#[test]
fn an_empty_loader_path_of_the_row_adds_no_separator() {
    let root = TempDir::new("basalt-library-path-empty");
    let config = row_with_env(&root, &[(VARIABLE, "")]);
    assert_eq!(library_paths(&config), [install_folder()]);
}

/// A program named as a bare word has no install root, so no folder is named from it.
#[test]
fn a_program_without_an_install_root_names_no_folder() {
    let root = TempDir::new("basalt-library-path-bare");
    let mut config = catalog(&root);
    config
        .backends
        .get_mut("basalt")
        .expect("the fixture's backend")
        .program = "basalt".into();
    assert!(
        library_paths(&config).is_empty(),
        "{:?}",
        library_paths(&config)
    );
}
