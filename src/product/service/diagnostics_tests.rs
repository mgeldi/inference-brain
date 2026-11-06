//! The diagnostic package (T-05D): what may never be in it, what must be, and how it lands on
//! disk. The fixture is a product root, a catalog with a credential reference and secret-shaped
//! arguments, a log with a resolved keyring value and a token-shaped header, and a supervisor that
//! answers the package's reads and keeps every request line it saw.
//!
//! Every canary is a value the source of the package really holds, and every test names the rule
//! that removes it. `the_sources_of_the_package_hold_every_canary` is the fixture's own check: it
//! fails first when a fixture stops planting, so no privacy test here can pass because nothing was
//! planted.
use super::diagnostics::LOG_TAIL_LINES;
use super::scrub::{Home, scrub_json, scrub_text};
use super::*;
use crate::platform::ipc::{UnixListener, UnixStream};
use crate::product::ProductPaths;
use crate::product::jobs::JobHandle;
use crate::sync::LockExt;
use crate::testkit::{PATIENCE, TempDir, entry_names};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;
use zip::ZipArchive;

/// How long the fake's accept loop waits between looks at its stop flag.
const ACCEPT_GRACE: Duration = Duration::from_millis(50);

// The synthetic secrets. Each is planted where the product really keeps such a thing, and each has
// a rule of its own in the export. None of them is a token shape the privacy gate knows.
const KEYRING_VALUE: &str = "ib_test_keyring_value";
const BEARER_VALUE: &str = "ib_test_bearer_value";
const CREDENTIAL_NAME: &str = "hf-token";
const HINT_VALUE: &str = "ib_test_in_hint";
const GATEWAY_VALUE: &str = "ib_test_gateway_secret";
const PRESET_VALUE: &str = "ib_test_preset_arg";
const MODEL_ARG_VALUE: &str = "ib_test_model_arg";
const HISTORY_VALUE: &str = "ib_test_history_value";
const ALL_CANARIES: [&str; 8] = [
    KEYRING_VALUE,
    BEARER_VALUE,
    CREDENTIAL_NAME,
    HINT_VALUE,
    GATEWAY_VALUE,
    PRESET_VALUE,
    MODEL_ARG_VALUE,
    HISTORY_VALUE,
];
/// The machine paths the fixture plants, and the keys of a model row the public port publishes
/// none of.
const PRIVATE_DIR: &str = "/home/someone/models";
const PRIVATE_KEYS: [&str; 8] = [
    "file",
    "local_path",
    "backend_program",
    "hint",
    "model_ref",
    "performance_history",
    "traits",
    "capabilities",
];
/// The keys the package carries for one model row, and for the gateway: the whole of the public
/// contract, nothing beside it.
const PUBLIC_ROW_KEYS: [&str; 8] = [
    "aliases",
    "context_window",
    "effective_slots",
    "model_key",
    "parallel_slots",
    "roles",
    "slot_context",
    "slot_policy",
];
const GATEWAY_KEYS: [&str; 5] = ["address", "auth", "lan_exposed", "listening", "port"];

/// What the person asked to add to the default package.
#[derive(Clone, Copy, Default)]
pub(super) struct Asked {
    pub(super) history: bool,
    pub(super) logs: bool,
}

impl Asked {
    pub(super) const HISTORY: Self = Self {
        history: true,
        logs: false,
    };
    pub(super) const LOGS: Self = Self {
        history: false,
        logs: true,
    };
    pub(super) const ALL: Self = Self {
        history: true,
        logs: true,
    };
}

struct AcceptAll;

impl CatalogValidator for AcceptAll {
    fn validate(&self, _candidate: &Path) -> Result<(), Cause> {
        Ok(())
    }
}

