//! A window started beside the tray app: the tray app holds `app.lock` and its daemon answers, so
//! the run is that owner's window. It takes no lock, owns and starts no daemon, leaves the daemon
//! alone on Quit, and keeps the login entry the tray app's own. A lock held with no daemon behind
//! it is still the refusal, and a run that gets the lock is the owner of its daemon, as before.

use super::core::{DesktopCore, DesktopOptions};
use super::core_tests::DEADLINE;
use super::daemon_fixture_tests::{Answers, FakeDaemon, Harness, RecordingSink, quick_paces};
use super::error::DesktopError;
use super::events::Notice;
use crate::app::autostart::ENTRY_NAME;
use crate::app::error::AppError;
use crate::app::lock;
use std::fs::File;
use std::sync::Arc;

/// What the tray app does for as long as it runs: holds the lock of the state directory.
fn the_tray_app_holds_the_lock(harness: &Harness) -> File {
    lock::acquire(&harness.state_dir.join("app.lock")).expect("the lock is free to take")
}

/// Whether the lock is held by somebody else now.
fn lock_is_held(harness: &Harness) -> bool {
    matches!(
        lock::acquire(&harness.state_dir.join("app.lock")),
        Err(AppError::AlreadyRunning { .. })
    )
}

/// A window beside the tray app, on the fake daemon the tray app owns.
fn window_beside_the_tray(
    harness: &Harness,
    options: DesktopOptions,
) -> (File, DesktopCore, FakeDaemon, Arc<RecordingSink>) {
    let held = the_tray_app_holds_the_lock(harness);
    let fake = FakeDaemon::serving(harness, Answers::up());
    let sink = RecordingSink::shared();
    let core = harness.start_at(options, quick_paces(), &sink).expect(
        "a lock held by the tray app and a daemon that answers make a window, not a refusal",
    );
    (held, core, fake, sink)
}

#[test]
fn a_start_beside_the_tray_app_is_its_window_and_owns_nothing() {
    let harness = Harness::new("window-only");
    let (held, core, fake, _sink) = window_beside_the_tray(&harness, harness.options());

    assert!(core.window_only(), "the lock is the tray app's");
    assert!(!core.owns_daemon(), "the daemon is the tray app's child");
    assert!(
        !harness.daemon_spawned(),
        "a window beside the tray app starts no daemon"
    );
    fake.wait_for_polls(1);
    assert!(core.dashboard().is_ok(), "it reads the tray app's daemon");

    drop(core);
    assert!(
        lock_is_held(&harness),
        "the window never held the lock, so closing it cannot let the tray app's go"
    );
    drop(held);
}

#[test]
fn the_flag_the_tray_passes_changes_nothing_but_the_promise() {
    let harness = Harness::new("window-only-attach-only");
    let options = DesktopOptions {
        attach_only: true,
        ..harness.options()
    };
    let (_held, core, _fake, _sink) = window_beside_the_tray(&harness, options);

    assert!(core.window_only());
    assert!(!harness.daemon_spawned());
}

#[test]
fn a_held_lock_with_no_daemon_behind_it_is_still_a_refusal() {
    let harness = Harness::new("window-only-silent");
    let _held = the_tray_app_holds_the_lock(&harness);
    let sink = RecordingSink::shared();

    let error = harness
        .start(harness.options(), &sink)
        .expect_err("nothing to be the window of");

    assert!(
        matches!(error, DesktopError::AlreadyRunning { .. }),
        "{error}"
    );
    assert!(!harness.daemon_spawned());
}

#[test]
fn a_run_that_gets_the_lock_is_the_owner_of_the_run_as_before() {
    let harness = Harness::new("window-only-owner");
    let _fake = FakeDaemon::serving(&harness, Answers::up());
    let sink = RecordingSink::shared();

    let core = harness
        .start(harness.options(), &sink)
        .expect("nobody holds the lock");

    assert!(!core.window_only());
    assert!(lock_is_held(&harness), "this run holds it");
}

#[test]
fn quit_of_a_window_beside_the_tray_app_leaves_the_daemon_and_the_lock_alone() {
    let harness = Harness::new("window-only-quit");
    let (held, core, fake, _sink) = window_beside_the_tray(&harness, harness.options());
    fake.wait_for_polls(1);

    core.quit(DEADLINE)
        .expect("a quit that asks for nothing ends at once");

    assert!(!fake.saw("POST /shutdown"), "the tray app's daemon stays");
    assert!(harness.socket.exists());
    assert!(lock_is_held(&harness), "and the tray app keeps its lock");
    drop(held);
}

#[test]
fn start_at_login_stays_the_tray_apps_entry() {
    let harness = Harness::new("window-only-login");
    let (_held, core, _fake, _sink) = window_beside_the_tray(&harness, harness.options());

    core.set_autostart(true).expect("the toggle goes on");

    let entry = std::fs::read_to_string(harness.autostart_dir().join(ENTRY_NAME))
        .expect("the entry is written");
    let control = harness
        .options()
        .control_binary
        .expect("the control binary");
    assert!(
        entry.contains(&format!("Exec={} app --autostart", control.display())),
        "the entry starts the tray app, which owns the daemon, not this window: {entry}"
    );
    let this_test = std::env::current_exe().expect("this test binary");
    assert!(
        !entry.contains(&this_test.display().to_string()),
        "the window does not put itself in the place of the tray app: {entry}"
    );
}

#[test]
fn the_daemons_story_is_the_tray_apps_to_tell_and_the_windows_own_events_are_not() {
    let model = || "m".to_owned();
    for told in [
        Notice::ModelStoppedFromOutside { model: model() },
        Notice::ModelReloaded { model: model() },
        Notice::ResumeGaveUp { model: model() },
        Notice::DaemonGone { reason: None },
    ] {
        assert!(told.is_told_by_the_tray_app(), "{told:?}");
    }
    for own in [
        Notice::DaemonStoppedByUser,
        Notice::TokenRegenerated,
        Notice::DownloadNotAdded {
            job: "j".into(),
            file: "f.gguf".into(),
        },
        Notice::PollFailed {
            message: "x".into(),
        },
    ] {
        assert!(!own.is_told_by_the_tray_app(), "{own:?}");
    }
}
