//! "Start at login" is one setting. The window's toggle and the tray's are the same call, and what
//! a `--autostart` launch reads (`app.toml`) is what the window shows: a toggle that only the
//! product service knew about would write an entry that the next login obeys with a leave.

use super::core::{DesktopCore, DesktopOptions};
use super::core_tests::attach;
use super::daemon_fixture_tests::{Answers, FakeDaemon, Harness, RecordingSink};
use super::error::DesktopError;
use super::poller::Paces;
use super::start::Tuning;
use crate::app::autostart::{ENTRY_NAME, Origin};
use crate::app::config::AppConfig;
use crate::product::{AutostartIssue, JobStatus, ProductAction};
use crate::testkit::{PATIENCE, wait_until};
use std::sync::Arc;
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;

/// Rounds of two writers released together. Each round asks for one value from both, so the two
/// orders — the entry written first and the file written last, and the other way round — both
/// happen, and a pair of rounds is 24 writes that may interleave.
const ROUNDS: u32 = 12;

fn set(enabled: bool) -> ProductAction {
    ProductAction::SetAutostart { enabled }
}

fn entry_text(harness: &Harness) -> String {
    std::fs::read_to_string(harness.autostart_dir().join(ENTRY_NAME)).unwrap_or_default()
}

fn app_toml_autostart(harness: &Harness) -> bool {
    AppConfig::load(&harness.app_config)
        .expect("app.toml of the run")
        .autostart
}

#[test]
fn the_windows_toggle_writes_app_toml_and_an_entry_that_starts_the_shell() {
    let harness = Harness::new("autostart-window");
    let (core, _fake, sink) = attach(&harness, Answers::up());
    assert!(
        app_toml_autostart(&harness),
        "the harness starts with the toggle on"
    );

    let off = core.dispatch(set(false)).expect("the toggle goes off");
    assert!(
        !app_toml_autostart(&harness),
        "app.toml is what a --autostart launch reads"
    );
    assert!(!core.autostart(), "the tray reads the same setting");
    assert!(
        !core.product_snapshot().autostart_enabled,
        "the window reads the same setting too"
    );
    assert_eq!(entry_text(&harness), "", "no entry is left behind");

    let on = core.dispatch(set(true)).expect("the toggle goes on");
    assert!(app_toml_autostart(&harness));
    assert!(core.autostart() && core.product_snapshot().autostart_enabled);
    let exe = std::env::current_exe().expect("this test binary");
    let entry = entry_text(&harness);
    assert!(
        entry.contains(&format!("Exec={} --autostart", exe.display())),
        "the entry names this executable with the flag the shell obeys: {entry}"
    );
    assert!(
        crate::desktop::tray::tray_state_without_daemon(core.autostart()).autostart,
        "the tray state is built from the same setting"
    );

    let snapshot = core.product_snapshot();
    for id in [off, on] {
        let job = snapshot
            .jobs
            .iter()
            .find(|job| job.id == id)
            .expect("the job the window follows is in the snapshot");
        assert_eq!(job.status, JobStatus::Succeeded, "{job:?}");
    }
    let watching = Arc::clone(&sink);
    wait_until("the window is told the toggle is on", PATIENCE, move || {
        watching
            .products()
            .last()
            .is_some_and(|snapshot| snapshot.autostart_enabled)
    });
}

#[test]
fn a_shell_that_owns_its_daemon_writes_the_entry_the_setting_promises() {
    let harness = Harness::new("autostart-start");
    assert!(
        app_toml_autostart(&harness),
        "the setting is on, and nothing has written an entry for it yet"
    );
    assert_eq!(entry_text(&harness), "");

    let (core, _fake, _sink) = attach(&harness, Answers::up());

    let exe = std::env::current_exe().expect("this test binary");
    let entry = entry_text(&harness);
    assert!(
        entry.contains(&format!("Exec={} --autostart", exe.display())),
        "the start made the entry the setup tells the person about: {entry:?}"
    );
    assert!(core.autostart() && core.product_snapshot().autostart_enabled);
    assert!(
        app_toml_autostart(&harness),
        "the setting itself is as it was"
    );
}