/// The catalog of the fixture: a private weights directory, a credential reference in a model's
/// environment, and a secret-shaped argument in the preset and in the row.
fn catalog_text() -> String {
    format!(
        r#"
[settings]
default_model = "alpha"
default_preset = "balanced"
default_port = 8081
model_dir = "{PRIVATE_DIR}"
log_dir = "{PRIVATE_DIR}/logs"

[backends.llama-cpp]
kind = "llama-cpp"
program = "/home/someone/runtimes/llama/llama-server"

[presets.balanced]
args = ["--api-key", "{PRESET_VALUE}", "-c", "4096"]

[[models]]
key = "alpha"
display_name = "Alpha"
file = "{PRIVATE_DIR}/alpha.gguf"
alias = "a1"
purpose = "test"
context = 4096
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "Synthetic row"
args = ["--token", "{MODEL_ARG_VALUE}"]
env = ["HF_TOKEN=@credential:{CREDENTIAL_NAME}", "CUDA_DEVICE_ORDER=PCI_BUS_ID"]
"#
    )
}

/// The tail of the run's log: a start line carrying the **resolved** keyring value the launch gave
/// the backend, and a request line carrying a token-shaped header.
fn log_text() -> String {
    format!(
        "[2026-10-31 04:00:00] starting the backend for alpha\n\
         [2026-10-31 04:00:00] env HF_TOKEN={KEYRING_VALUE}\n\
         [2026-10-31 04:00:01] --> POST /v1/chat/completions authorization: Bearer {BEARER_VALUE}\n\
         [2026-10-31 04:00:02] loaded {PRIVATE_DIR}/alpha.gguf with 4096 tokens\n"
    )
}

/// The body of each route the package reads: the running status with a log directory below this
/// user's home, the inventory with the row's private keys, the gateway with a `token` key the real
/// read never has, and the call history.
pub(super) fn answers(home: &str) -> Vec<(String, String)> {
    vec![
        (
            "/status".into(),
            format!(r#"{{"state":"running","model":"alpha","log_dir":"{home}/logs"}}"#),
        ),
        (
            "/models".into(),
            format!(
                r#"{{"default_model":"alpha","models":[{{
                    "key":"alpha","display_name":"Alpha","file":"{PRIVATE_DIR}/alpha.gguf",
                    "local_path":"{PRIVATE_DIR}/alpha.gguf","alias":"a1","context":4096,
                    "backend_program":"/home/someone/runtimes/llama/llama-server",
                    "hint":"a note naming {HINT_VALUE}","parallel_slots":2,"slot_context":2048,
                    "effective_slots":2,"slot_policy":"split_evenly","traits":["{HINT_VALUE}"],
                    "model_ref":"org/alpha","performance_history":{{"model":"alpha"}}
                }}],"roles":{{"coder":{{"model":"alpha","mode":null}},
                    "writer":{{"model":"beta","mode":null}}}}}}"#
            ),
        ),
        (
            "/gateway".into(),
            format!(
                r#"{{"listening":true,"address":"127.0.0.1","port":8081,"auth":"token",
                    "lan_exposed":false,"token":"{GATEWAY_VALUE}"}}"#
            ),
        ),
        (
            "/requests".into(),
            format!(
                r#"{{"requests":[{{"id":1,"timestamp_ms":1,"method":"GET",
                    "path":"/status?api_key={HISTORY_VALUE}","status":200,"duration_ms":3}},
                    {{"id":2,"timestamp_ms":2,"method":"GET",
                    "path":"{PRIVATE_DIR}/models.toml","status":200,"duration_ms":1}}],"truncated":false}}"#
            ),
        ),
    ]
}

