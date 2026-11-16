//! The hub a test stands on the loopback: it answers by path, honours a `Range`, and can drop the
//! connection in the middle of a body. Only the tests of `service::hf` use it, and it never leaves
//! the machine: every address is `127.0.0.1`, and every repository and file name is invented.
//!
//! The shape of the answers is the hub's own, read from the public API on 2026-10-31: the search
//! answers with an array of repositories, a repository answers with `cardData.license`, `gated` and
//! `siblings[]` carrying `rfilename`, `size` and `lfs.sha256`, and a `resolve` request answers with
//! a `302` whose `Location` is a signed URL on a CDN host, with `accept-ranges` beside it. A
//! refusal carries `X-Error-Code: GatedRepo` and the hub's words.
//!
//! # How it ends
//!
//! The thread accepts until the `FakeHub` drops: the drop sets the stop flag and connects once to
//! wake a blocked `accept`, then joins the thread, so a test never leaves a listener behind. Every
//! read of a request has a deadline: a client that connects and says nothing is skipped, not held,
//! and a connection that carries no request (the wake-up) ends the loop.

use crate::product::jobs::JobHandle;
use crate::product::types::{GpuDevice, HardwareInventory, JobSnapshot, ProductAction};
use crate::product::{CatalogValidator, ProductError, ProductPaths, ProductService};
use crate::sync::LockExt;
use crate::testkit::{PATIENCE, TempDir};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

/// Every answer ends its head with this: the fake drops each connection after one answer, and a
/// client that pooled it would send its next request into a socket that is closing, which the
/// kernel answers with a reset. `Connection: close` tells the client not to.
const CLOSE: &str = "Connection: close\r\n";

/// A client that connects and then says nothing must not keep the thread forever.
const READ_TIMEOUT: Duration = Duration::from_secs(10);

/// The path of the fake hub's CDN: the host a signed redirect points at, on the same loopback.
pub(super) const CDN_PATH: &str = "/cdn-lfs/signed";

/// One request the fake hub saw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Seen {
    /// The request line's method.
    pub(super) method: String,
    /// The path, with the query kept apart.
    pub(super) path: String,
    /// The query of the request line, exactly as it arrived.
    pub(super) query: String,
    /// The headers, names lowercased, as they arrived.
    pub(super) headers: Vec<(String, String)>,
}

impl Seen {
    /// The value of one header.
    pub(super) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// `path?query`, for a message that says which call was made.
    pub(super) fn address(&self) -> String {
        if self.query.is_empty() {
            return self.path.clone();
        }
        format!("{}?{}", self.path, self.query)
    }
}

/// How the fake hub answers the `resolve` of a file.
pub(super) enum Serving {
    /// The body, at once.
    Whole(Vec<u8>),
    /// The hub's own shape: a `302` to the loopback CDN, whose path serves the body.
    ViaCdn(Vec<u8>),
    /// The body in two parts: `first` bytes now, the rest only after the test releases the gate.
    Paced { first: usize, body: Vec<u8> },
    /// The first `first` bytes and then the connection ends; a request that comes back with a
    /// `Range` is answered with the rest, and the connection ends after it.
    DropsAfter { first: usize, body: Vec<u8> },
    /// A `302` to `location`, which the client must judge before it follows.
    Redirect { location: String },
    /// The whole body as a `200`, whatever `Range` the request carries: a server that cannot
    /// resume.
    IgnoresRange(Vec<u8>),
    /// A `416` to a request that carries a `Range`, the whole body to one that does not.
    RangeRefused(Vec<u8>),
    /// Every request is answered with at most `chunk` bytes of what is left of the body, and then
    /// the connection ends: a link that drops again and again, and still moves forward.
    DropsEvery { chunk: usize, body: Vec<u8> },
    /// A status with the hub's words.
    Refused { status: u16, words: String },
    /// A folder of files: the body of each by its path in the repository, whatever the revision
    /// the request names (a test reads the revision from what the hub saw); a path that is not
    /// there is a `404`.
    ByPath(Vec<(String, Vec<u8>)>),
}