#[test]
fn a_setting_that_is_off_writes_no_entry_at_start() {
    let harness = Harness::new("autostart-start-off");
    let text = std::fs::read_to_string(&harness.app_config).expect("app.toml");
    std::fs::write(
        &harness.app_config,
        text.replace("autostart = true", "autostart = false"),
    )
    .expect("the setting goes off");

    let (core, _fake, _sink) = attach(&harness, Answers::up());

    assert_eq!(entry_text(&harness), "");
    assert!(!harness.autostart_dir().exists(), "not even the directory");
    assert!(!core.autostart());
}

#[test]
fn a_window_that_only_attaches_leaves_the_session_alone() {
    let harness = Harness::new("autostart-start-attach");
    let _fake = FakeDaemon::serving(&harness, Answers::up());
    let sink = RecordingSink::shared();
    let options = DesktopOptions {
        attach_only: true,
        ..harness.options()
    };

    let core = harness.start(options, &sink).expect("attach");

    assert!(
        !harness.autostart_dir().exists(),
        "a smoke run or a screenshot leaves no entry in the session"
    );
    assert!(
        !core.autostart(),
        "it does not claim an entry that nobody wrote"
    );
    assert_eq!(core.autostart_issue(), Some(AutostartIssue::Missing));
}

#[test]
fn an_entry_that_cannot_be_written_at_start_shows_the_setting_off_until_a_toggle_works() {
    let harness = Harness::new("autostart-start-refused");
    // a file where the directory of the entries should be
    std::fs::write(harness.autostart_dir(), b"not a directory").expect("the blocking file");

    let (core, _fake, _sink) = attach(&harness, Answers::up());

    assert!(
        !core.autostart(),
        "the tray does not claim what is not there"
    );
    assert!(
        !core.product_snapshot().autostart_enabled,
        "the window does not either"
    );
    assert!(
        app_toml_autostart(&harness),
        "the person's setting is not rewritten by a start that failed"
    );
    let refused = core.dispatch(set(true));
    assert!(
        matches!(refused, Err(DesktopError::Autostart { .. })),
        "turning it on says it failed: {refused:?}"
    );
    assert!(!core.autostart());

    std::fs::remove_file(harness.autostart_dir()).expect("the blocking file goes");
    core.dispatch(set(true)).expect("now it can be written");
    assert!(core.autostart() && core.product_snapshot().autostart_enabled);
    assert!(entry_text(&harness).contains("--autostart"));
}

#[test]
fn the_trays_toggle_and_the_windows_are_one_writer() {
    let harness = Harness::new("autostart-tray");
    let (core, _fake, _sink) = attach(&harness, Answers::up());

    core.set_autostart(false).expect("the tray turns it off");
    assert!(
        !core.product_snapshot().autostart_enabled,
        "a toggle from the tray is what the window shows"
    );
    core.dispatch(set(true)).expect("the window turns it on");
    assert!(core.autostart(), "and the other way round");
    let entry = entry_text(&harness);
    assert_eq!(
        entry.matches("Exec=").count(),
        1,
        "one entry, one writer: {entry}"
    );
    assert!(
        !entry.contains("Exec=\""),
        "the product service's differently quoted line is not written: {entry}"
    );
}

#[test]
fn a_toggle_that_cannot_write_the_entry_is_an_error_and_changes_nothing() {
    let harness = Harness::new("autostart-refused");
    let (core, _fake, _sink) = attach(&harness, Answers::up());
    core.dispatch(set(false)).expect("the toggle goes off");
    assert!(!app_toml_autostart(&harness));
    // a file where the directory of the entries (made at the start) should be
    std::fs::remove_dir_all(harness.autostart_dir()).expect("the directory of the entries");
    std::fs::write(harness.autostart_dir(), b"not a directory").expect("the blocking file");

    let refused = core.dispatch(set(true));

    assert!(
        matches!(refused, Err(DesktopError::Autostart { issue: None, .. })),
        "the failure names the toggle, and it is the disk's: {refused:?}"
    );
    assert!(!app_toml_autostart(&harness), "app.toml still says off");
    assert!(!core.autostart(), "and so does the core");
}

