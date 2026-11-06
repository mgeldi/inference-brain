//! A session that runs no XDG autostart entries is told to the window with the line to add to the
//! compositor's own startup list, in the snapshot of the core and in the one the poller sends. The
//! session is the test's own (`Tuning::session`): no case asks the real systemd.

use super::core::DesktopCore;
use super::daemon_fixture_tests::{Answers, FakeDaemon, Harness, RecordingSink, still_paces};
use super::start::Tuning;
use crate::app::autostart::Origin;
use crate::platform::session::{Reading, TargetState};
use crate::product::{ManualStart, ProductSnapshot, StartupList};
use crate::testkit::{PATIENCE, wait_until};
use std::sync::Arc;

fn hyprland_without_a_session_manager() -> Reading {
    Reading {
        target: TargetState::Inactive,
        desktop: Some("Hyprland".to_owned()),
        hyprland_lua: false,
    }
}

fn hyprland_with_a_lua_configuration() -> Reading {
    Reading {
        hyprland_lua: true,
        ..hyprland_without_a_session_manager()
    }
}

fn gnome_with_the_target_inactive() -> Reading {
    Reading {
        target: TargetState::Inactive,
        desktop: Some("ubuntu:GNOME".to_owned()),
        hyprland_lua: false,
    }
}

fn a_session_that_cannot_be_asked() -> Reading {
    Reading::unknown()
}

/// A core attached to a fake daemon in the session `read` stands in for, what it sent, and the
/// harness whose directory all of it lives in: first in the tuple, so that it is dropped last and
/// the core never finds its directory gone.
fn core_in(
    label: &str,
    read: fn() -> Reading,
    origin: Origin,
) -> (Harness, DesktopCore, FakeDaemon, Arc<RecordingSink>) {
    let harness = Harness::new(label);
    let fake = FakeDaemon::serving(&harness, Answers::up());
    let sink = RecordingSink::shared();
    let tuning = Tuning {
        session: Some(read),
        origin: Some(origin),
        ..harness.tuning(still_paces())
    };
    let core = DesktopCore::start_with(harness.options(), &tuning, Arc::clone(&sink) as _)
        .expect("the core starts against a daemon that answers");
    (harness, core, fake, sink)
}

fn the_line_of_this_window() -> ManualStart {
    let exe = std::env::current_exe().expect("this test binary");
    ManualStart {
        list: StartupList::Hyprland,
        line: format!("exec-once = {} --autostart", exe.display()),
    }
}

#[test]
fn a_compositor_without_a_session_manager_is_told_with_the_exact_line() {
    let (_harness, core, _fake, sink) = core_in(
        "manual-hyprland",
        hyprland_without_a_session_manager,
        Origin::Installed,
    );

    let snapshot = core.product_snapshot();

    assert_eq!(snapshot.autostart_manual, Some(the_line_of_this_window()));
    assert!(
        snapshot.autostart_enabled,
        "the entry itself is still written: it is harmless and works if the session changes"
    );
    wait_until("the window is told the line", PATIENCE, move || {
        sink.products()
            .last()
            .is_some_and(|sent: &ProductSnapshot| sent.autostart_manual.is_some())
    });
}

#[test]
fn the_line_stays_while_the_setting_is_off_because_the_program_obeys_the_setting() {
    let (_harness, core, _fake, _sink) = core_in(
        "manual-off",
        hyprland_without_a_session_manager,
        Origin::Installed,
    );

    core.set_autostart(false).expect("the toggle goes off");

    let snapshot = core.product_snapshot();
    assert!(!snapshot.autostart_enabled);
    assert_eq!(snapshot.autostart_manual, Some(the_line_of_this_window()));
}

#[test]
fn a_session_that_runs_the_entries_or_cannot_be_asked_says_nothing() {
    for (label, read) in [
        (
            "manual-gnome",
            gnome_with_the_target_inactive as fn() -> Reading,
        ),
        ("manual-unknown", a_session_that_cannot_be_asked),
        (
            "manual-active",
            super::daemon_fixture_tests::a_session_that_runs_entries,
        ),
    ] {
        let (_harness, core, _fake, _sink) = core_in(label, read, Origin::Installed);

        assert_eq!(core.product_snapshot().autostart_manual, None, "{label}");
    }
}

#[test]
fn a_copy_that_runs_from_a_build_folder_names_no_line() {
    let (_harness, core, _fake, _sink) = core_in(
        "manual-build",
        hyprland_without_a_session_manager,
        Origin::BuildFolder,
    );

    assert_eq!(core.product_snapshot().autostart_manual, None);
}

#[test]
fn hyprland_with_a_lua_configuration_is_given_the_lua_line() {
    let (_harness, core, _fake, _sink) = core_in(
        "manual-lua",
        hyprland_with_a_lua_configuration,
        Origin::Installed,
    );

    let exe = std::env::current_exe().expect("this test binary");
    assert_eq!(
        core.product_snapshot().autostart_manual,
        Some(ManualStart {
            list: StartupList::HyprlandLua,
            line: format!("hl.exec_cmd(\"{} --autostart\")", exe.display()),
        })
    );
}