/// The fake hub: what it answers, and what it was asked.
pub(super) struct FakeHub {
    port: u16,
    requests: Arc<Mutex<Vec<Seen>>>,
    gate: Mutex<Option<Sender<()>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl FakeHub {
    /// Start the hub: `repos` answers a repository call per path, `search` the search call, and
    /// `serving` the bytes of a `resolve`.
    #[allow(clippy::needless_pass_by_value)] // why: a test helper every caller feeds literals to
    pub(super) fn start(repos: Vec<(&str, Value)>, search: Value, serving: Serving) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind a loopback port");
        let port = listener.local_addr().expect("the bound address").port();
        let (gate, released) = channel::<()>();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let script = Script {
            info: repos
                .into_iter()
                .map(|(repo, body)| (format!("/api/models/{repo}"), body.to_string()))
                .collect(),
            search: search.to_string(),
            serving,
            port,
        };
        let thread = std::thread::spawn({
            let (requests, stop) = (Arc::clone(&requests), Arc::clone(&stop));
            move || serve(&listener, &script, &requests, &released, &stop)
        });
        Self {
            port,
            requests,
            gate: Mutex::new(Some(gate)),
            stop,
            thread: Some(thread),
        }
    }

    /// The port every test's endpoint is built on.
    pub(super) fn port(&self) -> u16 {
        self.port
    }

    /// The requests it has seen, in the order they arrived.
    pub(super) fn requests(&self) -> Vec<Seen> {
        self.requests.lock_recover().clone()
    }

    /// The path of the search.
    pub(super) fn search_path() -> &'static str {
        "/api/models"
    }

    /// Let a paced body continue.
    pub(super) fn release(&self) {
        let sender = self.gate.lock_recover().take();
        if let Some(sender) = sender {
            // best effort: a gate nobody holds means the test ended, and the client's read dies with it
            let _ = sender.send(());
        }
    }
}

impl Drop for FakeHub {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // best effort: a connection wakes a blocked accept; the listener is gone once the thread
        // returns, and nothing depends on the answer
        let _ = TcpStream::connect(("127.0.0.1", self.port));
        if let Some(thread) = self.thread.take() {
            // best effort: a server thread that panicked already failed the test that used it
            let _ = thread.join();
        }
    }
}

/// What the hub answers, in the shape the real hub has.
struct Script {
    /// Each repository's answer, by the path a client asks it on.
    info: Vec<(String, String)>,
    search: String,
    serving: Serving,
    port: u16,
}

/// The accept loop: one request per connection, one answer per request.
fn serve(
    listener: &TcpListener,
    script: &Script,
    requests: &Mutex<Vec<Seen>>,
    released: &Receiver<()>,
    stop: &AtomicBool,
) {
    while !stop.load(Ordering::SeqCst) {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let Ok(Some(seen)) = read_request(&mut stream) else {
            continue;
        };
        requests.lock_recover().push(seen.clone());
        match answer(script, &seen, released) {
            Answer::Bytes(bytes) => {
                // best effort: a client that hung up mid-request has nothing left to read
                let _ = stream.write_all(&bytes).and_then(|()| stream.flush());
            }
            Answer::Paced { head, rest } => {
                // best effort: as above, and a client that cancels mid-body reads no more
                let _ = stream.write_all(&head).and_then(|()| stream.flush());
                // The test releases the gate once it has cancelled: the rest arrives, and the
                // client stops at the top of its next read.
                let _ = released.recv_timeout(PATIENCE);
                let _ = stream.write_all(&rest).and_then(|()| stream.flush());
            }
        }
    }
}

/// One answer for one request.
fn answer(script: &Script, seen: &Seen, released: &Receiver<()>) -> Answer {
    if seen.path == FakeHub::search_path() {
        return Answer::Bytes(json_response(&script.search));
    }
    if let Some(body) = script
        .info
        .iter()
        .find(|(path, _)| path == &seen.path)
        .map(|(_, body)| body)
    {
        return Answer::Bytes(json_response(body));
    }
    if seen.path.contains("/resolve/") {
        return resolve_answer(script, seen, released);
    }
    if seen.path.starts_with(CDN_PATH) {
        return Answer::Bytes(cdn_answer(script));
    }
    Answer::Bytes(status_response(404, "not found", None))
}

/// What the hub sends for one request: bytes, or a body in two parts with the gate between them.
enum Answer {
    Bytes(Vec<u8>),
    Paced { head: Vec<u8>, rest: Vec<u8> },
}