/// A file at the name of the entry that the product did not make: a person's, with their own line.
fn put_a_foreign_entry(harness: &Harness) -> String {
    let text =
        "[Desktop Entry]\nType=Application\nName=Mine\nExec=env CUDA_VISIBLE_DEVICES=1 ib app\n";
    std::fs::create_dir_all(harness.autostart_dir()).expect("the directory");
    std::fs::write(harness.autostart_dir().join(ENTRY_NAME), text).expect("their entry");
    text.to_owned()
}

#[test]
fn a_file_the_product_did_not_make_is_left_alone_and_is_not_claimed() {
    let harness = Harness::new("autostart-foreign");
    let theirs = put_a_foreign_entry(&harness);

    let (core, _fake, _sink) = attach(&harness, Answers::up());

    assert_eq!(entry_text(&harness), theirs, "the start left it as it is");
    assert!(!core.autostart(), "it is not on by Inference Brain");
    assert_eq!(core.autostart_issue(), Some(AutostartIssue::ForeignEntry));
    let snapshot = core.product_snapshot();
    assert!(!snapshot.autostart_enabled);
    assert_eq!(snapshot.autostart_issue, Some(AutostartIssue::ForeignEntry));

    let refused = core.dispatch(set(true));
    assert!(
        matches!(&refused, Err(error) if error.autostart_issue() == Some(AutostartIssue::ForeignEntry)),
        "the toggle says which: {refused:?}"
    );
    assert_eq!(entry_text(&harness), theirs, "and left it as it is");

    core.dispatch(set(false)).expect("off is recorded");
    assert!(!app_toml_autostart(&harness));
    assert_eq!(
        entry_text(&harness),
        theirs,
        "and a person's file is not removed"
    );
    assert_eq!(
        core.autostart_issue(),
        None,
        "off is off, with nothing to explain"
    );
}

#[test]
fn a_program_that_runs_from_a_build_folder_writes_no_entry_and_says_so() {
    let harness = Harness::new("autostart-build");
    let _fake = FakeDaemon::serving(&harness, Answers::up());
    let sink = RecordingSink::shared();
    let tuning = Tuning {
        origin: Some(Origin::BuildFolder),
        ..harness.tuning(Paces::DOCUMENTED)
    };
    let core = DesktopCore::start_with(harness.options(), &tuning, sink)
        .expect("the core starts from a build folder");

    assert!(!harness.autostart_dir().exists(), "nothing was written");
    assert!(!core.autostart());
    assert_eq!(core.autostart_issue(), Some(AutostartIssue::BuildFolder));
    let refused = core.dispatch(set(true));
    assert!(
        matches!(&refused, Err(error) if error.autostart_issue() == Some(AutostartIssue::BuildFolder)),
        "{refused:?}"
    );
    assert!(
        !harness.autostart_dir().exists(),
        "not by the toggle either"
    );
}

#[test]
fn an_entry_whose_program_is_gone_is_made_right_at_the_start() {
    let harness = Harness::new("autostart-stale");
    std::fs::create_dir_all(harness.autostart_dir()).expect("the directory");
    std::fs::write(
        harness.autostart_dir().join(ENTRY_NAME),
        "[Desktop Entry]\nExec=/gone/for/good/ib --autostart\nX-Inference-Brain-Managed=true\n",
    )
    .expect("a stale entry of the product's");

    let (core, _fake, _sink) = attach(&harness, Answers::up());

    let exe = std::env::current_exe().expect("this test binary");
    assert!(
        entry_text(&harness).contains(&format!("Exec={} --autostart", exe.display())),
        "{}",
        entry_text(&harness)
    );
    assert!(core.autostart());
}

