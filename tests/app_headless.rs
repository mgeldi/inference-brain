#![allow(clippy::unwrap_used, clippy::expect_used)] // a failed unwrap is the test failing
#![cfg(unix)]

//! The tray app without D-Bus (`app --no-tray`): it owns an idle daemon, leaves nothing
//! behind on quit, and takes the daemon down with it when it is killed.
use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

mod common;
#[path = "../src/test_ports.rs"]
mod test_ports;

use common::tempdir::TempDir;
use common::wait::{PATIENCE, wait_for};

/// Send `signal` to a child this test spawned.
fn signal(child: &Child, number: libc::c_int) {
    let pid =
        libc::pid_t::try_from(child.id()).expect("a process id the kernel handed out fits pid_t");
    // SAFETY: `kill` takes no pointers; `child` is a process this test spawned and has not yet
    // waited for (every caller signals before its `wait`), so its pid is still reserved and cannot
    // name another process; a pid the kernel hands to a child is above 1.
    unsafe {
        libc::kill(pid, number);
    }
}

/// The public port of the daemon this fixture starts, and the backend port derived from it: the
/// pool's claimed pair, because the numbers are written into the config the **child** daemon
/// reads and binds — the app owns a daemon process, so nothing here can bind them at the ask.
/// The pair draw marks both and claims both slices for this process, so no other test of it is
/// handed either number while the daemon lives.
fn fixture_port() -> u16 {
    test_ports::reserve_gateway_port_claimed(true)
}

struct Fixture {
    dir: TempDir,
    socket: PathBuf,
    app_config: PathBuf,
    log: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        // Short path: the socket must stay below SUN_LEN.
        let dir = TempDir::new("app");
        fs::write(dir.join("primary.gguf"), b"weights").unwrap();
        // A backend that records every launch: an idle daemon must never run it.
        let log = dir.join("launches.log");
        let backend = dir.join("backend.sh");
        fs::write(
            &backend,
            format!("#!/bin/sh\necho launch >> {}\nsleep 60\n", log.display()),
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&backend, fs::Permissions::from_mode(0o755)).unwrap();
        let port = fixture_port();
        let catalog = format!(
            r#"
[settings]
default_model = "primary"
default_preset = "balanced"
default_port = {port}
model_dir = {dir:?}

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
        let app_config = dir.join("app.toml");
        fs::write(
            &app_config,
            format!(
                "config = {:?}\nworkdir = {:?}\nlog_dir = {:?}\nlast_model_file = {:?}\nsocket = {:?}\nautostart = true\n",
                dir.join("catalog.toml"),
                dir.path(),
                dir.join("logs"),
                dir.join("last-model"),
                socket
            ),
        )
        .unwrap();
        Self {
            dir,
            socket,
            app_config,
            log,
        }
    }

    fn spawn_app(&self) -> Child {
        self.spawn_app_with(&[])
    }

