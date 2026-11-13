#![allow(clippy::unwrap_used, clippy::expect_used)] // a failed unwrap is the test failing
#![cfg_attr(test, allow(clippy::too_many_lines))] // linear scenario bodies
#![cfg(unix)]

//! The first run of the desktop core against the real `ib`: no catalog, no daemon, the setup adopts
//! an engine and adds a model, and the first start of a model brings up the daemon on the catalog the
//! setup made. A catalog the real daemon refuses fails here, which the bash fake daemon of the unit
//! tests cannot say. The engine is a script that exits at once: no model is ever run.
//!
//! The core takes its directories (`app.lock`, the product root, the login entry) from the
//! environment, and an environment cannot be changed in a process that has threads, so the test
//! runs itself again as a child with the sandbox in its environment and reads the child's verdict.
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use inference_brain::desktop::{
    ConnectionState, DesktopCore, DesktopEvent, DesktopOptions, EventSink,
};
use inference_brain::product::{
    ControlAction, JobId, JobStatus, ModelDraft, ProductAction, RuntimeOwnership,
    RuntimeRegistration,
};

mod common;
#[path = "../src/test_ports.rs"]
mod test_ports;

use common::tempdir::TempDir;
use common::wait::{PATIENCE, wait_until};

/// The smallest whole GGUF: the magic, version 3, no tensor and no key. The add refuses a file that
/// is no GGUF, so the model the setup registers is this one.
const WHOLE_GGUF_BYTES: [u8; 24] = [
    b'G', b'G', b'U', b'F', 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];

const SANDBOX: &str = "IB_FIRST_RUN_SANDBOX";
const PORT: &str = "IB_FIRST_RUN_PORT";
const CHILD: &str = "first_run_in_its_sandbox";

/// The events of a core, handed to the test through a channel: a lock is not the test's to take.
struct Sink(mpsc::Sender<DesktopEvent>);

impl EventSink for Sink {
    fn emit(&self, event: DesktopEvent) {
        // best effort: a test that has ended no longer reads
        let _ = self.0.send(event);
    }
}

/// A core's sink, and what the test has read of its connection states so far.
struct Watched {
    seen: Vec<ConnectionState>,
    events: mpsc::Receiver<DesktopEvent>,
}

impl Watched {
    fn new() -> (Arc<dyn EventSink>, Self) {
        let (sender, events) = mpsc::channel();
        (
            Arc::new(Sink(sender)),
            Self {
                seen: Vec::new(),
                events,
            },
        )
    }

    /// The connection states told so far, in order, a repeat as one.
    fn connections(&mut self) -> Vec<ConnectionState> {
        for event in self.events.try_iter() {
            if let DesktopEvent::Connection(state) = event
                && self.seen.last() != Some(&state)
            {
                self.seen.push(state);
            }
        }
        self.seen.clone()
    }
}

#[test]
fn the_first_run_ends_with_a_daemon_the_real_ib_loads() {
    if std::env::var_os(SANDBOX).is_some() {
        return; // this is the child's run of the whole file: its work is `first_run_in_its_sandbox`
    }
    // Short path: the socket must stay below SUN_LEN.
    let dir = TempDir::new("fr");
    let work = dir.join("work");
    fs::create_dir_all(&work).unwrap();
    let port = test_ports::reserve_gateway_port_claimed(true);
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", CHILD, "--nocapture", "--test-threads=1"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env(SANDBOX, dir.path())
        .env(PORT, port.to_string())
        .env("HOME", dir.join("home"))
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("XDG_DATA_HOME", dir.join("data"))
        .env("XDG_STATE_HOME", dir.join("state"))
        .env("XDG_CACHE_HOME", dir.join("cache"))
        .env(
            "INFERENCE_BRAIN_HIBERNATION_FILE",
            dir.join("hibernation.json"),
        )
        // The app.toml the child writes leaves fields out, and a file that leaves one out is
        // filled with the process's own defaults: name those defaults in the child's environment,
        // in the sandbox, so the child is a test process that resolves none of the person's own.
        .env("INFERENCE_BRAIN_SOCKET", dir.join("env-socket"))
        .env("INFERENCE_BRAIN_LOG_DIR", dir.join("env-logs"))
        .env(
            "INFERENCE_BRAIN_LAST_MODEL_FILE",
            dir.join("env-last-model"),
        )
        .current_dir(&work)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "the first run failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("1 passed"),
        "the child did not run the first run: {}",
        String::from_utf8_lossy(&output.stdout)
    );
}

