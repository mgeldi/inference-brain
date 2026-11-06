//! `ensure_user_dir`: create private or accept what is already private and ours, refuse the
//! rest without changing it.
use super::user_dir::open_error;
use super::*;
use crate::testkit::TempDir;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::PathBuf;

fn mode_of(path: &Path) -> u32 {
    std::fs::symlink_metadata(path).unwrap().mode() & 0o7777
}

fn private_directory_in(temp: &TempDir, name: &str, mode: u32) -> PathBuf {
    let path = temp.join(name);
    std::fs::create_dir(&path).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
    path
}

#[test]
fn a_missing_directory_is_created_private() {
    let temp = TempDir::new("user-dir-create");
    let path = temp.join("fresh");

    ensure_user_dir(&path).unwrap();

    assert!(std::fs::symlink_metadata(&path).unwrap().is_dir());
    assert_eq!(mode_of(&path), 0o700);
}

#[test]
fn a_private_directory_of_ours_is_accepted_and_left_alone() {
    let temp = TempDir::new("user-dir-accept");
    let path = private_directory_in(&temp, "mine", 0o700);
    let entry = temp.write("mine/state", b"kept");

    ensure_user_dir(&path).unwrap();
    ensure_user_dir(&path).unwrap();

    assert_eq!(std::fs::read(entry).unwrap(), b"kept");
    assert_eq!(mode_of(&path), 0o700);
}

#[test]
fn group_or_other_bits_are_refused_and_not_repaired() {
    let temp = TempDir::new("user-dir-exposed");
    for mode in [0o750, 0o770, 0o705, 0o707, 0o755, 0o777] {
        let path = private_directory_in(&temp, &format!("mode-{mode:o}"), mode);

        let error = ensure_user_dir(&path).unwrap_err();

        assert!(
            matches!(&error, UserDirError::Exposed { path: named, mode: seen } if *named == path && *seen == mode),
            "{mode:o}: {error}"
        );
        assert!(error.to_string().contains(&path.display().to_string()));
        assert_eq!(mode_of(&path), mode, "a refused directory keeps its mode");
    }
}

#[test]
fn a_symbolic_link_is_refused_whatever_it_points_at() {
    let temp = TempDir::new("user-dir-link");
    let target = private_directory_in(&temp, "target", 0o700);
    let to_directory = temp.join("link-to-directory");
    symlink(&target, &to_directory).unwrap();
    let dangling = temp.join("dangling");
    symlink(temp.join("nowhere"), &dangling).unwrap();

    for link in [&to_directory, &dangling] {
        let error = ensure_user_dir(link).unwrap_err();

        assert!(
            matches!(&error, UserDirError::NotADirectory { path } if path == link),
            "{error}"
        );
    }
    assert!(
        !temp.join("nowhere").exists(),
        "a link is not followed to create its target"
    );
    assert_eq!(mode_of(&target), 0o700);
}

#[test]
fn a_file_is_refused() {
    let temp = TempDir::new("user-dir-file");
    let file = temp.write("occupied", b"x");

    let error = ensure_user_dir(&file).unwrap_err();

    assert!(
        matches!(&error, UserDirError::NotADirectory { path } if *path == file),
        "{error}"
    );
    assert_eq!(std::fs::read(&file).unwrap(), b"x");
}

#[test]
fn a_directory_of_another_user_is_refused_before_its_mode_is_looked_at() {
    // `/` belongs to root and is 0755: refused as foreign, never chmod-ed.
    let root = Path::new("/");
    if owned_by_current_user(&std::fs::symlink_metadata(root).unwrap()) {
        crate::testkit::skip("`/` is owned by the user this test runs as");
        return;
    }
    let before = mode_of(root);

    let error = ensure_user_dir(root).unwrap_err();

    assert!(
        matches!(&error, UserDirError::Foreign { path } if path == root),
        "{error}"
    );
    assert_eq!(mode_of(root), before);
}

#[test]
fn a_directory_that_cannot_be_entered_is_reported_as_foreign_when_it_is_another_users() {
    // What `open` says for a stranger's 0700 directory, with `/` (root's) as the stranger's.
    let stranger = Path::new("/");
    if owned_by_current_user(&std::fs::symlink_metadata(stranger).unwrap()) {
        crate::testkit::skip("`/` is owned by the user this test runs as");
        return;
    }
    let denied = io::Error::from(io::ErrorKind::PermissionDenied);
    assert!(matches!(
        open_error(stranger, denied),
        UserDirError::Foreign { path } if path == stranger
    ));

    // A directory of ours that cannot be entered keeps the operating system's reason.
    let temp = TempDir::new("user-dir-denied");
    let denied = io::Error::from(io::ErrorKind::PermissionDenied);
    assert!(matches!(
        open_error(temp.path(), denied),
        UserDirError::Open { .. }
    ));
}

#[test]
fn a_missing_parent_is_a_create_error_that_names_the_directory() {
    let temp = TempDir::new("user-dir-parent");
    let path = temp.join("absent/child");

    let error = ensure_user_dir(&path).unwrap_err();

    assert!(
        matches!(&error, UserDirError::Create { path: named, .. } if *named == path),
        "{error}"
    );
    assert!(!temp.join("absent").exists());
}

#[test]
fn a_directory_this_call_created_is_secured_whatever_the_umask_left_of_its_mode() {
    // The mkdir of a process with umask 0277 leaves 0400; `create_with` stands in for it (a
    // test must not change the umask of the whole process).
    let temp = TempDir::new("user-dir-umask");
    let path = temp.join("fresh");

    user_dir::ensure_user_dir_created_with(&path, 0o400).unwrap();

    assert_eq!(
        mode_of(&path),
        0o700,
        "an owner that cannot enter is repaired"
    );
    std::fs::create_dir(path.join("next")).unwrap();
}

#[test]
fn a_directory_that_was_already_there_is_never_repaired_by_the_securing_step() {
    let temp = TempDir::new("user-dir-no-repair");
    let path = private_directory_in(&temp, "mine", 0o500);

    // Already there: judged as found (0500 has no group or other bits) and left as it is.
    user_dir::ensure_user_dir_created_with(&path, 0o700).unwrap();

    assert_eq!(mode_of(&path), 0o500);
}
