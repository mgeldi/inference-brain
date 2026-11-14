//! An API question to the hub that fails to reach it is asked again (`asked_again`): a model
//! folder's download asks for the repository's listing once per file, and one failed TLS handshake
//! ended a whole setup. Pure: no hub, no socket, so it runs on every target.

use super::*;
use std::cell::Cell;

fn unreachable() -> HfError {
    HfError::Unreachable {
        host: "huggingface.co".to_owned(),
        detail: "the TLS handshake failed".to_owned(),
    }
}

#[test]
fn a_question_that_failed_to_reach_the_hub_is_asked_again_until_it_is_answered() {
    let asked = Cell::new(0);
    let answer = asked_again(
        4,
        Duration::ZERO,
        || false,
        || {
            asked.set(asked.get() + 1);
            if asked.get() < 3 {
                Err(unreachable())
            } else {
                Ok(7)
            }
        },
    );
    assert_eq!(answer.ok(), Some(7));
    assert_eq!(asked.get(), 3);
}

#[test]
fn it_gives_up_after_the_attempts_and_says_the_last_failure() {
    let asked = Cell::new(0);
    let answer: Result<(), _> = asked_again(
        4,
        Duration::ZERO,
        || false,
        || {
            asked.set(asked.get() + 1);
            Err(unreachable())
        },
    );
    assert_eq!(asked.get(), 4);
    assert_eq!(
        answer.err().map(|error| error.to_string()).as_deref(),
        Some("cannot reach `huggingface.co`: the TLS handshake failed")
    );
}

#[test]
fn a_refusal_of_the_hub_and_a_cancelled_job_are_not_asked_again() {
    let asked = Cell::new(0);
    let refused: Result<(), _> = asked_again(
        4,
        Duration::ZERO,
        || false,
        || {
            asked.set(asked.get() + 1);
            Err(HfError::Status {
                status: 404,
                target: "huggingface.co/api/models/x/y".to_owned(),
                words: "Repository not found".to_owned(),
            })
        },
    );
    assert!(refused.is_err());
    assert_eq!(asked.get(), 1, "the hub's own answer is the answer");

    let asked = Cell::new(0);
    let cancelled: Result<(), _> = asked_again(
        4,
        Duration::ZERO,
        || true,
        || {
            asked.set(asked.get() + 1);
            Err(unreachable())
        },
    );
    assert!(cancelled.is_err());
    assert_eq!(asked.get(), 1, "a cancelled job asks nothing more");
}