fn script(path: &Path, body: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn succeeded(core: &DesktopCore, id: &JobId) -> bool {
    core.product_snapshot()
        .jobs
        .iter()
        .any(|job| &job.id == id && job.status == JobStatus::Succeeded)
}

fn settled(core: &DesktopCore, id: &JobId) -> bool {
    core.product_snapshot()
        .jobs
        .iter()
        .any(|job| &job.id == id && !matches!(job.status, JobStatus::Queued | JobStatus::Running))
}

/// How many idle daemons run on `socket`: processes whose command line says `daemon --idle --socket
/// <socket>`, read from the process table, so that "no second daemon" is counted and not assumed.
fn daemons_on(socket: &Path) -> usize {
    let mut needle = b"daemon\0--idle\0--socket\0".to_vec();
    needle.extend_from_slice(socket.as_os_str().as_encoded_bytes());
    fs::read_dir("/proc")
        .unwrap()
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .bytes()
                .all(|b| b.is_ascii_digit())
        })
        .filter_map(|entry| fs::read(entry.path().join("cmdline")).ok())
        .filter(|line| line.windows(needle.len()).any(|window| window == needle))
        .count()
}

/// The options of a core that reaches for none of the person's own places: `app.toml`, the lock, the
/// product's files and the login entry are all below the sandbox (the library refuses a Cargo test
/// binary the real ones, whatever `XDG_*` says).
fn options(sandbox: &Path, app_config: &Path) -> DesktopOptions {
    DesktopOptions {
        app_config: Some(app_config.to_path_buf()),
        control_binary: Some(PathBuf::from(env!("CARGO_BIN_EXE_ib"))),
        state_dir: Some(sandbox.join("state/inference-brain")),
        data_root: Some(sandbox.join("data/inference-brain")),
        autostart_dir: Some(sandbox.join("config/autostart")),
        ..DesktopOptions::default()
    }
}

