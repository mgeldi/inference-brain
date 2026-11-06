//! The lookup of the desktop shell's program and its command line: the order of the three places
//! (variable, the directory of `ib`, `PATH`), the cases that find nothing, and the arguments that
//! tie the window to the daemon of the tray that starts it. Every place is named by the test; no
//! lookup reads the real environment or `PATH`.

use super::desktop_window::{Places, find_in, program_name, window_command};
use crate::testkit::TempDir;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// A name that is no real program, so a stray file on the machine's `PATH` cannot answer a test.
const NAME: &str = "ib-desktop-lookup-probe";

/// `PATH` as this platform writes it, for directories given as data.
fn path_of(directories: &[&Path]) -> OsString {
    std::env::join_paths(directories).expect("directories without a separator in them")
}

/// A file called `NAME` in `directory` below `temp`.
fn program_in(temp: &TempDir, directory: &str) -> PathBuf {
    temp.write(format!("{directory}/{NAME}"), b"");
    temp.join(directory).join(NAME)
}

#[test]
fn the_variable_is_the_answer_when_it_names_a_file() {
    let temp = TempDir::new("window-env");
    let named = program_in(&temp, "elsewhere");
    let sibling = program_in(&temp, "bin");
    let bin = sibling.parent().expect("a file below bin").to_path_buf();
    let exe = bin.join("ib");
    let on_path = path_of(&[&bin]);

    let found = find_in(
        &Places {
            from_env: Some(named.as_os_str()),
            exe: Some(&exe),
            path: Some(&on_path),
        },
        NAME,
    );

    assert_eq!(
        found,
        Some(named),
        "the variable beats the sibling and PATH"
    );
}

#[test]
fn a_variable_that_names_no_file_is_not_a_reason_to_start_another_program() {
    let temp = TempDir::new("window-env-missing");
    let sibling = program_in(&temp, "bin");
    let exe = sibling.parent().expect("a file below bin").join("ib");
    let missing = temp.join("gone").join(NAME);
    let a_directory = temp.join("bin");

    for named in [missing.as_os_str(), a_directory.as_os_str()] {
        let found = find_in(
            &Places {
                from_env: Some(named),
                exe: Some(&exe),
                path: None,
            },
            NAME,
        );
        assert_eq!(
            found, None,
            "{named:?} is no program, and nothing replaces it"
        );
    }
}

#[test]
fn an_empty_variable_is_no_variable() {
    let temp = TempDir::new("window-env-empty");
    let sibling = program_in(&temp, "bin");
    let exe = sibling.parent().expect("a file below bin").join("ib");

    let found = find_in(
        &Places {
            from_env: Some(OsStr::new("")),
            exe: Some(&exe),
            path: None,
        },
        NAME,
    );

    assert_eq!(
        found,
        Some(sibling),
        "an exported empty variable falls through"
    );
}

#[test]
fn the_program_beside_ib_beats_path() {
    let temp = TempDir::new("window-sibling");
    let sibling = program_in(&temp, "bin");
    let other = program_in(&temp, "other");
    let exe = sibling.parent().expect("a file below bin").join("ib");
    let on_path = path_of(&[other.parent().expect("a file below other")]);

    let found = find_in(
        &Places {
            from_env: None,
            exe: Some(&exe),
            path: Some(&on_path),
        },
        NAME,
    );

    assert_eq!(found, Some(sibling));
}

#[test]
fn path_is_searched_in_order_and_an_empty_entry_is_not_the_working_directory() {
    let temp = TempDir::new("window-path");
    let first = program_in(&temp, "first");
    let second = program_in(&temp, "second");
    let without = temp.join("without");
    std::fs::create_dir_all(&without).expect("a directory of the test's own");
    let first_dir = first.parent().expect("a file below first");
    let second_dir = second.parent().expect("a file below second");

    let in_order = path_of(&[&without, second_dir, first_dir]);
    let found = find_in(
        &Places {
            path: Some(&in_order),
            ..Places::default()
        },
        NAME,
    );
    assert_eq!(
        found,
        Some(second),
        "the first directory that holds it wins"
    );

    // `PATH=:` is two empty entries, which a shell reads as the working directory
    let only_empty = path_of(&[Path::new("")]);
    let found = find_in(
        &Places {
            path: Some(&only_empty),
            ..Places::default()
        },
        NAME,
    );
    assert_eq!(found, None);
}

#[test]
fn nothing_found_is_none() {
    let temp = TempDir::new("window-none");
    let bare_bin = temp.join("bin");
    std::fs::create_dir_all(&bare_bin).expect("a directory of the test's own");
    let exe = bare_bin.join("ib");
    let on_path = path_of(&[&bare_bin]);

    let found = find_in(
        &Places {
            from_env: None,
            exe: Some(&exe),
            path: Some(&on_path),
        },
        NAME,
    );
    assert_eq!(found, None, "no variable, no sibling, nothing on PATH");

    assert_eq!(find_in(&Places::default(), NAME), None, "no place at all");
}

#[test]
fn a_directory_of_that_name_is_not_a_program() {
    let temp = TempDir::new("window-directory");
    let bin = temp.join("bin");
    std::fs::create_dir_all(bin.join(NAME)).expect("a directory of the test's own");
    let exe = bin.join("ib");

    let found = find_in(
        &Places {
            exe: Some(&exe),
            ..Places::default()
        },
        NAME,
    );

    assert_eq!(found, None);
}

#[test]
fn the_window_is_started_attached_to_the_daemon_of_this_tray() {
    let command = window_command(
        Path::new("/opt/bin/inference-brain"),
        Path::new("/home/me/app.toml"),
    );

    assert_eq!(
        command.get_program(),
        OsStr::new("/opt/bin/inference-brain")
    );
    let arguments: Vec<&OsStr> = command.get_args().collect();
    assert_eq!(
        arguments,
        ["--attach-only", "--app-config", "/home/me/app.toml"],
        "it starts no daemon of its own and reads the app.toml this tray runs on"
    );
}

#[test]
fn the_program_name_follows_the_platform() {
    let expected = if cfg!(windows) {
        "inference-brain.exe"
    } else {
        "inference-brain"
    };
    assert_eq!(program_name(), expected);
}
