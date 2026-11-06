//! Which catalog the core edits, and what it does when there is none: a missing file is a state
//! the window reads (and nothing is made for it), the daemon is not started without one, and the
//! file a write lands in is **the catalog the daemon on the socket names** in `GET /status`
//! (`status_naming_catalog`, T-09D and O-064) — a daemon that names none is refused, not guessed
//! at, and a relative `config` means the same file to the daemon and to the product service.

use super::core::DesktopCore;
use super::core_tests::{attach, spawned_at, spawned_in};
use super::daemon_fixture_tests::{
    Answers, FakeDaemon, Harness, RecordingSink, quick_paces, status_naming_nothing,
};
use super::error::DesktopError;
use super::events::ConnectionState;
use crate::app::config::AppConfig;
use crate::app::daemon_child::idle_daemon_command;
use crate::platform::process::{Scope, Signal, signal_pid};
use crate::product::{CatalogState, JobStatus, ProductAction};
use crate::testkit::{PATIENCE, is_running, toml_path, wait_until};
use crate::units::Pid;
use serde_json::json;
use std::path::{Path, PathBuf};

/// A harness whose `app.toml` names a catalog below a directory that does not exist, and whose
/// catalog is not there: a mistyped path, or a first run.
pub(super) fn mistyped(label: &str) -> (Harness, std::path::PathBuf) {
    let harness = Harness::new(label);
    let nested = harness.dir.join("typo/dir/inference-brain.models.toml");
    harness.name_the_catalog(&nested.display().to_string());
    harness.remove_catalog();
    (harness, nested)
}

pub(super) fn save_settings() -> ProductAction {
    ProductAction::SaveSettings {
        settings: json!({"default_port": 8082}),
    }
}

/// The catalog text of a run whose model directory is `models`, as a TOML value: no model row, so
/// a settings edit is written as it is (the service validates a catalog that has models, and a
/// synthetic run has none).
pub(super) fn catalog_text(models: &Path) -> String {
    format!(
        "[settings]\ndefault_model = \"__setup_required__\"\ndefault_preset = \"balanced\"\n\
         default_port = 8081\nmodel_dir = {}\nprompt_cache = false\n\n[presets.balanced]\nargs = []\n",
        toml_path(models)
    )
}

/// The catalog of a daemon this core did **not** start: a file of its own below the run's
/// directory, with the same `default_port` as the harness's so that a write of `8082` says which
/// file the service edited.
fn daemon_catalog(harness: &Harness) -> PathBuf {
    let path = harness.dir.join("elsewhere/inference-brain.models.toml");
    std::fs::create_dir_all(path.parent().expect("the daemon's directory"))
        .expect("the daemon's directory");
    std::fs::write(&path, catalog_text(&harness.data_root.join("models")))
        .expect("the catalog of a daemon of somebody else's");
    path
}

/// The text of a file, with the file in the message: these tests are about **which** file a write
/// lands in, so a read that fails says which one.
pub(super) fn text_of(path: &Path) -> String {
    std::fs::read_to_string(path)
        .unwrap_or_else(|source| panic!("cannot read {}: {source}", path.display()))
}

/// Queues one catalog write and waits for the job that carries it to succeed: the file it lands in
/// is what these tests are about, so a job that fails is a finding of its own.
pub(super) fn write_settings(core: &DesktopCore) {
    let id = core
        .dispatch(save_settings())
        .expect("a catalog write whose daemon names its catalog is queued");
    wait_until("the catalog write succeeds", PATIENCE, || {
        core.product_snapshot()
            .jobs
            .iter()
            .any(|job| job.id == id && job.status == JobStatus::Succeeded)
    });
}

#[test]
fn a_missing_catalog_is_a_state_the_core_reports_and_nothing_is_created() {
    let (harness, nested) = mistyped("catalog-missing");
    let sink = RecordingSink::shared();
    let core = harness
        .start(harness.options(), &sink)
        .expect("a missing catalog is a state, not a failed start");
    assert!(!core.owns_daemon(), "no daemon starts without a catalog");
    let missing = CatalogState::Missing {
        path: nested.clone(),
    };
    assert_eq!(core.product_snapshot().catalog_state, missing);
    assert!(
        core.product_snapshot().jobs.is_empty() && core.product_snapshot().last_error.is_none(),
        "no daemon was started, so no attach to it was tried and nothing failed"
    );
    let watching = std::sync::Arc::clone(&sink);
    wait_until(
        "the window is told the catalog is missing",
        PATIENCE,
        move || {
            watching
                .products()
                .iter()
                .any(|snapshot| snapshot.catalog_state == missing)
        },
    );
    let parent = nested.parent().expect("a parent");
    assert!(
        !nested.exists() && !parent.exists(),
        "neither the catalog nor a directory for it is made at the path app.toml names"
    );
    core.force_quit();
}

