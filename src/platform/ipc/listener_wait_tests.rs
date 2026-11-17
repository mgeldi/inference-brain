//! The wait of the daemon's accept loop on its listener: it ends the moment a client is there, it
//! ends on its timeout when none is, and a wait that fails still pauses for the timeout instead
//! of returning at once into a busy loop.
use super::*;
use crate::testkit::PATIENCE;

#[test]
fn a_wait_that_fails_sleeps_its_timeout_and_says_nobody_is_waiting() {
    let timeout = Duration::from_millis(30);
    let started = Instant::now();

    let readable = wait_or_sleep(timeout, || Err(std::io::Error::other("poll failed")));

    assert!(!readable);
    assert!(
        started.elapsed() >= timeout,
        "a failed wait returned after {:?}, so a loop on it would spin",
        started.elapsed()
    );
}

#[test]
fn a_wait_that_answers_keeps_its_answer() {
    assert!(wait_or_sleep(PATIENCE, || Ok(true)));
    assert!(!wait_or_sleep(PATIENCE, || Ok(false)));
}

#[test]
fn a_poll_takes_whole_milliseconds_rounded_up() {
    assert_eq!(poll_milliseconds(Duration::ZERO), 0);
    assert_eq!(poll_milliseconds(Duration::from_micros(1)), 1);
    assert_eq!(poll_milliseconds(Duration::from_millis(50)), 50);
    assert_eq!(poll_milliseconds(Duration::from_micros(1500)), 2);
    assert_eq!(
        poll_milliseconds(Duration::from_secs(u64::MAX / 1000)),
        i32::MAX
    );
}

#[cfg(unix)]
mod sockets {
    use super::*;
    use crate::testkit::TempDir;
    use std::thread;

    fn listening(name: &str) -> (TempDir, std::path::PathBuf, UnixListener) {
        let temp = TempDir::new(name);
        let path = temp.join("control.sock");
        let listener = UnixListener::bind(&path).unwrap();
        listener.set_nonblocking(true).unwrap();
        (temp, path, listener)
    }

    #[test]
    fn a_listener_nobody_has_connected_to_is_not_readable_before_its_timeout() {
        let (_temp, _path, listener) = listening("listener-wait-idle");
        let timeout = Duration::from_millis(30);
        let started = Instant::now();

        let readable = listener_readable(&listener, timeout);

        assert!(!readable);
        assert!(
            started.elapsed() >= timeout,
            "the wait ended after {:?}, before its timeout of {timeout:?}",
            started.elapsed()
        );
    }

    #[test]
    fn a_connection_that_is_already_waiting_makes_the_listener_readable() {
        let (_temp, path, listener) = listening("listener-wait-queued");
        let _client = UnixStream::connect(&path).unwrap();

        // A wait that did not see the connection would run its whole patience out and say false.
        assert!(listener_readable(&listener, PATIENCE));
    }

    #[test]
    fn a_client_that_connects_during_the_wait_ends_it() {
        let (_temp, path, listener) = listening("listener-wait-arrives");
        let client = thread::spawn(move || UnixStream::connect(&path).unwrap());

        assert!(listener_readable(&listener, PATIENCE));

        let _client = client.join().unwrap();
    }

    #[test]
    fn an_accepted_connection_leaves_the_listener_unreadable_again() {
        let (_temp, path, listener) = listening("listener-wait-drained");
        let _client = UnixStream::connect(&path).unwrap();
        assert!(listener_readable(&listener, PATIENCE));
        let (_accepted, _) = listener.accept().unwrap();

        assert!(!listener_readable(&listener, Duration::from_millis(30)));
    }
}
