//! The note of a declined staged capture: one per engine build per run, and the words it says.

use super::{SYNCHRONOUS_SAVE_WORDS, WritebackNotes};

#[test]
fn an_engine_build_is_told_once_and_a_second_build_on_the_same_run_is_told_too() {
    let notes = WritebackNotes::default();

    assert!(
        notes.tell("/runtimes/strata-a/bin/strata-server"),
        "the first start of a build tells"
    );
    assert!(
        !notes.tell("/runtimes/strata-a/bin/strata-server"),
        "a restart of that build says nothing"
    );
    assert!(
        notes.tell("/runtimes/strata-b/bin/strata-server"),
        "another build is told on its own"
    );
    assert!(
        !notes.tell("/runtimes/strata-a/bin/strata-server"),
        "and the first stays told"
    );
}

#[test]
fn the_note_says_what_the_build_does_instead_of_what_it_cannot() {
    // The words of the task: a note about a build, not a warning about the person's setup.
    let words = SYNCHRONOUS_SAVE_WORDS;
    assert_eq!(
        words,
        "This Strata build saves the conversation memory synchronously (the faster way is not qualified for it)."
    );
    assert!(!words.contains(';'), "one sentence, no joined clauses");
}
