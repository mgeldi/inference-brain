//! A download that gave up says why, and says only what is true: each way a connection can fail to
//! be made keeps its cause as a typed `Reach`, reaches the installer as plain words, and no word of
//! it claims that bytes are kept (the installer's staging folder is deleted with the failed job).
//!
//! The causes are made for real where a loopback can make them (a closed port, a server that is not
//! TLS) and by their `io::Error` where it cannot (a name that does not resolve, a connect that
//! times out): no test touches the internet.

use super::{FetchError, Link, Policy, Reach, Terms, Timeouts, classify, get_file};
use crate::product::ArchiveError;
use crate::product::jobs::JobStore;
use crate::testkit::{PATIENCE, TempDir};
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

fn terms(idle_rounds: usize) -> Terms {
    Terms {
        timeouts: Timeouts {
            connect: Duration::from_secs(5),
            idle: Duration::from_secs(20),
        },
        policy: Policy {
            retry_pause: Duration::ZERO,
            max_idle_rounds: idle_rounds,
            max_rounds: 16,
        },
        max_bytes: 1024 * 1024,
    }
}

/// A server that answers whatever it is asked with bytes that are no TLS: the handshake of a client
/// that expects TLS fails on them.
struct NotTls {
    port: u16,
    accepted: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl NotTls {
    fn start() -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind a loopback port");
        let port = listener.local_addr().expect("the bound address").port();
        let accepted = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = std::thread::spawn({
            let (accepted, stop) = (Arc::clone(&accepted), Arc::clone(&stop));
            move || answer_garbage(&listener, &accepted, &stop)
        });
        Self {
            port,
            accepted,
            stop,
            thread: Some(thread),
        }
    }
}

/// Answers every connection with bytes that are no TLS, until told to stop.
fn answer_garbage(listener: &TcpListener, accepted: &AtomicUsize, stop: &AtomicBool) {
    while let Ok((mut stream, _)) = listener.accept() {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        accepted.fetch_add(1, Ordering::SeqCst);
        let mut hello = [0u8; 1024];
        // best effort: only the arrival of the client's first bytes matters
        let _ = stream.set_read_timeout(Some(PATIENCE));
        let _ = stream.read(&mut hello);
        // best effort: a client that already gave up has nothing left to fail
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\n\r\nthis is not a TLS server");
    }
}

impl Drop for NotTls {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // best effort: a connection wakes the blocked accept
        let _ = TcpStream::connect(("127.0.0.1", self.port));
        if let Some(thread) = self.thread.take() {
            // best effort: a server thread that panicked already failed the test that used it
            let _ = thread.join();
        }
    }
}

/// A loopback port nothing listens on.
fn closed_port() -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind a loopback port");
    listener.local_addr().expect("the bound address").port()
}

fn download(url: &str, terms: &Terms) -> (Result<u64, FetchError>, TempDir) {
    let tmp = TempDir::new("fetch-unreachable");
    let store = JobStore::default();
    let job = store.create("download", tmp.join("job.log"));
    let result = get_file(url, &tmp.join("runtime.part"), terms, &job);
    (result, tmp)
}

// ---- real causes ----------------------------------------------------------------------------

#[test]
fn a_refused_connection_keeps_its_cause_and_leaves_no_file() {
    let url = format!("http://127.0.0.1:{}/runtime.tar.gz", closed_port());

    let (result, tmp) = download(&url, &terms(2));

    let error = result.unwrap_err();
    assert!(
        matches!(
            error,
            FetchError::Unreachable {
                reach: Reach::Refused,
                attempts: 2
            }
        ),
        "{error:?}"
    );
    assert!(!tmp.join("runtime.part").exists());
    assert_eq!(
        ArchiveError::from(error).to_string(),
        "read runtime download: cannot reach the server: the connection was refused (attempts: 2)"
    );
}

#[test]
fn a_server_that_is_not_tls_fails_the_handshake_once_and_is_not_asked_again() {
    let server = NotTls::start();
    let url = format!("https://127.0.0.1:{}/runtime.tar.gz", server.port);

    let (result, _tmp) = download(&url, &terms(4));

    let error = result.unwrap_err();
    assert!(
        matches!(
            error,
            FetchError::Unreachable {
                reach: Reach::Tls,
                attempts: 1
            }
        ),
        "{error:?}"
    );
    assert_eq!(
        server.accepted.load(Ordering::SeqCst),
        1,
        "a certificate that fails once fails every time: no second round"
    );
    assert_eq!(
        ArchiveError::from(error).to_string(),
        "read runtime download: cannot reach the server: the TLS handshake failed (attempts: 1)"
    );
}

