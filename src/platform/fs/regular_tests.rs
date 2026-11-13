//! `open_regular_within`: only a regular file of a size the caller can read, and never a wait.
use super::*;
use crate::testkit::TempDir;
#[cfg(unix)]
use crate::testkit::finishes;
use std::io::Read;

#[test]
fn a_regular_file_up_to_the_limit_opens_and_reads_as_it_always_did() {
    let temp = TempDir::new("regular-opens");
    let path = temp.write("program", b"0123456789");

    let mut text = String::new();
    open_regular_within(&path, 10)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();

    assert_eq!(text, "0123456789");
}

#[test]
fn a_file_past_the_limit_is_too_large_and_a_missing_one_is_not_found() {
    let temp = TempDir::new("regular-limit");
    let path = temp.write("program", b"0123456789");

    assert_eq!(
        open_regular_within(&path, 9).unwrap_err().kind(),
        io::ErrorKind::FileTooLarge
    );
    assert_eq!(
        open_regular_within(&temp.join("absent"), 10)
            .unwrap_err()
            .kind(),
        io::ErrorKind::NotFound
    );
}

#[test]
fn a_directory_is_not_a_file() {
    let temp = TempDir::new("regular-directory");

    assert_eq!(
        open_regular_within(temp.path(), u64::MAX)
            .unwrap_err()
            .kind(),
        io::ErrorKind::InvalidInput
    );
}

#[cfg(unix)]
#[test]
fn a_link_to_a_regular_file_is_followed_and_a_link_to_nothing_is_not_found() {
    let temp = TempDir::new("regular-links");
    let target = temp.write("libengine.so.1", b"library");
    std::os::unix::fs::symlink(&target, temp.join("libengine.so")).unwrap();
    std::os::unix::fs::symlink(temp.join("gone"), temp.join("dangling")).unwrap();

    assert!(open_regular_within(&temp.join("libengine.so"), 7).is_ok());
    assert_eq!(
        open_regular_within(&temp.join("dangling"), 7)
            .unwrap_err()
            .kind(),
        io::ErrorKind::NotFound
    );
}

#[cfg(unix)]
#[test]
fn a_fifo_is_refused_at_once_instead_of_waiting_for_a_writer() {
    let temp = TempDir::new("regular-fifo");
    let fifo = temp.join("pipe");
    crate::testkit::make_fifo(&fifo);

    // An open for reading waits for a writer; this one has none, now or ever.
    let kind = finishes("the open of a FIFO", move || {
        open_regular_within(&fifo, u64::MAX).unwrap_err().kind()
    });

    assert_eq!(kind, io::ErrorKind::InvalidInput);
}

#[cfg(unix)]
#[test]
fn a_device_is_refused_whether_named_or_reached_through_a_link() {
    let temp = TempDir::new("regular-device");
    std::os::unix::fs::symlink("/dev/zero", temp.join("model")).unwrap();

    for path in [temp.join("model"), "/dev/zero".into()] {
        // Read to its end, this would never finish.
        let kind = finishes("the open of a device", move || {
            open_regular_within(&path, u64::MAX).unwrap_err().kind()
        });
        assert_eq!(kind, io::ErrorKind::InvalidInput);
    }
}

/// The sleep capture syncs an engine's export it opened for reading: `flush_regular` syncs it
/// and leaves its bytes as they are, and creates nothing for a path that is not there.
#[test]
fn a_flush_syncs_an_existing_file_unchanged_and_creates_nothing() {
    let temp = TempDir::new("regular-flush");
    let path = temp.write("inference-1-2-0.conversation", b"slot state");
    let _reader = read_regular(&path).unwrap();

    flush_regular(&path).unwrap();

    assert_eq!(std::fs::read(&path).unwrap(), b"slot state");
    let absent = temp.join("inference-1-2-0.conversation.ckpt");
    assert_eq!(
        flush_regular(&absent).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
    assert!(!absent.exists());
    assert!(flush_regular(temp.path()).is_err());
}

/// Why the flush opens its own handle: Windows refuses to flush a handle opened for reading,
/// with the "access denied" (os error 5) that blocked every sleep capture there.
#[cfg(windows)]
#[test]
fn windows_refuses_to_flush_a_handle_opened_for_reading() {
    let temp = TempDir::new("regular-flush-read");
    let path = temp.write("state", b"slot state");

    let error = read_regular(&path).unwrap().sync_all().unwrap_err();

    assert_eq!(error.raw_os_error(), Some(5));
}
