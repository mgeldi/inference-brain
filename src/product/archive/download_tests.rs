//! `download` and `digest`, against loopback servers only, and the rule that keeps `install`
//! from ever connecting over plain HTTP.
//!
//! `download` itself accepts any URL: the HTTPS rule lives in the install plan (see
//! `archive_tests`), so these tests call `download` directly with `http://127.0.0.1:<port>/..`.

use super::{
    ArchiveError, ArchiveFormat, InstallSource, MAX_ARCHIVE_BYTES, digest, download, install,
    verify_sha256,
};
use crate::product::jobs::{JobHandle, JobStore};
use crate::product::types::{InstallPlan, JobSnapshot, JobStage, JobStatus, ProductPlatform};
use crate::testkit::{PATIENCE, TempDir, http_ok, serve_once, wait_until};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::thread::JoinHandle;

/// SHA-256 of the ASCII bytes `abc`, from FIPS 180-2 appendix B.1.
const ABC_SHA256: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

struct Fixture {
    tmp: TempDir,
    store: JobStore,
    job: JobHandle,
}

impl Fixture {
    fn new() -> Self {
        let tmp = TempDir::new("product-download");
        let store = JobStore::default();
        let job = store.create("download", tmp.join("job.log"));
        Self { tmp, store, job }
    }

    fn destination(&self) -> PathBuf {
        self.tmp.join("backend.download")
    }

    fn snapshot(&self) -> JobSnapshot {
        self.store.snapshots().remove(0)
    }
}

fn url(port: u16) -> String {
    format!("http://127.0.0.1:{port}/runtime.tar.gz")
}

fn raw_response(status_line: &str, content_length: u64, body: &[u8]) -> Vec<u8> {
    let head =
        format!("{status_line}\r\nContent-Length: {content_length}\r\nConnection: close\r\n\r\n");
    [head.as_bytes(), body].concat()
}

// ---- the happy path ---------------------------------------------------------------------

#[test]
fn download_allows_loopback_http_and_writes_the_body_to_the_destination() {
    let fixture = Fixture::new();
    let server = serve_once(vec![http_ok("abc")]);

    download(&url(server.port), &fixture.destination(), &fixture.job).unwrap();

    assert_eq!(std::fs::read(fixture.destination()).unwrap(), b"abc");
    let request = String::from_utf8(server.requests().remove(0))
        .unwrap()
        .to_ascii_lowercase();
    assert!(
        request.starts_with("get /runtime.tar.gz http/1.1"),
        "{request}"
    );
    assert!(request.contains("user-agent: inferencebrain/"), "{request}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(fixture.destination())
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "the download is private to the owner");
    }
}

#[test]
fn download_reports_the_transfer_on_the_job() {
    let fixture = Fixture::new();
    let server = serve_once(vec![http_ok("abc")]);

    download(&url(server.port), &fixture.destination(), &fixture.job).unwrap();

    let snapshot = fixture.snapshot();
    assert_eq!(snapshot.stage, JobStage::Downloading);
    assert_eq!(snapshot.status, JobStatus::Running);
    assert_eq!(snapshot.downloaded_bytes, 3);
    assert_eq!(snapshot.total_bytes, Some(3));
    assert_eq!(snapshot.progress, Some(1.0));
}

#[test]
fn download_verifies_sha256_and_keeps_the_file() {
    let fixture = Fixture::new();
    let server = serve_once(vec![http_ok("abc")]);

    download(&url(server.port), &fixture.destination(), &fixture.job).unwrap();

    verify_sha256(&fixture.destination(), ABC_SHA256).unwrap();
    assert!(
        fixture.destination().is_file(),
        "hashing must not consume the download"
    );
}

#[test]
#[cfg_attr(
    windows,
    ignore = "Windows: wine words a missing file as File not found, which the test does not accept; needs the native Windows run (M5)"
)]
fn digest_matches_known_vectors_and_streams_files_larger_than_its_buffer() {
    let tmp = TempDir::new("product-digest");
    let empty = tmp.write("empty", b"");
    assert_eq!(
        digest(&empty).unwrap(),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );

    // 2.5 MiB is more than two reads of the 1 MiB buffer and ends on a short read.
    let big: Vec<u8> = (0..2_621_440u32).map(|index| (index % 251) as u8).collect();
    let path = tmp.write("big", &big);
    assert_eq!(
        digest(&path).unwrap(),
        format!("{:x}", Sha256::digest(&big))
    );

    let error = digest(&tmp.join("missing")).unwrap_err().to_string();
    assert!(
        error.contains("No such file") || error.contains("cannot find"),
        "{error}"
    );
}

// ---- refusals ---------------------------------------------------------------------------

#[test]
fn download_rejects_an_http_error_status_without_creating_the_file() {
    let fixture = Fixture::new();
    let server = serve_once(vec![raw_response("HTTP/1.1 404 Not Found", 0, b"")]);

    let error = download(&url(server.port), &fixture.destination(), &fixture.job)
        .unwrap_err()
        .to_string();

    assert!(error.contains("download returned HTTP 404"), "{error}");
    assert!(!fixture.destination().exists());
}

#[test]
fn download_rejects_a_declared_size_over_the_cap_before_reading_the_body() {
    let fixture = Fixture::new();
    // The server announces 2 GiB + 1 byte and sends none of it.
    let server = serve_once(vec![raw_response(
        "HTTP/1.1 200 OK",
        MAX_ARCHIVE_BYTES + 1,
        b"",
    )]);

    let error = download(&url(server.port), &fixture.destination(), &fixture.job)
        .unwrap_err()
        .to_string();

    assert!(error.contains("2 GiB safety limit"), "{error}");
    assert!(
        !fixture.destination().exists(),
        "no file is created for an oversized download"
    );
}