/// The current user's home, as the export reads it. The module is Unix-gated, so it is there.
pub(super) fn home() -> String {
    std::env::var_os("HOME")
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// A supervisor that answers the package's reads by route and keeps every request line it saw, so a
/// test can say what the export asked for and what it never asked for.
struct FakeDaemon {
    socket: PathBuf,
    requests: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl FakeDaemon {
    /// Binds `socket` and serves it until it is dropped.
    fn at(socket: &Path, answers: Vec<(String, String)>) -> Self {
        let _ = std::fs::remove_file(socket); // best effort: a stale socket is replaced on bind
        let listener = UnixListener::bind(socket).unwrap();
        listener.set_nonblocking(true).unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let answers = Arc::new(answers);
            let (requests, stop) = (Arc::clone(&requests), Arc::clone(&stop));
            std::thread::spawn(move || serve(&listener, &answers, &requests, &stop))
        };
        Self {
            socket: socket.to_path_buf(),
            requests,
            stop,
            thread: Some(thread),
        }
    }

    /// The request lines, in the order they arrived.
    fn lines(&self) -> Vec<String> {
        self.requests.lock_recover().clone()
    }

    /// The routes it was asked for, in order.
    fn routes(&self) -> Vec<String> {
        self.lines()
            .iter()
            .filter_map(|line| route_of(line))
            .collect()
    }
}

impl Drop for FakeDaemon {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = UnixStream::connect(&self.socket); // best effort: the connect wakes the accept loop
        if let Some(thread) = self.thread.take() {
            let _ = thread.join(); // best effort: a fake that outlives its test is not the subject
        }
    }
}

/// The fake's accept loop: answer every connection until the stop flag is set. A listener that
/// fails ends it, which is how a socket the test removed is noticed.
fn serve(
    listener: &UnixListener,
    answers: &[(String, String)],
    requests: &Mutex<Vec<String>>,
    stop: &AtomicBool,
) {
    loop {
        if stop.load(Ordering::SeqCst) {
            return;
        }
        match listener.accept() {
            Ok((stream, _)) => answer(stream, answers, requests),
            Err(source) if source.kind() == std::io::ErrorKind::WouldBlock => {
                // negative assertion: bounded observation window (the fake's accept poll)
                std::thread::sleep(ACCEPT_GRACE);
            }
            Err(_) => return,
        }
    }
}

