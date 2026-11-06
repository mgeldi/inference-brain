//! The catalog the window edits is the one the daemon on the socket names **now**: the poller
//! follows a daemon that starts naming another file, a write the window made for the file it was
//! showing is refused when the daemon has moved (and lands in neither file), a path from the
//! daemon that is not absolute and plain is refused and never resolved against this process's
//! directory, and the files a daemon cannot be edited through are refused at the door with their
//! own words.
//!
//! The polls of these runs are either quick (the test watches the poller follow) or still, one
//! poll for the whole run (the test shows that a *door* reads the daemon again, which a poll
//! cannot be credited with). The fake daemon names the catalog in both `GET /status` and the
//! status its dashboard carries, which is the one the poller reads.

use super::catalog_tests::{catalog_text, save_settings, text_of, write_settings};
use super::core::DesktopCore;
use super::daemon_fixture_tests::{
    Answers, FakeDaemon, Harness, RecordingSink, quick_paces, status_with_paths, still_paces,
};
use super::error::DesktopError;
use super::preview::{MachineMemory, PreviewError};
use crate::platform::fs::is_root;
use crate::product::{CatalogState, JobStatus, ProductAction};
use crate::testkit::{PATIENCE, wait_until};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A catalog below `<run>/<dir>`, with `port` as its `default_port`, so that the text says which
/// file a reader or a writer meant.
fn catalog_named(harness: &Harness, dir: &str, port: u16) -> PathBuf {
    let path = harness.dir.join(dir).join("inference-brain.models.toml");
    let text = catalog_text(&harness.data_root.join("models"))
        .replace("default_port = 8081", &format!("default_port = {port}"));
    harness.dir.write(
        format!("{dir}/inference-brain.models.toml"),
        text.as_bytes(),
    );
    path
}

/// A core attached to a fake daemon, at the paces of the test.
fn attach_at(
    harness: &Harness,
    answers: Answers,
    paces: super::poller::Paces,
) -> (DesktopCore, FakeDaemon, Arc<RecordingSink>) {
    let fake = FakeDaemon::serving(harness, answers);
    let sink = RecordingSink::shared();
    let core = harness
        .start_at(harness.options(), paces, &sink)
        .expect("the core starts against a daemon that answers");
    (core, fake, sink)
}

/// Waits for a job the core queued to end, and says how.
fn finish(core: &DesktopCore, id: &str) -> JobStatus {
    let mut status = JobStatus::Queued;
    wait_until("the job ends", PATIENCE, || {
        status = core
            .product_snapshot()
            .jobs
            .iter()
            .find(|job| job.id == id)
            .map_or(JobStatus::Queued, |job| job.status.clone());
        !matches!(status, JobStatus::Queued | JobStatus::Running)
    });
    status
}

#[test]
fn the_poller_follows_a_daemon_that_starts_naming_another_catalog() {
    let harness = Harness::new("follow-poll");
    let first = catalog_named(&harness, "first", 8081);
    let second = catalog_named(&harness, "second", 9090);
    let (core, fake, sink) = attach_at(&harness, Answers::naming(&first), quick_paces());
    assert_eq!(core.product_snapshot().paths.catalog, first);
    fake.set_answers(Answers::naming(&second));
    wait_until(
        "the poller points the window at the catalog the daemon names now",
        PATIENCE,
        || core.product_snapshot().paths.catalog == second,
    );
    let snapshot = core.product_snapshot();
    assert_eq!(snapshot.catalog_state, CatalogState::Present);
    assert!(
        snapshot.catalog.toml.contains("default_port = 9090"),
        "the window reads the text of the new catalog, not the old one's: {}",
        snapshot.catalog.toml
    );
    let watching = Arc::clone(&sink);
    let seen = second;
    wait_until("the window is told", PATIENCE, move || {
        watching
            .products()
            .iter()
            .any(|snapshot| snapshot.paths.catalog == seen)
    });
    core.force_quit();
}

#[test]
fn a_write_after_a_poll_that_followed_the_daemon_lands_in_the_new_catalog() {
    let harness = Harness::new("follow-poll-write");
    let first = catalog_named(&harness, "first", 8081);
    let second = catalog_named(&harness, "second", 9090);
    let (core, fake, _sink) = attach_at(&harness, Answers::naming(&first), quick_paces());
    fake.set_answers(Answers::naming(&second));
    wait_until("the poller follows", PATIENCE, || {
        core.product_snapshot().paths.catalog == second
    });
    write_settings(&core);
    assert!(text_of(&second).contains("default_port = 8082"));
    assert!(
        text_of(&first).contains("default_port = 8081"),
        "the old catalog is left alone"
    );
    core.force_quit();
}

