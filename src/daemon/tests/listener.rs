//! Binding and replacing the control socket.
use crate::daemon::error::BindError;
use crate::daemon::listener::prepare_daemon_listener;
use crate::daemon::lock::daemon_lock_path;
use crate::platform::ipc::UnixListener;
use crate::platform::ipc::UnixStream;
use crate::testkit::TempDir;
use std::fs;
use std::os::unix::fs::PermissionsExt;

#[test]
fn reachable_control_socket_is_preserved() {
    let temp = TempDir::new("daemon");
    let socket = temp.join("control.sock");
    let _owner = UnixListener::bind(&socket).unwrap();

    let error = prepare_daemon_listener(&socket).unwrap_err();

    assert!(
        matches!(&error, BindError::AlreadyRunning { socket: named } if *named == socket),
        "{error}"
    );
    assert!(socket.exists());
}

#[test]
fn stale_control_socket_is_replaced() {
    let temp = TempDir::new("daemon");
    let socket = temp.join("control.sock");
    drop(UnixListener::bind(&socket).unwrap());

    let (_lock, _listener) = prepare_daemon_listener(&socket).unwrap();

    assert!(UnixStream::connect(&socket).is_ok());
}

#[test]
fn new_runtime_socket_and_lock_are_private() {
    let temp = TempDir::new("daemon");
    let socket = temp.join("private/control.sock");
    let (_lock, _listener) = prepare_daemon_listener(&socket).unwrap();
    for (path, mode) in [
        (socket.parent().unwrap().to_path_buf(), 0o700),
        (socket.clone(), 0o600),
        (daemon_lock_path(&socket), 0o600),
    ] {
        assert_eq!(
            fs::metadata(path).unwrap().permissions().mode() & 0o777,
            mode
        );
    }
}

#[test]
fn runtime_preparation_preserves_unrelated_files_and_symlink_targets() {
    use std::os::unix::fs::symlink;
    let temp = TempDir::new("daemon");
    let socket = temp.join("control.sock");
    fs::write(&socket, "unrelated").unwrap();
    assert!(matches!(
        prepare_daemon_listener(&socket).unwrap_err(),
        BindError::NotOurSocket
    ));
    assert_eq!(fs::read_to_string(&socket).unwrap(), "unrelated");
    let linked_socket = temp.join("linked.sock");
    symlink(&socket, daemon_lock_path(&linked_socket)).unwrap();
    assert!(prepare_daemon_listener(&linked_socket).is_err());
    assert_eq!(fs::read_to_string(&socket).unwrap(), "unrelated");
    let directory_link = temp.join("linked-directory");
    symlink(temp.path(), &directory_link).unwrap();
    assert!(prepare_daemon_listener(&directory_link.join("another.sock")).is_err());
    assert!(!temp.join("another.sock").exists());
}