#[test]
fn download_fails_when_the_body_is_shorter_than_the_declared_size() {
    let fixture = Fixture::new();
    let server = serve_once(vec![raw_response("HTTP/1.1 200 OK", 100, b"only ten b")]);

    let error = download(&url(server.port), &fixture.destination(), &fixture.job)
        .unwrap_err()
        .to_string();

    assert!(error.contains("read runtime download"), "{error}");
}

fn plan_for(url: String) -> InstallPlan {
    InstallPlan {
        id: "demo".into(),
        backend: "llama-cpp".into(),
        label: "demo runtime".into(),
        version: "b1".into(),
        platform: ProductPlatform::current(),
        architecture: "x86_64".into(),
        source: InstallSource::Archive {
            url,
            sha256: ABC_SHA256.into(),
            format: ArchiveFormat::TarGz,
            executable: PathBuf::from("tool"),
            required_files: Vec::new(),
            strip_components: 0,
        },
        validation_args: vec!["--version".into()],
        known_download_bytes: None,
        requirements: Vec::new(),
        build: None,
        variant: None,
    }
}

#[test]
fn download_rejects_a_non_https_url_for_remote_hosts_and_for_loopback() {
    let fixture = Fixture::new();
    // A server that would happily serve the archive: the plan must be refused before any
    // connection, so the server sees no request.
    let server = serve_once(vec![http_ok("abc")]);
    let stage = fixture.tmp.join("stage");
    for host in ["127.0.0.1", "localhost", "downloads.example.invalid"] {
        let plan = plan_for(format!("http://{host}:{}/runtime.tar.gz", server.port));
        let error = install(&plan, &stage, &fixture.job)
            .unwrap_err()
            .to_string();
        assert_eq!(error, "runtime downloads must use HTTPS", "{host}");
    }

    assert!(
        server.requests().is_empty(),
        "a plain-HTTP plan reached the network"
    );
    assert!(!stage.exists());
}

// ---- a transfer in progress -------------------------------------------------------------

/// Serves one response whose body arrives in two parts: `first` at once, `rest` only after
/// `release`. Dropping the server without releasing ends the connection after `first`.
struct PacedServer {
    port: u16,
    gate: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl PacedServer {
    fn start(first: Vec<u8>, rest: Vec<u8>) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (gate, released) = mpsc::channel::<()>();
        let thread = std::thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let mut head = [0u8; 4096];
            // best effort: only the end of the request head matters, not its content
            let _ = stream.read(&mut head);
            let length = first.len() + rest.len();
            let response = raw_response("HTTP/1.1 200 OK", length as u64, &first);
            // best effort: the client may have hung up when its test ended
            let _ = stream.write_all(&response).and_then(|()| stream.flush());
            if released.recv_timeout(PATIENCE).is_ok() {
                // best effort: as above
                let _ = stream.write_all(&rest);
            }
        });
        Self {
            port,
            gate: Some(gate),
            thread: Some(thread),
        }
    }

    fn release(&self) {
        if let Some(gate) = &self.gate {
            gate.send(()).unwrap();
        }
    }
}

impl Drop for PacedServer {
    fn drop(&mut self) {
        self.gate = None;
        if let Some(thread) = self.thread.take() {
            // best effort: a server thread that panicked already failed the test that used it
            let _ = thread.join();
        }
    }
}

const FIRST_PART: usize = 64 * 1024;
const SECOND_PART: usize = 1024 * 1024;

/// Starts `download` on its own thread against a paced server and waits until the first part
/// has been written.
fn start_paced_download(fixture: &Fixture) -> (PacedServer, JoinHandle<Result<(), ArchiveError>>) {
    let server = PacedServer::start(vec![1u8; FIRST_PART], vec![2u8; SECOND_PART]);
    let (address, destination, job) =
        (url(server.port), fixture.destination(), fixture.job.clone());
    let transfer = std::thread::spawn(move || download(&address, &destination, &job));
    wait_until("the first part to be downloaded", PATIENCE, || {
        fixture.snapshot().downloaded_bytes == FIRST_PART as u64
    });
    (server, transfer)
}

#[test]
fn download_progress_never_moves_backwards_within_the_stage() {
    let fixture = Fixture::new();
    let (server, transfer) = start_paced_download(&fixture);
    let total = (FIRST_PART + SECOND_PART) as u64;

    let midway = fixture.snapshot();
    assert_eq!(midway.stage, JobStage::Downloading);
    assert_eq!(midway.status, JobStatus::Running);
    assert_eq!(midway.total_bytes, Some(total));
    let halfway = midway.progress.expect("a known size gives a fraction");
    assert!(halfway > 0.0 && halfway < 1.0, "{halfway}");

    server.release();
    transfer.join().unwrap().unwrap();
    let done = fixture.snapshot();
    assert_eq!(done.stage, JobStage::Downloading);
    assert_eq!(done.downloaded_bytes, total);
    assert!(done.progress.unwrap() >= halfway);
    assert_eq!(done.progress, Some(1.0));
}

#[test]
fn download_cancellation_ends_the_transfer_before_the_body_is_complete() {
    let fixture = Fixture::new();
    let (server, transfer) = start_paced_download(&fixture);

    fixture.store.cancel(fixture.job.id()).unwrap();
    server.release();
    let error = transfer.join().unwrap().unwrap_err().to_string();

    // The flag is read before each chunk, so at most one more chunk (128 KiB) is written.
    assert_eq!(error, "operation cancelled");
    let written = std::fs::metadata(fixture.destination()).unwrap().len();
    assert!(
        written < (FIRST_PART + SECOND_PART) as u64,
        "{written} bytes: the whole body"
    );
    assert!(
        written >= FIRST_PART as u64,
        "{written} bytes: less than the first part"
    );
}
