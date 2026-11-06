#![allow(clippy::unwrap_used, clippy::expect_used)] // a failed unwrap is the test failing
//! A test binary under `tests/` links the library as it ships, so the build flag that guards the
//! library's own unit tests (`cfg(test)`) is not set here. The two public ways to write the
//! person's "Start at login" entry, `ProductService` with `SetAutostart` and `DesktopCore::start`
//! (which takes its directories from the session), are refused all the same: the library sees from
//! the place of its own executable that it runs in a Cargo test binary
//! (`platform::paths::test_process`).
//!
//! The product's data root (`ProductPaths::default_for_user`) is refused the same way.
//!
//! This test points `HOME` and the `XDG_*` directories at a `TempDir` first, so that a regression
//! of the guard would write there and not into the person's real `~/.config`.
#![cfg(unix)]

mod common;

use common::tempdir::TempDir;
use common::wait::{PATIENCE, wait_for};
use inference_brain::desktop::{DesktopCore, DesktopEvent, DesktopOptions, EventSink};
use inference_brain::product::{JobStatus, ProductAction, ProductPaths, ProductService};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Arc;

struct Quiet;

impl EventSink for Quiet {
    fn emit(&self, _event: DesktopEvent) {}
}

/// Names the person's places inside `temp` for this process; returns the config home.
///
/// `AppConfig::load` fills a file's missing fields from `AppConfig::default`, and serde reads
/// that default while deserializing even a complete one — so the daemon's places a default would
/// resolve are named in the environment, in the sandbox, the way a test names every place it
/// reaches for.
fn sandbox_environment(temp: &TempDir) -> PathBuf {
    for (name, leaf) in [
        ("HOME", "home"),
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_STATE_HOME", "state"),
        ("XDG_DATA_HOME", "data"),
        ("INFERENCE_BRAIN_SOCKET", "run/control.sock"),
        ("INFERENCE_BRAIN_LOG_DIR", "run/logs"),
        ("INFERENCE_BRAIN_LAST_MODEL_FILE", "run/last-model"),
    ] {
        // SAFETY: this binary holds one test, which runs on a thread of its own before anything
        // else starts; no other thread reads or writes the environment while it is set.
        unsafe { std::env::set_var(name, temp.join(leaf)) };
    }
    temp.join("config")
}

fn the_service_is_refused_the_sessions_directory(temp: &TempDir) {
    let service = ProductService::open(
        ProductPaths::from_root(temp.join("app")),
        PathBuf::from("unused-control-binary"),
    )
    .expect("a service on a data root of the test's own");

    let job = service
        .dispatch(ProductAction::SetAutostart { enabled: true })
        .expect("the toggle is queued");
    let ended = wait_for("the toggle job to end", PATIENCE, || {
        service
            .snapshot()
            .jobs
            .into_iter()
            .find(|snapshot| snapshot.id == job && snapshot.status != JobStatus::Running)
            .filter(|snapshot| snapshot.status != JobStatus::Queued)
    });

    assert_eq!(ended.status, JobStatus::Failed, "{ended:?}");
    assert!(
        ended
            .error
            .as_deref()
            .is_some_and(|error| error.contains("autostart directory")),
        "{ended:?}"
    );
    assert!(!service.snapshot().autostart_enabled);
}

fn the_core_is_refused_the_sessions_directories(temp: &TempDir) {
    // Every field is named, in a directory of the test's own: a file that leaves one out is
    // filled with the process's own defaults, which a test process is refused.
    let app_config = temp.write(
        "run/app.toml",
        format!(
            "config = \"{config}\"\nworkdir = \"{run}\"\nlog_dir = \"{logs}\"\n\
             last_model_file = \"{last}\"\nsocket = \"{socket}\"\npath_prepend = []\n\
             terminal = [\"true\"]\nautostart = true\n",
            config = temp.join("run/catalog.toml").display(),
            run = temp.join("run").display(),
            logs = temp.join("run/logs").display(),
            last = temp.join("run/last-model").display(),
            socket = temp.join("run/control.sock").display(),
        )
        .as_bytes(),
    );
    let options = DesktopOptions {
        app_config: Some(app_config),
        control_binary: Some(PathBuf::from("unused-control-binary")),
        ..DesktopOptions::default()
    };

    let started = catch_unwind(AssertUnwindSafe(|| {
        DesktopCore::start(options, Arc::new(Quiet)).map(|_core| ())
    }));

    let refusal = started.expect_err("a core of a test process is refused the session's state");
    let words = refusal
        .downcast_ref::<String>()
        .expect("the refusal is a formatted message");
    assert!(
        words.contains("person's real state directory"),
        "the first directory the core reaches for is the owner's state: {words}"
    );
}

fn the_data_root_is_refused_the_sessions_directory(temp: &TempDir) {
    let refused = catch_unwind(|| ProductPaths::default_for_user().map(|_paths| ()));

    let refusal = refused.expect_err("a test process is refused the person's data root");
    let words = refusal
        .downcast_ref::<String>()
        .expect("the refusal is a formatted message");
    assert!(
        words.contains("person's real product data directory"),
        "{words}"
    );
    assert!(
        !temp.join("data").join("inference-brain").exists(),
        "nothing was made in the data home the process names"
    );
}

#[test]
fn an_integration_test_is_refused_the_persons_own_directories() {
    let temp = TempDir::new("session-guard");
    let config_home = sandbox_environment(&temp);

    the_service_is_refused_the_sessions_directory(&temp);
    the_core_is_refused_the_sessions_directories(&temp);
    the_data_root_is_refused_the_sessions_directory(&temp);

    assert!(
        !config_home.join("autostart").exists(),
        "nothing was written to the config home the process names"
    );
}
