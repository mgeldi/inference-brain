//! The daemon lock.
use crate::daemon::error::LockError;
use crate::daemon::lock::acquire_daemon_lock;
use crate::testkit::{PATIENCE, TempDir, wait_for_describing};

#[test]
fn second_daemon_lock_is_rejected_until_owner_releases_it() {
    let temp = TempDir::new("daemon");
    let socket = temp.join("control.sock");
    let first = acquire_daemon_lock(&socket).unwrap();

    let error = acquire_daemon_lock(&socket).unwrap_err();
    assert!(
        matches!(&error, LockError::Held { socket: named } if *named == socket),
        "{error}"
    );

    drop(first);
    // A process another test forks (fork, then exec) holds a copy of the lock's open file
    // description until it execs, so the lock can outlive `drop(first)` by a moment on a busy
    // machine. A lock that is never released still fails: the wait runs out.
    let _second = wait_for_describing(
        "the lock to be free after its owner dropped it",
        PATIENCE,
        || acquire_daemon_lock(&socket).map_err(|error| error.to_string()),
    );
}
