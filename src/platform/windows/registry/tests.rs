//! The wrappers against the real `Run` key of the Windows user running the tests, under a value
//! name of their own that is removed again; `reg.exe` reads the result back. The value is only
//! ever set to a command that does nothing: this test binary listing its own tests. A run that is
//! killed before it cleans up leaves that harmless entry, and the next run removes it first.
use super::*;
use std::process::Command;

const TEST_VALUE: &str = "InferenceBrainPlatformTest";

/// Clears the test value on creation, so a leftover from a killed run is gone, and again when it
/// goes out of scope.
struct Scratch;

impl Scratch {
    fn new() -> Self {
        remove_value(TEST_VALUE).unwrap();
        Self
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // best effort: a leftover test value is harmless and the next run removes it
        let _ = remove_value(TEST_VALUE);
    }
}

/// A `Run` command that does nothing if Windows ever starts it: this test binary, by absolute
/// path, asked to list the tests whose name is `marker` (there are none). `marker` tells two
/// commands apart.
fn inert_command(marker: &str) -> OsString {
    let program = std::env::current_exe().unwrap();
    login_command(&program, &format!("--list --exact {marker}"))
}

/// What `reg query` prints for the test value, or `None` when it is not there.
fn queried() -> Option<String> {
    let output = Command::new("reg")
        .args(["query", &format!(r"HKCU\{RUN_KEY}"), "/v", TEST_VALUE])
        .output()
        .unwrap();
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

#[test]
fn the_command_is_the_program_in_quotes_then_its_arguments() {
    let command = login_command(
        Path::new(r"C:\Program Files\Inference Brain\ib.exe"),
        "app --autostart",
    );

    assert_eq!(
        command,
        OsString::from("\"C:\\Program Files\\Inference Brain\\ib.exe\" app --autostart")
    );
}

#[test]
fn a_value_is_set_replaced_and_removed_and_removing_it_again_succeeds() {
    let _scratch = Scratch::new();
    let first_command = inert_command("platform-test-first");
    let second_command = inert_command("platform-test-second");

    set_value(TEST_VALUE, &first_command).unwrap();
    let first = queried().unwrap();
    assert!(first.contains(first_command.to_str().unwrap()), "{first}");
    set_value(TEST_VALUE, &second_command).unwrap();
    let second = queried().unwrap();
    assert!(
        second.contains(second_command.to_str().unwrap()),
        "{second}"
    );
    assert!(!second.contains("platform-test-first"), "{second}");

    assert!(value_present(TEST_VALUE));
    remove_value(TEST_VALUE).unwrap();
    assert_eq!(queried(), None);
    assert!(
        !value_present(TEST_VALUE),
        "a value that was removed is not there"
    );
    remove_value(TEST_VALUE).unwrap();
}

#[test]
fn the_error_texts_carry_the_registry_code() {
    assert_eq!(
        RegistryError::Open { code: 5 }.to_string(),
        "open the current user's Run key: 5"
    );
    assert_eq!(
        RegistryError::Update { code: 5 }.to_string(),
        "update the current user's Run entry: 5"
    );
}

#[test]
fn a_test_cannot_set_or_clear_the_products_own_run_value() {
    // The product's value is refused before the registry is opened, so nothing is written even
    // where the guard is the only thing between a test and the person's login entry.
    for refused in [
        std::panic::catch_unwind(|| set_login_command(Path::new(r"C:\inert\ib.exe"), "app")),
        std::panic::catch_unwind(clear_login_command),
        std::panic::catch_unwind(|| set_value(VALUE_NAME, OsStr::new("inert"))),
        std::panic::catch_unwind(|| remove_value(VALUE_NAME)),
    ] {
        assert!(
            refused.is_err(),
            "a test reached the person's own Run value"
        );
    }
}

#[test]
fn a_value_of_another_name_is_not_refused() {
    // `Scratch` and the test above use such a name; the guard looks at the product's name only.
    refuse_the_products_value(TEST_VALUE);
}
