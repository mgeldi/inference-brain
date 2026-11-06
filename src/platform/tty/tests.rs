//! The terminal descriptor calls, on pipes, sockets and a pseudo-terminal. No test reads the
//! real standard input or touches the mode of the terminal the tests run in.
use super::*;
use crate::platform::ipc::UnixStream;
use crate::testkit::raw_pty;
use std::io::{Read, Write};
use std::os::fd::AsFd;
use std::time::Duration;

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(2)
}

// ---- wait -------------------------------------------------------------------------------------

#[test]
fn wait_is_ready_for_a_pipe_with_data_and_times_out_for_an_empty_one() {
    let (reader, mut writer) = std::io::pipe().unwrap();
    let fd = reader.as_fd();

    assert_eq!(wait(fd, Interest::Readable, Instant::now()), Wait::TimedOut);
    writer.write_all(b"x").unwrap();
    assert_eq!(wait(fd, Interest::Readable, soon()), Wait::Ready);
}

#[test]
fn wait_for_a_time_that_has_passed_asks_once_and_does_not_wait() {
    let (reader, _writer) = std::io::pipe().unwrap();
    let started = Instant::now();

    let outcome = wait(&reader, Interest::Readable, started);

    assert_eq!(outcome, Wait::TimedOut);
    assert!(started.elapsed() < Duration::from_secs(1));
}

#[test]
fn wait_gives_the_whole_time_to_a_descriptor_that_stays_quiet() {
    let (reader, _writer) = std::io::pipe().unwrap();
    let started = Instant::now();

    let outcome = wait(
        &reader,
        Interest::Readable,
        started + Duration::from_millis(60),
    );

    assert_eq!(outcome, Wait::TimedOut);
    assert!(started.elapsed() >= Duration::from_millis(60));
}

#[test]
fn wait_is_ready_to_read_when_the_other_side_hung_up() {
    let (reader, writer) = std::io::pipe().unwrap();
    drop(writer);

    assert_eq!(wait(&reader, Interest::Readable, soon()), Wait::Ready);
}

#[test]
fn wait_is_ready_to_write_into_a_pipe_with_room() {
    let (_reader, writer) = std::io::pipe().unwrap();

    assert_eq!(wait(&writer, Interest::Writable, soon()), Wait::Ready);
}

// ---- how a poll ended -------------------------------------------------------------------------

/// A signal that arrives while `poll` sleeps cannot be raised from a test without touching the
/// handlers of the whole test process, so the classifier is the unit: `poll` returns `-1` and
/// `errno` says `EINTR`.
#[test]
fn a_poll_cut_short_by_a_signal_is_interrupted_and_any_other_failure_is_not() {
    assert_eq!(
        classify_poll(-1, 0, io::ErrorKind::Interrupted),
        Wait::Interrupted
    );
    for error in [
        io::ErrorKind::InvalidInput,
        io::ErrorKind::OutOfMemory,
        io::ErrorKind::PermissionDenied,
    ] {
        assert_eq!(classify_poll(-1, 0, error), Wait::Failed, "{error:?}");
    }
}

#[test]
fn a_poll_that_reports_nothing_is_a_timeout_whatever_errno_still_says() {
    assert_eq!(
        classify_poll(0, 0, io::ErrorKind::Interrupted),
        Wait::TimedOut
    );
}

#[test]
fn a_poll_that_reports_the_descriptor_is_ready_unless_the_descriptor_is_not_open() {
    for events in [libc::POLLIN, libc::POLLOUT, libc::POLLHUP, libc::POLLERR] {
        assert_eq!(
            classify_poll(1, events, io::ErrorKind::Interrupted),
            Wait::Ready,
            "events {events:#x}"
        );
    }
    // A descriptor that is not open is a failure even when other events are set with it.
    assert_eq!(
        classify_poll(1, libc::POLLNVAL, io::ErrorKind::Other),
        Wait::Failed
    );
    assert_eq!(
        classify_poll(1, libc::POLLIN | libc::POLLNVAL, io::ErrorKind::Other),
        Wait::Failed
    );
}

