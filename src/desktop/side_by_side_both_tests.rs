//! Two different jobs side by side (`side_by_side::both`): each answers, the first on a thread of
//! its own when one can be had, and a first job that a helper lost is run again on the caller's
//! thread, so the answer is whole.

use super::side_by_side::both;
use crate::testkit::{PATIENCE, wait_until};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

#[test]
fn both_answer_and_each_answer_is_its_jobs() {
    let (first, second) = both(|| "first".to_owned(), || 7_usize);
    assert_eq!((first.as_str(), second), ("first", 7));
}

#[test]
fn the_two_jobs_work_at_the_same_moment() {
    // each job waits until the other is inside: one thread alone would wait out the patience
    let inside = AtomicUsize::new(0);
    let enter = || {
        inside.fetch_add(1, Ordering::SeqCst);
        wait_until("both jobs to be inside at once", PATIENCE, || {
            inside.load(Ordering::SeqCst) >= 2
        });
        thread::current().id()
    };
    let (first, second) = both(enter, enter);
    assert_ne!(first, second, "the first job ran on a thread of its own");
}

#[test]
fn a_first_job_that_a_helper_lost_is_run_again_on_the_callers_thread() {
    let caller = thread::current().id();
    // a job that fails on any thread but the caller's: what a helper's panic looks like, with no
    // panic on the caller's own thread
    let (first, second) = both(
        || {
            assert!(thread::current().id() == caller, "a helper's job");
            "first"
        },
        || "second",
    );
    assert_eq!((first, second), ("first", "second"));
}

#[test]
fn the_jobs_borrow_what_the_caller_holds() {
    let text = "a text that is not copied".to_owned();
    let (length, upper) = both(|| text.len(), || text.to_uppercase());
    assert_eq!(length, text.len());
    assert_eq!(upper, text.to_uppercase());
}
