//! `app.toml` is the user's file: kept in a dotfiles repository it is a symlink, and writing it
//! must change what the link points at, not replace the link. (The autostart entry is the other
//! way round: a link at its name is the person's, and is never written through; see
//! `autostart::tests`.)
use super::config::AppConfig;
use crate::testkit::{TempDir, entry_names};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;

fn is_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path).unwrap().is_symlink()
}

#[test]
fn saving_app_config_through_a_symlink_replaces_its_target_and_keeps_the_link() {
    let temp = TempDir::new("app-config-link");
    let target = temp.write("dotfiles/app.toml", "autostart = false\n");
    std::fs::create_dir(temp.join("config")).unwrap();
    let link = temp.join("config/app.toml");
    symlink(&target, &link).unwrap();
    let wanted = AppConfig {
        autostart: true,
        terminal: vec!["foot".into()],
        ..AppConfig::default()
    };

    wanted.save(&link).unwrap();

    assert!(is_link(&link), "the link was replaced by a regular file");
    assert!(!is_link(&target));
    assert_eq!(AppConfig::load(&target).unwrap(), wanted);
    assert_eq!(AppConfig::load(&link).unwrap(), wanted);
    let mode = std::fs::metadata(&target).unwrap().permissions().mode() & 0o7777;
    assert_eq!(mode, 0o600);
    assert_eq!(entry_names(&temp.join("dotfiles")), ["app.toml"]);
    assert_eq!(entry_names(&temp.join("config")), ["app.toml"]);
}

#[test]
fn saving_app_config_through_a_link_to_a_missing_file_creates_that_file() {
    let temp = TempDir::new("app-config-dangling");
    std::fs::create_dir(temp.join("dotfiles")).unwrap();
    let link = temp.join("app.toml");
    symlink("dotfiles/app.toml", &link).unwrap();

    AppConfig::default().save(&link).unwrap();

    assert!(is_link(&link));
    assert_eq!(
        AppConfig::load(&temp.join("dotfiles/app.toml")).unwrap(),
        AppConfig::default()
    );
}

#[test]
fn saving_app_config_through_a_link_into_a_missing_directory_creates_no_directory() {
    let temp = TempDir::new("app-config-no-dotfiles");
    let link = temp.join("app.toml");
    symlink("dotfiles/ib/app.toml", &link).unwrap();

    AppConfig::default().save(&link).unwrap();

    assert!(
        !is_link(&link),
        "the link is replaced, as before the link was followed"
    );
    assert!(!temp.join("dotfiles").exists());
    assert_eq!(AppConfig::load(&link).unwrap(), AppConfig::default());
}
