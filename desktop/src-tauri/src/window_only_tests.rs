//! The shell as the window beside the tray app: the flags the tray passes, the run that ends with
//! its window (it has no tray to keep it), the window that is shown even when the tray-only flag
//! is given, and the notices the tray app already tells. The core's side of this (no lock, no
//! daemon, the tray app's login entry) is the library's `desktop::window_only_tests`; a shell
//! here has no core, so the fact "this run is a window beside the tray app" is told to it through
//! [`Shell::beside_the_tray_app`].

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use inference_brain::desktop::DesktopEvent;
use inference_brain::desktop::events::Notice;

use crate::Flags;
use crate::commands::ShellError;
use crate::door_fixture_tests::{Asked, BoardLog, DoorLog, not_waits_for, waits_for};
use crate::shell::Shell;
use crate::window::{Door, ExitCause};

fn flags(words: &[&str]) -> Result<Flags, ShellError> {
    Flags::from_args(words.iter().map(|word| (*word).to_string()).collect())
}

fn shell_over(door: &Arc<DoorLog>) -> Arc<Shell> {
    Shell::new(
        Arc::clone(door) as Arc<dyn Door>,
        Arc::new(BoardLog::default()),
        Arc::clone(&door.lifecycle),
        None,
    )
}

#[test]
fn the_tray_app_opens_the_window_with_attach_only_and_its_own_app_toml() {
    // the line `app::desktop_window::window_command` writes
    let flags = flags(&["--attach-only", "--app-config", "/home/me/app.toml"])
        .expect("the tray app's line is the shell's own flags");

    assert!(flags.attach_only && !flags.autostart && !flags.no_window);
    assert_eq!(flags.app_config, Some(PathBuf::from("/home/me/app.toml")));
    let options = flags.options();
    assert!(options.attach_only, "the core is told to start no daemon");
    assert_eq!(
        options.app_config,
        Some(PathBuf::from("/home/me/app.toml")),
        "the core reads the app.toml of the tray that opened the window"
    );
}

#[test]
fn a_run_without_the_flag_reads_the_default_app_toml() {
    let flags = flags(&[]).expect("a plain start");

    assert_eq!(flags.app_config, None);
    assert_eq!(flags.options().app_config, None);
}

#[test]
fn an_app_config_flag_without_a_path_is_refused_by_name() {
    let missing = flags(&["--attach-only", "--app-config"]);

    assert!(
        matches!(&missing, Err(ShellError::MissingValue { argument }) if argument == "--app-config"),
        "{missing:?}"
    );
    assert_eq!(
        missing.expect_err("refused").to_string(),
        "--app-config needs a value"
    );
}

#[test]
fn the_last_window_going_ends_a_window_beside_the_tray_app() {
    let (door, _seen) = DoorLog::new("main");
    let shell = shell_over(&door);
    shell.beside_the_tray_app();
    let held = AtomicBool::new(false);

    shell.exit_requested(ExitCause::LastWindowGone, &|| {
        held.store(true, Ordering::SeqCst)
    });

    assert!(
        !held.load(Ordering::SeqCst),
        "no tray keeps this process: the window was all it was, and the tray app runs on"
    );
}

#[test]
fn a_stop_that_has_begun_still_holds_the_exit_of_a_window_beside_the_tray_app() {
    let (door, _seen) = DoorLog::new("main");
    let shell = shell_over(&door);
    shell.beside_the_tray_app();
    let held = AtomicBool::new(false);
    assert!(!door.lifecycle.begin(), "the stop begins");

    shell.exit_requested(ExitCause::LastWindowGone, &|| {
        held.store(true, Ordering::SeqCst)
    });

    assert!(
        held.load(Ordering::SeqCst),
        "the process still leaves after the stop it began, not before"
    );
}

#[test]
fn the_tray_only_flag_does_not_leave_a_window_beside_the_tray_app_with_nothing_to_show() {
    let (door, seen) = DoorLog::new("main");
    let shell = shell_over(&door);
    shell.beside_the_tray_app();

    shell.present(&Flags {
        no_window: true,
        ..Flags::default()
    });

    assert!(
        waits_for(&seen, |asked| matches!(asked, Asked::Show { .. })),
        "it has no tray, so the window is shown"
    );
    assert!(shell.watchdog_running());
}

#[test]
fn the_tray_app_tells_the_daemons_story_and_the_window_beside_it_does_not_repeat_it() {
    let (door, seen) = DoorLog::new("main");
    let shell = shell_over(&door);
    shell.beside_the_tray_app();

    shell.publish(DesktopEvent::Notice(Notice::ModelReloaded {
        model: "test-model".to_string(),
    }));
    shell.publish(DesktopEvent::Notice(Notice::DaemonGone { reason: None }));

    assert!(
        waits_for(&seen, |asked| {
            matches!(asked, Asked::Emitted { channel, .. } if channel == "ib://notice")
        }),
        "the window's page still gets the notice"
    );
    assert!(
        not_waits_for(&seen, |asked| matches!(asked, Asked::Notified { .. })),
        "and the desktop is told once, by the tray app"
    );
}

#[test]
fn an_event_of_the_window_itself_is_still_told_to_the_owner() {
    let (door, seen) = DoorLog::new("main");
    let shell = shell_over(&door);
    shell.beside_the_tray_app();

    shell.publish(DesktopEvent::Notice(Notice::TokenRegenerated));

    assert!(
        waits_for(&seen, |asked| matches!(asked, Asked::Notified { .. })),
        "a new token is the window's doing, and nobody else tells it"
    );
}