/// The answer of a `resolve`: the bytes, the hub's signed redirect, a cut, a hop, or a refusal.
fn resolve_answer(script: &Script, seen: &Seen, _released: &Receiver<()>) -> Answer {
    let range = seen.header("range").map(str::to_owned);
    match &script.serving {
        Serving::Whole(body) => Answer::Bytes(served(body, range.as_deref(), None)),
        Serving::ViaCdn(_) => {
            let location = format!(
                "http://127.0.0.1:{port}{CDN_PATH}?sig=signed-policy",
                port = script.port
            );
            Answer::Bytes(status_response(302, "Found", Some(location)))
        }
        // A paced body is answered by the serve loop, not here: the head and the first part go out
        // **before** the gate is waited on, so the client has bytes in hand while the test decides.
        Serving::Paced { first, body } => Answer::Paced {
            head: partial_head(body, *first),
            rest: body[*first..].to_vec(),
        },
        Serving::DropsAfter { first, body } => {
            Answer::Bytes(served(body, range.as_deref(), Some(*first)))
        }
        Serving::Redirect { location } => {
            Answer::Bytes(status_response(302, "Found", Some(location.clone())))
        }
        Serving::IgnoresRange(body) => {
            Answer::Bytes([full_head(body.len()).as_bytes(), body].concat())
        }
        Serving::RangeRefused(body) => Answer::Bytes(match range {
            Some(_) => status_response(416, "range not satisfiable", None),
            None => served(body, None, None),
        }),
        Serving::DropsEvery { chunk, body } => {
            Answer::Bytes(served_in_pieces(body, range.as_deref(), *chunk))
        }
        Serving::ByPath(files) => Answer::Bytes(match file_of(seen, files) {
            Some(body) => served(body, range.as_deref(), None),
            None => status_response(404, "no such file", None),
        }),
        Serving::Refused { status, words } => {
            // `{auth}` in the hub's words is replaced by the header the client sent: a test of the
            // token door needs a hub that echoes it, as a debugging host might.
            let echoed = words.replace("{auth}", seen.header("authorization").unwrap_or("none"));
            Answer::Bytes(status_response(*status, &echoed, None))
        }
    }
}

/// The body of the file a `resolve` request names (`/<repo>/resolve/<revision>/<path>`), among
/// `files` by path.
fn file_of<'a>(seen: &Seen, files: &'a [(String, Vec<u8>)]) -> Option<&'a Vec<u8>> {
    let (_, after) = seen.path.split_once("/resolve/")?;
    let (_, path) = after.split_once('/')?;
    files
        .iter()
        .find(|(name, _)| name == path)
        .map(|(_, body)| body)
}

/// The answer of the CDN path: the whole body the redirect promised.
fn cdn_answer(script: &Script) -> Vec<u8> {
    match &script.serving {
        Serving::ViaCdn(body) => served(body, None, None),
        _ => status_response(500, "the cdn serves nothing else", None),
    }
}

/// The body, answered to a request that may carry a `Range`. `cut_at` ends the first round of a
/// transfer that is about to be dropped.
fn served(body: &[u8], range: Option<&str>, cut_at: Option<usize>) -> Vec<u8> {
    let start = range.and_then(range_start).unwrap_or(0);
    let total = body.len();
    if start > 0 {
        if start >= body.len() {
            // Nothing of the body is left to give: the connection ends with no answer at all.
            return Vec::new();
        }
        let head = format!(
            "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\n\
             Content-Range: bytes {}-{}/{}\r\nAccept-Ranges: bytes\r\n{CLOSE}\r\n",
            total - start,
            start,
            total - 1,
            total
        );
        return [head.as_bytes(), &body[start..]].concat();
    }
    let end = cut_at.map_or(body.len(), |cut| body.len().min(cut));
    [full_head(body.len()).as_bytes(), &body[..end]].concat()
}

/// At most `chunk` bytes of the body from where a `Range` starts, under the head of the whole rest.
fn served_in_pieces(body: &[u8], range: Option<&str>, chunk: usize) -> Vec<u8> {
    let total = body.len();
    let start = range.and_then(range_start).unwrap_or(0).min(total);
    let head = if start > 0 {
        format!(
            "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\n\
             Content-Range: bytes {}-{}/{}\r\nAccept-Ranges: bytes\r\n{CLOSE}\r\n",
            total - start,
            start,
            total - 1,
            total
        )
    } else {
        full_head(total)
    };
    [head.as_bytes(), &body[start..total.min(start + chunk)]].concat()
}