#[test]
fn an_export_is_made_from_the_catalog_the_daemon_names_now() {
    let harness = Harness::new("follow-export");
    let first = catalog_named(&harness, "first", 8081);
    let second = catalog_named(&harness, "second", 9090);
    let (core, fake, _sink) = attach_at(&harness, Answers::naming(&first), quick_paces());
    fake.set_answers(Answers::naming(&second));
    wait_until("the poller follows", PATIENCE, || {
        core.product_snapshot().paths.catalog == second
    });
    std::fs::create_dir(harness.dir.join("export")).expect("a directory for the export");
    let destination = harness.dir.join("export/portable.toml");
    let id = core
        .dispatch(ProductAction::ExportCatalog {
            destination: destination.clone(),
        })
        .expect("an export is not a catalog write");
    assert_eq!(finish(&core, &id), JobStatus::Succeeded);
    assert!(
        text_of(&destination).contains("9090"),
        "the export is of the catalog the daemon runs now: {}",
        text_of(&destination)
    );
    core.force_quit();
}

#[test]
fn a_write_is_refused_when_the_daemon_switched_since_the_window_last_looked() {
    let harness = Harness::new("follow-door");
    let first = catalog_named(&harness, "first", 8081);
    let second = catalog_named(&harness, "second", 9090);
    let (core, fake, _sink) = attach_at(&harness, Answers::naming(&first), still_paces());
    fake.wait_for_polls(1);
    // the daemon is reloaded onto another catalog; no poll will notice for an hour
    fake.set_answers(Answers::naming(&second));
    match core.dispatch(save_settings()) {
        Err(DesktopError::CatalogMoved { from, to }) => {
            assert_eq!((from, to), (first.clone(), second.clone()));
        }
        other => panic!("a write made for the file the window showed is refused: {other:?}"),
    }
    assert!(text_of(&first).contains("default_port = 8081"));
    assert!(text_of(&second).contains("default_port = 9090"));
    assert_eq!(
        core.product_snapshot().paths.catalog,
        second,
        "the window shows the catalog the daemon runs now, so the next change is made on it"
    );
    write_settings(&core);
    assert!(text_of(&second).contains("default_port = 8082"));
    assert!(
        text_of(&first).contains("default_port = 8081"),
        "the refused write landed in neither file"
    );
    core.force_quit();
}

#[test]
fn a_path_from_the_daemon_that_is_not_absolute_and_plain_is_never_used() {
    let harness = Harness::new("follow-unusable");
    let beside = catalog_named(&harness, "beside", 8081);
    let tricky = [
        (
            "relative",
            "elsewhere/inference-brain.models.toml".to_owned(),
        ),
        (
            "with a parent part",
            format!(
                "{}/beside/../beside/inference-brain.models.toml",
                harness.dir.path().display()
            ),
        ),
        (
            "with a current-directory part",
            format!(
                "{}/beside/./inference-brain.models.toml",
                harness.dir.path().display()
            ),
        ),
    ];
    for (label, published) in tricky {
        let answers = Answers::with_status(status_with_paths(Some(&published), None));
        let (core, _fake, _sink) = attach_at(&harness, answers, still_paces());
        match core.dispatch(save_settings()) {
            Err(DesktopError::CatalogPathUnusable { path, .. }) => assert_eq!(path, published),
            other => panic!("a path {label} is refused, not resolved: {other:?}"),
        }
        assert_eq!(
            core.product_snapshot().paths.catalog,
            harness.catalog_path(),
            "the service is not pointed at a path {label}"
        );
        assert!(
            text_of(&beside).contains("default_port = 8081"),
            "{label}: the real file is untouched"
        );
        assert!(
            !Path::new("elsewhere").exists(),
            "nothing is made below this process's directory"
        );
        core.force_quit();
    }
}

#[test]
fn a_role_edit_is_refused_when_the_daemon_publishes_no_user_catalog() {
    let harness = Harness::new("follow-roles-unknown");
    let named = catalog_named(&harness, "daemon", 8081);
    let (core, _fake, _sink) = attach_at(&harness, Answers::naming(&named), still_paces());
    let role = ProductAction::SetRole {
        name: "coder".into(),
        model: "ghost".into(),
        mode: None,
    };
    match core.dispatch(role) {
        Err(DesktopError::UserCatalogUnknown { socket }) => assert_eq!(socket, harness.socket),
        other => panic!("a role has no file to land in: {other:?}"),
    }
    core.force_quit();
}

#[test]
fn a_daemon_that_runs_without_a_catalog_file_is_not_called_old() {
    let harness = Harness::new("follow-nofile");
    let answers = Answers::with_status(status_with_paths(None, None));
    let (core, _fake, _sink) = attach_at(&harness, answers, still_paces());
    match core.dispatch(save_settings()) {
        Err(DesktopError::DaemonWithoutCatalogFile { socket }) => {
            assert_eq!(socket, harness.socket)
        }
        other => panic!("a daemon with no catalog file has none to edit: {other:?}"),
    }
    core.force_quit();
}

