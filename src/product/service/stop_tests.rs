//! The slot of the owned supervisor while a stop is under way: a stop that dies half way frees
//! it, and a wait for a stop that never ends gives up.
use super::tests::{adopt_stubborn_supervisor, is_running, pid_from, service_with_stop_deadline};
use super::*;
use crate::testkit::{PATIENCE, TempDir, wait_until};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

const UNFINISHED: &str = "another stop of the owned supervisor did not finish";

fn slot_is_empty(service: &ProductService) -> bool {
    service.slot_is(|slot| matches!(slot, OwnedSupervisor::None))
}

/// A service whose slot says `Stopping` with nobody stopping anything, and that gives a stop
/// `deadline` plus `margin` before it stops waiting for it.
fn service_with_stuck_stop(tmp: &TempDir, deadline: Duration, margin: Duration) -> ProductService {
    let service = service_with_stop_deadline(tmp, deadline).with_stop_margin(margin);
    *service.inner.supervisor.lock_recover() = OwnedSupervisor::Stopping;
    service
}

#[test]
fn a_panicking_stop_frees_the_slot() {
    let tmp = TempDir::new("product-stop-panic");
    let service = service_with_stop_deadline(&tmp, Duration::from_secs(2));
    let marker = tmp.join("sleeper.pid");
    let supervisor = adopt_stubborn_supervisor(&service, &marker);
    let sleeper = pid_from(&marker);

    let outcome = catch_unwind(AssertUnwindSafe(|| {
        let _stop = service.take_for_stop().unwrap().unwrap();
        assert!(service.slot_is(|slot| matches!(slot, OwnedSupervisor::Stopping)));
        // An unwind without the panic hook's message on the test output.
        resume_unwind(Box::new("the stop path failed"));
    }));

    assert!(outcome.is_err());
    assert!(slot_is_empty(&service), "the slot stayed `Stopping`");
    assert!(!service.owns_supervisor());
    assert!(
        !is_running(supervisor),
        "the supervisor outlived its handle"
    );
    wait_until(
        "the supervisor's child to die with its group",
        PATIENCE,
        || !is_running(sleeper),
    );
    // Later stops and starts do not wait for the stop that died.
    service.shutdown_owned().unwrap();
    service.wait_for_stop_in_progress().unwrap();
}

#[test]
fn a_stop_that_keeps_the_supervisor_leaves_it_in_the_slot() {
    let tmp = TempDir::new("product-stop-keep");
    let service = service_with_stop_deadline(&tmp, Duration::from_millis(300));
    let supervisor = adopt_stubborn_supervisor(&service, &tmp.join("sleeper.pid"));

    let stop = service.take_for_stop().unwrap().unwrap();
    let error = stop
        .keep_owned(ProductError::Validator(Cause::message("could not tell")))
        .unwrap_err()
        .to_string();

    assert_eq!(error, "could not tell");
    assert!(service.slot_is(|slot| matches!(slot, OwnedSupervisor::Running(_))));
    assert!(is_running(supervisor), "a kept supervisor is not touched");
    // It is still ours to stop.
    service.shutdown_owned().unwrap_err().to_string();
    assert!(!is_running(supervisor));
}

#[test]
fn waiting_for_a_stuck_stop_gives_up() {
    let tmp = TempDir::new("product-stop-stuck");
    let service =
        service_with_stuck_stop(&tmp, Duration::from_millis(150), Duration::from_millis(150));

    let started = Instant::now();
    let error = service.wait_for_stop_in_progress().unwrap_err().to_string();

    assert_eq!(error, UNFINISHED);
    assert!(
        started.elapsed() >= Duration::from_millis(300),
        "gave up before the deadline and its margin: {:?}",
        started.elapsed()
    );
    assert!(started.elapsed() < Duration::from_secs(2));
    // The same rule bounds a stop that has to wait for the other one.
    assert_eq!(
        service.shutdown_owned().unwrap_err().to_string(),
        UNFINISHED
    );
}

#[test]
fn starting_while_a_stop_is_stuck_gives_up_and_frees_the_operation_lock() {
    let tmp = TempDir::new("product-stop-start");
    let service =
        service_with_stuck_stop(&tmp, Duration::from_millis(100), Duration::from_millis(100));
    let job = service.inner.jobs.create("start", tmp.join("job.log"));

    let error = service.start_supervisor(&job).unwrap_err().to_string();

    assert_eq!(error, UNFINISHED);
    assert!(
        service.inner.operation_lock.try_lock_recover().is_some(),
        "the failed start kept the operation lock"
    );
}

#[test]
fn waiting_for_a_stop_ends_when_the_stop_does() {
    let tmp = TempDir::new("product-stop-ends");
    let service = service_with_stuck_stop(&tmp, Duration::from_secs(1), Duration::from_secs(1));
    let stopper = {
        let service = service.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            *service.inner.supervisor.lock_recover() = OwnedSupervisor::None;
        })
    };

    let started = Instant::now();
    service.wait_for_stop_in_progress().unwrap();

    assert!(started.elapsed() < Duration::from_secs(1));
    stopper.join().unwrap();
}
