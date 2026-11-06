//! The Linux credential store: `@credential:` values resolved through a fake `secret-tool`, and
//! every call to it under a deadline. The fake is the program of the test's thread only; the real
//! keyring is never reached.
use super::*;
use crate::testkit::backend::write_fake_server;
use crate::testkit::credentials::FakeSecretTool;
use crate::testkit::{PATIENCE, TempDir};

/// How long the deadline tests give a `secret-tool` that must miss it. Nothing waits this long:
/// the fake is killed at the deadline.
const MISSED: Duration = Duration::from_millis(300);

fn env(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

/// A `secret-tool` that does not answer for two minutes, installed for this thread.
fn hanging_secret_tool(temp: &TempDir) -> SecretToolGuard {
    let program = temp.join("hanging/secret-tool");
    write_fake_server(&program, "#!/bin/sh\nexec sleep 120\n");
    use_secret_tool(&program)
}

#[test]
fn a_marker_is_replaced_by_the_stored_secret_and_other_values_are_kept() {
    let temp = TempDir::new("credentials");
    let keyring = FakeSecretTool::install(&temp, &[("hf-token", "fake-secret-value")]);

    let resolved = resolve_env(&env(&[
        ("HF_TOKEN", "@credential:hf-token"),
        ("CUDA_DEVICE_ORDER", "PCI_BUS_ID"),
    ]))
    .unwrap();

    assert_eq!(
        resolved,
        env(&[
            ("HF_TOKEN", "fake-secret-value"),
            ("CUDA_DEVICE_ORDER", "PCI_BUS_ID")
        ])
    );
    assert_eq!(keyring.asked_for(), ["hf-token"]);
}

#[test]
fn a_value_without_the_marker_is_never_looked_up() {
    let temp = TempDir::new("credentials");
    let keyring = FakeSecretTool::install(&temp, &[]);

    let resolved = resolve_env(&env(&[("A", "plain"), ("B", "x@credential:y")])).unwrap();

    assert_eq!(resolved, env(&[("A", "plain"), ("B", "x@credential:y")]));
    assert!(keyring.asked_for().is_empty());
}

#[test]
fn the_newline_secret_tool_prints_after_a_secret_is_not_part_of_it() {
    let temp = TempDir::new("credentials");
    let program = temp.join("newline/secret-tool");
    write_fake_server(&program, "#!/bin/sh\necho fake-secret-value\n");
    let _installed = use_secret_tool(&program);

    let resolved = resolve_env(&env(&[("K", "@credential:name")])).unwrap();

    assert_eq!(resolved, env(&[("K", "fake-secret-value")]));
}

#[test]
fn a_missing_credential_fails_the_start_and_the_error_names_it() {
    let temp = TempDir::new("credentials");
    let _keyring = FakeSecretTool::install(&temp, &[("other", "fake-secret-value")]);

    let error = resolve_env(&env(&[("HF_TOKEN", "@credential:hf-token")])).unwrap_err();

    assert!(
        matches!(&error, CredentialError::Missing { name } if name == "hf-token"),
        "{error}"
    );
    assert!(!error.to_string().contains("fake-secret-value"));
}

#[test]
fn a_secret_tool_that_hangs_is_cut_off_with_a_typed_error_that_names_the_credential() {
    let temp = TempDir::new("credentials");
    let _hanging = hanging_secret_tool(&temp);

    let error =
        resolve_env_within(&env(&[("HF_TOKEN", "@credential:hf-token")]), MISSED).unwrap_err();

    assert!(
        matches!(&error, CredentialError::TimedOut { name } if name == "hf-token"),
        "{error}"
    );
    assert!(error.to_string().contains("`hf-token`"), "{error}");
}

#[test]
fn the_lookups_of_one_start_share_one_budget() {
    let temp = TempDir::new("credentials");
    let program = temp.join("slow/secret-tool");
    // Each lookup answers, but only after 0.2 s: three of them cannot fit in the budget.
    write_fake_server(
        &program,
        "#!/bin/sh\nsleep 0.2\nprintf '%s' fake-secret-value\n",
    );
    let _installed = use_secret_tool(&program);

    let error = resolve_env_within(
        &env(&[
            ("A", "@credential:one"),
            ("B", "@credential:two"),
            ("C", "@credential:three"),
        ]),
        MISSED,
    )
    .unwrap_err();

    assert!(matches!(error, CredentialError::TimedOut { .. }), "{error}");
}

#[test]
fn a_slow_secret_tool_that_answers_within_the_budget_is_read() {
    let temp = TempDir::new("credentials");
    let program = temp.join("slow/secret-tool");
    write_fake_server(
        &program,
        "#!/bin/sh\nsleep 0.2\nprintf '%s' fake-secret-value\n",
    );
    let _installed = use_secret_tool(&program);

    let resolved = resolve_env_within(&env(&[("A", "@credential:one")]), PATIENCE).unwrap();

    assert_eq!(resolved, env(&[("A", "fake-secret-value")]));
}

#[test]
fn storing_and_removing_a_credential_are_bounded_too() {
    let temp = TempDir::new("credentials");
    let _hanging = hanging_secret_tool(&temp);

    let store = store_within("hf-token", "fake-secret-value", MISSED).unwrap_err();
    let remove = remove_within("hf-token", MISSED).unwrap_err();

    for error in [store, remove] {
        assert!(
            matches!(&error, CredentialError::TimedOut { name } if name == "hf-token"),
            "{error}"
        );
        assert!(!error.to_string().contains("fake-secret-value"));
    }
}

#[test]
fn a_secret_that_is_not_utf8_is_never_printed_by_its_error_in_display_or_debug() {
    let temp = TempDir::new("credentials");
    let program = temp.join("binary/secret-tool");
    // The stored bytes: `sec`, one byte that is not UTF-8, `ret`.
    write_fake_server(&program, "#!/bin/sh\nprintf 'sec\\377ret'\n");
    let _installed = use_secret_tool(&program);

    let error = resolve_env(&env(&[("K", "@credential:binary")])).unwrap_err();

    assert!(
        matches!(&error, CredentialError::NotUtf8 { name, .. } if name == "binary"),
        "{error}"
    );
    for text in [
        error.to_string(),
        format!("{error:?}"),
        format!("{error:#?}"),
    ] {
        for leaked in ["sec", "ret", "bytes:", "115", "101", "99", "255"] {
            assert!(!text.contains(leaked), "`{leaked}` in {text}");
        }
    }
    // What is left is where the bad byte is and how long it is.
    assert!(format!("{error:?}").contains("valid_up_to: 3"), "{error:?}");
}

/// R-M3-48: the difference between "no such item" and "the keyring could not be asked" is the
/// whole of the gateway token's safety: a read error that reads as a miss makes the daemon
/// generate and store a **new** token over the one its clients were given. The fake answers with
/// the three shapes `secret-tool` leaves behind — the bare exit 1, an exit 1 that said something,
/// and a locked keyring that failed with a code and a message.
#[test]
fn only_a_silent_exit_one_is_a_missing_credential() {
    let shapes: &[(&str, &str)] = &[
        ("the tool's answer for no item", "#!/bin/sh\nexit 1\n"),
        (
            "an exit 1 that said why is no bare miss",
            "#!/bin/sh\necho 'no such schema' >&2\nexit 1\n",
        ),
        (
            "a keyring that is not there at all",
            "#!/bin/sh\necho 'The Secret Service is not running' >&2\nexit 2\n",
        ),
        (
            "a code that left a value on stdout",
            "#!/bin/sh\nprintf '%s' 'fake-secret-value'\necho 'failed' >&2\nexit 3\n",
        ),
    ];
    for (index, (behaviour, script)) in shapes.iter().enumerate() {
        let temp = TempDir::new("credentials-lookup-shape");
        let program = temp.join(format!("shape-{index}/secret-tool"));
        write_fake_server(&program, script);
        let _installed = use_secret_tool(&program);

        let error = resolve_env(&env(&[("K", "@credential:gateway-token")])).unwrap_err();

        let missing =
            matches!(&error, CredentialError::Missing { name } if name == "gateway-token");
        assert_eq!(
            missing,
            index == 0,
            "{behaviour}: a bare silent exit 1 is the only miss"
        );
        for text in [error.to_string(), format!("{error:?}")] {
            assert!(
                !text.contains("fake-secret-value"),
                "{behaviour}: a read error prints no value: {text}"
            );
        }
        if index > 0 {
            assert!(
                error.to_string().contains("gateway-token"),
                "{behaviour}: the error names the credential: {error}"
            );
        }
    }
}

#[test]
fn a_nested_fake_hands_the_thread_back_to_the_outer_one_when_it_drops() {
    let temp = TempDir::new("credentials");
    let outer = FakeSecretTool::install(&temp, &[("one", "outer-value")]);
    {
        let inner_dir = TempDir::new("credentials-inner");
        let _inner = FakeSecretTool::install(&inner_dir, &[("one", "inner-value")]);
        assert_eq!(
            resolve_env(&env(&[("K", "@credential:one")])).unwrap(),
            env(&[("K", "inner-value")])
        );
    }

    assert_eq!(
        resolve_env(&env(&[("K", "@credential:one")])).unwrap(),
        env(&[("K", "outer-value")])
    );
    assert_eq!(outer.asked_for(), ["one"]);
}

/// What a refused call panicked with, as text.
fn refusal_of(call: impl FnOnce() + std::panic::UnwindSafe) -> String {
    let payload = std::panic::catch_unwind(call).expect_err("the call is refused");
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| {
            payload
                .downcast_ref::<&str>()
                .map(|text| (*text).to_owned())
        })
        .expect("the refusal is a message")
}

