#![allow(clippy::unwrap_used, clippy::expect_used)] // a failed unwrap is the test failing
#![cfg(unix)]

//! Regression tests for the control transport that need a real daemon process.
use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

mod common;
#[path = "../src/test_ports.rs"]
mod test_ports;

use common::tempdir::TempDir;

/// The public port of the daemon this fixture starts, and the backend port derived from it: the
/// pool's claimed pair, because the numbers go into the config file a **child** daemon binds; a
/// port the kernel chose at the ask is not one a child can be told about.
fn fixture_port() -> u16 {
    test_ports::reserve_gateway_port_claimed(true)
}

struct Fixture {
    dir: TempDir,
    config_path: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        // Socket paths must stay below SUN_LEN, so the fixture lives in the
        // short system temp dir, never in a deeper scratch location.
        let dir = TempDir::new("transport");
        fs::write(dir.join("primary.gguf"), b"weights").unwrap();
        fs::write(dir.join("safe.gguf"), b"weights").unwrap();
        let port = fixture_port();
        let mut input = format!(
            r#"
[settings]
default_model = "primary"
fallback_model = "safe"
default_preset = "balanced"
default_port = {port}
model_dir = {dir:?}

[backends.llama-cpp]
kind = "llama-cpp"
program = "/bin/true"
"#,
            dir = dir.path().display()
        );
        for key in ["primary", "safe"] {
            input.push_str(&format!(
                r#"
[[models]]
key = "{key}"
file = "{key}.gguf"
alias = "{key}"
purpose = "test"
context = 4096
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
hint = "test"
args = []
"#
            ));
        }
        let config_path = dir.join("catalog.toml");
        fs::write(&config_path, input).unwrap();
        Self { dir, config_path }
    }

    /// Starts the daemon with the fixture directory as its working directory.
    fn spawn_daemon(&self, socket_argument: &str) -> Child {
        Command::new(env!("CARGO_BIN_EXE_ib"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env(
                "INFERENCE_BRAIN_HIBERNATION_FILE",
                self.dir.join("hibernation.json"),
            )
            .current_dir(self.dir.path())
            .arg("--config")
            .arg(&self.config_path)
            .args(["daemon", "--idle"])
            .args(["--socket", socket_argument])
            .arg("--log-dir")
            .arg(self.dir.join("logs"))
            .arg("--last-model-file")
            .arg(self.dir.join("last-model"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    }
}

fn request(socket: &Path, request: &str) -> Option<String> {
    let mut stream = UnixStream::connect(socket).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
    stream.write_all(request.as_bytes()).ok()?;
    stream.shutdown(std::net::Shutdown::Write).ok()?;
    let mut response = String::new();
    stream.read_to_string(&mut response).ok()?;
    Some(response)
}

/// Waits for the daemon to answer `GET /status` or to exit, whichever is first.
fn wait_for_status(daemon: &mut Child, socket: &Path, timeout: Duration) -> Option<String> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(response) = request(socket, "GET /status HTTP/1.1\r\n\r\n")
            && response.starts_with("HTTP/1.1 200 ")
        {
            return Some(response);
        }
        if daemon.try_wait().unwrap().is_some() || Instant::now() >= deadline {
            return None;
        }
        thread::sleep(Duration::from_millis(50));
    }
}

fn stop_daemon(mut daemon: Child, socket: &Path) -> String {
    let _ = request(
        socket,
        "POST /shutdown HTTP/1.1\r\nContent-Length: 0\r\n\r\n",
    );
    let deadline = Instant::now() + Duration::from_secs(15);
    while daemon.try_wait().unwrap().is_none() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(50));
    }
    if daemon.try_wait().unwrap().is_none() {
        let _ = daemon.kill();
    }
    let output = daemon.wait_with_output().unwrap();
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn daemon_binds_a_bare_socket_filename_in_the_working_directory() {
    let fixture = Fixture::new();
    let socket = fixture.dir.join("control.sock");
    let mut daemon = fixture.spawn_daemon("control.sock");
    let status = wait_for_status(&mut daemon, &socket, Duration::from_secs(10));
    let stderr = stop_daemon(daemon, &socket);
    assert!(
        status.is_some(),
        "daemon did not answer on a bare socket filename; stderr: {stderr}"
    );
    assert!(
        fixture.dir.join("control.sock.lock").exists(),
        "daemon lock is not next to the socket in the working directory; stderr: {stderr}"
    );
}
