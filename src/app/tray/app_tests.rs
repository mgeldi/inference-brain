//! What the tray app's loop keeps and the menu is drawn from: the language read from the window's
//! setting, and "Start at login" claimed only while the product's own entry is in place.

use super::*;
use crate::app::autostart::{ENTRY_NAME, Issue};
use crate::testkit::TempDir;

fn app(temp: &TempDir, locale: Option<&str>) -> App {
    let (events, _inbox) = mpsc::channel();
    let (hibernation_changes, _changes) = mpsc::channel();
    App {
        cfg: AppConfig::default(),
        cfg_path: temp.join("app.toml"),
        // a program the entry can name: it exists, and it is not in a build folder
        exe: temp.write("bin/ib", b""),
        daemon: None,
        gone_reason: None,
        events,
        notifier: None,
        hibernation_changes,
        locale: locale.map(str::to_owned),
        autostart_dir: temp.join("autostart"),
        origin: Origin::Installed,
    }
}

#[test]
fn the_menu_is_in_the_language_the_window_is_set_to_and_follows_a_change() {
    let temp = TempDir::new("tray-app-language");
    let app = app(&temp, Some("en_US.UTF-8"));
    assert_eq!(app.lang(), Lang::En, "no ui.toml: the session's locale");

    temp.write("ui.toml", "language = \"de\"\n");
    assert_eq!(
        app.lang(),
        Lang::De,
        "the next poll reads the window's choice"
    );

    temp.write("ui.toml", "language = \"auto\"\n");
    assert_eq!(app.lang(), Lang::En, "auto is the locale again");

    let german_session = self::app(&temp, Some("de_DE.UTF-8"));
    assert_eq!(german_session.lang(), Lang::De);
}

#[test]
fn start_at_login_is_claimed_only_while_the_entry_is_in_place_and_follows_the_files() {
    let temp = TempDir::new("tray-app-autostart");
    let mut app = app(&temp, None);
    assert!(app.cfg.autostart);
    assert_eq!(
        autostart::shown(true, &app.autostart_dir, &login_start(&app.exe, app.origin)).issue,
        Some(Issue::Missing),
        "the setting is on and nothing is behind it yet"
    );

    autostart::ensure_entry(
        &app.cfg,
        &app.autostart_dir,
        &login_start(&app.exe, app.origin),
    )
    .unwrap();
    assert!(app.autostart_shown().on);

    // the window beside the tray turns it off: the setting file and the entry change, not this loop
    temp.write("app.toml", "autostart = false\n");
    assert_eq!(
        app.autostart_shown().issue,
        None,
        "the next poll reads the setting again"
    );
    assert!(!app.cfg.autostart);

    temp.write("app.toml", "autostart = true\n");
    std::fs::remove_file(app.autostart_dir.join(ENTRY_NAME)).unwrap();
    assert!(app.autostart_shown().issue.is_some());

    // a copy from a build folder claims nothing and writes nothing
    app.origin = Origin::BuildFolder;
    assert_eq!(app.autostart_shown().issue, Some(Issue::BuildFolder));
}

#[test]
fn the_refusals_of_the_toggle_have_words_of_their_own() {
    let foreign = AppError::AutostartForeignEntry {
        path: PathBuf::from("/x"),
    };
    assert_eq!(login_refusal_of(&foreign), Some(LoginRefusal::ForeignEntry));
    assert_eq!(
        login_refusal_of(&AppError::AutostartBuildFolder),
        Some(LoginRefusal::BuildFolder)
    );
    assert_eq!(login_refusal_of(&AppError::HibernationWorkerStopped), None);
}

#[cfg(unix)]
#[test]
fn the_reason_a_daemon_left_is_kept_for_the_notification_of_its_going() {
    use crate::app::daemon_child::DaemonChild;
    use crate::app::words::notice_text;
    use crate::daemon_launch::last_words::FILE_NAME;
    use crate::testkit::backend::write_fake_server;
    use crate::testkit::{PATIENCE, wait_until};
    use std::process::Command;

    let temp = TempDir::new("tray-app-gone");
    let mut app = app(&temp, Some("en_US.UTF-8"));
    let logs = temp.join("logs");
    std::fs::create_dir(&logs).unwrap();
    let script = temp.join("dying-daemon");
    write_fake_server(
        &script,
        &format!(
            "#!/usr/bin/env bash\nsleep 0.2\nprintf 'error: the model server closed its port\\n' > {}\nexit 1\n",
            logs.join(FILE_NAME).display()
        ),
    );
    app.daemon = Some(
        DaemonChild::spawn_command(&mut Command::new(&script), temp.join("c.sock"), &logs).unwrap(),
    );

    wait_until("the going of the daemon to be seen", PATIENCE, || {
        app.forget_exited_daemon();
        app.daemon.is_none()
    });

    let reason = app.gone_reason.take();
    assert_eq!(reason.as_deref(), Some("the model server closed its port"));
    let (_, body) = notice_text(&Notice::DaemonGone { reason }, Lang::En);
    assert_eq!(
        body,
        "The Inference Brain daemon exited unexpectedly. Nothing restarted it.\nReason: the model server closed its port"
    );
}