#[test]
#[should_panic(expected = "a test reached the person's real keyring (secret-tool)")]
fn a_test_that_installed_no_fake_is_refused_the_real_secret_tool() {
    // This thread has no fake: the call must stop before it spawns anything.
    let _ = read("any-name");
}

/// Only the two reads: they end in the one function every call to the program goes through
/// (`secret_tool`, which `store` and `remove` use as well), and a refusal that regressed would
/// then look up a name nobody stored. A test of the refusal never calls `store` or `remove`: with
/// the guard gone they would write to, or delete from, the person's own keyring.
#[test]
fn both_reads_of_the_real_secret_tool_are_refused_and_the_refusal_holds_no_secret() {
    for words in [
        refusal_of(|| drop(read("any-name"))),
        refusal_of(|| drop(read_for_operator("any-name"))),
    ] {
        assert!(
            words.contains("install a fake with `use_secret_tool`"),
            "{words}"
        );
        assert!(
            words.contains("a test reached the person's real keyring"),
            "{words}"
        );
    }
}

#[test]
fn a_fake_installed_by_the_thread_is_still_the_program_it_asked_for() {
    let temp = TempDir::new("credentials-refusal");
    let keyring = FakeSecretTool::install(&temp, &[("any-name", "fake-secret-value")]);

    assert_eq!(read("any-name").unwrap(), "fake-secret-value");
    assert_eq!(keyring.asked_for(), ["any-name"]);
}
