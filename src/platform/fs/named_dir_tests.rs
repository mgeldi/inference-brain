//! `ensure_named_dir`: a directory the operator named for the control socket. An existing one is
//! judged by what was opened (owner, writability), never repaired; a missing one is created
//! private.
use super::named_dir::{Refusal, verdict};
use super::*;
use crate::testkit::TempDir;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::PathBuf;

fn mode_of(path: &Path) -> u32 {
    std::fs::symlink_metadata(path).unwrap().mode() & 0o7777
}

fn directory_with_mode(temp: &TempDir, name: &str, mode: u32) -> PathBuf {
    let path = temp.join(name);
    std::fs::create_dir(&path).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
    path
}

/// A user id that is neither this user's nor root's.
fn a_stranger() -> Option<u32> {
    let own = effective_uid();
    if own == 0 {
        crate::testkit::skip("root trusts every owner, so no user is a stranger to it");
        return None;
    }
    Some(own + 1)
}

#[test]
fn the_verdict_trusts_this_user_and_root_and_nobody_else() {
    let own = 1000;
    assert_eq!(verdict(own, 0o755, own), Ok(()));
    assert_eq!(verdict(0, 0o755, own), Ok(()));
    assert_eq!(verdict(1001, 0o755, own), Err(Refusal::Foreign));
    assert_eq!(verdict(1001, 0o700, own), Err(Refusal::Foreign));
    // A stranger's directory is refused whatever else is true of it, a sticky bit included.
    assert_eq!(verdict(1001, 0o1777, own), Err(Refusal::Foreign));
}

#[test]
fn the_verdict_refuses_a_directory_others_can_write_unless_it_is_sticky() {
    let own = 1000;
    for mode in [0o775, 0o757, 0o777, 0o772, 0o722, 0o720, 0o702] {
        assert_eq!(
            verdict(own, mode, own),
            Err(Refusal::Writable { mode }),
            "{mode:o}"
        );
        assert_eq!(
            verdict(0, mode, own),
            Err(Refusal::Writable { mode }),
            "root-owned {mode:o}"
        );
    }
    for mode in [0o700, 0o750, 0o755, 0o705, 0o1777, 0o1775, 0o1757, 0o1700] {
        assert_eq!(verdict(own, mode, own), Ok(()), "{mode:o}");
        assert_eq!(verdict(0, mode, own), Ok(()), "root-owned {mode:o}");
    }
}

#[test]
fn a_directory_of_ours_that_nobody_else_can_write_is_accepted_and_left_alone() {
    let temp = TempDir::new("named-dir-accept");
    for mode in [0o700, 0o750, 0o755, 0o705] {
        let path = directory_with_mode(&temp, &format!("mode-{mode:o}"), mode);
        let entry = temp.write(format!("mode-{mode:o}/state"), b"kept");

        ensure_named_dir(&path).unwrap();

        assert_eq!(std::fs::read(entry).unwrap(), b"kept");
        assert_eq!(mode_of(&path), mode, "an existing directory is not touched");
    }
}

#[test]
fn a_directory_others_can_write_is_refused_and_not_repaired() {
    let temp = TempDir::new("named-dir-writable");
    for mode in [0o775, 0o757, 0o777, 0o722] {
        let path = directory_with_mode(&temp, &format!("mode-{mode:o}"), mode);

        let error = ensure_named_dir(&path).unwrap_err();

        assert!(
            matches!(&error, UserDirError::Writable { path: named, mode: seen } if *named == path && *seen == mode),
            "{mode:o}: {error}"
        );
        assert!(error.to_string().contains(&path.display().to_string()));
        assert_eq!(mode_of(&path), mode, "a refused directory keeps its mode");
    }
}

#[test]
fn a_sticky_shared_directory_stays_usable() {
    // `/tmp` itself: root's, everyone writes, nobody can rename another user's entry.
    let tmp = Path::new("/tmp");
    if mode_of(tmp) & 0o1000 == 0 {
        crate::testkit::skip("`/tmp` is not sticky on this host");
        return;
    }
    ensure_named_dir(tmp).unwrap();

    let temp = TempDir::new("named-dir-sticky");
    let ours = directory_with_mode(&temp, "sticky", 0o1777);
    ensure_named_dir(&ours).unwrap();
    assert_eq!(mode_of(&ours), 0o1777);
}

