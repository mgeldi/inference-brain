//! The writes of the "Start at login" entry against a directory of the test's own: what is
//! written and marked, what is rewritten and what is never touched (a file without the mark, a
//! link, the name earlier builds used), and what a menu may claim of it.

use super::*;
use crate::app::config::AppConfig;
use crate::testkit::{TempDir, environment};
use std::path::PathBuf;

/// A test directory with a program in it, and the places a test writes to.
struct Place {
    dir: TempDir,
    exe: PathBuf,
}

impl Place {
    fn new(label: &str) -> Self {
        let dir = TempDir::new(label);
        let exe = dir.write("bin/ib", b"");
        Self { dir, exe }
    }

    fn xdg(&self) -> PathBuf {
        self.dir.join("autostart")
    }

    fn entry(&self) -> PathBuf {
        self.xdg().join(ENTRY_NAME)
    }

    fn cfg_path(&self) -> PathBuf {
        self.dir.join("inference-brain/app.toml")
    }

    fn tray(&self) -> LoginStart<'_> {
        LoginStart {
            exe: &self.exe,
            args: &["app", "--autostart"],
            origin: Origin::Installed,
        }
    }

    fn window(&self) -> LoginStart<'_> {
        LoginStart {
            exe: &self.exe,
            args: &["--autostart"],
            origin: Origin::Installed,
        }
    }

    fn marked(&self, exec: &str, extra: &str) -> String {
        format!(
            "[Desktop Entry]\nType=Application\nName=Inference Brain\nExec={exec}\n{MARKER_LINE}\n{extra}"
        )
    }
}

#[test]
fn toggle_writes_a_marked_entry_and_removes_it() {
    let place = Place::new("app-autostart");
    let mut cfg = AppConfig::default();

    set(
        true,
        &mut cfg,
        &place.cfg_path(),
        &place.xdg(),
        &place.tray(),
    )
    .unwrap();
    let entry = std::fs::read_to_string(place.entry()).unwrap();
    assert!(
        entry.contains(&format!("Exec={} app --autostart", place.exe.display())),
        "{entry}"
    );
    assert!(entry.lines().any(|line| line == MARKER_LINE), "{entry}");
    assert!(AppConfig::load(&place.cfg_path()).unwrap().autostart);

    set(
        false,
        &mut cfg,
        &place.cfg_path(),
        &place.xdg(),
        &place.tray(),
    )
    .unwrap();
    assert!(!place.entry().exists());
    assert!(!AppConfig::load(&place.cfg_path()).unwrap().autostart);
    assert!(!cfg.autostart);
}

#[test]
fn a_program_path_the_specification_reserves_characters_in_is_quoted() {
    let line = |path: &str| {
        LoginStart {
            exe: Path::new(path),
            args: &["--autostart"],
            origin: Origin::Installed,
        }
        .line()
    };

    assert_eq!(
        line("/opt/inference-brain/ib"),
        "/opt/inference-brain/ib --autostart",
        "a plain path stays as it was written before"
    );
    assert_eq!(
        line("/home/user/My Apps/ib"),
        "\"/home/user/My Apps/ib\" --autostart",
        "a space would split the program into two words"
    );
    assert_eq!(
        line("/opt/a$b"),
        "\"/opt/a\\\\$b\" --autostart",
        "inside quotes a dollar takes a backslash, and the entry's string rule doubles it"
    );
    assert_eq!(
        line("/opt/50%/ib"),
        "/opt/50%%/ib --autostart",
        "a percent sign starts a field code"
    );
}

#[test]
fn the_desktop_shell_is_started_by_its_own_flag() {
    let place = Place::new("app-autostart-desktop");
    let mut cfg = AppConfig::default();

    set(
        true,
        &mut cfg,
        &place.cfg_path(),
        &place.xdg(),
        &place.window(),
    )
    .unwrap();

    let entry = std::fs::read_to_string(place.entry()).unwrap();
    assert!(
        entry.contains(&format!("Exec={} --autostart", place.exe.display())),
        "{entry}"
    );
    assert!(
        !entry.contains(" app "),
        "the shell is not a subcommand of the CLI: {entry}"
    );
}

#[test]
fn the_entry_is_named_by_the_application_identifier() {
    let config = include_str!("../../../desktop/src-tauri/tauri.conf.json");
    let identifier = ENTRY_NAME.trim_end_matches(".desktop");
    assert!(
        config.contains(&format!("\"identifier\": \"{identifier}\"")),
        "the window reports {identifier} as its application identifier"
    );
}

