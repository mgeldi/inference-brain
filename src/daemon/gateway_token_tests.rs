//! The gateway's bearer token in the keyring: read at every start, generated and stored on a
//! genuine first start only, and **never rotated by a read error** (R-M3-48). The keyring is a
//! `secret-tool` fake over files in the test's `TempDir`; the real store is never touched. No
//! value of it ever reaches the event log, in any form.
//!
//! The three facts the daemon distinguishes (the review's I-4): the keyring has the token; the
//! keyring answered **"no such item"** — a bare exit 1 with nothing on stdout *or* stderr, the
//! only answer that is a first start; and the keyring **could not be asked** — a code that is not
//! a bare 1, text on stderr, a timeout, a tool that is not there. The first start draws one token
//! and stores it; the second, and a store that fails, leave the port with **no token in memory**
//! and one `Error` event that names the keyring and the remedy, and the public port answers 503
//! `gateway_token_unavailable` to every request (`inference_gateway::auth_tests`). A read error
//! that generated a token would overwrite the value the clients were configured with, and a
//! stored-in-memory-only token is a value nobody, not even `ib gateway token`, can learn.

use super::gateway_token::{TOKEN_CREDENTIAL, prepare};
use crate::config::GatewayAuth;
use crate::credentials;
use crate::protocol::gateway::GatewayAuthWord;
use crate::sync::LockExt;
use crate::telemetry::EventLog;
use crate::testkit::TempDir;
use crate::testkit::backend::write_fake_server;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// A `secret-tool` that keeps each stored credential in a file under the test directory:
/// `store` writes stdin to the name's file, `lookup` prints it, `clear` removes it. A lookup of a
/// name it does not have is the tool's own **bare** exit 1: nothing on stdout, nothing on stderr,
/// which is the only answer that says "no such item" (R-M3-48).
fn fake_keyring(temp: &TempDir) -> PathBuf {
    keyring_script(temp, "ok")
}

/// The same fake with the store call of `behaviour` (the `store-ok` script writes to the
/// file; `store-fails` refuses; `no-keyring` fails every call, as `secret-tool` does when
/// the Secret Service is not running).
fn keyring_script(temp: &TempDir, behaviour: &str) -> PathBuf {
    let program = temp.join(behaviour).join("secret-tool");
    let db = temp.join(behaviour).join("db");
    let db = db.display();
    let store = match behaviour {
        "store-fails" => "  store) exit 3;;",
        _ => &format!("  store) mkdir -p '{db}'; cat > '{db}'/$6 || exit 3;;"),
    };
    let lookup = match behaviour {
        "no-keyring" => "  *) exit 2;;",
        _ => &format!(
            "  lookup) [ -f '{db}'/$5 ] || exit 1; cat '{db}'/$5;;\n  clear) rm -f '{db}'/$5;;"
        ),
    };
    write_fake_server(
        &program,
        &format!("#!/bin/sh\ncase \"$1\" in\n{lookup}\n{store}\n  *) exit 2;;\nesac\n"),
    );
    program
}

/// A keyring that is **there and holds the token, and cannot be asked**: every lookup answers with
/// the tool's own failure on stderr, and `store` works. This is the shape the reviewed code read
/// as "no such item" (`secret-tool lookup` exits non-zero), and the shape that rotated a good
/// token over a locked keyring. Its store writes to the directory of the working fake, so a
/// daemon that did generate and store is visible in the file the test reads back.
fn locked_keyring(temp: &TempDir) -> PathBuf {
    let program = temp.join("locked/secret-tool");
    let db = temp.join("ok").join("db");
    let db = db.display();
    write_fake_server(
        &program,
        &format!(
            "#!/bin/sh\ncase \"$1\" in\n  lookup) echo 'The Secret Service is not running' >&2; \
             exit 1;;\n  store) mkdir -p '{db}'; cat > '{db}'/$6 || exit 3;;\n  *) exit 2;;\nesac\n"
        ),
    );
    program
}

fn events() -> Arc<Mutex<EventLog>> {
    Arc::new(Mutex::new(EventLog::new(100)))
}

fn log_text(log: &Mutex<EventLog>) -> String {
    log.lock_recover().json()
}