/// One connection of the fake: read the request head, record it, answer its route. The read has its
/// own deadline, so a client that connects and sends nothing cannot park this thread.
fn answer(mut stream: UnixStream, answers: &[(String, String)], requests: &Mutex<Vec<String>>) {
    stream
        .set_read_timeout(Some(PATIENCE))
        .expect("a read deadline on the fake's connection");
    let Some(head) = read_head(&mut stream) else {
        return;
    };
    let line = head.lines().next().unwrap_or_default().to_owned();
    requests.lock_recover().push(line.clone());
    let Some(route) = route_of(&line) else { return };
    let known = answers.iter().any(|(path, _)| path == &route);
    let body = answers
        .iter()
        .find(|(path, _)| path == &route)
        .map(|(_, body)| body.clone())
        .unwrap_or_else(|| r#"{"ok":false,"error":"no answer for this route"}"#.into());
    let status = if known { "200 OK" } else { "404 Not Found" };
    let reply = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(reply.as_bytes()); // best effort: a client that left has nothing to read
}

/// The request bytes up to the end of the head, `None` when the peer sent nothing in time.
fn read_head(stream: &mut UnixStream) -> Option<String> {
    let mut bytes = Vec::new();
    let mut buffer = [0u8; 4096];
    loop {
        let read = stream.read(&mut buffer).ok()?;
        if read == 0 {
            return (!bytes.is_empty()).then(|| String::from_utf8_lossy(&bytes).into_owned());
        }
        bytes.extend_from_slice(&buffer[..read]);
        if bytes.windows(4).any(|window| window == b"\r\n\r\n") {
            return Some(String::from_utf8_lossy(&bytes).into_owned());
        }
    }
}

/// The path of a `GET /status HTTP/1.1` line, without its query.
fn route_of(line: &str) -> Option<String> {
    let mut words = line.split_whitespace();
    let _method = words.next()?;
    let path = words.next()?;
    Some(path.split('?').next()?.to_owned())
}

/// What a fixture is built from.
pub(super) struct Setup {
    /// The routes the fake daemon answers; `None` is no daemon behind the socket.
    pub(super) answers: Option<Vec<(String, String)>>,
    pub(super) validator: Arc<dyn CatalogValidator>,
    pub(super) catalog: String,
}

impl Setup {
    /// The standard daemon answers and catalog, checked by nothing.
    pub(super) fn standard() -> Self {
        Self {
            answers: Some(answers(&home())),
            validator: Arc::new(AcceptAll),
            catalog: catalog_text(),
        }
    }
}

/// A product root with a catalog, one log file and a supervisor that answers the package's reads.
pub(super) struct Fixture {
    pub(super) tmp: TempDir,
    pub(super) paths: ProductPaths,
    pub(super) service: ProductService,
    daemon: Option<FakeDaemon>,
}

impl Fixture {
    pub(super) fn new(label: &str) -> Self {
        Self::build(label, true)
    }

    /// The same root with no daemon behind its socket: a package is made from what is readable.
    fn without_daemon(label: &str) -> Self {
        Self::build(label, false)
    }

    fn build(label: &str, with_daemon: bool) -> Self {
        Self::with_setup(
            label,
            Setup {
                answers: with_daemon.then(|| answers(&home())),
                validator: Arc::new(AcceptAll),
                catalog: catalog_text(),
            },
        )
    }

    /// A root with the daemon answers, the validator and the catalog the test chose.
    pub(super) fn with_setup(label: &str, setup: Setup) -> Self {
        let tmp = TempDir::new(label);
        let paths = ProductPaths::from_root(tmp.join("app"));
        std::fs::create_dir_all(&paths.root).unwrap();
        let daemon = setup
            .answers
            .map(|answers| FakeDaemon::at(&paths.socket, answers));
        let service = ProductService::open_with_validator(
            paths.clone(),
            "unused-control-binary".into(),
            setup.validator,
        )
        .unwrap();
        service.save_catalog(&setup.catalog).unwrap();
        tmp.write("app/logs/model.log", log_text().as_bytes());
        Self {
            tmp,
            paths,
            service,
            daemon,
        }
    }

    fn job(&self) -> JobHandle {
        self.service
            .inner
            .jobs
            .create("diagnostics", self.tmp.join("job.log"))
    }

    pub(super) fn run(
        &self,
        destination: &Path,
        asked: Asked,
    ) -> Result<(Value, String), ProductError> {
        self.service.run_action(
            ProductAction::ExportDiagnostics {
                destination: destination.to_path_buf(),
                include_request_history: asked.history,
                include_logs: asked.logs,
            },
            &self.job(),
        )
    }

    /// A package in a folder of its own: the destination and the archive as it was written.
    pub(super) fn package(&self, asked: Asked, name: &str) -> (PathBuf, Vec<u8>) {
        let dir = self.tmp.join(name);
        std::fs::create_dir(&dir).unwrap();
        let destination = dir.join("diagnostics.zip");
        self.run(&destination, asked).unwrap();
        let bytes = std::fs::read(&destination).unwrap();
        (destination, bytes)
    }

    /// The routes the supervisor was asked for, in order.
    pub(super) fn routes(&self) -> Vec<String> {
        self.daemon
            .as_ref()
            .map(FakeDaemon::routes)
            .unwrap_or_default()
    }

    /// The request lines the supervisor saw, in order.
    fn lines(&self) -> Vec<String> {
        self.daemon
            .as_ref()
            .map(FakeDaemon::lines)
            .unwrap_or_default()
    }
}

/// Every entry of the archive: its name and its text.
pub(super) fn entries(bytes: &[u8]) -> Vec<(String, String)> {
    let mut reader = ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..reader.len())
        .map(|index| {
            let mut file = reader.by_index(index).unwrap();
            let name = file.name().unwrap().into_owned();
            let mut text = String::new();
            file.read_to_string(&mut text).unwrap();
            (name, text)
        })
        .collect()
}

