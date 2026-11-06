//! The `409` of a memory preflight block names itself: the reply carries `error_code:
//! "preflight_blocked"` beside the words, so a client branches on the code and not on a
//! sentence it copied, and the typed `preflight_facts` object beside the code, so that a client
//! that draws the situation needs no figures out of the words. Every other refusal keeps the body
//! it always had.

use super::outcome;
use crate::control_error::{Cause, ControlError};
use crate::protocol::error::{ErrorBody, PREFLIGHT_BLOCKED};
use crate::protocol::preflight::PreflightFacts;
use crate::supervisor::SupervisorError;

/// The sentence the daemon has always written for this block, byte for byte.
const SENTENCE: &str = "model alpha cannot fit: its weights alone are 100000 MiB and the machine \
                        has 92000 MiB of VRAM and RAM together; send \"override\": true \
                        (ib switch --override) to start it anyway";

fn facts() -> PreflightFacts {
    PreflightFacts {
        model: "alpha".to_owned(),
        estimate_mib: None,
        available_mib: Some(30_000),
        weights_mib: Some(100_000),
        vram_total_mib: Some(32_000),
        ram_total_mib: Some(60_000),
        engine_holds_mib: Some(4_000),
    }
}

fn blocked() -> ControlError {
    SupervisorError::PreflightBlocked {
        model: "alpha".into(),
        weights_mib: 100_000,
        machine_mib: 92_000,
        facts: Box::new(facts()),
    }
    .into()
}

#[test]
fn the_code_is_the_documented_word() {
    // `docs/control-api.md` and every client spell it this way; a rename is a wire change.
    assert_eq!(PREFLIGHT_BLOCKED, "preflight_blocked");
}

#[test]
fn the_sentence_is_byte_equal_to_before() {
    // The words are what a person reads and what an older client parses: the numbers ride beside
    // them and change nothing of them, in the error of the reply and in the event log.
    let (status, body) = outcome(Err(blocked()));

    assert_eq!(status, 409);
    assert_eq!(ErrorBody::parse(&body).expect("error JSON").error, SENTENCE);
    assert_eq!(blocked().to_string(), SENTENCE);
    assert_eq!(
        facts().machine_mib(),
        Some(92_000),
        "the object's totals are the machine the words name"
    );
}

#[test]
fn a_preflight_block_is_a_409_with_its_code_and_the_words_it_always_had() {
    let (status, body) = outcome(Err(blocked()));

    assert_eq!(status, 409);
    assert_eq!(
        body,
        r#"{"ok":false,"error":"model alpha cannot fit: its weights alone are 100000 MiB and the machine has 92000 MiB of VRAM and RAM together; send \"override\": true (ib switch --override) to start it anyway","error_code":"preflight_blocked","preflight_facts":{"model":"alpha","available_mib":30000,"weights_mib":100000,"vram_total_mib":32000,"ram_total_mib":60000,"engine_holds_mib":4000}}"#
    );
    // The client's own parser reads the code and the numbers from it.
    let parsed = ErrorBody::parse(&body).expect("error JSON");
    assert_eq!(parsed.error_code.as_deref(), Some(PREFLIGHT_BLOCKED));
    assert_eq!(parsed.preflight_facts, Some(facts()));
}

#[test]
fn every_other_refusal_keeps_its_plain_body() {
    let lent = || {
        ControlError::from(SupervisorError::GpuLent {
            holder: "a game".into(),
        })
    };
    let cases = [
        (
            lent(),
            409,
            r#"{"ok":false,"error":"GPU is lent to a game"}"#,
        ),
        (
            ControlError::lifecycle_conflict(Cause::message("transition already running")),
            409,
            r#"{"ok":false,"error":"transition already running"}"#,
        ),
        (
            ControlError::launch(Cause::message("spawn failed")),
            502,
            r#"{"ok":false,"error":"spawn failed"}"#,
        ),
        (
            ControlError::ShuttingDown,
            503,
            r#"{"ok":false,"error":"daemon is shutting down"}"#,
        ),
    ];
    for (error, status, body) in cases {
        let words = error.to_string();
        assert_eq!(outcome(Err(error)), (status, body.to_string()), "{words}");
    }
}

#[test]
fn a_sentence_that_only_reads_like_the_block_gets_no_code() {
    // The code follows the typed error behind the category, never the wording.
    let lookalike = ControlError::lifecycle_conflict(Cause::message(
        "model alpha cannot fit: its weights alone are 1 MiB; send \"override\": true",
    ));

    let (status, body) = outcome(Err(lookalike));

    assert_eq!(status, 409);
    assert_eq!(
        ErrorBody::parse(&body).expect("error JSON").error_code,
        None
    );
}