/// The keyring line of the log, as the daemon wrote it: the records of the token's kind, with
/// their severity. The leaf this file's policy owns.
fn keyring_lines(log: &Mutex<EventLog>) -> Vec<(String, String)> {
    let document = log_text(log);
    let events = serde_json::from_str::<serde_json::Value>(&document)
        .unwrap_or_else(|error| panic!("the log is JSON: {error}: {document}"));
    events["events"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter(|event| event["kind"].as_str() == Some("gateway_token_keyring"))
        .map(|event| {
            (
                event["severity"].as_str().unwrap_or("").to_owned(),
                event["message"].as_str().unwrap_or("").to_owned(),
            )
        })
        .collect()
}

/// How many `Error`-severity keyring lines the log holds.
fn errors_in(log: &Mutex<EventLog>) -> Vec<String> {
    keyring_lines(log)
        .into_iter()
        .filter(|(severity, _)| severity == "error")
        .map(|(_, message)| message)
        .collect()
}

/// A secret of the token's shape is 64 lowercase hex digits. No log line of the daemon's life of
/// the token may contain one, in any position: a generated value that leaked would be found here.
fn carries_a_token_shaped_word(text: &str) -> bool {
    text.as_bytes()
        .windows(64)
        .any(|window| window.iter().all(u8::is_ascii_hexdigit))
}

/// The named test: the daemon generates the token on first start, stores it, and the next
/// daemon start reads the same value back — and the event log of both runs carries nothing
/// of it.
#[test]
fn a_generated_token_survives_a_restart_and_never_reaches_the_event_log() {
    let temp = TempDir::new("gateway-token");
    let _keyring = credentials::use_secret_tool(&fake_keyring(&temp));
    let first_log = events();

    let first = prepare(GatewayAuth::Token, vec![], &first_log).expect("the first start");
    let token = first
        .token_text()
        .expect("a token-mode gateway has a token");
    assert_eq!(
        token.len(),
        64,
        "a generated token is 32 bytes in hex: {token}"
    );

    // The keyring holds the value the daemon keeps.
    let stored = fs::read_to_string(temp.join("ok").join("db").join(TOKEN_CREDENTIAL)).unwrap();
    assert_eq!(stored, token);

    // The restart: the token is read back, not regenerated.
    let second_log = events();
    let second = prepare(GatewayAuth::Token, vec![], &second_log).expect("the restart");
    assert_eq!(
        second.token_text().as_deref(),
        Some(token.as_str()),
        "the token survives a restart"
    );

    // Neither log carries the value, in any shape.
    for log in [log_text(&first_log), log_text(&second_log)] {
        assert!(
            !log.contains(&token),
            "the event log prints no token: {log}"
        );
        assert!(
            !carries_a_token_shaped_word(&log),
            "and no token-shaped word: {log}"
        );
    }
    // The first start stored; the restart read. The gateway of both runs answers the token and
    // refuses its absence: the in-memory value is the live one.
    for auth in [&first, &second] {
        assert!(auth.accepts(&format!("Bearer {token}")));
        assert!(!auth.accepts("Bearer not-the-token"));
        assert!(!auth.accepts(""));
    }
    assert_eq!(
        keyring_lines(&first_log).len(),
        1,
        "the first start says it stored one, once"
    );
    assert!(
        keyring_lines(&second_log).is_empty(),
        "the restart that read the token records nothing"
    );
}

/// R-M3-48: a keyring that **could not be asked** is not an empty one. The token the working
/// keyring stored stays the stored value; the daemon generates nothing, stores nothing, and keeps
/// nothing in memory. The mode is still `token` for the `GET /gateway` read, one `Error` event
/// says what the keyring answered and names the remedy, and the port's compare accepts nothing —
/// not even the value that stands in the keyring, because the daemon never read it.
#[test]
fn a_keyring_read_error_never_rotates_the_token() {
    let temp = TempDir::new("gateway-token-rotate");
    let stored = temp.join("ok").join("db").join(TOKEN_CREDENTIAL);

    // A first start with a working keyring: the token is generated and stored.
    let token = {
        let _keyring = credentials::use_secret_tool(&fake_keyring(&temp));
        let log = events();
        let auth = prepare(GatewayAuth::Token, vec![], &log).expect("the first start");
        auth.token_text().expect("a token")
    };
    assert_eq!(
        fs::read_to_string(&stored).expect("the token is stored"),
        token,
        "the keyring holds the value the clients were given"
    );

    // The keyring locks: every lookup fails with the tool's own message.
    let _locked = credentials::use_secret_tool(&locked_keyring(&temp));
    let log = events();

    let auth = prepare(GatewayAuth::Token, vec![], &log).expect("the daemon starts, unusable");

    assert!(
        auth.token_text().is_none(),
        "a read error generates no token and keeps none in memory"
    );
    assert_eq!(
        auth.dto_word(),
        GatewayAuthWord::Token,
        "the read still says `token`: the port is a token-mode port that lost its token"
    );
    assert_eq!(
        fs::read_to_string(&stored).expect("the keyring still holds the token"),
        token,
        "the stored token was NOT overwritten: a rotation is the failure R-M3-48 ends"
    );
    assert!(
        !auth.accepts(&format!("Bearer {token}")),
        "the port has nothing to compare against: not even the stored token answers it"
    );

    let error = errors_in(&log);
    assert_eq!(error.len(), 1, "one Error event, and not a Warn: {error:?}");
    for words in [
        "keyring",
        "gateway_token_unavailable",
        "gateway_auth",
        "off",
        "loopback",
    ] {
        assert!(
            error[0].contains(words),
            "the event names {words}: {}",
            error[0]
        );
    }
    assert!(
        !error[0].contains(&token),
        "the event prints no value: {}",
        error[0]
    );
    assert!(
        !carries_a_token_shaped_word(&log_text(&log)),
        "and no token-shaped word: {}",
        log_text(&log)
    );
}

/// R-M3-48: a store that fails after a genuine miss leaves **no token**: the generated value is
/// dropped, not kept in memory, and the port is the same unusable one. The reviewed promise
/// ("the run keeps it in memory, the port is guarded all the same") was the door with no key: the
/// value could not be learned by the operator, and every client was answered 401 forever.
#[test]
fn a_failed_store_leaves_no_token_and_one_error_event() {
    let temp = TempDir::new("gateway-token-store");
    let _keyring = credentials::use_secret_tool(&keyring_script(&temp, "store-fails"));
    let log = events();

    let auth = prepare(GatewayAuth::Token, vec![], &log).expect("the daemon starts, unusable");

    assert!(
        auth.token_text().is_none(),
        "a token nobody can store is kept nowhere"
    );
    assert_eq!(auth.dto_word(), GatewayAuthWord::Token);
    assert!(
        !temp.join("store-fails").join("db").exists(),
        "nothing was written to the keyring"
    );
    assert!(
        !auth.accepts("Bearer anything"),
        "the port accepts no bearer value at all"
    );

    let error = errors_in(&log);
    assert_eq!(error.len(), 1, "one Error event: {error:?}");
    assert!(
        error[0].contains("refused the store"),
        "the event says which door failed: {}",
        error[0]
    );
    for words in ["keyring", "gateway_token_unavailable", "gateway_auth"] {
        assert!(error[0].contains(words), "the event names {words}");
    }
    assert!(
        !carries_a_token_shaped_word(&log_text(&log)),
        "the log carries no token-shaped word: {}",
        log_text(&log)
    );
}

/// A keyring that is not there at all (`secret-tool` fails every call with a code that is not a
/// bare miss): the same rule as a read error — no token is drawn, and the port is unusable with
/// one `Error` event.
#[test]
fn a_keyring_that_fails_every_call_is_a_read_error() {
    let temp = TempDir::new("gateway-token-none");
    let _keyring = credentials::use_secret_tool(&keyring_script(&temp, "no-keyring"));
    let log = events();

    let auth = prepare(GatewayAuth::Token, vec![], &log).expect("the daemon starts, unusable");

    assert!(auth.token_text().is_none());
    assert_eq!(auth.dto_word(), GatewayAuthWord::Token);
    assert_eq!(errors_in(&log).len(), 1, "one Error event, once");
    assert!(!carries_a_token_shaped_word(&log_text(&log)));
}

/// `gateway_auth = off` asks the keyring for nothing: no token is read, generated, stored, or
/// kept. The publication rule for a non-loopback bind is `a_public_bind_without_a_token_is_not_published`
/// at the gateway, and the setting's words are `config::gateway_tests`.
#[test]
fn the_off_mode_creates_no_token_and_asks_the_keyring_nothing() {
    let temp = TempDir::new("gateway-token-off");
    let _keyring = credentials::use_secret_tool(&fake_keyring(&temp));
    let log = events();

    let auth = prepare(GatewayAuth::Off, vec![], &log).expect("off is a policy, not a failure");

    assert!(auth.token_text().is_none());
    assert!(!temp.join("ok").join("db").join(TOKEN_CREDENTIAL).exists());
    assert!(!log_text(&log).contains("gateway_token"));
    assert_eq!(auth.dto_word(), GatewayAuthWord::Off);
}