#[test]
fn first_run_in_its_sandbox() {
    let Some(sandbox) = std::env::var_os(SANDBOX).map(PathBuf::from) else {
        return; // a plain run of the file: the parent test has run this in a sandbox
    };
    let port: u16 = std::env::var(PORT).unwrap().parse().unwrap();
    let app_config = sandbox.join("config/inference-brain/app.toml");
    // an app.toml that names neither the catalog nor the daemon's working directory
    fs::create_dir_all(app_config.parent().unwrap()).unwrap();
    fs::write(
        &app_config,
        format!(
            "log_dir = {:?}\nlast_model_file = {:?}\nsocket = {:?}\nterminal = [\"true\"]\nautostart = false\n",
            sandbox.join("logs"),
            sandbox.join("last-model"),
            sandbox.join("c.sock"),
        ),
    )
    .unwrap();
    let catalog = sandbox.join("config/inference-brain/inference-brain.models.toml");

    let (sink, mut events) = Watched::new();
    let core = DesktopCore::start(options(&sandbox, &app_config), sink)
        .expect("a first run starts with no catalog and no daemon");
    wait_until("the window is told there is no daemon", PATIENCE, || {
        core.connection_known() == Some(ConnectionState::Gone)
    });
    assert!(!core.owns_daemon() && !catalog.exists());

    // the engine step: the starter catalog is made beside app.toml, not in the working directory
    let engine = sandbox.join("engine/llama-server");
    script(&engine, "#!/bin/sh\nexit 1\n");
    let adopt = core
        .dispatch(ProductAction::AdoptRuntime {
            registration: RuntimeRegistration {
                id: "llama-cpp-1.0".into(),
                backend: "llama-cpp".into(),
                label: "llama.cpp".into(),
                version: "1.0".into(),
                program: engine,
                runtime_dir: None,
                ownership: RuntimeOwnership::Adopted,
                source: None,
                integrity: None,
                previous: Vec::new(),
            },
        })
        .expect("the engine step is let through");
    wait_until("the engine is adopted", PATIENCE, || {
        succeeded(&core, &adopt)
    });
    assert!(catalog.is_file(), "the starter catalog is beside app.toml");
    assert!(
        !sandbox.join("work/inference-brain.models.toml").exists(),
        "nothing is made in the working directory"
    );
    let pinned = fs::read_to_string(&app_config).unwrap();
    assert!(
        pinned.contains("config =") && pinned.contains("workdir ="),
        "{pinned}"
    );
    assert!(
        !core.owns_daemon(),
        "a catalog with no model starts no daemon"
    );

    // the public port of the real daemon is this test's own, not the default one
    let port_job = core
        .dispatch(ProductAction::SaveSettings {
            settings: serde_json::json!({ "default_port": port }),
        })
        .expect("the settings are let through");
    wait_until("the port is saved", PATIENCE, || {
        succeeded(&core, &port_job)
    });

    // the model step
    let weights = sandbox.join("models/first-model.gguf");
    fs::create_dir_all(weights.parent().unwrap()).unwrap();
    fs::write(&weights, WHOLE_GGUF_BYTES).unwrap();
    let register = core
        .dispatch(ProductAction::RegisterModel {
            draft: ModelDraft {
                key: "first-model".into(),
                display_name: "First model".into(),
                backend: "llama-cpp".into(),
                runtime_id: "llama-cpp-1.0".into(),
                artifact: weights,
                model_ref: None,
                context: 4096,
                fields: serde_json::json!({}),
            },
        })
        .expect("the model step is let through");
    wait_until("the model is registered", PATIENCE, || {
        succeeded(&core, &register)
    });
    assert!(core.product_snapshot().catalog.configured);

    // the first model makes the catalog one a daemon can load, and the core starts the real daemon
    // by itself, with no start of a model asked for: what the model step waits for is its list
    wait_until(
        "the core starts the daemon of the first model",
        PATIENCE,
        || core.owns_daemon(),
    );
    wait_until("the window hears the daemon", PATIENCE, || {
        core.connection() == ConnectionState::Connected
    });
    let dashboard = core
        .dashboard()
        .expect("the real daemon answers its dashboard");
    let models = dashboard
        .component("models")
        .expect("a models part")
        .to_string();
    assert!(
        models.contains("first-model"),
        "the daemon loaded the catalog the setup made: {models}"
    );
    assert_eq!(
        events.connections(),
        vec![ConnectionState::Gone, ConnectionState::Connected],
        "gone before the setup, connected after it, and never lost in between"
    );

    // a start of a model reaches that daemon and starts no second one
    assert_eq!(
        daemons_on(&sandbox.join("c.sock")),
        1,
        "the daemon of the first model"
    );
    let start = core
        .dispatch(ProductAction::Control {
            command: ControlAction::StartModel {
                model: "first-model".into(),
                preset: "balanced".into(),
                port: None,
                override_preflight: false,
            },
        })
        .expect("the start of a model is queued for the daemon there is");
    // the engine exits at once, so the daemon refuses or loses the start: either way it settles
    wait_until("the start settles", PATIENCE, || settled(&core, &start));
    assert_eq!(
        daemons_on(&sandbox.join("c.sock")),
        1,
        "the start of a model reached the daemon there was and started no second one"
    );

    core.quit(Duration::from_secs(60))
        .expect("the daemon stops with the app");
    assert!(!core.owns_daemon());
    drop(core);

    // the next launch finds the catalog app.toml now names, from any directory, and starts the
    // daemon at once: the catalog holds a model
    let (sink, _again) = Watched::new();
    let core =
        DesktopCore::start(options(&sandbox, &app_config), sink).expect("the next launch starts");
    assert!(
        core.owns_daemon(),
        "a catalog with a model starts its daemon at launch"
    );
    wait_until("the window hears the daemon", PATIENCE, || {
        core.connection() == ConnectionState::Connected
    });
    core.quit(Duration::from_secs(60))
        .expect("the daemon stops with the app");
}
