//! The native-slot fixture of this module's tests: a loopback server that answers the slot's
//! save and restore, a `CacheLaunch` built over it, a request identity built from a prompt, and
//! the disk-backed directory the archive insists on. Each item is the parent test module's, and
//! reaches the module under test through the `use super::*` below.

use super::*;

pub(super) fn disk_temp() -> TempDir {
    TempDir::new_in(&target_dir(), "conversation")
}
#[allow(clippy::needless_pass_by_value)] // every call site hands over a fresh `json!` literal
pub(super) fn request(id: Option<&str>, messages: serde_json::Value) -> Arc<RequestContext> {
    // The live context is **shared**, not copied: the fixture hands out the same shape the
    // preparation does, an `Arc` an `Active` clone takes a pointer to (R-M3-56).
    Arc::new(
        RequestContext::from_request(
            "/v1/chat/completions",
            id,
            serde_json::json!({"messages":messages,"stream":true})
                .to_string()
                .as_bytes(),
        )
        .unwrap(),
    )
}
pub(super) fn launch(dir: &std::path::Path, port: u16) -> CacheLaunch {
    launch_with_args(dir, port, &[], crate::backend_kind::BackendKind::LlamaCpp)
}
pub(super) fn launch_with_args(
    dir: &Path,
    port: u16,
    extra: &[&str],
    backend: crate::backend_kind::BackendKind,
) -> CacheLaunch {
    crate::prompt_cache::prepare_conversations(
        crate::config::PromptCacheSettings {
            enabled: false,
            dir: dir.into(),
            timeout: Duration::from_secs(2),
            max_entries: 1,
            max_bytes: 64 * 1024,
        },
        &crate::testkit::plan_of(&crate::launch::LaunchCommand {
            program: "/missing/native".into(),
            args: vec![
                "--parallel".into(),
                "1".into(),
                "--slot-save-path".into(),
                dir.display().to_string(),
            ]
            .into_iter()
            .chain(extra.iter().map(|s| s.to_string()))
            .collect(),
            env: vec![],
            model_key: "same-model".into(),
            port: Port::from(port),
            backend,
            backend_label: "fixture".into(),
        }),
    )
}
/// The fake backend's side of a `Native`: answers `actions` slot requests, one connection
/// each.
pub(super) struct NativeServer {
    listener: TcpListener,
    dir: PathBuf,
    save: SaveBehaviour,
    log: Arc<Mutex<Vec<String>>>,
    live: Arc<Mutex<Vec<u8>>>,
}
impl NativeServer {
    fn run(self, actions: usize) {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        for _ in 0..actions {
            let mut socket = accept_before(&self.listener, deadline);
            let (head, value) = read_request(&mut socket);
            let name = value["filename"].as_str().unwrap();
            let action = slot_action(&head);
            self.log.lock_recover().push(action.into());
            let (status, body) = self.answer(action, name);
            write!(
                socket,
                "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    }
    /// The refusal of a save, after locking the directory when the behaviour says so.
    fn refuse(&self) -> (u16, String) {
        if self.save == SaveBehaviour::RefuseAfterLockingDirectory {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&self.dir, fs::Permissions::from_mode(0o555)).unwrap();
        }
        (500, "{\"error\":\"capture refused\"}".to_string())
    }
    fn answer(&self, action: &str, name: &str) -> (u16, String) {
        if action == "save" && self.save != SaveBehaviour::Serve {
            return self.refuse();
        }
        if action == "save" {
            fs::write(self.dir.join(name), self.live.lock_recover().as_slice()).unwrap();
            fs::write(self.dir.join(format!("{name}.ckpt")), b"companion").unwrap();
        } else {
            *self.live.lock_recover() = fs::read(self.dir.join(name)).unwrap();
        }
        let size = fs::metadata(self.dir.join(name)).unwrap().len();
        (
            200,
            serde_json::json!({"n_saved":1,"n_restored":1,"n_written":size,"n_read":size})
                .to_string(),
        )
    }
}
/// The slot action a request head asks for.
pub(super) fn slot_action(head: &str) -> &'static str {
    if head.contains("action=save") {
        "save"
    } else {
        "restore"
    }
}
/// Accepts the next connection, failing the test when none arrives before `deadline`.
pub(super) fn accept_before(
    listener: &TcpListener,
    deadline: std::time::Instant,
) -> std::net::TcpStream {
    loop {
        match listener.accept() {
            Ok((socket, _)) => return socket,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                assert!(
                    std::time::Instant::now() < deadline,
                    "missing native action"
                );
                thread::sleep(Duration::from_millis(2));
            }
            Err(e) => panic!("{e}"),
        }
    }
}
/// Reads one HTTP request off `socket`: its head and its JSON body.
pub(super) fn read_request(socket: &mut std::net::TcpStream) -> (String, serde_json::Value) {
    socket
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let (head, body) = crate::testkit::read_stream_request(socket);
    (head, serde_json::from_slice(&body).unwrap())
}
pub(super) struct Native {
    pub(super) port: u16,
    pub(super) log: Arc<Mutex<Vec<String>>>,
    pub(super) live: Arc<Mutex<Vec<u8>>>,
    pub(super) thread: Option<thread::JoinHandle<()>>,
}
/// How the fake backend answers a save request.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SaveBehaviour {
    /// Writes the live state to the named file.
    Serve,
    /// Answers `500`.
    Refuse,
    /// Answers `500` after making the directory read-only.
    RefuseAfterLockingDirectory,
}
impl Native {
    pub(super) fn new(dir: PathBuf, actions: usize, fail_save: bool) -> Self {
        let save = if fail_save {
            SaveBehaviour::Refuse
        } else {
            SaveBehaviour::Serve
        };
        Self::build(dir, actions, save)
    }
    /// Refuses the save after making `dir` read-only, so the claim of the finished export
    /// cannot be written.
    #[cfg(unix)]
    pub(super) fn refusing_save_in_a_locked_directory(dir: PathBuf) -> Self {
        Self::build(dir, 1, SaveBehaviour::RefuseAfterLockingDirectory)
    }
    pub(super) fn build(dir: PathBuf, actions: usize, save: SaveBehaviour) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let log = Arc::new(Mutex::new(Vec::new()));
        let live = Arc::new(Mutex::new(b"live-A".to_vec()));
        let server = NativeServer {
            listener,
            dir,
            save,
            log: log.clone(),
            live: live.clone(),
        };
        let thread = thread::spawn(move || server.run(actions));
        Self {
            port,
            log,
            live,
            thread: Some(thread),
        }
    }
    pub(super) fn join(mut self) {
        self.thread.take().unwrap().join().unwrap();
    }
}