    /// The app with `flags` among its own, as a session start passes them.
    fn spawn_app_with(&self, flags: &[&str]) -> Child {
        Command::new(env!("CARGO_BIN_EXE_ib"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env(
                "INFERENCE_BRAIN_HIBERNATION_FILE",
                self.dir.join("hibernation.json"),
            )
            .env("HOME", self.dir.path())
            .env("XDG_STATE_HOME", self.dir.join("state"))
            .args(["app", "--no-tray"])
            .args(flags)
            .arg("--app-config")
            .arg(&self.app_config)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    }
}

/// The pid of the daemon `app` owns: its only child (the app no longer writes a pid file).
fn daemon_pid(app: &Child) -> u32 {
    wait_for("the app's daemon process", PATIENCE, || {
        fs::read_dir("/proc").ok()?.flatten().find_map(|entry| {
            let pid: u32 = entry.file_name().to_str()?.parse().ok()?;
            let stat = fs::read_to_string(entry.path().join("stat")).ok()?;
            let parent: u32 = stat
                .rsplit_once(')')?
                .1
                .split_whitespace()
                .nth(1)?
                .parse()
                .ok()?;
            (parent == app.id()).then_some(pid)
        })
    })
}

fn status(socket: &Path) -> Option<String> {
    let mut stream = UnixStream::connect(socket).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    stream
        .write_all(b"GET /status HTTP/1.1\r\nContent-Length: 0\r\n\r\n")
        .ok()?;
    stream.shutdown(std::net::Shutdown::Write).ok()?;
    let mut response = String::new();
    stream.read_to_string(&mut response).ok()?;
    Some(response)
}

fn wait_for_status(socket: &Path) -> String {
    wait_for(
        &format!("the app's daemon to answer on {}", socket.display()),
        PATIENCE,
        || status(socket).filter(|response| response.starts_with("HTTP/1.1 200 ")),
    )
}

fn alive(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
        && !fs::read_to_string(format!("/proc/{pid}/stat"))
            .unwrap_or_default()
            .contains(") Z ")
}

fn wait_gone(pid: u32, within: Duration) -> bool {
    let deadline = Instant::now() + within;
    while Instant::now() < deadline {
        if !alive(pid) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

#[test]
fn the_app_owns_an_idle_daemon_and_leaves_nothing_on_quit() {
    let fixture = Fixture::new();
    let mut app = fixture.spawn_app();
    let response = wait_for_status(&fixture.socket);
    assert!(response.contains("\"state\":\"stopped\""), "{response}");
    assert!(!fixture.log.exists(), "an idle app launched a model");
    let daemon = daemon_pid(&app);
    assert!(alive(daemon));

    signal(&app, libc::SIGTERM);
    let exit = app.wait().unwrap();
    assert!(exit.success(), "{exit:?}");
    assert!(wait_gone(daemon, PATIENCE), "daemon survived the app");
    assert!(!fixture.socket.exists(), "control socket left behind");
}

#[test]
fn a_killed_app_takes_its_daemon_down() {
    let fixture = Fixture::new();
    let mut app = fixture.spawn_app();
    wait_for_status(&fixture.socket);
    let daemon = daemon_pid(&app);

    signal(&app, libc::SIGKILL);
    let _ = app.wait();
    assert!(
        wait_gone(daemon, PATIENCE),
        "daemon outlived a SIGKILLed app"
    );
}

#[test]
fn a_second_app_refuses_to_start() {
    let fixture = Fixture::new();
    let mut first = fixture.spawn_app();
    wait_for_status(&fixture.socket);
    let second = fixture.spawn_app().wait_with_output().unwrap();
    assert!(!second.status.success());
    assert!(
        String::from_utf8_lossy(&second.stderr).contains("already running"),
        "{}",
        String::from_utf8_lossy(&second.stderr)
    );
    signal(&first, libc::SIGTERM);
    let _ = first.wait();
}

/// The session's autostart entry and a line of a compositor's own configuration may both start
/// `ib app --autostart`. The second start must find the first, change nothing of it, start neither
/// a second daemon nor a second tray (the lock is taken before either) and leave with status 0 and
/// one line in the log; a start by hand (`a_second_app_refuses_to_start`) keeps its refusal.
#[test]
fn a_second_session_start_finds_the_first_app_and_starts_nothing() {
    use std::os::unix::fs::MetadataExt;
    let fixture = Fixture::new();
    let mut first = fixture.spawn_app_with(&["--autostart"]);
    wait_for_status(&fixture.socket);
    let daemon = daemon_pid(&first);
    let socket_before = fs::metadata(&fixture.socket).unwrap().ino();

    let second = fixture
        .spawn_app_with(&["--autostart"])
        .wait_with_output()
        .unwrap();

    assert!(
        second.status.success(),
        "a second start by the session has nothing to do, which is not a failure: {:?}",
        second.status
    );
    let said = String::from_utf8_lossy(&second.stderr);
    assert!(said.contains("already running"), "{said}");
    assert_eq!(said.lines().count(), 1, "one line in the log: {said}");
    assert!(
        !said.contains("daemon"),
        "the second start never got as far as a daemon: {said}"
    );
    assert_eq!(
        daemon_pid(&first),
        daemon,
        "the first app's daemon is the same process"
    );
    assert!(alive(daemon));
    assert_eq!(
        fs::metadata(&fixture.socket).unwrap().ino(),
        socket_before,
        "the second start did not bind the socket again"
    );
    wait_for_status(&fixture.socket);
    assert!(!fixture.log.exists(), "nothing launched a model");

    signal(&first, libc::SIGTERM);
    let exit = first.wait().unwrap();
    assert!(exit.success(), "{exit:?}");
    assert!(wait_gone(daemon, PATIENCE), "daemon survived the app");
}

#[test]
fn autostart_off_exits_before_starting_anything() {
    let fixture = Fixture::new();
    let text = fs::read_to_string(&fixture.app_config)
        .unwrap()
        .replace("autostart = true", "autostart = false");
    fs::write(&fixture.app_config, text).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ib"))
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", fixture.dir.path())
        .env(
            "INFERENCE_BRAIN_HIBERNATION_FILE",
            fixture.dir.join("hibernation.json"),
        )
        .env("XDG_STATE_HOME", fixture.dir.join("state"))
        .args(["app", "--no-tray", "--autostart", "--app-config"])
        .arg(&fixture.app_config)
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(!fixture.socket.exists());
}

#[test]
fn check_config_validates_the_catalog_without_starting_anything() {
    let fixture = Fixture::new();
    let run = |config: &Path| {
        Command::new(env!("CARGO_BIN_EXE_ib"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", fixture.dir.path())
            .env(
                "INFERENCE_BRAIN_HIBERNATION_FILE",
                fixture.dir.join("hibernation.json"),
            )
            .env("XDG_STATE_HOME", fixture.dir.join("state"))
            .args(["app", "--check-config", "--app-config"])
            .arg(config)
            .output()
            .unwrap()
    };
    let ok = run(&fixture.app_config);
    assert!(
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );
    assert!(!fixture.socket.exists());
    let broken = fixture.dir.join("broken-app.toml");
    fs::write(
        &broken,
        fs::read_to_string(&fixture.app_config)
            .unwrap()
            .replace("catalog.toml", "missing.toml"),
    )
    .unwrap();
    assert!(!run(&broken).status.success());
}
