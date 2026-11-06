#![allow(clippy::unwrap_used, clippy::expect_used)] // a failed unwrap is the test failing
#![cfg(unix)]

//! The daemon of an app whose owner has died. The owner reads the daemon's standard error through
//! a pipe to learn why a start failed; when the owner crashes or is killed, the read end closes,
//! and the daemon (which `PR_SET_PDEATHSIG` asks to stop with a SIGTERM) must still stop cleanly:
//! exit 0, remove its socket and take its model server's process group down. A daemon that wrote
//! a line to a pipe nobody reads used to panic on the first one (`eprintln!` on `EPIPE`) before it
//! stopped anything, leaving the socket and the model's group behind.
//!
//! Two cases. A daemon started with `--release-stderr`, as the app starts it, hands the pipe back
//! once it serves, so the reader sees the end while the daemon lives. A daemon that kept the pipe
//! (an older app, or the window before it has served) must survive its closing all the same.
//! The real `ib` runs a bash model server; nothing here starts a real model.
use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

mod common;
#[path = "../src/test_ports.rs"]
mod test_ports;

use common::tempdir::TempDir;
use common::wait::{PATIENCE, wait_for, wait_until};

struct Fixture {
    dir: TempDir,
    socket: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        // Short path: the socket must stay below SUN_LEN.
        let dir = TempDir::new("own");
        fs::write(dir.join("primary.gguf"), b"weights").unwrap();
        // A model server with a worker of its own in its group, as vLLM has: both pids are
        // written, and both must be gone after the stop.
        let backend = dir.join("backend.sh");
        fs::write(
            &backend,
            format!(
                "#!/bin/sh\necho $$ > {pid}\nsleep 300 &\necho $! > {worker}\nwait\n",
                pid = dir.join("backend.pid").display(),
                worker = dir.join("worker.pid").display()
            ),
        )
        .unwrap();
        fs::set_permissions(&backend, fs::Permissions::from_mode(0o755)).unwrap();
        let port = test_ports::reserve_gateway_port_claimed(true);
        let catalog = format!(
            r#"
[settings]
default_model = "primary"
default_preset = "balanced"
default_port = {port}
model_dir = {dir:?}
prompt_cache = false

[backends.llama-cpp]
kind = "llama-cpp"
program = {backend:?}

[presets.balanced]
args = []

[[models]]
key = "primary"
file = "primary.gguf"
alias = "primary"
purpose = "test"
context = 4096
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
hint = "test"
args = []
"#,
            dir = dir.path().display(),
            backend = backend.display()
        );
        fs::write(dir.join("catalog.toml"), catalog).unwrap();
        let socket = dir.join("c.sock");
        Self { dir, socket }
    }

    /// The real `ib daemon --idle` with its standard error piped, as the app starts it.
    fn spawn_daemon(&self, release_stderr: bool) -> Child {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ib"));
        command
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.dir.path())
            .env(
                "INFERENCE_BRAIN_HIBERNATION_FILE",
                self.dir.join("hibernation.json"),
            )
            .arg("--config")
            .arg(self.dir.join("catalog.toml"))
            .args(["daemon", "--idle", "--socket"])
            .arg(&self.socket)
            .arg("--last-model-file")
            .arg(self.dir.join("last-model"))
            .arg("--log-dir")
            .arg(self.dir.join("logs"));
        if release_stderr {
            command.arg("--release-stderr");
        }
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    }

    fn pid_of(&self, file: &str) -> u32 {
        wait_for(&format!("{file} to be written"), PATIENCE, || {
            fs::read_to_string(self.dir.join(file))
                .ok()
                .and_then(|text| text.trim().parse().ok())
        })
    }
}

fn request(socket: &Path, request: &str) -> Option<String> {
    let mut stream = UnixStream::connect(socket).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    stream.write_all(request.as_bytes()).ok()?;
    stream.shutdown(std::net::Shutdown::Write).ok()?;
    let mut response = String::new();
    // a reply that does not come in time is not needed: the daemon goes on with what it was asked
    let _ = stream.read_to_string(&mut response);
    Some(response)
}

fn wait_for_status(socket: &Path) {
    wait_for("the daemon to answer", PATIENCE, || {
        request(socket, "GET /status HTTP/1.1\r\nContent-Length: 0\r\n\r\n")
            .filter(|response| response.starts_with("HTTP/1.1 200 "))
    });
}

/// Asks the daemon for its model: the model server and its worker are then running.
fn start_the_model(fixture: &Fixture) {
    let body = r#"{"model":"primary","override":true}"#;
    let _ = request(
        &fixture.socket,
        &format!(
            "POST /switch HTTP/1.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        ),
    );
    fixture.pid_of("backend.pid");
    fixture.pid_of("worker.pid");
}

fn alive(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
        && !fs::read_to_string(format!("/proc/{pid}/stat"))
            .unwrap_or_default()
            .contains(") Z ")
}

/// What the stop that the owner's death sets off must do, whatever became of the pipe.
fn assert_clean_stop(fixture: &Fixture, mut daemon: Child) {
    let backend = fixture.pid_of("backend.pid");
    let worker = fixture.pid_of("worker.pid");
    let pid = libc::pid_t::try_from(daemon.id()).unwrap();
    // SAFETY: `kill` takes no pointers; `daemon` is a child this test spawned and has not waited
    // for, so its pid is still reserved and names no other process.
    unsafe {
        libc::kill(pid, libc::SIGTERM);
    }
    let status = wait_for("the daemon to exit", PATIENCE, || {
        daemon.try_wait().unwrap()
    });

    assert_eq!(
        status.code(),
        Some(0),
        "the stop panicked or failed: {status:?}"
    );
    assert!(
        !fixture.socket.exists(),
        "the control socket was left behind"
    );
    wait_until("the model server to be gone", PATIENCE, || !alive(backend));
    wait_until("the model server's worker to be gone", PATIENCE, || {
        !alive(worker)
    });
}

#[test]
fn a_daemon_that_released_standard_error_closes_the_pipe_once_it_serves_and_stops_cleanly() {
    let fixture = Fixture::new();
    let mut daemon = fixture.spawn_daemon(true);
    wait_for_status(&fixture.socket);

    // The reader reaches the end while the daemon lives: the pipe is closed on the daemon's side.
    let mut stderr = daemon.stderr.take().unwrap();
    let (ended, hear) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut said = String::new();
        let _ = stderr.read_to_string(&mut said);
        let _ = ended.send(said);
    });
    hear.recv_timeout(PATIENCE)
        .expect("the pipe stayed open after the daemon served: standard error was not released");
    reader.join().unwrap();
    assert!(
        daemon.try_wait().unwrap().is_none(),
        "the daemon is still running when its reader sees the end"
    );

    start_the_model(&fixture);
    assert_clean_stop(&fixture, daemon);
}

#[test]
fn a_daemon_whose_owner_died_with_the_pipe_still_open_stops_cleanly() {
    let fixture = Fixture::new();
    let mut daemon = fixture.spawn_daemon(false);
    wait_for_status(&fixture.socket);
    start_the_model(&fixture);

    // The owner dies: the read end of the daemon's standard error closes. The daemon's next line
    // on it is a broken pipe.
    drop(daemon.stderr.take());

    assert_clean_stop(&fixture, daemon);
}