#[test]
fn a_daemon_that_has_gone_is_not_called_old_either() {
    let harness = Harness::new("follow-gone");
    let named = catalog_named(&harness, "daemon", 8081);
    let (core, fake, _sink) = attach_at(&harness, Answers::naming(&named), still_paces());
    fake.wait_for_polls(1);
    fake.go_offline();
    match core.dispatch(save_settings()) {
        Err(DesktopError::AttachedDaemonSilent { socket }) => assert_eq!(socket, harness.socket),
        other => panic!("a daemon that answers nothing is not one that names nothing: {other:?}"),
    }
    assert!(text_of(&named).contains("default_port = 8081"));
    core.force_quit();
}

#[test]
fn a_catalog_this_user_cannot_write_is_refused_at_the_door() {
    if is_root() {
        return; // root writes anything: there is no read-only file to refuse
    }
    use std::os::unix::fs::PermissionsExt;
    let harness = Harness::new("follow-readonly");
    let named = catalog_named(&harness, "daemon", 8081);
    std::fs::set_permissions(&named, std::fs::Permissions::from_mode(0o444)).expect("chmod");
    let (core, _fake, _sink) = attach_at(&harness, Answers::naming(&named), still_paces());
    match core.dispatch(save_settings()) {
        Err(DesktopError::CatalogReadOnly { path }) => assert_eq!(path, named),
        other => panic!("a read-only catalog is refused with its path: {other:?}"),
    }
    assert!(text_of(&named).contains("default_port = 8081"));
    core.force_quit();
}

/// A catalog with one model, so that a role can name it.
fn catalog_with_a_model(harness: &Harness, dir: &str) -> PathBuf {
    let path = harness.dir.join(dir).join("inference-brain.models.toml");
    let text = "[settings]\ndefault_model = \"alpha\"\ndefault_preset = \"balanced\"\n\
         default_port = 8081\nmodel_dir = \"models\"\nprompt_cache = false\n\n\
         [backends.llama-cpp]\nkind = \"llama-cpp\"\nprogram = \"bin/server\"\n\n\
         [presets.balanced]\nargs = []\n\n\
         [[models]]\nkey = \"alpha\"\nfile = \"alpha.gguf\"\nalias = \"alpha\"\npurpose = \"test\"\n\
         context = 4096\nquant = \"Q4\"\nkv = \"K=q8_0,V=q8_0\"\nbackend = \"raw llama.cpp\"\n\
         backend_kind = \"llama-cpp\"\nhint = \"test\"\nargs = []\n";
    harness.dir.write(
        format!("{dir}/inference-brain.models.toml"),
        text.as_bytes(),
    );
    path
}

#[test]
fn a_role_edit_lands_in_the_user_catalog_the_daemon_names_and_comes_out_again() {
    let harness = Harness::new("follow-roles");
    let shared = catalog_with_a_model(&harness, "daemon");
    // the daemon's own configuration directory is not this process's
    let user = harness.dir.join("daemon-home/inference-brain/catalog.toml");
    let (core, _fake, _sink) = attach_at(
        &harness,
        Answers::naming_both(&shared, &user),
        still_paces(),
    );
    let set = ProductAction::SetRole {
        name: "coder".into(),
        model: "alpha".into(),
        mode: None,
    };
    let id = core.dispatch(set).expect("a role has a file to land in");
    assert_eq!(finish(&core, &id), JobStatus::Succeeded);
    assert!(
        text_of(&user).contains("coder"),
        "the role is in the daemon's user catalog"
    );
    let before = text_of(&shared);
    let clear = ProductAction::ClearRole {
        name: "coder".into(),
    };
    let id = core.dispatch(clear).expect("queued");
    assert_eq!(finish(&core, &id), JobStatus::Succeeded);
    assert!(!text_of(&user).contains("coder"));
    assert_eq!(
        text_of(&shared),
        before,
        "the shared catalog is never written by a role"
    );
    core.force_quit();
}

#[test]
fn the_preview_reads_the_catalog_the_daemon_names_now() {
    let harness = Harness::new("follow-preview");
    let first = catalog_named(&harness, "first", 8081);
    let gone = harness.dir.join("gone/inference-brain.models.toml");
    let (core, fake, _sink) = attach_at(&harness, Answers::naming(&first), quick_paces());
    let machine = || MachineMemory {
        gpu_total_mib: Some(4_096),
        gpu_free_mib: Some(3_000),
        gpu_held_by_model_mib: None,
        ram_total_mib: Some(60_000),
        ram_free_mib: Some(50_000),
    };
    match core.profile_preview_on(machine(), "alpha", &[]) {
        Err(DesktopError::Preview(PreviewError::Catalog { path, .. })) => assert_eq!(path, first),
        other => panic!("the first catalog is read, and is a catalog with no model: {other:?}"),
    }
    fake.set_answers(Answers::naming(&gone));
    wait_until("the poller follows", PATIENCE, || {
        core.product_snapshot().paths.catalog == gone
    });
    match core.profile_preview_on(machine(), "alpha", &[]) {
        Err(DesktopError::Preview(PreviewError::Catalog { path, .. })) => assert_eq!(path, gone),
        other => panic!("the preview is of the catalog the daemon names now: {other:?}"),
    }
    core.force_quit();
}
