//! The port pre-check of a launch (`ensure_loopback_port_available`) must not take a port that is
//! only briefly held for a conflict.
//!
//! The pre-check binds a listener and drops it. A process forked at that moment gets a copy of
//! the listening socket, which keeps the port busy until the copy is closed (at the latest when
//! the child execs). The launch checks the port twice, a hundred microseconds apart, and the
//! second check runs after the old model is stopped, so a copy made by the first check made the
//! second one fail and the switch silently started the fallback model instead of the requested
//! one (`stop_to_fallback_starts_default_after_switch` timed out waiting for the requested
//! model's launch). A child that is handed the listener as its standard input holds it exactly as
//! such a copy does, for as long as the child lives.

use super::super::start::ensure_loopback_port_available_within;
use super::*;
use std::os::fd::OwnedFd;
use std::process::Stdio;

/// A child that holds `listener` for `lifetime`, as a forked copy of it would. The listener
/// closes in this process when this returns.
fn hold_port_for(listener: TcpListener, lifetime: Duration) -> Child {
    Command::new("sleep")
        .arg(format!("{}", lifetime.as_secs_f64()))
        .stdin(Stdio::from(OwnedFd::from(listener)))
        .spawn()
        .expect("start the process that holds the port")
}

#[test]
fn a_port_held_for_a_moment_is_waited_for() {
    let port = unused_loopback_port();
    let holder = TcpListener::bind(("127.0.0.1", port)).unwrap();
    let releaser = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        drop(holder);
    });

    let result = ensure_loopback_port_available_within("dense-test", Port::from(port), PATIENCE);

    releaser.join().unwrap();
    assert!(result.is_ok(), "{result:?}");
}

#[test]
fn a_port_that_stays_held_is_refused_when_the_patience_runs_out() {
    let port = unused_loopback_port();
    let _holder = TcpListener::bind(("127.0.0.1", port)).unwrap();
    let patience = Duration::from_millis(150);

    let started = std::time::Instant::now();
    let error = ensure_loopback_port_available_within("dense-test", Port::from(port), patience)
        .unwrap_err()
        .to_string();

    assert!(started.elapsed() >= patience, "{:?}", started.elapsed());
    assert!(
        error.contains("refusing to start model=dense-test"),
        "{error}"
    );
    assert!(error.contains(&format!("127.0.0.1:{port}")), "{error}");
}

#[test]
fn a_port_a_child_still_holds_does_not_send_a_switch_to_the_fallback() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    let port = unused_loopback_port();
    supervisor
        .switch(
            LaunchRequest {
                model: FALLBACK_MODEL_KEY.to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(port)),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap();
    // The running model owns the port, so the first check is skipped and the second one, after
    // the stop, meets the child that has not let go yet.
    let mut holder = hold_port_for(
        TcpListener::bind(("127.0.0.1", port)).unwrap(),
        Duration::from_millis(400),
    );

    let outcome = supervisor
        .switch_outcome(
            LaunchRequest {
                model: "dense-test".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(port)),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap();

    holder.wait().unwrap();
    assert_eq!(outcome.active_model, "dense-test", "{outcome:?}");
    assert_eq!(outcome.fallback_cause, None);
    wait_for_file_contains(&temp.join("fake.log"), "dense.gguf");
    assert!(supervisor.recovery.record().is_none());
}