/// The head of a whole body of `total` bytes, and the first `first` of them.
fn partial_head(body: &[u8], first: usize) -> Vec<u8> {
    [
        full_head(body.len()).as_bytes(),
        &body[..first.min(body.len())],
    ]
    .concat()
}

/// The head a `200` of a body of `total` bytes carries.
fn full_head(total: usize) -> String {
    format!("HTTP/1.1 200 OK\r\nContent-Length: {total}\r\nAccept-Ranges: bytes\r\n{CLOSE}\r\n")
}

/// The start of a `Range: bytes=<start>-`.
fn range_start(range: &str) -> Option<usize> {
    let (_, rest) = range.split_once("bytes=")?;
    rest.split('-').next()?.parse().ok()
}

/// A JSON answer of the hub.
fn json_response(body: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{CLOSE}\r\n{body}",
        body.len()
    )
    .into_bytes()
}

/// A status answer, with the hub's words as its body and, for a refusal of a gated repository, its
/// `X-Error-Code` beside them.
fn status_response(status: u16, words: &str, location: Option<String>) -> Vec<u8> {
    let reason = if status == 302 { "Found" } else { "Refused" };
    let mut head = format!("HTTP/1.1 {status} {reason}\r\n");
    if let Some(location) = location {
        head.push_str(&format!("Location: {location}\r\n"));
    }
    if status == 401 {
        head.push_str("X-Error-Code: GatedRepo\r\n");
    }
    head.push_str(&format!(
        "X-Error-Message: {words}\r\nContent-Length: {}\r\n{CLOSE}\r\n{words}",
        words.len()
    ));
    head.into_bytes()
}

/// The request line and the headers of one request, as a record. `None` when the peer closed
/// without sending anything.
fn read_request(stream: &mut TcpStream) -> std::io::Result<Option<Seen>> {
    stream.set_read_timeout(Some(READ_TIMEOUT))?;
    let mut text = String::new();
    let mut chunk = [0u8; 4096];
    loop {
        let read = stream.read(&mut chunk)?;
        if read == 0 {
            break;
        }
        text.push_str(&String::from_utf8_lossy(&chunk[..read]));
        if text.contains("\r\n\r\n") {
            break;
        }
    }
    Ok(parse_request(&text))
}

/// One request head as a record.
fn parse_request(text: &str) -> Option<Seen> {
    let mut lines = text.lines();
    let mut words = lines.next()?.split(' ');
    let method = words.next()?;
    let address = words.next()?;
    let (path, query) = address.split_once('?').unwrap_or((address, ""));
    let headers = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
        .collect();
    Some(Seen {
        method: method.to_owned(),
        path: path.to_owned(),
        query: query.to_owned(),
        headers,
    })
}

/// The repository the fixtures describe: three quantisations with a published digest, one file the
/// hub gives **no** digest for, and two that are no weights at all.
pub(super) fn repo_info(digest: &str, bytes: u64, licence: Option<&str>, gated: bool) -> Value {
    json!({
        "_id": "600000000000000000000000",
        "id": REPO,
        "sha": COMMIT,
        "gated": if gated { Value::String("manual".to_owned()) } else { Value::Bool(false) },
        "private": false,
        "tags": ["gguf", "text-generation"],
        "cardData": { "license": licence.map(str::to_owned), "base_model": "acme-lab/widget-7b" },
        "siblings": [
            { "rfilename": ".gitattributes", "size": 2000 },
            { "rfilename": "README.md", "size": 900 },
            { "rfilename": FILE, "size": bytes, "blobId": "a50e65369b5160b2d8d925d249b8516705ff2c2c",
              "lfs": { "sha256": digest, "size": bytes, "pointerSize": 130 } },
            { "rfilename": "Widget-7B-Q8_0.gguf", "size": 8_589_934_592u64,
              "lfs": { "sha256": Q8_SHA, "size": 8_589_934_592u64 } },
            { "rfilename": "Widget-7B-BF16.gguf", "size": 15_032_385_536u64,
              "lfs": { "sha256": BF16_SHA, "size": 15_032_385_536u64 } },
            { "rfilename": "Widget-7B-plain.gguf", "size": 4_294_967_296u64,
              "lfs": { "sha256": "3333333333333333333333333333333333333333333333333333333333333333",
                       "size": 4_294_967_296u64 } },
            { "rfilename": "Widget-7B-no-digest.gguf", "size": 1000 },
            { "rfilename": "Widget-7B-HUGE.gguf", "size": 225_485_783_040u64,
              "lfs": { "sha256": HUGE_SHA, "size": 225_485_783_040u64 } }
        ]
    })
}

