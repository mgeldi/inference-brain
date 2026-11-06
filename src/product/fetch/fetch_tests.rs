//! The downloader against loopback servers only: a body cut at 40 % and resumed to the exact
//! digest, a transfer that outlasts the idle timeout because it keeps moving, a stall and a drop
//! that end in typed errors, a cancel that leaves no lock, a part that one download holds at a
//! time, and the size limit.
//!
//! The servers are `range_server_tests::RangeServer`: they honour `Range` and misbehave on cue.
//! The idle timeouts here are scaled to the test (a second where the installer waits a minute);
//! what they pin is the shape: the clock restarts at every byte, and there is no total deadline.

use super::range_server_tests::{Behavior, RangeServer, wait_until_free};
use super::{
    CHUNK_BYTES, FetchError, HttpSource, Opening, Part, Policy, Resume, Rules, Setback, Source,
    Stop, Terms, Timeouts, Versioning, get_file, meta_path, run,
};
use crate::product::jobs::{JobHandle, JobStore};
use crate::product::types::{JobSnapshot, JobStage, JobStatus};
use crate::testkit::{PATIENCE, TempDir, finishes, wait_until};
use sha2::{Digest, Sha256};
use std::cell::Cell;
use std::path::PathBuf;
use std::time::Duration;

struct Fixture {
    tmp: TempDir,
    store: JobStore,
    job: JobHandle,
}

impl Fixture {
    fn new() -> Self {
        let tmp = TempDir::new("fetch");
        let store = JobStore::default();
        let job = store.create("download", tmp.join("job.log"));
        Self { tmp, store, job }
    }

    /// Where the partial is staged.
    fn part(&self) -> PathBuf {
        self.tmp.join("runtime.part")
    }

    fn snapshot(&self) -> JobSnapshot {
        self.store.snapshots().remove(0)
    }
}

/// A file of `len` bytes that is not the same byte twice in a row for long.
fn body(len: usize) -> Vec<u8> {
    (0..len)
        .map(|index| u8::try_from(index % 251).unwrap_or(0))
        .collect()
}

fn len_of(bytes: &[u8]) -> u64 {
    u64::try_from(bytes.len()).unwrap_or(u64::MAX)
}