#[test]
fn a_setting_that_is_on_gets_its_entry_and_app_toml_stays_as_it_was() {
    let place = Place::new("app-autostart-ensure");
    let cfg = AppConfig::default();
    assert!(
        cfg.autostart,
        "the setting is on until a person turns it off"
    );

    ensure_entry(&cfg, &place.xdg(), &place.tray()).unwrap();

    let entry = std::fs::read_to_string(place.entry()).unwrap();
    assert!(entry.contains("app --autostart"), "{entry}");
    assert!(entry.lines().any(|line| line == MARKER_LINE), "{entry}");
    assert!(
        !place.cfg_path().exists(),
        "a start does not rewrite the setting"
    );
    assert!(shown(true, &place.xdg(), &place.tray()).on);
}

#[test]
fn an_entry_that_is_in_place_is_kept_and_a_setting_that_is_off_writes_none() {
    let place = Place::new("app-autostart-keep");
    let line = format!("{} app --autostart", place.exe.display());
    let mine = place.marked(&line, "X-Mine=a person added this line\n");
    place.dir.write(format!("autostart/{ENTRY_NAME}"), &mine);
    let mut cfg = AppConfig::default();

    ensure_entry(&cfg, &place.xdg(), &place.tray()).unwrap();
    assert_eq!(
        std::fs::read_to_string(place.entry()).unwrap(),
        mine,
        "an entry that is in place is not rewritten at every start"
    );

    std::fs::remove_file(place.entry()).unwrap();
    cfg.autostart = false;
    ensure_entry(&cfg, &place.xdg(), &place.tray()).unwrap();
    assert!(!place.entry().exists(), "off means no entry");
}

#[test]
fn an_entry_that_cannot_be_written_is_an_error_the_caller_can_show() {
    let place = Place::new("app-autostart-refused");
    // a file where the directory of the entries should be
    place.dir.write("autostart", b"not a directory");

    let refused = ensure_entry(&AppConfig::default(), &place.xdg(), &place.tray());

    assert!(
        matches!(refused, Err(AppError::AutostartDirectory { .. })),
        "{refused:?}"
    );
    assert_eq!(
        shown(true, &place.xdg(), &place.tray()),
        Shown::because(Issue::Missing)
    );
}

#[test]
fn a_relative_directory_is_never_written() {
    let place = Place::new("app-autostart-relative");
    let relative = Path::new(".config/autostart");

    for result in [
        ensure_entry(&AppConfig::default(), relative, &place.tray()),
        write_entry(relative, &place.tray()),
    ] {
        assert!(
            matches!(result, Err(AppError::AutostartNoDirectory { .. })),
            "{result:?}"
        );
    }
    assert!(
        !relative.exists(),
        "nothing was made below the working directory"
    );
}

/// A file that the product did not make, however it got there.
fn put_foreign(place: &Place) -> String {
    let text =
        "[Desktop Entry]\nType=Application\nName=Mine\nExec=env CUDA_VISIBLE_DEVICES=1 ib app\n";
    place.dir.write(format!("autostart/{ENTRY_NAME}"), text);
    text.to_owned()
}

#[test]
fn a_file_the_product_did_not_make_is_never_rewritten_or_removed() {
    let place = Place::new("app-autostart-foreign");
    let theirs = put_foreign(&place);
    let mut cfg = AppConfig::default();

    let started = ensure_entry(&cfg, &place.xdg(), &place.tray());
    assert!(
        matches!(started, Err(AppError::AutostartForeignEntry { .. })),
        "{started:?}"
    );
    let turned_on = set(
        true,
        &mut cfg,
        &place.cfg_path(),
        &place.xdg(),
        &place.tray(),
    );
    assert!(
        matches!(turned_on, Err(AppError::AutostartForeignEntry { .. })),
        "{turned_on:?}"
    );
    assert!(
        !place.cfg_path().exists(),
        "a refused toggle changes nothing"
    );
    assert_eq!(
        shown(true, &place.xdg(), &place.tray()),
        Shown::because(Issue::ForeignEntry),
        "it is not counted as on by Inference Brain"
    );

    set(
        false,
        &mut cfg,
        &place.cfg_path(),
        &place.xdg(),
        &place.tray(),
    )
    .unwrap();
    assert!(
        !AppConfig::load(&place.cfg_path()).unwrap().autostart,
        "off is recorded"
    );
    assert_eq!(
        std::fs::read_to_string(place.entry()).unwrap(),
        theirs,
        "and the file stays"
    );
}