/// The search answer the fixtures describe: the repository, and one gated neighbour whose card the
/// test's hub will not answer.
pub(super) fn search_value() -> Value {
    json!([
        { "_id": "600000000000000000000000", "id": REPO, "downloads": 12345, "likes": 67,
          "gated": false, "private": false, "tags": ["gguf", "license:mit"],
          "pipeline_tag": "text-generation" },
        { "_id": "600000000000000000000001", "id": "acme-lab/gated-7b-gguf", "downloads": 7,
          "likes": 1, "gated": "manual", "private": false, "tags": ["gguf", "license:llama3"],
          "pipeline_tag": "text-to-speech" }
    ])
}

/// The repository of the fixtures.
pub(super) const REPO: &str = "acme-lab/widget-7b-gguf";
/// The commit the fixture repository stands at: the revision a download asks its bytes at.
pub(super) const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
/// The file of the fixtures: the one a download is asked for.
pub(super) const FILE: &str = "Widget-7B-Q4_K_M.gguf";
/// The published digest of a fixture file nobody downloads.
const Q8_SHA: &str = "1111111111111111111111111111111111111111111111111111111111111111";
/// The published digest of the other fixture file nobody downloads.
const BF16_SHA: &str = "2222222222222222222222222222222222222222222222222222222222222222";
/// The published digest of the fixture file above the size limit.
const HUGE_SHA: &str = "4444444444444444444444444444444444444444444444444444444444444444";

/// The same length as [`weights`], with different bytes: the pair a digest test needs, because a
/// body that is complete but not the bytes the digest stands for is the case that must delete.
pub(super) fn alt_weights(length: usize) -> (Vec<u8>, String) {
    let body: Vec<u8> = (0..length)
        .map(|index| u8::try_from((index % 251) ^ 0x5a).unwrap_or(0))
        .collect();
    let digest = format!("{:x}", Sha256::digest(&body));
    (body, digest)
}

/// The bytes of a synthetic weights file, and the SHA-256 of those bytes: the two halves of one
/// fixture, so a test never states a digest it did not compute.
pub(super) fn weights(length: usize) -> (Vec<u8>, String) {
    let body: Vec<u8> = (0..length)
        .map(|index| u8::try_from(index % 251).unwrap_or(0))
        .collect();
    let digest = format!("{:x}", Sha256::digest(&body));
    (body, digest)
}

/// The staged partial a download of `FILE` writes for the digest `digest`.
pub(super) fn part_path(paths: &ProductPaths, digest: &str) -> std::path::PathBuf {
    paths
        .staging
        .join("acme-lab")
        .join("widget-7b-gguf")
        .join(format!("{FILE}.{}.part", &digest[..16]))
}

/// Every staged partial under the staging folder, by name: what a test compares to nothing to show
/// that a job left no leftover.
pub(super) fn staged_parts(paths: &ProductPaths) -> Vec<String> {
    names_under(&paths.staging)
        .into_iter()
        .filter(|name| name.ends_with(".part"))
        .collect()
}

/// The name `FILE` takes in the models folder.
pub(super) fn target_path(paths: &ProductPaths) -> std::path::PathBuf {
    paths
        .models
        .join("acme-lab")
        .join("widget-7b-gguf")
        .join(FILE)
}

/// A staged partial left by an earlier run: `bytes`, at the name a download of `digest` resumes.
pub(super) fn seed_part(paths: &ProductPaths, digest: &str, bytes: &[u8]) {
    let part = part_path(paths, digest);
    let folder = part.parent().expect("a partial has a folder");
    crate::platform::fs::private_directory(folder).expect("the staging folder");
    std::fs::write(&part, bytes).expect("the seeded partial");
}

/// A product service opened on a fake hub, with a job to report to: the shape every test of this
/// module runs on. The service makes its own catalog under a `TempDir`, and its stop deadline,
/// supervisor and control socket are never touched by a model client.
pub(super) struct Fixture {
    pub(super) tmp: TempDir,
    pub(super) service: ProductService,
    pub(super) job: JobHandle,
}

impl Fixture {
    /// The service, on the hub at `hub`, with no token in its keyring: the store answers that the
    /// credential is missing, which is the public world.
    pub(super) fn at(hub: &FakeHub) -> Self {
        Self::with_keyring(
            hub,
            crate::testkit::credentials::StandInSource::storing(&[]).keyring(),
        )
    }