#[cfg(unix)]
#[test]
fn a_host_name_no_resolver_accepts_is_a_name_that_was_not_found() {
    // A label of 64 characters is refused by the resolver itself, at once and without a query:
    // the failure is the real one of a name that does not resolve, and no packet leaves the machine.
    let url = format!("http://{}.test/runtime.tar.gz", "x".repeat(64));

    let (result, tmp) = download(&url, &terms(2));

    let error = result.unwrap_err();
    assert!(
        matches!(
            error,
            FetchError::Unreachable {
                reach: Reach::NameNotFound,
                attempts: 2
            }
        ),
        "{error:?}"
    );
    assert!(!tmp.join("runtime.part").exists());
    assert_eq!(
        ArchiveError::from(error).to_string(),
        "read runtime download: cannot reach the server: the host name could not be resolved (attempts: 2)"
    );
}

// ---- the causes by their chain ---------------------------------------------------------------

#[test]
fn each_cause_is_read_from_the_error_at_the_bottom_of_the_chain() {
    let refused = io::Error::from(io::ErrorKind::ConnectionRefused);
    let timed_out = io::Error::from(io::ErrorKind::TimedOut);
    // What a refused certificate or message arrives as, and what a resolver that found nothing
    // arrives as: no operating-system code, told apart by the layers above them.
    let library = io::Error::other("received corrupt message");
    let resolver = io::Error::other("failed to lookup address information");
    // A socket error this module has no word for.
    let socket = io::Error::from_raw_os_error(101);
    let chains = [
        (
            vec![Link::Client, Link::Layer, Link::Layer, Link::Io(&refused)],
            Reach::Refused,
        ),
        (
            vec![Link::Client, Link::Layer, Link::Layer, Link::Io(&timed_out)],
            Reach::TimedOut,
        ),
        (
            vec![Link::Client, Link::Layer, Link::Io(&library)],
            Reach::Tls,
        ),
        (
            vec![Link::Client, Link::Layer, Link::Layer, Link::Io(&resolver)],
            Reach::NameNotFound,
        ),
        (
            vec![Link::Client, Link::Layer, Link::Layer, Link::Io(&socket)],
            Reach::Other,
        ),
        (vec![Link::Client, Link::Layer], Reach::Other),
    ];
    for (links, reach) in chains {
        assert_eq!(classify(&links), reach, "{links:?}");
    }
}

// ---- the words ---------------------------------------------------------------------------------

#[test]
fn every_cause_has_its_plain_words_in_the_installers_error() {
    let words = [
        (
            Reach::NameNotFound,
            "read runtime download: cannot reach the server: the host name could not be resolved (attempts: 4)",
        ),
        (
            Reach::Refused,
            "read runtime download: cannot reach the server: the connection was refused (attempts: 4)",
        ),
        (
            Reach::Tls,
            "read runtime download: cannot reach the server: the TLS handshake failed (attempts: 4)",
        ),
        (
            Reach::TimedOut,
            "read runtime download: cannot reach the server: the connection timed out (attempts: 4)",
        ),
        (
            Reach::Other,
            "read runtime download: cannot reach the server: the connection could not be made (attempts: 4)",
        ),
    ];
    for (reach, text) in words {
        let error = ArchiveError::from(FetchError::Unreachable { reach, attempts: 4 });
        assert_eq!(error.to_string(), text);
    }
}

#[test]
fn the_cause_stays_reachable_as_a_typed_value_behind_the_words() {
    let error = ArchiveError::from(FetchError::Unreachable {
        reach: Reach::Refused,
        attempts: 3,
    });

    let ArchiveError::ReadDownload(source) = &error else {
        panic!("a give-up reads as a download that stopped: {error:?}");
    };
    let fetch = source
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<FetchError>());
    assert!(
        matches!(
            fetch,
            Some(FetchError::Unreachable {
                reach: Reach::Refused,
                attempts: 3
            })
        ),
        "{fetch:?}"
    );
}

#[test]
fn no_give_up_claims_that_bytes_are_kept() {
    // The staging folder of a failed install is deleted, and an empty part is removed at once: the
    // words say what happened and leave what became of the bytes to the caller.
    let give_ups = [
        FetchError::Stalled { attempts: 4 },
        FetchError::Interrupted { attempts: 4 },
        FetchError::Unreachable {
            reach: Reach::Refused,
            attempts: 4,
        },
        FetchError::Unreachable {
            reach: Reach::NameNotFound,
            attempts: 4,
        },
    ];
    for give_up in give_ups {
        let text = give_up.to_string();
        assert!(!text.contains("kept"), "{text}");
        let archive = ArchiveError::from(give_up).to_string();
        assert!(!archive.contains("kept"), "{archive}");
        assert!(archive.starts_with("read runtime download: "), "{archive}");
    }
    let stall = ArchiveError::from(FetchError::Stalled { attempts: 4 });
    assert_eq!(
        stall.to_string(),
        "read runtime download: the server stopped sending data; 4 rounds in a row moved nothing"
    );
    let cut = ArchiveError::from(FetchError::Interrupted { attempts: 4 });
    assert_eq!(
        cut.to_string(),
        "read runtime download: the connection ended early 4 times in a row and the transfer was given up on"
    );
}