pub(super) fn names(bytes: &[u8]) -> BTreeSet<String> {
    entries(bytes).into_iter().map(|(name, _)| name).collect()
}

pub(super) fn part(bytes: &[u8], name: &str) -> String {
    entries(bytes)
        .into_iter()
        .find(|(entry, _)| entry == name)
        .map(|(_, text)| text)
        .unwrap_or_default()
}

/// The whole package as text: every entry, so one assertion covers all of it.
pub(super) fn whole(bytes: &[u8]) -> String {
    entries(bytes)
        .into_iter()
        .map(|(_, text)| text)
        .collect::<Vec<_>>()
        .join("\n")
}

fn mode_of(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn the_sources_of_the_package_hold_every_canary() {
    let fixture = Fixture::new("diag-sources");
    let catalog = std::fs::read_to_string(&fixture.paths.catalog).unwrap();
    let log = std::fs::read_to_string(fixture.paths.logs.join("model.log")).unwrap();
    let answers = answers(&home());
    let reply_of = |route: &str| {
        answers
            .iter()
            .find(|(path, _)| path == route)
            .map(|(_, body)| body.clone())
            .unwrap_or_default()
    };

    for canary in [PRESET_VALUE, MODEL_ARG_VALUE, CREDENTIAL_NAME, PRIVATE_DIR] {
        assert!(catalog.contains(canary), "the catalog plants {canary}");
    }
    for canary in [KEYRING_VALUE, BEARER_VALUE] {
        assert!(log.contains(canary), "the log plants {canary}");
    }
    assert!(
        reply_of("/models").contains(HINT_VALUE),
        "the row plants {HINT_VALUE}"
    );
    assert!(
        reply_of("/gateway").contains(GATEWAY_VALUE),
        "the gateway reply plants {GATEWAY_VALUE}"
    );
    assert!(
        reply_of("/status").contains(&home()),
        "the status plants this user's home"
    );
    assert!(
        reply_of("/requests").contains(HISTORY_VALUE)
            && reply_of("/requests").contains(PRIVATE_DIR),
        "the history plants a secret-shaped value and a private path"
    );
}

#[test]
fn no_planted_secret_appears_anywhere_in_the_archive() {
    let fixture = Fixture::new("diag-secrets");
    let (_destination, bytes) = fixture.package(Asked::ALL, "out");
    let package = whole(&bytes);

    for canary in ALL_CANARIES {
        assert!(
            !package.contains(canary),
            "{canary} left the package: {package}"
        );
        let raw = String::from_utf8_lossy(&bytes);
        assert!(!raw.contains(canary), "{canary} is in the archive bytes");
    }
    assert!(
        !package.contains("@credential:"),
        "no credential reference is carried: {package}"
    );
    // The removal is the scrubber's doing, not an empty source: the lines it cut are still there.
    assert!(part(&bytes, "logs/model.log").contains("HF_TOKEN=[removed]"));
    assert!(part(&bytes, "logs/model.log").contains("Bearer [removed]"));
    let configuration = part(&bytes, "configuration.json");
    assert!(
        configuration.contains("\"key\": \"alpha\""),
        "the typed view of the configuration is there, not an empty part: {configuration}"
    );
    assert!(
        !configuration.contains("--api-key")
            && !configuration.contains('@')
            && !configuration.contains("log_dir"),
        "the view dropped the credential references, the secret arguments and the log directory: {configuration}"
    );
}

#[test]
fn home_directory_is_replaced() {
    let fixture = Fixture::new("diag-home");
    let (_destination, bytes) = fixture.package(Asked::default(), "out");

    assert!(
        !whole(&bytes).contains(&home()),
        "the home is collapsed in every part"
    );
    assert!(
        part(&bytes, "status.json").contains("~/logs"),
        "the status names its log directory under ~: {}",
        part(&bytes, "status.json")
    );
    assert_eq!(
        collapsed("/home/someone/models/alpha.gguf", "/home/someone"),
        "~/models/alpha.gguf"
    );
    assert_eq!(
        collapsed("/data/modelsx/a", "/data/models"),
        "/data/modelsx/a",
        "a directory whose name merely begins like the home is not collapsed"
    );
    assert_eq!(
        collapsed("/home/someone/logs", "/home/someone"),
        "~/logs",
        "the placeholder home of the fixture is collapsed at its separator"
    );
    assert_eq!(
        collapsed("D:\\Models\\alpha.gguf", "D:\\Models"),
        "~/alpha.gguf"
    );
    assert_eq!(
        collapsed("D:/Models/alpha.gguf", "D:\\Models"),
        "~/alpha.gguf"
    );
}

/// `text` with the placeholder home `home` collapsed.
fn collapsed(text: &str, home: &str) -> String {
    Home::of(&[PathBuf::from(home)]).collapse(text)
}

#[test]
fn request_history_is_excluded_unless_asked() {
    let fixture = Fixture::new("diag-history");

    let (_destination, kept_out) = fixture.package(Asked::default(), "off");
    let names_off = names(&kept_out);
    assert!(!names_off.contains("request-history.json"), "{names_off:?}");
    assert!(
        !fixture.routes().contains(&"/requests".into()),
        "the history is not even read: {:?}",
        fixture.routes()
    );

    let (_destination, asked_for) = fixture.package(Asked::HISTORY, "on");
    let names_on = names(&asked_for);
    assert!(names_on.contains("request-history.json"), "{names_on:?}");
    assert!(
        fixture.routes().contains(&"/requests".into()),
        "the read happened when it was asked for"
    );
    assert!(part(&asked_for, "request-history.json").contains("GET"));
}

#[test]
fn the_archive_is_written_atomically_and_private() {
    let fixture = Fixture::new("diag-write");
    let dir = fixture.tmp.join("out");
    std::fs::create_dir(&dir).unwrap();
    let destination = dir.join("diagnostics.zip");

    fixture.run(&destination, Asked::LOGS).unwrap();

    assert_eq!(
        mode_of(&destination),
        0o600,
        "the package is private to its user"
    );
    assert_eq!(
        entry_names(&dir),
        ["diagnostics.zip"],
        "no temporary file is left beside it"
    );
    let listed = names(&std::fs::read(&destination).unwrap());
    for wanted in [
        "manifest.json",
        "metadata.json",
        "status.json",
        "models.json",
        "gateway.json",
        "doctor.json",
        "hardware.json",
        "configuration.json",
        "logs/model.log",
    ] {
        assert!(
            listed.contains(wanted),
            "{wanted} is part of the package: {listed:?}"
        );
    }

    let before = std::fs::read(&destination).unwrap();
    let error = fixture.run(&destination, Asked::LOGS).unwrap_err();
    assert!(
        matches!(error, ProductError::ExportExists { .. }),
        "{error}"
    );
    assert_eq!(
        std::fs::read(&destination).unwrap(),
        before,
        "a second export never overwrites what is there"
    );
}

#[test]
fn a_missing_destination_directory_is_a_typed_error() {
    let fixture = Fixture::new("diag-folder");
    let folder = fixture.tmp.join("nowhere");
    let destination = folder.join("diagnostics.zip");

    let error = fixture.run(&destination, Asked::LOGS).unwrap_err();

    assert!(
        matches!(error, ProductError::ExportFolderMissing { .. }),
        "{error}"
    );
    assert_eq!(
        error.to_string(),
        format!("export folder {} does not exist", folder.display())
    );
    assert!(!folder.exists(), "the export makes no folder of its own");
}

#[test]
fn export_does_not_start_or_stop_anything() {
    let fixture = Fixture::new("diag-quiet");
    let catalog_before = std::fs::read(&fixture.paths.catalog).unwrap();
    let staging = fixture.paths.staging.clone();

    let (_destination, _bytes) = fixture.package(Asked::ALL, "out");

    for line in fixture.lines() {
        assert!(line.starts_with("GET "), "the package only reads: {line}");
    }
    for route in fixture.routes() {
        assert!(
            matches!(
                route.as_str(),
                "/status" | "/models" | "/gateway" | "/requests"
            ),
            "{route} is a read the package has no use for"
        );
    }
    assert!(
        !fixture.service.owns_supervisor(),
        "no supervisor was started"
    );
    assert_eq!(
        std::fs::read(&fixture.paths.catalog).unwrap(),
        catalog_before,
        "the catalog is left as it was"
    );
    assert_eq!(
        entry_names(&staging),
        Vec::<String>::new(),
        "the doctor's scratch copy is removed"
    );
}

#[test]
fn the_model_rows_are_the_public_allowlist_and_nothing_private() {
    let fixture = Fixture::new("diag-rows");
    let (_destination, bytes) = fixture.package(Asked::default(), "out");
    let public: BTreeSet<String> = protocol_public_row_keys();

    for key in PUBLIC_ROW_KEYS {
        assert!(
            public.contains(key),
            "{key} is a public key, so the package may carry it"
        );
    }
    let document: Value = serde_json::from_str(&part(&bytes, "models.json")).unwrap();
    let rows = document["models"].as_array().unwrap();
    assert_eq!(
        rows.len(),
        1,
        "the model list of the package: {}",
        part(&bytes, "models.json")
    );
    let row = rows[0].as_object().unwrap();
    for key in row.keys() {
        assert!(
            public.contains(key),
            "{key} is no key of the public row: {row:?}"
        );
    }
    assert_eq!(row["model_key"], json!("alpha"));
    assert_eq!(row["context_window"], json!(4096));
    assert_eq!(row["aliases"], json!(["a1"]));
    assert_eq!(
        row["roles"],
        json!(["coder"]),
        "only the role that resolves to this model"
    );
    assert_eq!(row["slot_policy"], json!("split_evenly"));

    let models = part(&bytes, "models.json");
    for private in PRIVATE_KEYS {
        assert!(
            !models.contains(private),
            "{private} is a private key of the row: {models}"
        );
    }
    assert!(!models.contains(HINT_VALUE) && !models.contains(PRIVATE_DIR));
}

/// The keys of the public row of the inference port: the allowlist the package's rows are held to,
/// read from `protocol::routing::PublicModelRow` by the module that writes them.
fn protocol_public_row_keys() -> BTreeSet<String> {
    super::diagnostics::public_row_keys()
}

#[test]
fn the_gateway_part_names_the_mode_and_carries_no_token_key() {
    let fixture = Fixture::new("diag-gateway");
    let (_destination, bytes) = fixture.package(Asked::default(), "out");
    let documented: BTreeSet<String> =
        crate::protocol::to_value(&crate::protocol::gateway::GatewayDto::default())
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
    assert_eq!(
        documented,
        GATEWAY_KEYS.iter().map(|key| (*key).to_string()).collect(),
        "the gateway keys of the package are the read's own five"
    );

    let text = part(&bytes, "gateway.json");
    let document: Value = serde_json::from_str(&text).unwrap();
    let keys: BTreeSet<String> = document.as_object().unwrap().keys().cloned().collect();
    assert_eq!(keys, documented);
    assert_eq!(
        document["auth"],
        json!("token"),
        "the mode is named, its value never"
    );
    assert!(
        !text.contains(GATEWAY_VALUE),
        "the token of the reply is gone: {text}"
    );
}

#[test]
fn a_daemon_that_answers_nothing_still_makes_a_package() {
    let fixture = Fixture::without_daemon("diag-no-daemon");

    let (_destination, bytes) = fixture.package(Asked::ALL, "out");

    for name in [
        "status.json",
        "models.json",
        "gateway.json",
        "request-history.json",
    ] {
        assert!(
            part(&bytes, name).contains("unavailable"),
            "{name} says the daemon answered nothing: {}",
            part(&bytes, name)
        );
    }
    assert!(part(&bytes, "configuration.json").contains("\"balanced\""));
    assert!(part(&bytes, "manifest.json").contains("request_history"));
    assert!(part(&bytes, "hardware.json").contains("\"os\""));
}

#[test]
fn the_scrubber_removes_secret_shaped_values_and_keeps_the_rest() {
    let none = &Home::none();

    assert_eq!(
        scrub_text("env HF_TOKEN=ib_test_keyring_value", none),
        "env HF_TOKEN=[removed]"
    );
    assert_eq!(
        scrub_text(
            "--> POST /v1/chat authorization: Bearer ib_test_bearer_value",
            none
        ),
        "--> POST /v1/chat authorization: Bearer [removed]"
    );
    assert_eq!(
        scrub_text("token = ib_test_model_arg", none),
        "token = [removed]",
        "a key, its separator and its value on three words: the value goes, the rest stays"
    );
    assert!(
        !scrub_text("env = [\"HF_TOKEN=@credential:hf-token\"]", none).contains("hf-token"),
        "a credential reference names an item of the keyring: {}",
        scrub_text("env = [\"HF_TOKEN=@credential:hf-token\"]", none)
    );
    assert_eq!(
        scrub_text(
            "purpose = \"test\"\ncapabilities = [\"coding\"]\nmodel_key = \"alpha\"",
            none
        ),
        "purpose = \"test\"\ncapabilities = [\"coding\"]\nmodel_key = \"alpha\""
    );
    assert_eq!(
        scrub_text("model_ref = \"org/alpha\"", none),
        "model_ref = \"org/alpha\"",
        "a reference is not a secret, and the scrubber does not eat it here"
    );
}

#[test]
fn the_log_part_is_the_last_lines_of_the_file() {
    let fixture = Fixture::new("diag-tail");
    let long = (0..500)
        .map(|line| format!("line {line}"))
        .collect::<Vec<_>>()
        .join("\n");
    fixture.tmp.write("app/logs/long.log", long.as_bytes());

    let (_destination, bytes) = fixture.package(Asked::LOGS, "out");
    let part = part(&bytes, "logs/long.log");
    let kept: Vec<&str> = part.lines().skip(1).collect();

    assert_eq!(kept.len(), LOG_TAIL_LINES);
    assert_eq!(
        kept.first().copied(),
        Some("line 300"),
        "the newest lines are kept"
    );
    assert!(
        part.starts_with("... 300 earlier lines dropped ..."),
        "{part}"
    );
    assert!(
        !part.contains("line 299"),
        "the dropped lines are not in the package"
    );
}

#[test]
fn the_scrubber_removes_a_token_shaped_word_wherever_it_stands() {
    let none = &Home::none();

    assert_eq!(
        scrub_text("GET /v1/models glpat-ibtestlongshapedword", none),
        "GET /v1/models [removed]"
    );
    assert_eq!(
        scrub_text("a line with no secret in it at all", none),
        "a line with no secret in it at all"
    );
}

#[test]
fn the_json_scrubber_removes_a_secret_key_and_keeps_the_shape() {
    let value = json!({
        "gateway_token": "ib_test_value",
        "model": "alpha",
        "nested": {"api_key": "x", "ok": true, "path": "/home/someone/models/a.gguf"}
    });

    let scrubbed = scrub_json(&value, &Home::of(&[PathBuf::from("/home/someone")]));

    assert_eq!(scrubbed["gateway_token"], json!("[removed]"));
    assert_eq!(scrubbed["nested"]["api_key"], json!("[removed]"));
    assert_eq!(scrubbed["model"], json!("alpha"));
    assert_eq!(scrubbed["nested"]["ok"], json!(true));
    assert_eq!(scrubbed["nested"]["path"], json!("~/models/a.gguf"));
}
