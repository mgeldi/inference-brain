//! The token door: the value stays behind it.
//!
//! A canary token is planted in a `secret-tool` this thread reads and writes. Then every door the
//! window has is opened — the copy, the reveal, the regeneration — and the whole text of every
//! event, every error, the core's own `Debug` and the preferences file on disk is searched for the
//! canary and for the value the door stored. The clipboard the shell writes is the one place a test
//! is allowed to find it.

use super::core::DesktopCore;
use super::daemon_fixture_tests::{
    Answers, FakeDaemon, Harness, RecordingClipboard, RecordingSink, http_reply,
};
use super::error::DesktopError;
use super::events::{DesktopEvent, Notice};
use super::prefs::{Language, UiPrefs};
use super::token;
use crate::credentials::{SecretToolGuard, use_secret_tool};
use crate::inference_gateway::TOKEN_CREDENTIAL;
use crate::testkit::TempDir;
use crate::testkit::backend::write_fake_server;
use std::path::PathBuf;
use std::sync::Arc;

/// A token in the shape of one: `ib_test_…`, the form a fixture may use, and the string a leak
/// would be caught by.
const CANARY: &str = "ib_test_canary_0a1b2c3d4e5f60718293a4b5c6d7e8f9";

/// A keyring for the thread that built it: it answers the gateway token's lookup from a file,
/// keeps the value of every store, and records the names it was asked for.
struct FakeKeyring {
    stored: PathBuf,
    asked: PathBuf,
    _guard: SecretToolGuard,
}

impl FakeKeyring {
    fn install(dir: &TempDir, value: &str) -> Self {
        let stored = dir.join("keyring-value");
        let asked = dir.join("keyring-asked");
        let program = dir.join("secret-tool");
        std::fs::write(&stored, value).expect("plant the canary");
        write_fake_server(
            &program,
            &format!(
                "#!/usr/bin/env bash\ncase \"$1\" in\nlookup)\n  echo \"$5\" >> '{asked}'\n\
                 4if [ \"$5\" = '{TOKEN_CREDENTIAL}' ] && [ -f '{stored}' ]; then cat '{stored}'; \
                 exit 0; fi\n  exit 1 ;;\nstore)\n  echo \"$6\" >> '{asked}'\n  cat > '{stored}' ;;\n\
                 clear)\n  rm -f '{stored}' ;;\n*)\n  exit 2 ;;\nesac\n",
                asked = asked.display(),
                stored = stored.display(),
            )
            .replace("4if", "  if"),
        );
        Self {
            stored,
            asked,
            _guard: use_secret_tool(&program),
        }
    }

    /// The value the keyring holds now.
    fn value(&self) -> String {
        std::fs::read_to_string(&self.stored).unwrap_or_default()
    }

