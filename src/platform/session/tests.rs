//! The rule over a reading, the parse of what systemd says, the question put to a program that
//! stands in for `systemctl`, and the reading kept for a while. No test asks the real systemd.
use super::*;
use crate::clock::instant_ago;
#[cfg(unix)]
use crate::testkit::TempDir;
#[cfg(unix)]
use crate::testkit::backend::write_fake_server;
use crate::testkit::environment;
use std::sync::atomic::{AtomicUsize, Ordering};

fn reading(target: TargetState, desktop: Option<&str>) -> Reading {
    Reading {
        target,
        desktop: desktop.map(str::to_owned),
        hyprland_lua: false,
    }
}

#[test]
fn a_compositor_without_a_session_manager_runs_no_entries() {
    for desktop in [
        Some("Hyprland"),
        Some("sway"),
        Some("niri"),
        Some("i3"),
        None,
    ] {
        assert_eq!(
            support_of(&reading(TargetState::Inactive, desktop)),
            Support::NotRun,
            "{desktop:?}"
        );
    }
}

#[test]
fn an_active_target_runs_the_entries_whatever_the_desktop_is_called() {
    for desktop in [Some("Hyprland"), Some("sway"), None] {
        assert_eq!(
            support_of(&reading(TargetState::Active, desktop)),
            Support::Runs,
            "{desktop:?}"
        );
    }
}

#[test]
fn a_desktop_environment_that_runs_them_itself_does_so_with_the_target_inactive_or_unknown() {
    for desktop in [
        "GNOME",
        "ubuntu:GNOME",
        "KDE",
        "XFCE",
        "X-Cinnamon",
        "MATE",
        "LXQt",
        "Budgie:GNOME",
        "Pantheon",
    ] {
        for target in [TargetState::Inactive, TargetState::Unknown] {
            assert_eq!(
                support_of(&reading(target, Some(desktop))),
                Support::Runs,
                "{desktop} with {target:?}"
            );
        }
    }
}

#[test]
fn when_nothing_can_be_asked_nothing_is_claimed() {
    for desktop in [None, Some("Hyprland"), Some("")] {
        assert_eq!(
            support_of(&reading(TargetState::Unknown, desktop)),
            Support::Unknown,
            "{desktop:?}"
        );
    }
    assert_eq!(support_of(&Reading::unknown()), Support::Unknown);
}

#[test]
fn a_name_is_matched_whole_and_not_as_a_part_of_another() {
    // `Hyprland` is not `LXQt`, and a desktop that merely contains a known name is not it.
    assert_eq!(
        support_of(&reading(TargetState::Inactive, Some("not-gnome-at-all"))),
        Support::NotRun
    );
}

#[test]
fn the_desktop_names_are_lower_case_words_without_the_x_prefix() {
    assert_eq!(desktop_names("ubuntu:GNOME"), ["ubuntu", "gnome"]);
    assert_eq!(desktop_names("X-Cinnamon"), ["cinnamon"]);
    assert_eq!(desktop_names("Hyprland"), ["hyprland"]);
    assert_eq!(desktop_names(" a ::b: "), ["a", "b"]);
    assert!(desktop_names("").is_empty());
}

#[test]
fn only_a_loaded_inactive_unit_is_inactive() {
    let shown = |load: &str, active: &str| {
        target_state_in(&format!("LoadState={load}\nActiveState={active}\n"))
    };

    assert_eq!(shown("loaded", "inactive"), TargetState::Inactive);
    assert_eq!(shown("loaded", "active"), TargetState::Active);
    assert_eq!(shown("loaded", "activating"), TargetState::Active);
    assert_eq!(shown("loaded", "reloading"), TargetState::Active);
    // a unit that is not there (no generator), one that failed, and states this does not know
    assert_eq!(shown("not-found", "inactive"), TargetState::Unknown);
    assert_eq!(shown("loaded", "failed"), TargetState::Unknown);
    assert_eq!(shown("loaded", "deactivating"), TargetState::Unknown);
    assert_eq!(shown("masked", "inactive"), TargetState::Unknown);
    assert_eq!(target_state_in(""), TargetState::Unknown);
    assert_eq!(
        target_state_in("ActiveState=inactive\n"),
        TargetState::Unknown
    );
    assert_eq!(
        target_state_in("Failed to connect to bus\n"),
        TargetState::Unknown
    );
}

#[test]
fn the_line_order_and_spaces_of_the_answer_do_not_matter() {
    assert_eq!(
        target_state_in("ActiveState=inactive\r\nLoadState=loaded\r\n"),
        TargetState::Inactive
    );
}

/// A program that stands in for `systemctl`: it answers only to the question the product asks.
#[cfg(unix)]
fn fake_systemctl(temp: &TempDir, body: &str) -> std::path::PathBuf {
    let path = temp.join("systemctl");
    write_fake_server(
        &path,
        &format!(
            "#!/bin/sh\n[ \"$1 $2 $3 $4\" = \"--user show --property=LoadState,ActiveState xdg-desktop-autostart.target\" ] || exit 64\n{body}\n"
        ),
    );
    path
}

#[cfg(unix)]
#[test]
fn systemd_is_asked_the_one_question_through_an_owned_child() {
    let temp = TempDir::new("session-systemctl");
    let inactive = fake_systemctl(&temp, "printf 'LoadState=loaded\\nActiveState=inactive\\n'");

    assert_eq!(
        ask_systemd(inactive.as_os_str(), Duration::from_secs(10)),
        TargetState::Inactive
    );
}

