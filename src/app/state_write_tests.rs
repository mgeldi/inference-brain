//! The two files the tray app writes for itself, `app.toml` and the autostart entry: each is
//! replaced atomically, so a reader or a crash never sees half of one.
use super::autostart::{self, ENTRY_NAME, LoginStart, Origin};
use super::config::AppConfig;
use super::error::AppError;
use crate::testkit::{PATIENCE, TempDir, entry_names};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

fn mode_of(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o7777
}

/// A file that is replaced, not rewritten in place, is a different inode afterwards.
fn inode_of(path: &Path) -> u64 {
    std::fs::metadata(path).unwrap().ino()
}

#[test]
fn app_config_save_survives_an_interrupted_write() {
    // A directory with content at the path: the rename fails once the new file is complete,
    // the point at which a crash would also leave the target as it was.
    let temp = TempDir::new("app-config-interrupted");
    let blocked = temp.join("app.toml");
    temp.write("app.toml/keep.txt", b"previous");

    let error = AppConfig::default().save(&blocked).unwrap_err();

    assert!(matches!(error, AppError::WriteConfig { .. }), "{error:?}");
    assert!(error.to_string().contains("app.toml"), "{error}");
    assert_eq!(
        std::fs::read(blocked.join("keep.txt")).unwrap(),
        b"previous"
    );
    assert_eq!(
        entry_names(temp.path()),
        ["app.toml"],
        "a temporary file was left behind"
    );

    // The file a save does publish is private, and replaces the one before it as a whole.
    let path = temp.join("inference-brain/app.toml");
    let first = AppConfig {
        autostart: false,
        ..AppConfig::default()
    };
    first.save(&path).unwrap();
    assert_eq!(mode_of(&path), 0o600);
    assert_eq!(mode_of(path.parent().unwrap()), 0o700);
    let second = AppConfig {
        autostart: true,
        terminal: vec!["foot".into()],
        ..first
    };
    let before = inode_of(&path);
    second.save(&path).unwrap();
    assert_ne!(inode_of(&path), before, "the file was rewritten in place");
    assert_eq!(AppConfig::load(&path).unwrap(), second);
    assert_eq!(entry_names(path.parent().unwrap()), ["app.toml"]);
}

#[test]
fn app_config_readers_never_see_a_torn_file() {
    let temp = TempDir::new("app-config-readers");
    let path = temp.join("app.toml");
    let large = |tag: &str| AppConfig {
        path_prepend: (0..4000)
            .map(|index| PathBuf::from(format!("/opt/{tag}/toolchain/{index}")))
            .collect(),
        ..AppConfig::default()
    };
    let (old, new) = (large("old"), large("new"));
    old.save(&path).unwrap();
    let (writer_path, writer_old, writer_new) = (path.clone(), old.clone(), new.clone());
    let writer = std::thread::spawn(move || {
        for round in 0..40 {
            let config = if round % 2 == 0 {
                &writer_new
            } else {
                &writer_old
            };
            config.save(&writer_path).unwrap();
        }
    });

    let deadline = std::time::Instant::now() + PATIENCE;
    while !writer.is_finished() && std::time::Instant::now() < deadline {
        let seen = AppConfig::load(&path).expect("a torn app.toml was visible");
        assert!(seen == old || seen == new);
    }
    writer.join().unwrap();
}

#[test]
fn autostart_entry_is_written_atomically() {
    let temp = TempDir::new("autostart-atomic");
    let cfg_path = temp.join("inference-brain/app.toml");
    let xdg = temp.join("autostart");
    let mut cfg = AppConfig::default();
    let args = ["app", "--autostart"];
    let old = LoginStart {
        exe: Path::new("/opt/ib/old"),
        args: &args,
        origin: Origin::Installed,
    };
    let new = LoginStart {
        exe: Path::new("/opt/ib/new"),
        args: &args,
        origin: Origin::Installed,
    };

    autostart::set(true, &mut cfg, &cfg_path, &xdg, &old).unwrap();
    let before = inode_of(&xdg.join(ENTRY_NAME));
    autostart::set(true, &mut cfg, &cfg_path, &xdg, &new).unwrap();
    assert_ne!(
        inode_of(&xdg.join(ENTRY_NAME)),
        before,
        "the entry was rewritten in place"
    );

    let entry = std::fs::read_to_string(xdg.join(ENTRY_NAME)).unwrap();
    assert!(
        entry.contains("Exec=/opt/ib/new app --autostart"),
        "{entry}"
    );
    assert_eq!(
        entry_names(&xdg),
        [ENTRY_NAME],
        "no temporary file is left beside it"
    );
    // The entry is for the desktop session to read: it is not made private.
    assert_ne!(mode_of(&xdg.join(ENTRY_NAME)) & 0o044, 0);

    // The write is refused (a directory that cannot be written to): what was there stays, whole,
    // and no temporary file is left beside it.
    let before_text = std::fs::read(xdg.join(ENTRY_NAME)).unwrap();
    std::fs::set_permissions(&xdg, std::fs::Permissions::from_mode(0o555)).unwrap();
    let mut other = AppConfig::default();
    let refused = autostart::set(true, &mut other, &cfg_path, &xdg, &old);
    std::fs::set_permissions(&xdg, std::fs::Permissions::from_mode(0o755)).unwrap();
    let error = refused.unwrap_err();
    assert!(
        matches!(error, AppError::AutostartEntry { .. }),
        "{error:?}"
    );
    assert!(error.to_string().contains(ENTRY_NAME), "{error}");
    assert_eq!(std::fs::read(xdg.join(ENTRY_NAME)).unwrap(), before_text);
    assert_eq!(entry_names(&xdg), [ENTRY_NAME]);
}