#[test]
fn without_a_catalog_the_daemon_is_not_started_and_a_catalog_write_is_refused() {
    let (harness, nested) = mistyped("catalog-missing-refusals");
    let sink = RecordingSink::shared();
    let core = harness
        .start(harness.options(), &sink)
        .expect("the core starts");
    match core.start_daemon() {
        Err(DesktopError::CatalogMissing { path }) => assert_eq!(path, nested),
        other => panic!("a start without a catalog is refused with its path: {other:?}"),
    }
    match core.dispatch(save_settings()) {
        Err(DesktopError::CatalogMissing { path }) => assert_eq!(path, nested),
        other => panic!("a catalog write without a catalog is refused: {other:?}"),
    }
    core.dispatch(ProductAction::Refresh)
        .expect("a read is not a write");
    assert!(
        !nested.parent().expect("a parent").exists(),
        "a refused write makes no directory either"
    );
    core.force_quit();
}

#[test]
fn once_the_setup_has_made_the_catalog_the_daemon_starts_and_the_state_clears() {
    let harness = Harness::new("catalog-resolved");
    let catalog = std::fs::read_to_string(harness.catalog_path()).expect("the catalog");
    harness.remove_catalog();
    let options = harness.spawning(harness.spawned_daemon(false));
    let sink = RecordingSink::shared();
    let core = harness.start(options, &sink).expect("the core starts");
    assert!(matches!(
        core.product_snapshot().catalog_state,
        CatalogState::Missing { .. }
    ));
    // the setup (a later task) writes the catalog; the core reads it again on a refresh
    harness
        .dir
        .write("inference-brain.models.toml", catalog.as_bytes());
    let id = core.dispatch(ProductAction::Refresh).expect("a refresh");
    wait_until("the refresh settles", PATIENCE, || {
        core.product_snapshot()
            .jobs
            .iter()
            .any(|job| job.id == id && job.status == JobStatus::Succeeded)
    });
    assert_eq!(core.product_snapshot().catalog_state, CatalogState::Present);
    let (marker, socket) = (harness.spawn_marker(), harness.socket.clone());
    let binder =
        std::thread::spawn(move || FakeDaemon::serving_when(marker, socket, Answers::up()));
    core.start_daemon().expect("the daemon starts");
    let (keeper, done) = binder.join().expect("the fake is bound");
    let pid = harness.daemon_pid();
    assert!(core.owns_daemon() && is_running(pid));
    core.force_quit();
    assert!(!is_running(pid));
    drop(done);
    keeper.join().expect("the keeper ends");
}

#[test]
fn a_write_lands_in_the_catalog_an_attached_daemon_names() {
    let harness = Harness::new("catalog-attached-named");
    let named = daemon_catalog(&harness);
    let answers = Answers::naming(&named);
    let before = text_of(&harness.catalog_path());
    let (core, _fake, _sink) = attach(&harness, answers);
    assert_eq!(
        core.product_snapshot().paths.catalog,
        named,
        "the service is pointed at the catalog the daemon names, from the first snapshot on"
    );
    assert_eq!(
        core.product_snapshot().catalog_state,
        CatalogState::Present,
        "the state speaks of that file, not of the one app.toml names"
    );
    write_settings(&core);
    let written = text_of(&named);
    assert!(
        written.contains("default_port = 8082"),
        "the write landed in the daemon's catalog: {written}"
    );
    assert_eq!(
        text_of(&harness.catalog_path()),
        before,
        "the file app.toml names is not touched"
    );
    core.force_quit();
}

#[test]
fn an_attached_daemon_that_names_no_catalog_is_refused() {
    let harness = Harness::new("catalog-attached-unnamed");
    let before = text_of(&harness.catalog_path());
    let (core, _fake, _sink) = attach(
        &harness,
        Answers {
            status: status_naming_nothing(),
            ..Answers::up()
        },
    );
    match core.dispatch(save_settings()) {
        Err(DesktopError::AttachedCatalogUnknown { socket, catalog }) => {
            assert_eq!(socket, harness.socket);
            assert_eq!(catalog, harness.catalog_path());
        }
        other => panic!("a daemon that names no catalog is not guessed at: {other:?}"),
    }
    assert_eq!(
        text_of(&harness.catalog_path()),
        before,
        "the file app.toml names is not touched"
    );
    assert_eq!(
        core.product_snapshot().paths.catalog,
        harness.catalog_path(),
        "a daemon that names nothing leaves the service on the file of app.toml"
    );
    core.dispatch(ProductAction::Refresh)
        .expect("a read does not depend on the catalog the daemon runs");
    core.force_quit();
}