#[test]
fn a_squatted_directory_of_a_stranger_is_refused_even_with_a_sticky_bit() {
    let Some(stranger) = a_stranger() else { return };
    let temp = TempDir::new("named-dir-squat");
    let squatted = directory_with_mode(&temp, "inference-brain", 0o1777);
    let quiet = directory_with_mode(&temp, "quiet", 0o700);
    let _stranger = use_effective_uid(stranger);

    for path in [&squatted, &quiet] {
        let error = ensure_named_dir(path).unwrap_err();

        assert!(
            matches!(&error, UserDirError::Foreign { path: named } if named == path),
            "{error}"
        );
        assert!(error.to_string().contains(&path.display().to_string()));
    }
    assert_eq!(
        mode_of(&squatted),
        0o1777,
        "a refused directory is not chmod-ed"
    );
    assert_eq!(mode_of(&quiet), 0o700);
}

#[test]
fn a_directory_of_root_is_accepted() {
    // `/` belongs to root and is 0755: the owner a stranger cannot be.
    ensure_named_dir(Path::new("/")).unwrap();
}

#[test]
fn a_link_is_refused_whatever_it_points_at_and_never_followed() {
    let temp = TempDir::new("named-dir-link");
    let target = directory_with_mode(&temp, "target", 0o700);
    let to_directory = temp.join("link-to-directory");
    symlink(&target, &to_directory).unwrap();
    let dangling = temp.join("dangling");
    symlink(temp.join("nowhere"), &dangling).unwrap();

    for link in [&to_directory, &dangling] {
        let error = ensure_named_dir(link).unwrap_err();

        assert!(
            matches!(&error, UserDirError::NotADirectory { path } if path == link),
            "{error}"
        );
    }
    assert!(
        !temp.join("nowhere").exists(),
        "a link target is not created"
    );
    assert_eq!(std::fs::read_dir(&target).unwrap().count(), 0);
}

#[test]
fn a_file_is_refused() {
    let temp = TempDir::new("named-dir-file");
    let file = temp.write("occupied", b"x");

    let error = ensure_named_dir(&file).unwrap_err();

    assert!(
        matches!(&error, UserDirError::NotADirectory { path } if *path == file),
        "{error}"
    );
}

#[test]
fn a_missing_directory_is_created_private_with_its_missing_parents() {
    let temp = TempDir::new("named-dir-create");
    let path = temp.join("a/b/run");

    ensure_named_dir(&path).unwrap();

    assert!(std::fs::symlink_metadata(&path).unwrap().is_dir());
    assert_eq!(mode_of(&path), 0o700);
    assert_eq!(mode_of(&temp.join("a")), 0o700);
    ensure_named_dir(&path).unwrap();
}

#[test]
fn the_verdict_is_taken_from_the_descriptor_that_was_opened() {
    // The directory the check opened is the one it judges, not whatever the name means a
    // moment later: after the swap the name is a world-writable stranger's-style directory,
    // the descriptor still is the good one.
    let temp = TempDir::new("named-dir-descriptor");
    let name = directory_with_mode(&temp, "run", 0o700);
    let opened = open_dir_nofollow(&name).unwrap();
    std::fs::rename(&name, temp.join("run.moved")).unwrap();
    directory_with_mode(&temp, "run", 0o777);

    super::named_dir::check_opened(&name, &opened).unwrap();
    assert!(matches!(
        ensure_named_dir(&name).unwrap_err(),
        UserDirError::Writable { .. }
    ));
}

#[test]
fn a_directory_this_call_created_is_secured_whatever_the_umask_left_of_its_mode() {
    // The mkdir of a process with umask 0277 leaves 0400 (a test must not change the umask of
    // the whole process, so the requested mode stands in for it).
    let temp = TempDir::new("named-dir-umask");
    let path = temp.join("fresh");

    super::named_dir::ensure_named_dir_created_with(&path, 0o400).unwrap();

    assert_eq!(mode_of(&path), 0o700);
}
