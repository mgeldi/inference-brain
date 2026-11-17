//! Jobs side by side: the answers come back in the order the jobs were asked in, more than one
//! thread works when more than one is allowed, a count of one stays on the caller's thread, and a
//! helper that panics costs its jobs a second run, not the answer.

use super::side_by_side::{MAX_WORKERS, in_order, workers_for};
use crate::testkit::{PATIENCE, wait_until};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::{self, ThreadId};

/// The jobs of a test: the numbers below `count`, each its own job.
fn numbers(count: usize) -> Vec<usize> {
    (0..count).collect()
}

#[test]
fn the_answers_are_in_the_order_of_the_jobs_whichever_thread_ran_them() {
    let answers = in_order(&numbers(100), MAX_WORKERS, |index| index * index);
    assert_eq!(
        answers,
        (0..100).map(|index| index * index).collect::<Vec<_>>()
    );
}

#[test]
fn no_jobs_are_no_answers_and_no_thread() {
    let answers: Vec<usize> = in_order(&numbers(0), MAX_WORKERS, |index| *index);
    assert!(answers.is_empty());
}

#[test]
fn a_single_worker_runs_every_job_on_the_callers_thread() {
    let caller = thread::current().id();
    let threads = in_order(&numbers(10), 1, |_| thread::current().id());
    assert!(
        threads.iter().all(|thread| *thread == caller),
        "one worker is the caller"
    );
}

#[test]
fn two_threads_work_at_once_when_two_are_allowed() {
    // each of the two jobs waits until both are inside: one thread alone would wait out the
    // patience, so the test passes only when two threads run at the same moment
    let inside = AtomicUsize::new(0);
    let threads = in_order(&numbers(2), 2, |_| {
        inside.fetch_add(1, Ordering::SeqCst);
        wait_until("both jobs to be inside at once", PATIENCE, || {
            inside.load(Ordering::SeqCst) >= 2
        });
        thread::current().id()
    });
    assert_ne!(threads[0], threads[1], "the two jobs ran on two threads");
}

#[test]
fn a_helper_that_panics_costs_its_jobs_a_second_run_not_the_answer() {
    let caller: ThreadId = thread::current().id();
    // a job that fails on any thread but the caller's: what a helper's panic looks like, with no
    // panic on the caller's own thread
    let answers = in_order(&numbers(40), MAX_WORKERS, |index| {
        assert!(
            thread::current().id() == caller || index % 2 == 1,
            "a helper's job"
        );
        *index
    });
    assert_eq!(
        answers,
        (0..40).collect::<Vec<_>>(),
        "the answer is whole: every job a helper lost was run again here"
    );
}

#[test]
fn the_number_of_threads_follows_the_jobs_and_never_passes_the_cores_or_the_bound() {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    assert_eq!(workers_for(0), 1, "no jobs: the caller");
    assert_eq!(workers_for(1), 1, "one job runs where it stands");
    assert!(workers_for(2) <= 2, "never more threads than jobs");
    assert!(workers_for(1_000) <= MAX_WORKERS);
    assert!(workers_for(1_000) <= cores);
    assert!(workers_for(1_000) >= 1);
}