#[test]
fn a_daemon_that_names_a_catalog_that_is_not_there_is_a_missing_catalog() {
    let harness = Harness::new("catalog-attached-absent");
    let named = harness
        .dir
        .join("typo/dir/elsewhere/inference-brain.models.toml");
    let answers = Answers::naming(&named);
    let (core, _fake, _sink) = attach(&harness, answers);
    match core.dispatch(save_settings()) {
        Err(DesktopError::CatalogMissing { path }) => assert_eq!(path, named),
        other => panic!("the daemon's catalog is the file the door checks: {other:?}"),
    }
    assert!(
        !named.exists() && !named.parent().expect("a parent").exists(),
        "a refused write makes no catalog and no directory for it, not even at the daemon's path"
    );
    assert_eq!(
        core.product_snapshot().catalog_state,
        CatalogState::Missing { path: named },
        "the snapshot says what the door found"
    );
    core.force_quit();
}

#[test]
fn a_daemon_somebody_else_started_after_ours_exited_is_not_guessed_either() {
    let (core, sink, harness, keeper) = spawned_at(true, Answers::up(), quick_paces());
    let pid = harness.daemon_pid();
    drop(keeper);
    signal_pid(Pid::from(pid), Scope::Process, Signal::Kill).expect("kill the daemon");
    let watching = std::sync::Arc::clone(&sink);
    wait_until("the exit is seen", PATIENCE, move || {
        watching.connections().contains(&ConnectionState::Gone)
    });
    assert!(!core.owns_daemon(), "an exited child is nobody's");
    let before = std::fs::read_to_string(harness.catalog_path()).expect("the catalog");
    // another program starts a daemon on the socket
    let successor = FakeDaemon::serving(&harness, Answers::up());
    assert!(matches!(
        core.dispatch(save_settings()),
        Err(DesktopError::AttachedCatalogUnknown { .. })
    ));
    assert_eq!(
        std::fs::read_to_string(harness.catalog_path()).expect("the catalog"),
        before
    );
    drop(successor);
    core.force_quit();
}

/// A daemon this core **started**: `spawned_in` with a socket of the test's answering for it. The
/// cell holds an owned handle, so the door knows the daemon is ours; the file it names, when it
/// names one, is the file the write lands in (O-064).
#[test]
fn the_catalog_a_daemon_names_is_where_the_write_lands_when_this_core_started_it() {
    let harness = Harness::new("catalog-spawned-named");
    let named = daemon_catalog(&harness);
    let answers = Answers::naming(&named);
    let before = text_of(&harness.catalog_path());
    let (core, _sink, harness, _keeper) = spawned_in(harness, false, answers, quick_paces());
    assert!(core.owns_daemon(), "the core started this daemon");
    write_settings(&core);
    assert!(
        text_of(&named).contains("default_port = 8082"),
        "the daemon names this catalog, so the daemon runs on it"
    );
    assert_eq!(
        text_of(&harness.catalog_path()),
        before,
        "app.toml's own file is not the one a running daemon reads"
    );
    core.force_quit();
}

#[test]
fn a_daemon_this_core_started_that_names_no_catalog_is_written_at_app_tomls_file() {
    let (core, _sink, harness, _keeper) = spawned_at(false, Answers::up(), quick_paces());
    assert!(core.owns_daemon(), "the core started this daemon");
    assert_eq!(
        core.product_snapshot().paths.catalog,
        harness.catalog_path(),
        "the daemon is the one app.toml's `config` starts, and it names nothing"
    );
    write_settings(&core);
    assert!(
        text_of(&harness.catalog_path()).contains("default_port = 8082"),
        "the file this core started its daemon with is the file the write lands in"
    );
    core.force_quit();
}

#[test]
fn a_relative_config_is_the_same_file_to_the_daemon_and_to_the_product_service() {
    let harness = Harness::new("catalog-relative");
    std::fs::create_dir_all(harness.dir.join("models")).expect("a directory below the workdir");
    std::fs::rename(harness.catalog_path(), harness.dir.join("models/rel.toml"))
        .expect("move the catalog");
    harness.name_the_catalog("models/rel.toml");
    let expected = harness.dir.join("models/rel.toml");
    let (core, _fake, _sink) = attach(&harness, Answers::up());
    assert_eq!(
        core.product_snapshot().paths.catalog,
        expected,
        "the service edits the file below the workdir, not one below this process's directory"
    );
    assert_eq!(core.product_snapshot().catalog_state, CatalogState::Present);
    let app = AppConfig::load(&harness.app_config).expect("app.toml");
    let command = idle_daemon_command(&app, Path::new("ib")).expect("a command");
    let args: Vec<_> = command.get_args().collect();
    assert_eq!(
        args[1],
        expected.as_os_str(),
        "the daemon is started with the same file"
    );
    core.force_quit();
}
