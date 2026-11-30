//! Is this process a test, and the one refusal that follows: no test names the person's own
//! directories.
//!
//! `cfg(test)` is true only in the library's own unit-test build. The integration tests under
//! `tests/` and the desktop shell's tests link the library as it ships, so the library cannot tell
//! them apart by a build flag. Cargo puts test executables either in `<profile>/deps` beside a
//! fingerprint directory, or in a per-unit `out` directory beside a test fingerprint. Programs
//! copied to the profile root for running or installation have neither layout.
//!
//! `refuse_in_test_process` is the guard the resolvers of the real directories and the writers of
//! the real places call: `app_config_path`, `app_state_dir`, `xdg_autostart_dir`, the
//! daemon's own places (`default_socket_path`, `default_log_dir`, `default_last_model_file`, the
//! mapping of a setting that is the old shared default, and the defaults `AppConfig::load` fills
//! into a partial `app.toml`), `hibernation_policy::default_policy_path`,
//! `tui::cockpit::config::config_path` (the dashboard's `tui.toml`),
//! `product::ProductPaths::default_for_user` for the data root, `credentials::secret_tool` for the
//! keyring, and on Windows the registry writer of the product's own `Run` value. A test that
//! reaches one fails at the call, naming what to pass instead, and nothing is written. It panics,
//! as `assert!` does, because those resolvers return a path and a test is the only caller it can
//! ever fire for.
//!
//! The user catalog is a read-only layer with no place to pass instead, so a test process is not
//! refused it but answered none: `host_config::process_environment` answers the
//! configuration-directory variables of a test process with a directory that does not exist,
//! while a program the test starts reads the one its environment names.

use std::path::Path;

/// Recognize the shared deps directory and Cargo's per-unit build directory.
fn is_cargo_test_binary(exe: &Path) -> bool {
    let Some(folder) = exe.parent() else {
        return false;
    };
    let Some(parent) = folder.parent() else {
        return false;
    };
    if folder.ends_with("deps") {
        return parent.join(".fingerprint").is_dir();
    }
    if !folder.ends_with("out") {
        return false;
    }
    let Some((name, hash)) = exe
        .file_stem()
        .and_then(|stem| stem.to_str())
        .and_then(|stem| stem.rsplit_once('-'))
    else {
        return false;
    };
    let fingerprint = parent.join("fingerprint");
    parent.ends_with(hash)
        && ["integration-test", "lib", "bin", "example", "bench"]
            .iter()
            .any(|kind| fingerprint.join(format!("test-{kind}-{name}")).is_file())
}

/// Whether this process is a test: the library's own unit-test build, or a Cargo test binary of any
/// crate. The answer is read once and kept: the executable does not move under the process, and
/// the check is the one every guarded resolver and the environment hiding make.
pub(crate) fn is_test_process() -> bool {
    static ANSWER: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ANSWER.get_or_init(|| {
        cfg!(test) || std::env::current_exe().is_ok_and(|exe| is_cargo_test_binary(&exe))
    })
}

/// Fails the caller, with `what` the person's own place it reached for and `instead` what a test
/// passes in its stead, when this process is a test.
pub(crate) fn refuse_in_test_process(what: &str, instead: &str) {
    // why: a rule-1 exception (docs/development/style.md, Exceptions): it fires only in a Cargo
    // test binary, before a test can write the person's real directories.
    assert!(
        !is_test_process(),
        "a test reached the person's real {what}: {instead}"
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::TempDir;

    /// A build tree with the shape Cargo gives one profile, and the paths of the two kinds of
    /// program in it.
    fn build_tree(temp: &TempDir) -> (std::path::PathBuf, std::path::PathBuf) {
        temp.write("target/debug/.fingerprint/marker", b"");
        let test = temp.write("target/debug/deps/inference_brain-0123abcd", b"");
        let shipped = temp.write("target/debug/ib", b"");
        (test, shipped)
    }

    #[test]
    fn a_binary_in_the_deps_directory_of_a_build_tree_is_a_test_and_one_beside_it_is_not() {
        let temp = TempDir::new("test-process-tree");
        let (test, shipped) = build_tree(&temp);

        assert!(is_cargo_test_binary(&test));
        assert!(!is_cargo_test_binary(&shipped), "a program that ships");
    }

    #[test]
    fn per_unit_outputs_require_the_matching_test_fingerprint() {
        let temp = TempDir::new("test-process-unit");
        let unit = temp.join("debug/build/pkg/abc123");
        let exe = unit.join("out/check-abc123");
        temp.write("debug/build/pkg/abc123/fingerprint/bin-check", b"");
        assert!(!is_cargo_test_binary(&exe));
        temp.write(
            "debug/build/pkg/abc123/fingerprint/test-integration-test-check",
            b"",
        );
        assert!(is_cargo_test_binary(&exe));
        assert!(is_cargo_test_binary(&exe.with_extension("exe")));
        assert!(!is_cargo_test_binary(&unit.join("out/other-abc123")));
    }

    #[test]
    fn a_deps_directory_that_is_not_part_of_a_build_tree_is_not_a_test() {
        let temp = TempDir::new("test-process-plain");
        let program = temp.write("opt/deps/ib", b"");

        assert!(!is_cargo_test_binary(&program), "no `.fingerprint` beside");
        assert!(!is_cargo_test_binary(Path::new("ib")), "no parent at all");
    }

    #[test]
    fn this_process_is_a_test_and_a_resolver_that_asks_is_refused() {
        assert!(is_test_process());
        assert!(
            std::panic::catch_unwind(|| refuse_in_test_process("thing", "pass a path")).is_err()
        );
    }

    #[test]
    #[should_panic(expected = "a test reached the person's real thing: pass a path")]
    fn the_refusal_names_what_was_reached_and_what_to_pass_instead() {
        refuse_in_test_process("thing", "pass a path");
    }
}
