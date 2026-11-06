//! A daemon that cannot start: what the core tells the window about it. The daemon here is a bash
//! script that writes to standard error and exits, or never needs to run at all; nothing launches
//! a real daemon, and every directory of the run is the test's own (`Harness`).

use super::DesktopError;
use super::daemon_fixture_tests::{Harness, RecordingSink};
use crate::app::error::AppError;
use crate::platform::ipc::SocketPathError;
use crate::testkit::backend::write_fake_server;
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::ExitStatus;

fn exit_status(code: i32) -> ExitStatus {
    ExitStatus::from_raw(code << 8)
}

#[test]
fn an_exit_during_start_keeps_its_reason_and_names_the_file_with_the_rest() {
    let error = DesktopError::daemon_start(AppError::DaemonExitedDuringStart {
        status: exit_status(1),
        reason: Some("bind /run/ib/control.sock: path must be shorter than SUN_LEN".into()),
        log: Some(PathBuf::from("/logs/daemon-start.log")),
    });

    let DesktopError::DaemonExitedDuringStart {
        status,
        reason,
        log,
    } = &error
    else {
        panic!("expected the exit of the daemon, got {error:?}");
    };
    assert_eq!(status, "exit status: 1");
    assert_eq!(
        reason.as_deref(),
        Some("bind /run/ib/control.sock: path must be shorter than SUN_LEN")
    );
    assert_eq!(
        log.as_deref(),
        Some(PathBuf::from("/logs/daemon-start.log").as_path())
    );
    assert_eq!(
        error.to_string(),
        "the daemon exited during start (exit status: 1): bind /run/ib/control.sock: path must be shorter than SUN_LEN. Its standard error is kept in /logs/daemon-start.log"
    );
    assert_eq!(error.log_dir(), Some(PathBuf::from("/logs").as_path()));
}

#[test]
fn an_exit_that_said_nothing_is_still_an_exit_of_its_own() {
    let error = DesktopError::daemon_start(AppError::DaemonExitedDuringStart {
        status: exit_status(3),
        reason: None,
        log: None,
    });

    assert_eq!(
        error.to_string(),
        "the daemon exited during start (exit status: 3)"
    );
    assert_eq!(
        error.log_dir(),
        None,
        "no file, no folder to open the shell log in"
    );
}

#[test]
fn a_socket_path_that_is_too_long_and_any_other_failure_are_told_apart() {
    let long = DesktopError::daemon_start(AppError::SocketPath(SocketPathError::TooLong {
        path: PathBuf::from("/run/ib/control.sock"),
        bytes: 140,
        limit: 107,
    }));
    assert!(
        matches!(
            long,
            DesktopError::SocketPathTooLong {
                bytes: 140,
                limit: 107,
                ..
            }
        ),
        "{long:?}"
    );
    assert_eq!(
        long.to_string(),
        "the control socket path /run/ib/control.sock is 140 bytes long, and a socket path can have at most 107 bytes on this platform: set a shorter `socket` in app.toml or INFERENCE_BRAIN_SOCKET"
    );

    let other = DesktopError::daemon_start(AppError::DaemonExited {
        status: None,
        reason: None,
    });
    assert!(matches!(other, DesktopError::Daemon { .. }), "{other:?}");
    assert_eq!(
        other.to_string(),
        "the daemon: the Inference Brain daemon exited unexpectedly"
    );
}

#[test]
fn a_core_whose_daemon_dies_while_it_starts_fails_with_the_reason_and_the_file() {
    let harness = Harness::new("daemon-dies");
    let script = harness.dir.join("dying-daemon.sh");
    write_fake_server(
        &script,
        "#!/usr/bin/env bash\necho 'opening the catalog' >&2\n\
         echo 'error: the catalog has no default model' >&2\nexit 1\n",
    );

    let sink = RecordingSink::shared();
    let error = harness
        .start(harness.spawning(script), &sink)
        .expect_err("a start whose daemon dies fails");

    let DesktopError::DaemonExitedDuringStart { reason, log, .. } = &error else {
        panic!("expected the exit of the daemon, got {error:?}");
    };
    assert_eq!(reason.as_deref(), Some("the catalog has no default model"));
    let kept = harness.dir.join("logs/daemon-start.log");
    assert_eq!(log.as_deref(), Some(kept.as_path()));
    assert_eq!(
        std::fs::read_to_string(&kept).unwrap(),
        "opening the catalog\nerror: the catalog has no default model\n"
    );
    assert_eq!(error.log_dir(), Some(harness.dir.join("logs").as_path()));
}

#[test]
fn a_core_whose_socket_path_is_too_long_starts_no_daemon() {
    let harness = Harness::new("socket-too-long");
    let long = harness.dir.join("s".repeat(150)).join("control.sock");
    let text = std::fs::read_to_string(&harness.app_config).unwrap();
    let short = harness.socket.display().to_string();
    std::fs::write(
        &harness.app_config,
        text.replace(&short, &long.display().to_string()),
    )
    .unwrap();

    let sink = RecordingSink::shared();
    let error = harness
        .start(harness.options(), &sink)
        .expect_err("a start on a path that cannot be bound fails");

    let DesktopError::SocketPathTooLong { path, bytes, limit } = &error else {
        panic!("expected the refusal of the path, got {error:?}");
    };
    assert_eq!(path, &long);
    assert_eq!(*bytes, long.as_os_str().len());
    assert!(bytes > limit, "{bytes} <= {limit}");
    assert!(
        !harness.daemon_spawned(),
        "a daemon was started for a path it cannot bind"
    );
}