#[test]
fn the_name_earlier_builds_used_is_never_touched() {
    let place = Place::new("app-autostart-legacy");
    let legacy = place.dir.write(
        "autostart/inference-brain.desktop",
        "[Desktop Entry]\nName=Inference Brain\nExec=env X=1 ib app --autostart\nX-GNOME-Autostart-enabled=true\n",
    );
    let before = std::fs::read(&legacy).unwrap();
    let mut cfg = AppConfig::default();

    ensure_entry(&cfg, &place.xdg(), &place.tray()).unwrap();
    set(
        true,
        &mut cfg,
        &place.cfg_path(),
        &place.xdg(),
        &place.tray(),
    )
    .unwrap();
    set(
        false,
        &mut cfg,
        &place.cfg_path(),
        &place.xdg(),
        &place.tray(),
    )
    .unwrap();

    assert_eq!(std::fs::read(&legacy).unwrap(), before);
}

#[test]
fn a_link_is_never_written_through_and_never_removed() {
    use std::os::unix::fs::symlink;
    let place = Place::new("app-autostart-link");
    // a dotfiles repository keeps the person's own entry, even one that carries the mark
    let kept = place.marked(&format!("{} app --autostart", place.exe.display()), "");
    let target = place.dir.write("dotfiles/entry.desktop", &kept);
    std::fs::create_dir_all(place.xdg()).unwrap();
    symlink(&target, place.entry()).unwrap();
    let mut cfg = AppConfig::default();

    let started = ensure_entry(&cfg, &place.xdg(), &place.tray());
    let turned_on = set(
        true,
        &mut cfg,
        &place.cfg_path(),
        &place.xdg(),
        &place.window(),
    );
    set(
        false,
        &mut cfg,
        &place.cfg_path(),
        &place.xdg(),
        &place.tray(),
    )
    .unwrap();

    assert!(
        matches!(started, Err(AppError::AutostartForeignEntry { .. })),
        "{started:?}"
    );
    assert!(
        matches!(turned_on, Err(AppError::AutostartForeignEntry { .. })),
        "{turned_on:?}"
    );
    assert!(
        std::fs::symlink_metadata(place.entry())
            .unwrap()
            .is_symlink()
    );
    assert_eq!(
        std::fs::read_to_string(&target).unwrap(),
        kept,
        "the target is as it was"
    );
    assert_eq!(
        crate::testkit::entry_names(&place.xdg()),
        [ENTRY_NAME],
        "nothing beside the link"
    );
}

#[test]
fn a_dangling_link_is_not_a_gap_to_fill() {
    use std::os::unix::fs::symlink;
    let place = Place::new("app-autostart-dangling");
    std::fs::create_dir_all(place.xdg()).unwrap();
    // the checkout of the dotfiles is not restored yet
    symlink(place.dir.join("dotfiles/not-yet.desktop"), place.entry()).unwrap();

    let started = ensure_entry(&AppConfig::default(), &place.xdg(), &place.tray());

    assert!(
        matches!(started, Err(AppError::AutostartForeignEntry { .. })),
        "{started:?}"
    );
    assert!(
        std::fs::symlink_metadata(place.entry())
            .unwrap()
            .is_symlink()
    );
    assert!(
        !place.dir.join("dotfiles").exists(),
        "nothing was made at the end of the link"
    );
}

#[test]
fn an_entry_whose_program_is_gone_or_moved_is_rewritten_by_the_next_start() {
    let place = Place::new("app-autostart-stale");
    let gone = place.marked("/gone/for/good/ib app --autostart", "");
    place.dir.write(format!("autostart/{ENTRY_NAME}"), &gone);
    assert_eq!(
        shown(true, &place.xdg(), &place.tray()),
        Shown::because(Issue::Missing)
    );

    ensure_entry(&AppConfig::default(), &place.xdg(), &place.tray()).unwrap();

    let entry = std::fs::read_to_string(place.entry()).unwrap();
    assert!(
        entry.contains(&format!("Exec={} app --autostart", place.exe.display())),
        "{entry}"
    );
    assert!(shown(true, &place.xdg(), &place.tray()).on);

    // an install that moved: the old copy is still there, and this one starts the same way
    let old = place.dir.write("old/ib", b"");
    place.dir.write(
        format!("autostart/{ENTRY_NAME}"),
        place.marked(&format!("{} app --autostart", old.display()), ""),
    );
    ensure_entry(&AppConfig::default(), &place.xdg(), &place.tray()).unwrap();
    let entry = std::fs::read_to_string(place.entry()).unwrap();
    assert!(entry.contains(&place.exe.display().to_string()), "{entry}");
    assert!(!entry.contains(&old.display().to_string()), "{entry}");
}