#[cfg(unix)]
#[test]
fn a_program_that_is_missing_fails_or_hangs_leaves_the_state_unknown() {
    let temp = TempDir::new("session-systemctl-bad");
    let failing = fake_systemctl(
        &temp,
        "printf 'LoadState=loaded\\nActiveState=inactive\\n'; exit 1",
    );
    let hanging = temp.join("hanging");
    write_fake_server(&hanging, "#!/bin/sh\nexec sleep 60\n");

    assert_eq!(
        ask_systemd(temp.join("absent").as_os_str(), Duration::from_secs(10)),
        TargetState::Unknown
    );
    assert_eq!(
        ask_systemd(failing.as_os_str(), Duration::from_secs(10)),
        TargetState::Unknown
    );
    assert_eq!(
        ask_systemd(hanging.as_os_str(), Duration::from_millis(300)),
        TargetState::Unknown
    );
}

#[test]
fn a_test_process_reads_nothing_of_the_real_session() {
    assert_eq!(read_system(), Reading::unknown());
    assert_eq!(Session::system().current(), Reading::unknown());
}

#[test]
fn a_reading_is_kept_until_it_is_stale() {
    static ASKED: AtomicUsize = AtomicUsize::new(0);
    fn counted() -> Reading {
        ASKED.fetch_add(1, Ordering::SeqCst);
        reading(TargetState::Inactive, Some("Hyprland"))
    }
    let session = Session::reading(counted);

    let first = session.current();
    let second = session.current();

    assert_eq!(first, reading(TargetState::Inactive, Some("Hyprland")));
    assert_eq!(second, first);
    assert_eq!(
        ASKED.load(Ordering::SeqCst),
        1,
        "the second look used the first reading"
    );

    *session.last.lock_recover() = Some((
        instant_ago(FRESH + Duration::from_secs(1)),
        Reading::unknown(),
    ));
    assert_eq!(session.current(), first, "a stale reading is read again");
    assert_eq!(ASKED.load(Ordering::SeqCst), 2);
}

#[test]
fn a_session_that_may_still_be_on_its_way_to_the_target_is_asked_again_soon() {
    static ASKED: AtomicUsize = AtomicUsize::new(0);
    fn counted() -> Reading {
        ASKED.fetch_add(1, Ordering::SeqCst);
        reading(TargetState::Active, Some("Hyprland"))
    }
    let age = RECHECK + Duration::from_secs(1);
    assert!(age < FRESH, "the two ages are told apart by this one");
    let inactive = reading(TargetState::Inactive, Some("Hyprland"));
    let active = reading(TargetState::Active, Some("Hyprland"));
    let session = Session::reading(counted);

    // a reading that says no entries run is stale after RECHECK: uwsm may have reached the target
    *session.last.lock_recover() = Some((instant_ago(age), inactive));
    assert_eq!(session.current(), active, "the stale answer is asked again");
    assert_eq!(ASKED.load(Ordering::SeqCst), 1);

    // one that says they run is kept for the longer time
    *session.last.lock_recover() = Some((instant_ago(age), reading(TargetState::Unknown, None)));
    assert_eq!(
        session.current(),
        reading(TargetState::Unknown, None),
        "an answer of another kind is kept"
    );
    assert_eq!(ASKED.load(Ordering::SeqCst), 1);
}

fn exists_in<'a>(files: &'a [&'a str]) -> impl Fn(&Path) -> bool + 'a {
    move |path| files.iter().any(|file| Path::new(file) == path)
}

#[test]
fn hyprland_is_lua_when_only_the_lua_file_is_there() {
    let xdg = environment(&[("XDG_CONFIG_HOME", "/xdg/config"), ("HOME", "/home/user")]);
    let home = environment(&[("HOME", "/home/user")]);

    assert!(hyprland_uses_lua_in(
        &xdg,
        exists_in(&["/xdg/config/hypr/hyprland.lua"])
    ));
    assert!(hyprland_uses_lua_in(
        &home,
        exists_in(&["/home/user/.config/hypr/hyprland.lua"])
    ));
    // the configuration directory of the session is the one named, not the home's
    assert!(!hyprland_uses_lua_in(
        &xdg,
        exists_in(&["/home/user/.config/hypr/hyprland.lua"])
    ));
    // a conf file beside it, or alone, or nothing: the old format applies
    assert!(!hyprland_uses_lua_in(
        &xdg,
        exists_in(&[
            "/xdg/config/hypr/hyprland.lua",
            "/xdg/config/hypr/hyprland.conf"
        ])
    ));
    assert!(!hyprland_uses_lua_in(
        &xdg,
        exists_in(&["/xdg/config/hypr/hyprland.conf"])
    ));
    assert!(!hyprland_uses_lua_in(&xdg, exists_in(&[])));
}

#[test]
fn an_empty_config_home_falls_back_to_home_and_no_place_at_all_is_not_lua() {
    let empty = environment(&[("XDG_CONFIG_HOME", ""), ("HOME", "/home/user")]);

    assert!(hyprland_uses_lua_in(
        &empty,
        exists_in(&["/home/user/.config/hypr/hyprland.lua"])
    ));
    assert!(!hyprland_uses_lua_in(environment(&[]), |_| true));
}
