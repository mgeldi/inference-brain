//! The worker: jobs run in order on one thread that is not the caller's, a job handed over after
//! `stop` does not run, and the thread ends with its owner.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::Duration;

use crate::worker::Worker;

/// A ceiling for one wait, not a delay (style rule 15).
const PATIENCE: Duration = Duration::from_secs(30);

#[test]
fn a_slow_job_does_not_hold_back_the_caller_and_jobs_keep_their_order() {
    let worker = Worker::start("test-worker").expect("the thread starts");
    let (release, held) = channel::<()>();
    let (done, finished) = channel::<&'static str>();
    let slow = done.clone();

    // `held` is not released yet: a caller that had to wait for the first job would never get here
    assert!(worker.submit(move || {
        let _ = held.recv_timeout(PATIENCE);
        let _ = slow.send("slow");
    }));
    assert!(worker.submit(move || {
        let _ = done.send("fast");
    }));
    assert!(
        finished.try_recv().is_err(),
        "nothing ran on the caller's thread, and the blocked job has not finished"
    );

    let _ = release.send(());
    let order: Vec<&str> = (0..2)
        .map(|_| finished.recv_timeout(PATIENCE).expect("a job ran"))
        .collect();
    assert_eq!(
        order,
        ["slow", "fast"],
        "jobs run in the order they were handed over"
    );
}

#[test]
fn a_job_runs_on_a_thread_of_its_own() {
    let worker = Worker::start("test-worker").expect("the thread starts");
    let (seen, ran_on) = channel();

    assert!(worker.submit(move || {
        let _ = seen.send(thread::current().id());
    }));

    let id = ran_on.recv_timeout(PATIENCE).expect("the job ran");
    assert_ne!(id, thread::current().id());
}

#[test]
fn dropping_the_worker_waits_for_the_job_it_runs() {
    let worker = Worker::start("test-worker").expect("the thread starts");
    let ended = Arc::new(AtomicBool::new(false));
    let started = Arc::new(OnceLock::<()>::new());
    let (release, held) = channel::<()>();
    let (flag, begun) = (Arc::clone(&ended), Arc::clone(&started));
    let (hello, said) = channel::<()>();
    assert!(worker.submit(move || {
        let _ = begun.set(());
        let _ = hello.send(());
        let _ = held.recv_timeout(PATIENCE);
        flag.store(true, Ordering::SeqCst);
    }));
    said.recv_timeout(PATIENCE).expect("the job started");

    thread::scope(|scope| {
        let dropping = scope.spawn(move || drop(worker));
        let _ = release.send(());
        dropping.join().expect("the drop ended");
    });

    assert!(started.get().is_some());
    assert!(
        ended.load(Ordering::SeqCst),
        "the owner waited for the job that was running"
    );
}

#[test]
fn a_job_handed_over_after_stop_is_not_run() {
    let worker = Worker::start("test-worker").expect("the thread starts");
    let (done, finished) = channel::<()>();

    worker.stop();
    let _ = worker.submit(move || {
        let _ = done.send(());
    });
    drop(worker); // waits for the thread: after this, a job that was going to run has run

    assert!(
        finished.try_recv().is_err(),
        "a stopped worker runs nothing more"
    );
}

#[test]
fn a_ticker_calls_its_function_until_it_is_stopped() {
    let (ticks, counted) = channel::<()>();
    let ticker = crate::worker::Ticker::start("test-ticker", Duration::from_millis(5), move || {
        ticks.send(()).is_ok()
    })
    .expect("the thread starts");

    for _ in 0..3 {
        counted.recv_timeout(PATIENCE).expect("a tick");
    }
    ticker.stop();
    drop(ticker); // waits for the thread: after this, no tick is still to come

    let _already_sent = counted.try_iter().count();
    assert!(
        counted.recv_timeout(PATIENCE).is_err(),
        "the sender is gone: the thread ended and no tick is still to come"
    );
}

#[test]
fn a_ticker_ends_by_itself_when_its_function_says_stop() {
    let (done, finished) = channel::<()>();
    let _ticker =
        crate::worker::Ticker::start("test-ticker", Duration::from_millis(5), move || {
            let _ = done.send(());
            false
        })
        .expect("the thread starts");

    finished.recv_timeout(PATIENCE).expect("one tick");
    assert!(
        finished.recv_timeout(PATIENCE).is_err(),
        "the thread ended after the tick that said stop (its sender is gone)"
    );
}