#[test]
fn what_the_tray_and_the_window_say_follows_the_files_at_every_look() {
    let harness = Harness::new("autostart-follows");
    let (core, _fake, _sink) = attach(&harness, Answers::up());
    assert!(core.autostart());

    // the tray app beside the window turns it off: the entry goes and app.toml says off
    std::fs::remove_file(harness.autostart_dir().join(ENTRY_NAME)).expect("the entry goes");
    assert_eq!(
        core.autostart_issue(),
        Some(AutostartIssue::Missing),
        "the entry is gone while the setting is still on"
    );
    let text = std::fs::read_to_string(&harness.app_config).expect("app.toml");
    std::fs::write(
        &harness.app_config,
        text.replace("autostart = true", "autostart = false"),
    )
    .expect("the setting goes off");
    assert!(!core.autostart());
    assert_eq!(core.autostart_issue(), None, "the setting is read again");
}

/// One writer carries the whole toggle: the copy of `app.toml`, the write of the entry, the write
/// of the file and the recorded value. A test that stands in front of the gate sees no half of it
/// done: the call waits, the file keeps its words and the tray keeps its value, until the gate is
/// free.
#[test]
fn one_writer_carries_the_whole_of_a_toggle() {
    let harness = Harness::new("autostart-one-writer");
    let (core, _fake, _sink) = attach(&harness, Answers::up());
    let core = Arc::new(core);
    let gate = core.hold_one_toggle();

    let (done, seen) = channel::<()>();
    let toggling = {
        let core = Arc::clone(&core);
        thread::spawn(move || {
            core.set_autostart(false).expect("the tray turns it off");
            let _ = done.send(());
        })
    };
    // negative assertion: bounded observation window
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        seen.try_recv().is_err(),
        "the toggle waits behind the one writer of the gate"
    );
    assert!(
        app_toml_autostart(&harness),
        "no half of the toggle wrote the file a --autostart launch reads"
    );
    assert!(
        core.autostart(),
        "and no half of it moved the value the tray shows"
    );

    drop(gate);
    seen.recv_timeout(PATIENCE)
        .expect("the toggle is carried out once the gate is free");
    toggling.join().expect("the toggle thread panicked");
    assert!(
        !app_toml_autostart(&harness) && !core.autostart(),
        "the file and the value moved together"
    );
    assert_eq!(entry_text(&harness), "", "and the entry is gone with them");
}

/// The window's toggle reaches `set_autostart` from the pool for blocking work and the tray's from
/// its click worker, so two of them can be in the call at the same moment. One owner across the
/// read, the two writes and the recorded value is what keeps them one setting: after two toggles
/// released together, the XDG entry, `app.toml`, the core's value and the window's snapshot all
/// say the same thing.
#[test]
fn two_toggles_at_once_leave_one_setting_behind() {
    let harness = Harness::new("autostart-two-writers");
    let (core, _fake, _sink) = attach(&harness, Answers::up());
    let core = Arc::new(core);

    for round in 0..ROUNDS {
        let mut releases = Vec::new();
        let mut workers = Vec::new();
        for enabled in [true, false] {
            let core = Arc::clone(&core);
            let (release, waiting) = channel::<()>();
            releases.push(release);
            workers.push(thread::spawn(move || {
                waiting
                    .recv_timeout(PATIENCE)
                    .expect("both writers are released together");
                core.set_autostart(enabled)
                    .expect("a toggle of the tray or of the window");
            }));
        }
        for release in releases {
            release
                .send(())
                .expect("the round is released to both writers");
        }
        for worker in workers {
            worker.join().expect("the toggle thread panicked");
        }

        let on = core.autostart();
        assert_eq!(
            app_toml_autostart(&harness),
            on,
            "round {round}: the value the tray shows and the file a --autostart launch reads agree"
        );
        assert_eq!(
            !entry_text(&harness).is_empty(),
            on,
            "round {round}: the XDG entry is there exactly when the setting is on"
        );
        assert_eq!(
            core.product_snapshot().autostart_enabled,
            on,
            "round {round}: the window shows the one setting"
        );
    }
}