    /// The service, on the hub at `hub`, with `token` stored as the credential `huggingface-token`.
    pub(super) fn with_token(hub: &FakeHub, token: &str) -> Self {
        let table = [(super::TOKEN_CREDENTIAL, token)];
        Self::with_keyring(
            hub,
            crate::testkit::credentials::StandInSource::storing(&table).keyring(),
        )
    }

    /// The service, on the hub at `hub`, reading its credentials from `keyring`.
    pub(super) fn with_keyring(hub: &FakeHub, keyring: crate::credentials::Keyring) -> Self {
        Self::build(hub, keyring, Arc::new(AcceptAll))
    }

    /// The service, on the hub at `hub`, whose catalogs `validator` judges instead of `AcceptAll`.
    pub(super) fn with_validator(hub: &FakeHub, validator: Arc<dyn CatalogValidator>) -> Self {
        Self::build(
            hub,
            crate::testkit::credentials::StandInSource::storing(&[]).keyring(),
            validator,
        )
    }

    fn build(
        hub: &FakeHub,
        keyring: crate::credentials::Keyring,
        validator: Arc<dyn CatalogValidator>,
    ) -> Self {
        let tmp = TempDir::new("hf-client");
        let paths = ProductPaths::from_root(tmp.join("app"));
        let service =
            ProductService::open_with_validator(paths, "unused-control-binary".into(), validator)
                .expect("the service opens on its own temporary root")
                .with_keyring(keyring)
                .with_hub_endpoint(hub.port());
        let job = service.inner.jobs.create("hf", tmp.join("job.log"));
        Self { tmp, service, job }
    }

    /// This fixture's service, told that the filesystem has `bytes` free whatever it really has.
    pub(super) fn with_free_bytes(mut self, bytes: u64) -> Self {
        let inner = Arc::get_mut(&mut self.service.inner)
            .expect("a fixture's service is not shared before its test starts");
        inner.hf_endpoint = inner.hf_endpoint.clone().with_free_bytes(bytes);
        self
    }

    /// Run one action on this thread: the injection of the hub and of the keyring belongs to the
    /// service, so a job thread would read the same, and a synchronous call keeps the failure in
    /// the test that made it.
    pub(super) fn run(&self, action: ProductAction) -> Result<(Value, String), ProductError> {
        self.service.run_action(action, &self.job)
    }

    /// The job's own report: what a window reads while the action runs, and after it.
    pub(super) fn snapshot(&self) -> JobSnapshot {
        self.service
            .inner
            .jobs
            .snapshots()
            .into_iter()
            .find(|job| job.id == self.job.id())
            .expect("the job of this fixture is in the store")
    }

    /// State the fixture gives this service's hardware inventory, so a fit is a fact of the test
    /// and not of the machine it runs on.
    pub(super) fn set_gpu(&self, name: &str, memory_mib: u64) {
        let mut snapshot = self.service.inner.snapshot.lock_recover();
        snapshot.hardware = HardwareInventory {
            gpu: vec![GpuDevice {
                name: name.to_owned(),
                memory_mib: Some(memory_mib),
                driver: None,
                compute_cap: None,
            }],
            ..HardwareInventory::default()
        };
    }

    /// Every file the fixture's root holds, as paths relative to it: what a test compares before
    /// and after an action to show that nothing was written.
    pub(super) fn tree(&self) -> Vec<String> {
        names_under(self.tmp.path())
    }
}

/// A validator that accepts any catalog text: the model client reads no catalog, and a test of it
/// must not depend on the doctor.
pub(super) struct AcceptAll;

impl CatalogValidator for AcceptAll {
    fn validate(&self, _candidate: &Path) -> Result<(), crate::product::Cause> {
        Ok(())
    }
}

/// The names under `root`, sorted, with every path relative to it.
fn names_under(root: &Path) -> Vec<String> {
    let mut names = Vec::new();
    collect(root, root, &mut names);
    names.sort();
    names
}

fn collect(root: &Path, directory: &Path, names: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let relative = path
            .strip_prefix(root)
            .map(|rest| rest.display().to_string())
            .unwrap_or_else(|_| path.display().to_string());
        names.push(relative.clone());
        if path.is_dir() {
            collect(root, &path, names);
        }
    }
}