    /// The names the door asked the keyring for, in order.
    fn asked(&self) -> Vec<String> {
        std::fs::read_to_string(&self.asked)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// A keyring with nothing stored: the answer of a fresh machine.
    fn forget(&self) {
        let _ = std::fs::remove_file(&self.stored); // best effort: the point is that it is gone
    }
}

/// A core with the canary behind its door, and the fake daemon it is attached to.
fn keyring_core(
    harness: &Harness,
    keyring: &FakeKeyring,
) -> (DesktopCore, FakeDaemon, Arc<RecordingSink>) {
    let _ = keyring;
    let fake = FakeDaemon::serving(harness, Answers::up());
    let sink = RecordingSink::shared();
    let core = harness
        .start(harness.options(), &sink)
        .expect("the core starts against a daemon that answers");
    (core, fake, sink)
}

/// Every text a shell could show, log or send: the events in both forms, the errors in all of
/// theirs, the core's own `Debug`, and the preferences file as it lies on disk.
fn every_text(
    events: &[DesktopEvent],
    errors: &[DesktopError],
    core: &DesktopCore,
    prefs_file: &str,
) -> Vec<String> {
    let mut texts = vec![format!("{core:?}"), prefs_file.to_owned()];
    for event in events {
        texts.push(format!("{event:?}"));
        texts.push(event.channel().to_owned());
        texts.push(event.payload().expect("an event is JSON").to_string());
    }
    for error in errors {
        texts.push(format!("{error}"));
        texts.push(format!("{error:?}"));
        texts.push(crate::testkit::error_chain(error));
    }
    texts
}

#[test]
fn the_canary_token_is_in_no_event_error_debug_or_prefs_file() {
    let harness = Harness::new("token-canary");
    let keyring = FakeKeyring::install(&harness.dir, CANARY);
    let (core, fake, sink) = keyring_core(&harness, &keyring);
    let clipboard = RecordingClipboard::default();
    core.token_copy(&clipboard).expect("the clipboard door");
    let revealed = core.token_reveal().expect("the reveal door");
    assert_eq!(revealed.expose(), CANARY, "the door answers the caller");
    core.token_regenerate().expect("the store door");
    let stored = keyring.value();
    core.set_prefs(UiPrefs {
        language: Language::De,
        ..UiPrefs::default()
    })
    .expect("the preferences write");
    core.dashboard().expect("a dashboard");
    core.gateway().expect("the gateway read");
    core.telemetry_history().expect("the history read");
    let mut errors = vec![
        core.cancel_job("no-such-job")
            .expect_err("a job that is not there is a refusal"),
    ];
    fake.go_offline();
    errors.push(
        core.gateway()
            .expect_err("a daemon that stopped answering is a refusal"),
    );
    assert!(
        core.dashboard().is_ok(),
        "the last good view stands over a daemon that stopped answering"
    );
    errors.push(
        core.telemetry_history()
            .expect_err("a read of a daemon that stopped answering is a refusal"),
    );
    keyring.forget();
    errors.push(
        core.token_reveal()
            .expect_err("a keyring that holds nothing answers with a refusal"),
    );
    let prefs_file =
        std::fs::read_to_string(harness.prefs_path()).expect("the file the shell wrote");
    let texts = every_text(&sink.events(), &errors, &core, &prefs_file);
    for text in &texts {
        assert!(!text.contains(CANARY), "the canary left its door: {text}");
        assert!(
            !text.contains(&stored),
            "the new token left its door: {text}"
        );
    }
    assert_eq!(
        clipboard.writes(),
        vec![CANARY.to_owned()],
        "the clipboard is the door it is allowed to be in"
    );
    assert!(
        keyring.asked().contains(&TOKEN_CREDENTIAL.to_owned()),
        "the door asked the keyring, by name"
    );
    core.force_quit();
}

#[test]
fn token_reveal_returns_the_value_only_to_the_caller() {
    let harness = Harness::new("token-reveal");
    let keyring = FakeKeyring::install(&harness.dir, CANARY);
    let (core, _fake, sink) = keyring_core(&harness, &keyring);
    let revealed = core.token_reveal().expect("the keyring holds the canary");
    assert_eq!(revealed.expose(), CANARY, "the caller is answered");
    assert!(
        !format!("{revealed:?}").contains(CANARY),
        "the token's `Debug` is redacted"
    );
    assert!(
        !format!("{revealed}").contains(CANARY),
        "the token's `Display` is redacted"
    );
    let gateway = core.gateway().expect("the gateway read");
    assert!(
        !format!("{gateway:?}").contains(CANARY)
            && !serde_json::to_string(&gateway)
                .expect("json")
                .contains(CANARY),
        "the port's read names the mode, never the value"
    );
    let texts = every_text(&sink.events(), &[], &core, "");
    for text in &texts {
        assert!(!text.contains(CANARY), "no event carries the value: {text}");
    }
    let clipboard = RecordingClipboard::default();
    core.token_copy(&clipboard).expect("copy");
    assert_eq!(
        clipboard.writes(),
        vec![CANARY.to_owned()],
        "the copy goes to the sink, not to an event"
    );
    assert!(
        !sink
            .events()
            .iter()
            .any(|event| format!("{event:?}").contains(CANARY)),
        "the copy published no event with the value"
    );
    core.force_quit();
}

#[test]
fn regenerate_stores_a_new_value_and_never_returns_it() {
    let harness = Harness::new("token-regenerate");
    let keyring = FakeKeyring::install(&harness.dir, CANARY);
    let (core, fake, sink) = keyring_core(&harness, &keyring);
    // A daemon without the take-up route (an older build) checks the old key until it restarts:
    // the door answers only that, nothing of the value, and the notice says what to do.
    let mut no_take_up = fake.answers();
    no_take_up.gateway_raw = Some(http_reply(404, r#"{"ok":false,"error":"not found"}"#));
    fake.set_answers(no_take_up);
    let taken_up = core.token_regenerate().expect("a fresh token is stored");
    assert!(!taken_up, "the daemon had no route to take the key up");
    let stored = keyring.value();
    assert_ne!(stored, CANARY, "the store holds a new value");
    assert!(
        token::shaped(&stored),
        "a drawn token is 32 bytes of entropy in lowercase hex: {stored}"
    );
    let texts = every_text(&sink.events(), &[], &core, "");
    for text in &texts {
        assert!(
            !text.contains(&stored),
            "the new value is in nothing the shell can show: {text}"
        );
    }
    assert!(
        sink.notices()
            .iter()
            .any(|notice| matches!(notice, Notice::TokenRegenerated)),
        "the words that the daemon must restart are an event: {:?}",
        sink.notices()
    );
    let words = sink
        .notices()
        .iter()
        .find(|notice| matches!(notice, Notice::TokenRegenerated))
        .expect("the notice")
        .to_string();
    assert!(
        words.contains("restart"),
        "the notice says in words what the owner has to do: {words}"
    );
    // WIN-217: a daemon that has the route takes the new key up at once, and no restart is asked.
    fake.set_answers(Answers::up());
    let notices_before = sink.notices().len();
    let taken_up = core.token_regenerate().expect("a second draw");
    assert!(taken_up, "the daemon took the new key up");
    assert!(
        fake.saw("POST /gateway/token"),
        "the core asked the daemon to take it up"
    );
    assert_eq!(
        sink.notices().len(),
        notices_before,
        "no restart is asked for a key the daemon took up"
    );
    assert_ne!(keyring.value(), stored, "every draw is a new value");
    core.force_quit();
}
