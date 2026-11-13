//! `is_unix_socket_endpoint` on a real bound socket and on what is not one.
use super::endpoint::is_unix_socket_endpoint;
use crate::platform::ipc::UnixListener;
use crate::testkit::TempDir;
use std::fs;

#[test]
#[cfg_attr(
    windows,
    ignore = "Windows: wine 11 has no AF_UNIX sockets (error 10047); needs the native Windows run (M5)"
)]
fn a_bound_socket_is_an_endpoint() {
    let dir = TempDir::new("endpoint-socket");
    let socket = dir.join("control.sock");
    let _listener = UnixListener::bind(&socket).unwrap();
    let metadata = fs::symlink_metadata(&socket).unwrap();

    assert!(is_unix_socket_endpoint(&socket, &metadata).unwrap());
}

#[test]
fn a_regular_file_is_not_an_endpoint_and_is_not_opened() {
    let dir = TempDir::new("endpoint-file");
    dir.write("plain", b"x");
    let plain = dir.join("plain");
    let metadata = fs::symlink_metadata(&plain).unwrap();

    assert!(!is_unix_socket_endpoint(&plain, &metadata).unwrap());
}

#[test]
fn a_directory_is_not_an_endpoint() {
    let dir = TempDir::new("endpoint-directory");
    let metadata = fs::symlink_metadata(dir.path()).unwrap();

    assert!(!is_unix_socket_endpoint(dir.path(), &metadata).unwrap());
}

#[test]
#[cfg_attr(
    windows,
    ignore = "Windows: wine 11 has no AF_UNIX sockets (error 10047); needs the native Windows run (M5)"
)]
fn a_reparse_point_that_cannot_be_opened_is_an_error() {
    let dir = TempDir::new("endpoint-missing");
    let socket = dir.join("control.sock");
    let _listener = UnixListener::bind(&socket).unwrap();
    let metadata = fs::symlink_metadata(&socket).unwrap();
    fs::remove_file(&socket).unwrap();

    assert!(is_unix_socket_endpoint(&socket, &metadata).is_err());
}