fn sha256_of(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// A silence that no test waits out.
const PATIENT: Duration = Duration::from_secs(20);

/// The installer's shape with a silence of `idle` allowed, no pause between rounds, `idle_rounds`
/// rounds in a row that may move nothing, 64 rounds in all and 1 MiB as the limit.
fn terms(idle: Duration, idle_rounds: usize) -> Terms {
    Terms {
        timeouts: Timeouts {
            connect: Duration::from_secs(5),
            idle,
        },
        policy: Policy {
            retry_pause: Duration::ZERO,
            max_idle_rounds: idle_rounds,
            max_rounds: 64,
        },
        max_bytes: 1024 * 1024,
    }
}

fn download(server: &RangeServer, fixture: &Fixture, terms: &Terms) -> Result<u64, FetchError> {
    get_file(&server.url(), &fixture.part(), terms, &fixture.job)
}

/// Leaves what a call that was interrupted leaves: the first `cut` bytes of `file` in the part, and
/// the record of the version they belong to beside it. The server of that call is gone.
fn leave_part(fixture: &Fixture, file: &[u8], cut: usize) {
    let server = RangeServer::start(file, vec![Behavior::Serve { cut: Some(cut) }]);
    let one_round = Terms {
        policy: Policy {
            max_rounds: 1,
            ..terms(PATIENT, 3).policy
        },
        ..terms(PATIENT, 3)
    };
    let error = download(&server, fixture, &one_round).unwrap_err();
    assert!(
        matches!(error, FetchError::Interrupted { attempts: 1 }),
        "{error:?}"
    );
    assert_eq!(
        std::fs::metadata(fixture.part()).unwrap().len(),
        len_of(&file[..cut])
    );
    // The next call locks the same part. The lock of this one goes with its handle, a moment later
    // when another test of the process is between `fork` and `exec` and holds a copy of it.
    wait_until_free(&fixture.part());
}

// ---- resume ---------------------------------------------------------------------------------

#[test]
fn a_body_cut_at_forty_percent_resumes_to_the_exact_digest() {
    let fixture = Fixture::new();
    let file = body(300 * 1024);
    let cut = file.len() * 2 / 5;
    let server = RangeServer::start(
        &file,
        vec![
            Behavior::Serve { cut: Some(cut) },
            Behavior::Serve { cut: None },
        ],
    );

    let bytes = download(&server, &fixture, &terms(PATIENT, 3)).unwrap();

    assert_eq!(bytes, len_of(&file));
    let staged = std::fs::read(fixture.part()).unwrap();
    assert_eq!(
        sha256_of(&staged),
        sha256_of(&file),
        "the digest of the whole file"
    );
    assert_eq!(
        server.ranges(),
        vec![None, Some(format!("bytes={cut}-"))],
        "the second round asks for the rest and nothing else"
    );
    assert_eq!(
        server.if_ranges(),
        vec![None, server.validator()],
        "and only for the rest of the version the first round got"
    );
    let done = fixture.snapshot();
    assert_eq!(done.stage, JobStage::Downloading);
    assert_eq!(done.downloaded_bytes, len_of(&file));
    assert_eq!(done.total_bytes, Some(len_of(&file)));
    assert_eq!(done.progress, Some(1.0));
}

#[test]
fn a_server_that_ignores_range_starts_the_file_over() {
    let fixture = Fixture::new();
    let file = body(100 * 1024);
    let cut = 4096;
    // The second answer is the whole file again: the staged prefix must not survive it.
    let server = RangeServer::start(
        &file,
        vec![Behavior::Serve { cut: Some(cut) }, Behavior::Whole],
    );

    download(&server, &fixture, &terms(PATIENT, 3)).unwrap();

    assert_eq!(server.ranges(), vec![None, Some(format!("bytes={cut}-"))]);
    assert_eq!(std::fs::read(fixture.part()).unwrap(), file);
}

#[test]
fn a_416_to_a_resume_starts_the_file_over() {
    let fixture = Fixture::new();
    let file = body(100 * 1024);
    let cut = 1000;
    let server = RangeServer::start(
        &file,
        vec![Behavior::Serve { cut: Some(cut) }, Behavior::RefusesRange],
    );

    download(&server, &fixture, &terms(PATIENT, 3)).unwrap();

    assert_eq!(
        server.ranges(),
        vec![None, Some(format!("bytes={cut}-")), None]
    );
    assert_eq!(std::fs::read(fixture.part()).unwrap(), file);
}

#[test]
fn a_part_whose_record_names_a_larger_file_than_the_limit_allows_is_emptied_first() {
    let fixture = Fixture::new();
    let file = body(500);
    leave_part(&fixture, &body(3000), 2000);
    let limited = Terms {
        max_bytes: 1000,
        ..terms(PATIENT, 3)
    };
    let server = RangeServer::start(&file, vec![Behavior::Serve { cut: None }]);

    download(&server, &fixture, &limited).unwrap();

    assert_eq!(
        server.ranges(),
        vec![None],
        "it is not a prefix of anything"
    );
    assert_eq!(std::fs::read(fixture.part()).unwrap(), file);
}

#[test]
fn a_part_named_for_its_version_continues_without_a_validator() {
    // The hub's way: the partial's file name holds the digest of the file, so nothing else vouches
    // for it, and a resume is a plain `Range`.
    let fixture = Fixture::new();
    let file = body(200 * 1024);
    let prefix = file.len() * 2 / 5;
    std::fs::write(fixture.part(), &file[..prefix]).unwrap();
    let server = RangeServer::start(&file, vec![Behavior::Serve { cut: None }]);
    let source = HttpSource::new(&server.url(), terms(PATIENT, 3).timeouts).unwrap();
    let rules = Rules {
        total: Some(len_of(&file)),
        max_bytes: len_of(&file),
        policy: terms(PATIENT, 3).policy,
        versioning: Versioning::ByName,
    };
    let mut part = Part::lock(&fixture.part()).unwrap().unwrap();

    run(&source, &mut part, &rules, &fixture.job).unwrap();

    assert_eq!(server.ranges(), vec![Some(format!("bytes={prefix}-"))]);
    assert_eq!(server.if_ranges(), vec![None]);
    drop(part);
    assert_eq!(std::fs::read(fixture.part()).unwrap(), file);
}

// ---- the idle timeout -----------------------------------------------------------------------

#[test]
fn a_slow_transfer_that_keeps_moving_outlasts_the_idle_timeout() {
    let fixture = Fixture::new();
    let file = body(6 * 1024);
    // Six pieces, a quarter of a second apart: the transfer takes longer than the one second of
    // silence it tolerates, and no piece comes late. A total deadline would end it at one second.
    let server = RangeServer::start(
        &file,
        vec![Behavior::Dribble {
            chunk: 1024,
            gap: Duration::from_millis(250),
        }],
    );

    download(&server, &fixture, &terms(Duration::from_secs(1), 3)).unwrap();

    assert_eq!(server.requests().len(), 1, "it never needed a second round");
    assert_eq!(std::fs::read(fixture.part()).unwrap(), file);
}

#[test]
fn a_server_that_goes_silent_ends_in_a_typed_stall_and_keeps_the_bytes() {
    let fixture = Fixture::new();
    let file = body(64 * 1024);
    // The first answer gives 1000 bytes and then nothing; every later one gives nothing at all.
    let server = RangeServer::start(
        &file,
        vec![
            Behavior::Silent { first: 1000 },
            Behavior::Silent { first: 0 },
        ],
    );

    let error = download(&server, &fixture, &terms(Duration::from_millis(300), 2)).unwrap_err();

    assert!(
        matches!(error, FetchError::Stalled { attempts: 2 }),
        "{error:?}"
    );
    assert_eq!(
        std::fs::metadata(fixture.part()).unwrap().len(),
        1000,
        "what arrived is kept for the next call"
    );
    assert_eq!(
        server.requests().len(),
        3,
        "one round that moved, two that did not"
    );
}

// ---- drops and patience ---------------------------------------------------------------------

#[test]
fn a_connection_that_keeps_dropping_ends_interrupted_and_leaves_no_file() {
    let fixture = Fixture::new();
    let file = body(10 * 1024);
    let server = RangeServer::start(&file, vec![Behavior::Serve { cut: Some(0) }]);

    let error = download(&server, &fixture, &terms(PATIENT, 3)).unwrap_err();

    assert!(
        matches!(error, FetchError::Interrupted { attempts: 3 }),
        "{error:?}"
    );
    assert_eq!(server.requests().len(), 3);
    assert!(
        !fixture.part().exists(),
        "a partial without a byte is not kept"
    );
    assert!(
        !meta_path(&fixture.part()).exists(),
        "and neither is the record beside it"
    );
}

#[test]
fn a_transfer_that_keeps_moving_is_not_counted_against_the_idle_rounds() {
    let fixture = Fixture::new();
    let file = body(300 * 1024);
    // Six rounds of 50 KiB, with room for two idle ones: each round moves.
    let server = RangeServer::start(
        &file,
        vec![Behavior::Serve {
            cut: Some(50 * 1024),
        }],
    );

    download(&server, &fixture, &terms(PATIENT, 2)).unwrap();

    assert_eq!(server.requests().len(), 6);
    assert_eq!(std::fs::read(fixture.part()).unwrap(), file);
}

#[test]
fn a_job_ends_after_its_rounds_whatever_they_moved() {
    let fixture = Fixture::new();
    let file = body(100);
    let server = RangeServer::start(&file, vec![Behavior::Serve { cut: Some(1) }]);
    let few = Terms {
        policy: Policy {
            max_rounds: 5,
            ..terms(PATIENT, 3).policy
        },
        ..terms(PATIENT, 3)
    };

    let error = download(&server, &fixture, &few).unwrap_err();

    assert!(
        matches!(error, FetchError::Interrupted { attempts: 5 }),
        "{error:?}"
    );
    assert_eq!(server.requests().len(), 5);
    assert_eq!(std::fs::metadata(fixture.part()).unwrap().len(), 5);
}

#[test]
fn the_pause_between_rounds_doubles_with_every_idle_round_up_to_a_ceiling() {
    let policy = Policy::patient(Duration::from_secs(2));
    let seconds: Vec<u64> = (0..8).map(|idle| policy.delay(idle).as_secs()).collect();
    assert_eq!(seconds, [2, 4, 8, 16, 32, 64, 64, 64]);
}

#[test]
fn a_cancel_ends_the_pause_between_two_rounds() {
    let fixture = Fixture::new();
    let file = body(10 * 1024);
    let server = RangeServer::start(&file, vec![Behavior::Serve { cut: Some(0) }]);
    let slow = Terms {
        policy: Policy::patient(Duration::from_secs(3600)),
        ..terms(PATIENT, 3)
    };
    let (url, part, job) = (server.url(), fixture.part(), fixture.job.clone());
    let transfer = std::thread::spawn(move || get_file(&url, &part, &slow, &job));
    wait_until("the first round to fail", PATIENCE, || {
        !server.requests().is_empty()
    });

    fixture.store.cancel(fixture.job.id()).unwrap();
    let error = finishes("a cancelled pause to end", move || transfer.join().unwrap()).unwrap_err();

    assert!(matches!(error, FetchError::Cancelled(_)), "{error:?}");
}

// ---- cancel and the lock --------------------------------------------------------------------

type Transfer = std::thread::JoinHandle<Result<u64, FetchError>>;

/// Starts `get_file` against a gated server on its own thread and waits for the first part.
fn start_gated(fixture: &Fixture, file: &[u8], first: usize) -> (RangeServer, Transfer) {
    let server = RangeServer::start(file, vec![Behavior::Gated { first }]);
    let (url, part, job) = (server.url(), fixture.part(), fixture.job.clone());
    let transfer = std::thread::spawn(move || get_file(&url, &part, &terms(PATIENT, 3), &job));
    wait_until("the first part to arrive", PATIENCE, || {
        fixture.snapshot().downloaded_bytes == len_of(&file[..first])
    });
    (server, transfer)
}

#[test]
fn a_cancel_stops_at_the_next_chunk_and_leaves_the_part_unlocked() {
    let fixture = Fixture::new();
    let file = body(1024 * 1024);
    let first = 64 * 1024;
    let (server, transfer) = start_gated(&fixture, &file, first);
    assert!(
        Part::lock(&fixture.part()).unwrap().is_none(),
        "the part is held while the transfer runs"
    );

    fixture.store.cancel(fixture.job.id()).unwrap();
    server.release();
    let error = transfer.join().unwrap().unwrap_err();

    assert!(matches!(error, FetchError::Cancelled(_)), "{error:?}");
    let kept = std::fs::metadata(fixture.part()).unwrap().len();
    let chunk = u64::try_from(CHUNK_BYTES).unwrap();
    assert!(
        kept >= len_of(&file[..first]),
        "{kept} bytes: less than the first part"
    );
    assert!(
        kept <= len_of(&file[..first]) + chunk,
        "{kept} bytes: more than one chunk after the cancel"
    );
    wait_until_free(&fixture.part());
}

#[test]
fn a_second_download_of_one_part_is_refused_while_the_first_holds_it() {
    let fixture = Fixture::new();
    let file = body(256 * 1024);
    let (server, transfer) = start_gated(&fixture, &file, 64 * 1024);

    let other = RangeServer::start(&file, vec![Behavior::Serve { cut: None }]);
    let refused = download(&other, &fixture, &terms(PATIENT, 3)).unwrap_err();

    assert!(
        matches!(refused, FetchError::PartHeld { .. }),
        "{refused:?}"
    );
    assert!(
        other.requests().is_empty(),
        "the second download asked nothing"
    );
    server.release();
    transfer.join().unwrap().unwrap();
    assert_eq!(std::fs::read(fixture.part()).unwrap(), file);
    assert_eq!(fixture.snapshot().status, JobStatus::Running);
}

// ---- the size -------------------------------------------------------------------------------

#[test]
fn an_announced_size_over_the_limit_is_refused_before_a_byte_is_read() {
    let fixture = Fixture::new();
    let server = RangeServer::start(&body(10_000), vec![Behavior::Serve { cut: None }]);
    let limited = Terms {
        max_bytes: 4_000,
        ..terms(PATIENT, 3)
    };

    let error = download(&server, &fixture, &limited).unwrap_err();

    assert!(
        matches!(
            error,
            FetchError::TooLarge {
                announced: 10_000,
                limit: 4_000
            }
        ),
        "{error:?}"
    );
    assert!(
        !fixture.part().exists(),
        "no file for an oversized download"
    );
}

#[test]
fn a_body_that_outgrows_the_limit_without_announcing_it_is_stopped() {
    let fixture = Fixture::new();
    let server = RangeServer::start(&body(300 * 1024), vec![Behavior::Unannounced]);
    let limited = Terms {
        max_bytes: 100 * 1024,
        ..terms(PATIENT, 3)
    };

    let error = download(&server, &fixture, &limited).unwrap_err();

    assert!(
        matches!(error, FetchError::LimitExceeded { limit } if limit == 100 * 1024),
        "{error:?}"
    );
    let held = std::fs::metadata(fixture.part()).unwrap().len();
    assert!(held <= 100 * 1024, "{held} bytes: past the limit");
}

#[test]
fn the_installer_terms_have_an_idle_timeout_and_no_total_one() {
    let terms = Terms::installer(2 * 1024 * 1024 * 1024);
    assert_eq!(terms.max_bytes, 2 * 1024 * 1024 * 1024);
    assert_eq!(terms.timeouts.idle, Duration::from_secs(60));
    assert_eq!(terms.timeouts.connect, Duration::from_secs(20));
    assert_eq!(terms.policy.max_idle_rounds, 4);
    assert_eq!(terms.policy.max_rounds, 256);
}

// ---- what the server says -------------------------------------------------------------------

#[test]
fn a_refused_request_is_a_typed_status_and_leaves_no_file() {
    let fixture = Fixture::new();
    let server = RangeServer::start(
        &[],
        vec![Behavior::Raw(
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_vec(),
        )],
    );

    let error = download(&server, &fixture, &terms(PATIENT, 3)).unwrap_err();

    assert!(
        matches!(&error, FetchError::Status(status) if status.as_u16() == 404),
        "{error:?}"
    );
    assert!(!fixture.part().exists());
}

#[test]
fn a_206_that_states_another_size_than_the_first_answer_is_refused() {
    let fixture = Fixture::new();
    let file = body(100 * 1024);
    let cut = 40 * 1024;
    let lying = format!(
        "HTTP/1.1 206 Partial Content\r\nContent-Length: 10\r\n\
         Content-Range: bytes {cut}-{}/{}\r\n\r\n0123456789",
        cut + 9,
        file.len() + 5
    );
    let server = RangeServer::start(
        &file,
        vec![
            Behavior::Serve { cut: Some(cut) },
            Behavior::Raw(lying.into_bytes()),
        ],
    );

    let error = download(&server, &fixture, &terms(PATIENT, 3)).unwrap_err();

    assert!(
        matches!(&error, FetchError::SizeDisagreement { published, answered }
            if *published == len_of(&file) && *answered == len_of(&file) + 5),
        "{error:?}"
    );
}

#[test]
fn a_206_that_starts_elsewhere_than_the_partial_ends_is_refused() {
    let fixture = Fixture::new();
    let file = body(10 * 1024);
    leave_part(&fixture, &file, 1000);
    let elsewhere = format!(
        "HTTP/1.1 206 Partial Content\r\nContent-Length: 10\r\n\
         Content-Range: bytes 0-9/{}\r\n\r\n0123456789",
        file.len()
    );
    let server = RangeServer::start(&file, vec![Behavior::Raw(elsewhere.into_bytes())]);

    let error = download(&server, &fixture, &terms(PATIENT, 3)).unwrap_err();

    assert!(
        matches!(error, FetchError::SizeDisagreement { .. }),
        "{error:?}"
    );
}

#[test]
fn a_206_without_a_content_range_is_refused() {
    let fixture = Fixture::new();
    let file = body(10 * 1024);
    leave_part(&fixture, &file, 1000);
    let bare = "HTTP/1.1 206 Partial Content\r\nContent-Length: 10\r\n\r\n0123456789";
    let server = RangeServer::start(&file, vec![Behavior::Raw(bare.as_bytes().to_vec())]);

    let error = download(&server, &fixture, &terms(PATIENT, 3)).unwrap_err();

    assert!(matches!(error, FetchError::NoContentRange), "{error:?}");
}

// ---- a source with rules of its own ---------------------------------------------------------

/// What a stub source refuses with.
#[derive(Debug, PartialEq, Eq)]
enum Refusal {
    NoRoom,
    Gone,
}

/// A source that never gives a body: it refuses before the round, or in the request.
struct Refusing {
    in_the_request: bool,
    requests: Cell<usize>,
}

impl Source for Refusing {
    type Error = Refusal;

    fn open(
        &self,
        _resume: Option<Resume<'_>>,
    ) -> Result<reqwest::blocking::Response, Opening<Refusal>> {
        self.requests.set(self.requests.get() + 1);
        if self.in_the_request {
            return Err(Opening::Failed(Stop::Source(Refusal::Gone)));
        }
        Err(Opening::Retry(Setback::Dropped))
    }

    fn before_round(&self, _from: u64) -> Result<(), Refusal> {
        if self.in_the_request {
            Ok(())
        } else {
            Err(Refusal::NoRoom)
        }
    }
}

fn rules() -> Rules {
    Rules {
        total: Some(1000),
        max_bytes: 1000,
        policy: terms(PATIENT, 3).policy,
        versioning: Versioning::ByName,
    }
}

#[test]
fn a_refusal_before_the_round_ends_the_transfer_in_the_sources_own_words() {
    let fixture = Fixture::new();
    let source = Refusing {
        in_the_request: false,
        requests: Cell::new(0),
    };
    let mut part = Part::lock(&fixture.part()).unwrap().unwrap();

    let stop = run(&source, &mut part, &rules(), &fixture.job).unwrap_err();

    assert!(matches!(stop, Stop::Source(Refusal::NoRoom)), "{stop:?}");
    assert_eq!(source.requests.get(), 0, "nothing was asked");
}

#[test]
fn a_refusal_in_the_request_ends_the_transfer_in_the_sources_own_words() {
    let fixture = Fixture::new();
    let source = Refusing {
        in_the_request: true,
        requests: Cell::new(0),
    };
    let mut part = Part::lock(&fixture.part()).unwrap().unwrap();

    let stop = run(&source, &mut part, &rules(), &fixture.job).unwrap_err();

    assert!(matches!(stop, Stop::Source(Refusal::Gone)), "{stop:?}");
    assert_eq!(source.requests.get(), 1);
}

#[test]
fn a_part_as_long_as_the_stated_size_needs_no_round() {
    let fixture = Fixture::new();
    std::fs::write(fixture.part(), vec![1u8; 1000]).unwrap();
    let source = Refusing {
        in_the_request: true,
        requests: Cell::new(0),
    };
    let mut part = Part::lock(&fixture.part()).unwrap().unwrap();

    let written = run(&source, &mut part, &rules(), &fixture.job).unwrap();

    assert_eq!(written, 1000);
    assert_eq!(source.requests.get(), 0, "no byte was asked for");
}