// ---- read_some and write_some ------------------------------------------------------------------

#[test]
fn read_some_returns_what_is_there_and_zero_at_the_end() {
    let (mut reader, mut writer) = std::io::pipe().unwrap();
    writer.write_all(b"hello").unwrap();
    let mut buffer = [0u8; 3];

    assert_eq!(read_some(&reader, &mut buffer).unwrap(), 3);
    assert_eq!(&buffer, b"hel");
    let mut rest = Vec::new();
    drop(writer);
    reader.read_to_end(&mut rest).unwrap();
    assert_eq!(rest, b"lo");
    assert_eq!(read_some(&reader, &mut buffer).unwrap(), 0);
}

#[test]
fn read_some_with_no_room_reads_nothing() {
    let (reader, mut writer) = std::io::pipe().unwrap();
    writer.write_all(b"kept").unwrap();

    assert_eq!(read_some(&reader, &mut []).unwrap(), 0);
    let mut buffer = [0u8; 4];
    assert_eq!(read_some(&reader, &mut buffer).unwrap(), 4);
    assert_eq!(&buffer, b"kept");
}

#[test]
fn read_some_refuses_a_descriptor_open_only_for_writing() {
    let (_reader, writer) = std::io::pipe().unwrap();
    let mut buffer = [0u8; 1];

    let error = read_some(&writer, &mut buffer).unwrap_err();

    assert_eq!(error.raw_os_error(), Some(libc::EBADF));
}

#[test]
fn write_some_takes_bytes_that_the_peer_then_reads() {
    let (ours, mut theirs) = UnixStream::pair().unwrap();

    assert_eq!(write_some(&ours, b"ping").unwrap(), 4);

    let mut received = [0u8; 4];
    theirs.read_exact(&mut received).unwrap();
    assert_eq!(&received, b"ping");
}

#[test]
fn write_some_refuses_a_descriptor_open_only_for_reading() {
    let (reader, _writer) = std::io::pipe().unwrap();

    let error = write_some(&reader, b"x").unwrap_err();

    assert_eq!(error.raw_os_error(), Some(libc::EBADF));
}

#[test]
fn bytes_written_to_a_pty_master_are_read_from_its_slave() {
    let (master, slave) = raw_pty();

    assert_eq!(write_some(&master, b"key").unwrap(), 3);

    assert_eq!(wait(&slave, Interest::Readable, soon()), Wait::Ready);
    let mut buffer = [0u8; 8];
    let count = read_some(&slave, &mut buffer).unwrap();
    assert_eq!(&buffer[..count], b"key");
}

// ---- discard_pending_input ---------------------------------------------------------------------

#[test]
fn pending_tty_input_is_flushed() {
    let (mut master, slave) = raw_pty();
    master.write_all(b"d").expect("a late key");
    assert_eq!(
        wait(&slave, Interest::Readable, soon()),
        Wait::Ready,
        "no input arrived on the pty"
    );

    assert!(discard_pending_input(&slave));

    assert_eq!(
        wait(&slave, Interest::Readable, Instant::now()),
        Wait::TimedOut,
        "the queued key survived"
    );
}

#[test]
fn discarding_input_on_a_pipe_is_a_no_op() {
    let (reader, mut writer) = std::io::pipe().expect("pipe");
    writer.write_all(b"d").expect("a byte");

    assert!(!discard_pending_input(&reader));

    assert_eq!(
        wait(&reader, Interest::Readable, Instant::now()),
        Wait::Ready,
        "a pipe's data must stay"
    );
}

#[test]
fn discarding_input_on_a_socket_is_a_no_op() {
    let (ours, mut theirs) = UnixStream::pair().unwrap();
    theirs.write_all(b"d").unwrap();

    assert!(!discard_pending_input(&ours));

    let mut byte = [0u8; 1];
    assert_eq!(read_some(&ours, &mut byte).unwrap(), 1);
}
