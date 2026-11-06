use super::*;
use std::path::PathBuf;
#[test]
fn replacement_overwrites_and_releases_lock() {
    let temp = crate::testkit::TempDir::new("platform-fs");
    let root = temp.join("private");
    private_directory(&root).unwrap();
    let lock = private_file(&root.join("lock"), PrivateOpen::OpenOrCreate).unwrap();
    lock_exclusive(&lock).unwrap();
    let second = private_file(&root.join("lock"), PrivateOpen::OpenOrCreate).unwrap();
    assert!(lock_exclusive(&second).is_err());
    drop(lock);
    lock_exclusive(&second).unwrap();
    drop(second);
    std::fs::write(root.join("source"), b"new").unwrap();
    std::fs::write(root.join("target"), b"old").unwrap();
    replace(&root.join("source"), &root.join("target")).unwrap();
    assert_eq!(std::fs::read(root.join("target")).unwrap(), b"new");
    sync_directory(&root).unwrap();
}

#[cfg(unix)]
#[test]
fn is_root_matches_geteuid() {
    // SAFETY: `geteuid` has no preconditions and no side effects.
    let root = unsafe { libc::geteuid() } == 0;
    assert_eq!(is_root(), root);
}

/// What the tests that skip themselves as root rely on: root ignores a directory's mode, anyone
/// else is refused.
#[cfg(unix)]
#[test]
fn is_root_says_whether_file_permissions_are_ignored() {
    let scratch = crate::testkit::TempDir::new("is-root");
    let locked = scratch.join("locked");
    std::fs::create_dir(&locked).unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o500)).unwrap();

    let created = std::fs::File::create(locked.join("file"));
    // Before the assertion: the scratch directory is removed next, and needs its mode back to be.
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o700)).unwrap();

    assert_eq!(created.is_ok(), is_root());
}

/// What the daemon lock, the runtime directory and the staging root rely on: a path found on
/// disk was made by this user.
#[cfg(unix)]
#[test]
fn owned_by_current_user_is_true_for_what_this_process_made() {
    let scratch = crate::testkit::TempDir::new("owned-by");
    let file = scratch.write("file", b"x");

    assert!(owned_by_current_user(&std::fs::metadata(&file).unwrap()));
    assert!(owned_by_current_user(
        &std::fs::symlink_metadata(scratch.path()).unwrap()
    ));
}

/// The root directory belongs to root: a different owner for everyone who is not root.
#[cfg(unix)]
#[test]
fn owned_by_current_user_is_false_for_a_path_of_another_owner() {
    if is_root() {
        return;
    }

    assert!(!owned_by_current_user(
        &std::fs::symlink_metadata("/").unwrap()
    ));
}

// ---- write_atomic -----------------------------------------------------------------------------

use crate::testkit::{TempDir, entry_names};
use std::collections::BTreeSet;
use std::io;

#[cfg(unix)]
fn mode_of(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).unwrap().permissions().mode() & 0o7777
}

#[test]
fn write_atomic_replaces_the_target_and_leaves_no_temp() {
    let temp = TempDir::new("fs-atomic-replace");
    let target = temp.join("state.json");

    write_atomic(&target, b"old", Mode::Shared).unwrap();
    write_atomic(&target, b"new content", Mode::Private).unwrap();

    assert_eq!(std::fs::read(&target).unwrap(), b"new content");
    assert_eq!(entry_names(temp.path()), ["state.json"]);
}

#[test]
fn write_atomic_keeps_old_content_when_the_guard_fails() {
    let temp = TempDir::new("fs-atomic-guard");
    let target = temp.write("state.json", b"old");

    let error = write_atomic_guarded(&target, b"new", Mode::Private, |staged| {
        assert_eq!(
            std::fs::read(staged).unwrap(),
            b"new",
            "the guard sees the finished temporary file"
        );
        Err(io::Error::other("refused by the guard"))
    })
    .unwrap_err();

    assert_eq!(error.to_string(), "refused by the guard");
    assert!(!was_published(&error));
    assert_eq!(std::fs::read(&target).unwrap(), b"old");
    assert_eq!(
        entry_names(temp.path()),
        ["state.json"],
        "the temporary file stayed"
    );
}

#[cfg(unix)]
#[test]
fn write_atomic_guard_can_adjust_the_staged_file_before_it_is_published() {
    use std::os::unix::fs::PermissionsExt;
    let temp = TempDir::new("fs-atomic-guard-mode");
    let target = temp.join("settings.toml");

    write_atomic_guarded(&target, b"x = 1\n", Mode::Shared, |staged| {
        std::fs::set_permissions(staged, std::fs::Permissions::from_mode(0o640))
    })
    .unwrap();

    assert_eq!(mode_of(&target), 0o640);
}