#[test]
fn an_entry_the_desktop_switched_off_is_not_on_and_is_left_alone_by_a_start() {
    let place = Place::new("app-autostart-disabled");
    let line = format!("{} app --autostart", place.exe.display());
    let off = place.marked(&line, "X-GNOME-Autostart-enabled=false\n");
    place.dir.write(format!("autostart/{ENTRY_NAME}"), &off);

    ensure_entry(&AppConfig::default(), &place.xdg(), &place.tray()).unwrap();
    assert_eq!(std::fs::read_to_string(place.entry()).unwrap(), off);
    assert_eq!(
        shown(true, &place.xdg(), &place.tray()),
        Shown::because(Issue::Disabled)
    );

    // a person who turns it on here gets an entry that is on
    let mut cfg = AppConfig::default();
    set(
        true,
        &mut cfg,
        &place.cfg_path(),
        &place.xdg(),
        &place.tray(),
    )
    .unwrap();
    assert!(shown(true, &place.xdg(), &place.tray()).on);
}

#[test]
fn a_copy_that_runs_from_a_build_folder_writes_and_removes_nothing() {
    let place = Place::new("app-autostart-build");
    let build = LoginStart {
        origin: Origin::BuildFolder,
        ..place.tray()
    };
    let mut cfg = AppConfig::default();

    let started = ensure_entry(&cfg, &place.xdg(), &build);
    let turned_on = set(true, &mut cfg, &place.cfg_path(), &place.xdg(), &build);
    assert!(
        matches!(started, Err(AppError::AutostartBuildFolder)),
        "{started:?}"
    );
    assert!(
        matches!(turned_on, Err(AppError::AutostartBuildFolder)),
        "{turned_on:?}"
    );
    assert!(!place.xdg().exists() && !place.cfg_path().exists());
    assert_eq!(
        shown(true, &place.xdg(), &build),
        Shown::because(Issue::BuildFolder)
    );

    // the installed copy's entry is not the build's to remove; the setting is still recorded
    ensure_entry(&cfg, &place.xdg(), &place.tray()).unwrap();
    set(false, &mut cfg, &place.cfg_path(), &place.xdg(), &build).unwrap();
    assert!(place.entry().exists());
    assert!(!AppConfig::load(&place.cfg_path()).unwrap().autostart);
}

#[test]
fn a_build_is_a_path_below_a_target_directory_or_a_program_cargo_started() {
    let none = environment(&[]);
    let at = |path: &str| Origin::of(Path::new(path), &none);
    assert_eq!(at("/work/u/.local/bin/ib"), Origin::Installed);
    assert_eq!(at("/opt/inference-brain/0.1.0/ib"), Origin::Installed);
    assert_eq!(at("/work/u/ib/target/debug/ib"), Origin::BuildFolder);
    assert_eq!(
        at("/work/u/ib/target/desktop-release/inference-brain"),
        Origin::BuildFolder
    );
    assert_eq!(
        at("/work/u/ib/target/debug/deps/inference_brain-0123"),
        Origin::BuildFolder
    );
    assert_eq!(
        at("/work/u/targets/ib"),
        Origin::Installed,
        "only a directory called target"
    );
    for variable in ["CARGO", "CARGO_MANIFEST_DIR"] {
        assert_eq!(
            Origin::of(Path::new("/opt/ib"), environment(&[(variable, "/x")])),
            Origin::BuildFolder,
            "{variable}"
        );
    }
    assert_eq!(
        Origin::of(Path::new("/opt/ib"), environment(&[("CARGO", "")])),
        Origin::Installed,
        "a variable set empty is unset"
    );
}

#[test]
fn what_is_claimed_of_the_setting_follows_the_entry_every_time_it_is_asked() {
    let place = Place::new("app-autostart-shown");
    let on = |setting| shown(setting, &place.xdg(), &place.tray());
    assert_eq!(on(false), Shown::OFF, "the setting is off: nothing to say");
    assert_eq!(on(true), Shown::because(Issue::Missing));

    ensure_entry(&AppConfig::default(), &place.xdg(), &place.tray()).unwrap();
    assert_eq!(on(true), Shown::ON);
    assert_eq!(
        on(false),
        Shown::OFF,
        "the entry is there and the setting is off"
    );

    std::fs::remove_file(place.entry()).unwrap();
    assert_eq!(
        on(true),
        Shown::because(Issue::Missing),
        "a person removed it"
    );
}

#[test]
fn the_setting_is_read_from_app_toml_on_its_own() {
    let dir = TempDir::new("app-autostart-setting");
    let path = dir.join("app.toml");
    assert_eq!(setting_in(&path), Some(true), "no file: the default");

    dir.write("app.toml", "terminal = [\"foot\"]\n");
    assert_eq!(setting_in(&path), Some(true), "no key: the default");
    dir.write("app.toml", "autostart = false\n");
    assert_eq!(setting_in(&path), Some(false));
    dir.write("app.toml", "autostart = \"maybe\"\n");
    assert_eq!(setting_in(&path), None);
    dir.write("app.toml", "autostart = [\n");
    assert_eq!(
        setting_in(&path),
        None,
        "not TOML: the caller keeps what it had"
    );
}
