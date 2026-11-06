//! The configuration a desktop names and the line written for it, on any host.
use super::*;
use crate::app::autostart::Origin;
use crate::platform::session::{Reading, TargetState};

fn tray_line(list: StartupList, exe: &str) -> String {
    line_for(list, Path::new(exe), &["app", "--autostart"])
}

#[test]
fn the_first_compositor_with_a_line_of_its_own_names_the_configuration() {
    assert_eq!(list_of(Some("Hyprland"), false), StartupList::Hyprland);
    assert_eq!(list_of(Some("sway"), false), StartupList::Sway);
    assert_eq!(list_of(Some("niri"), false), StartupList::Niri);
    assert_eq!(list_of(Some("wlroots:Sway"), false), StartupList::Sway);
    assert_eq!(list_of(Some("labwc:wlroots"), false), StartupList::Other);
    assert_eq!(list_of(Some(""), false), StartupList::Other);
    assert_eq!(list_of(None, false), StartupList::Other);
}

#[test]
fn hyprland_with_a_lua_configuration_gets_the_lua_form_and_no_other_compositor_does() {
    assert_eq!(list_of(Some("Hyprland"), true), StartupList::HyprlandLua);
    assert_eq!(list_of(Some("sway"), true), StartupList::Sway);
    assert_eq!(list_of(None, true), StartupList::Other);
}

#[test]
fn hyprland_and_sway_read_the_command_with_a_shell() {
    assert_eq!(
        tray_line(StartupList::Hyprland, "/opt/inference-brain/bin/ib"),
        "exec-once = /opt/inference-brain/bin/ib app --autostart"
    );
    assert_eq!(
        tray_line(StartupList::Sway, "/opt/inference-brain/bin/ib"),
        "exec /opt/inference-brain/bin/ib app --autostart"
    );
}

#[test]
fn the_lua_form_calls_exec_cmd_with_one_lua_string() {
    assert_eq!(
        tray_line(StartupList::HyprlandLua, "/opt/inference-brain/bin/ib"),
        r#"hl.exec_cmd("/opt/inference-brain/bin/ib app --autostart")"#
    );
    // the shell quoting stays inside the Lua string, whose own escapes are applied after it
    assert_eq!(
        tray_line(StartupList::HyprlandLua, r#"/opt/My "Apps"/ib"#),
        r#"hl.exec_cmd("'/opt/My \"Apps\"/ib' app --autostart")"#
    );
    assert_eq!(
        tray_line(StartupList::HyprlandLua, r"/opt/a\b/ib"),
        r#"hl.exec_cmd("'/opt/a\\b/ib' app --autostart")"#
    );
}

#[test]
fn a_hash_in_a_hyprland_config_line_is_doubled_and_elsewhere_it_is_left() {
    assert_eq!(
        tray_line(StartupList::Hyprland, "/opt/a#b/ib"),
        "exec-once = '/opt/a##b/ib' app --autostart"
    );
    // only hyprlang reads `#` as a comment: the Lua string and the others keep it as it is
    assert_eq!(
        tray_line(StartupList::HyprlandLua, "/opt/a#b/ib"),
        r#"hl.exec_cmd("'/opt/a#b/ib' app --autostart")"#
    );
    assert_eq!(
        tray_line(StartupList::Sway, "/opt/a#b/ib"),
        "exec '/opt/a#b/ib' app --autostart"
    );
}

#[test]
fn a_dollar_in_a_path_is_quoted_for_the_shell_and_sway_is_left_to_the_person() {
    // Sway expands `$name` for a name it was given with `set`, before the shell sees the command:
    // a path that holds one is the person's to adjust. The line is the shell-quoted command.
    assert_eq!(
        tray_line(StartupList::Sway, "/opt/$home/ib"),
        "exec '/opt/$home/ib' app --autostart"
    );
}

#[test]
fn a_program_with_a_space_or_a_quote_is_quoted_for_the_shell() {
    assert_eq!(
        tray_line(StartupList::Hyprland, "/opt/My Apps/ib"),
        "exec-once = '/opt/My Apps/ib' app --autostart"
    );
    assert_eq!(
        tray_line(StartupList::Sway, "/opt/it's/ib"),
        r"exec '/opt/it'\''s/ib' app --autostart"
    );
    assert_eq!(
        tray_line(StartupList::Other, "/opt/$HOME/ib"),
        "'/opt/$HOME/ib' app --autostart"
    );
}

#[test]
fn niri_gets_one_string_for_each_word() {
    assert_eq!(
        tray_line(StartupList::Niri, "/opt/inference-brain/bin/ib"),
        r#"spawn-at-startup "/opt/inference-brain/bin/ib" "app" "--autostart""#
    );
    assert_eq!(
        tray_line(StartupList::Niri, r#"/opt/a "b"/ib"#),
        r#"spawn-at-startup "/opt/a \"b\"/ib" "app" "--autostart""#
    );
}

#[test]
fn an_unknown_compositor_gets_the_command_alone() {
    assert_eq!(
        tray_line(StartupList::Other, "/usr/bin/ib"),
        "/usr/bin/ib app --autostart"
    );
}

#[test]
fn the_line_is_the_one_the_entry_names() {
    let exe = Path::new("/opt/ib/bin/inference-brain");
    let start = LoginStart {
        exe,
        args: &["--autostart"],
        origin: Origin::Installed,
    };

    let session = Reading {
        target: TargetState::Inactive,
        desktop: Some("Hyprland".to_owned()),
        hyprland_lua: false,
    };
    let manual = manual_start(&session, &start);

    assert_eq!(manual.list, StartupList::Hyprland);
    assert_eq!(
        manual.line,
        "exec-once = /opt/ib/bin/inference-brain --autostart"
    );
}