#[cfg(unix)]
#[test]
fn write_atomic_private_mode_is_0600() {
    use std::os::unix::fs::PermissionsExt;
    let temp = TempDir::new("fs-atomic-private");
    let shared = temp.join("shared");
    std::fs::create_dir(&shared).unwrap();
    std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o755)).unwrap();
    let target = shared.join("fresh/deeper/state.json");

    write_atomic(&target, b"{}", Mode::Private).unwrap();
    write_atomic(&target, b"{\"again\":true}", Mode::Private).unwrap();

    assert_eq!(mode_of(&target), 0o600);
    assert_eq!(mode_of(&shared.join("fresh")), 0o700);
    assert_eq!(mode_of(&shared.join("fresh/deeper")), 0o700);
    assert_eq!(
        mode_of(&shared),
        0o755,
        "an existing directory is left alone"
    );
    assert_eq!(entry_names(&shared.join("fresh/deeper")), ["state.json"]);
}

#[test]
fn write_atomic_removes_the_temp_when_the_directory_is_missing() {
    let temp = TempDir::new("fs-atomic-missing-directory");
    let missing = temp.join("not-there");

    let error = write_atomic(&missing.join("state.json"), b"x", Mode::Shared).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::NotFound, "{error}");
    assert!(
        !missing.exists(),
        "a shared write does not create directories"
    );
    assert!(entry_names(temp.path()).is_empty());
}

#[test]
fn write_atomic_removes_the_temp_when_the_replace_fails() {
    // A directory with content at the target: the rename fails after the temporary file is
    // complete, the point at which a crash would also leave the target as it was.
    let temp = TempDir::new("fs-atomic-replace-fails");
    let target = temp.join("state.json");
    temp.write("state.json/keep.txt", b"previous");

    let error = write_atomic(&target, b"replacement", Mode::Private).unwrap_err();

    assert!(!was_published(&error), "{error}");
    assert_eq!(std::fs::read(target.join("keep.txt")).unwrap(), b"previous");
    assert_eq!(entry_names(temp.path()), ["state.json"]);
}

#[test]
fn a_target_without_a_parent_directory_is_refused_as_invalid_input() {
    let error = write_atomic(Path::new(""), b"x", Mode::Shared).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    assert!(error.to_string().contains("no parent directory"), "{error}");
}

#[cfg(unix)]
#[test]
fn a_temp_is_a_new_file_so_a_planted_link_or_leftover_is_never_followed_or_reused() {
    let temp = TempDir::new("fs-atomic-planted");
    let victim = temp.write("victim", b"keep me");
    let link = temp.join(".t.tmp-1-0");
    std::os::unix::fs::symlink(&victim, &link).unwrap();
    let leftover = temp.write(".t.tmp-1-1", b"half a file");
    let free = temp.join(".t.tmp-1-2");

    for mode in [Mode::Private, Mode::Shared] {
        let candidates = [link.clone(), leftover.clone(), free.clone()].into_iter();
        let (_file, staged) = atomic::create_staged(mode, candidates).unwrap();
        assert_eq!(staged.path(), free, "{mode:?}");
        drop(staged);
        assert!(!free.exists(), "the temporary file is removed when dropped");
    }

    assert_eq!(std::fs::read(&victim).unwrap(), b"keep me");
    assert_eq!(std::fs::read(&leftover).unwrap(), b"half a file");
    assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
}

#[test]
fn temp_sibling_names_do_not_collide_across_threads() {
    let path = Path::new("state/last-model");
    let threads: Vec<_> = (0..8)
        .map(|_| {
            std::thread::spawn(|| {
                (0..500)
                    .map(|_| temp_sibling(Path::new("state/last-model")))
                    .collect::<Vec<_>>()
            })
        })
        .collect();

    let all: Vec<PathBuf> = threads
        .into_iter()
        .flat_map(|thread| thread.join().unwrap())
        .collect();

    assert_eq!(all.len(), 4000);
    assert_eq!(all.iter().collect::<BTreeSet<_>>().len(), 4000);
    let prefix = format!(".last-model.tmp-{}-", std::process::id());
    for name in &all {
        assert_eq!(name.parent(), path.parent());
        let leaf = name.file_name().unwrap().to_string_lossy();
        assert!(leaf.starts_with(&prefix), "{leaf}");
    }
}

// ---- read_array -------------------------------------------------------------------------------

#[test]
fn read_array_returns_the_next_bytes_and_leaves_the_rest() {
    let mut remaining: &[u8] = &[1, 2, 3, 4, 5];
    assert_eq!(read_array::<2>(&mut remaining).unwrap(), [1, 2]);
    assert_eq!(read_array::<3>(&mut remaining).unwrap(), [3, 4, 5]);
    assert!(remaining.is_empty());
    assert_eq!(read_array::<0>(&mut remaining).unwrap(), [0u8; 0]);
}

#[test]
fn read_array_reports_a_short_read() {
    let mut remaining: &[u8] = &[1, 2, 3];
    let error = read_array::<4>(&mut remaining).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
}
