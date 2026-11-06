//! The per-user defaults, resolved from an injected environment and checked on real directories.
use super::*;
use crate::testkit::TempDir;
use std::ffi::OsString;
use std::os::unix::fs::{PermissionsExt, symlink};

fn socket_in(runtime_dir: Option<&str>, usable: bool) -> PathBuf {
    socket_with(runtime_dir, |_| usable)
}

/// The socket for user 1000 when `usable` says which of the candidate directories are.
fn socket_with(runtime_dir: Option<&str>, usable: impl Fn(&Path) -> bool) -> PathBuf {
    let runtime_dir = runtime_dir.map(OsString::from);
    control_directory_in(runtime_dir.as_deref(), 1000, usable).join(CONTROL_SOCKET)
}

fn directory_with_mode(temp: &TempDir, name: &str, mode: u32) -> PathBuf {
    let path = temp.join(name);
    std::fs::create_dir(&path).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
    path
}

#[test]
fn control_socket_is_in_the_runtime_directory_when_it_is_usable() {
    assert_eq!(
        socket_in(Some("/run/user/1000"), true),
        Path::new("/run/user/1000/inference-brain/control.sock")
    );
    assert_eq!(
        socket_in(Some("/run/user/1000/"), true),
        Path::new("/run/user/1000/inference-brain/control.sock")
    );
}

#[test]
fn control_socket_falls_back_to_the_user_run_directory_when_the_variable_is_no_use() {
    let run_user = Path::new("/run/user/1000/inference-brain/control.sock");
    assert_eq!(socket_in(None, true), run_user);
    assert_eq!(socket_in(Some(""), true), run_user);
    assert_eq!(socket_in(Some("run/user/1000"), true), run_user);
    // The variable names a directory that is no use; `/run/user/<uid>` is.
    let only_run_user = |dir: &Path| dir == Path::new("/run/user/1000");
    assert_eq!(socket_with(Some("/srv/other"), only_run_user), run_user);
    let long = format!("/run/{}", "x".repeat(100));
    assert_eq!(socket_with(Some(&long), |_| true), run_user);
}

#[test]
fn the_variable_wins_over_the_user_run_directory() {
    assert_eq!(
        socket_with(Some("/srv/runtime"), |_| true),
        Path::new("/srv/runtime/inference-brain/control.sock")
    );
}

#[test]
fn control_socket_falls_back_to_the_per_user_temp_root_when_nothing_is_usable() {
    let fallback = Path::new("/tmp/inference-brain-1000/control.sock");
    assert_eq!(socket_in(None, false), fallback);
    assert_eq!(socket_in(Some("/run/user/1000"), false), fallback);
    assert_eq!(socket_in(Some("/srv/runtime"), false), fallback);
    assert_eq!(socket_with(Some("/srv/runtime"), |_| false), fallback);
}

#[test]
fn control_socket_path_just_under_the_socket_limit_is_kept() {
    // `<dir>/inference-brain/control.sock` is `dir.len() + 29`; 107 bytes still fit `sun_path`.
    let fits = format!("/{}", "x".repeat(107 - 29 - 1));
    assert_eq!(socket_in(Some(&fits), true).as_os_str().len(), 107);
    assert!(socket_in(Some(&fits), true).starts_with(&fits));
    // One byte more does not fit; the user run directory (usable too) is next.
    let too_long = format!("{fits}x");
    assert_eq!(
        socket_in(Some(&too_long), true),
        Path::new("/run/user/1000/inference-brain/control.sock")
    );
    assert_eq!(
        socket_with(Some(&too_long), |dir| dir == Path::new(&too_long)),
        Path::new("/tmp/inference-brain-1000/control.sock")
    );
}

#[test]
fn temp_root_names_the_user_so_two_users_never_share_it() {
    assert_eq!(temp_root_for(0), Path::new("/tmp/inference-brain-0"));
    assert_eq!(temp_root_for(1000), Path::new("/tmp/inference-brain-1000"));
    assert_ne!(temp_root_for(1000), temp_root_for(1001));
}

#[test]
fn slot_cache_and_staging_are_below_the_temp_root_of_this_user() {
    let root = temp_root_for(effective_uid());
    assert_eq!(default_slot_cache_dir(), root.join("slot-cache"));
    assert_eq!(default_cache_staging_dir(), root.join("cache-staging"));
}

#[test]
fn a_runtime_directory_is_usable_only_when_ours_and_not_writable_by_others() {
    let temp = TempDir::new("runtime-usable");
    for (mode, usable) in [
        (0o700, true),
        (0o755, true),
        (0o775, false),
        (0o757, false),
        (0o777, false),
    ] {
        let dir = directory_with_mode(&temp, &format!("mode-{mode:o}"), mode);
        assert_eq!(runtime_dir_usable(&dir), usable, "{mode:o}");
    }
}

#[test]
fn a_link_is_not_followed_when_the_value_ends_in_a_separator() {
    // `lstat("link/")` resolves the link: the trailing separators come off first.
    let temp = TempDir::new("runtime-trailing-slash");
    let real = directory_with_mode(&temp, "real", 0o700);
    let link = temp.join("link");
    symlink(&real, &link).unwrap();

    for suffix in ["", "/", "//", "///"] {
        let with = |path: &Path| PathBuf::from(format!("{}{suffix}", path.display()));
        assert!(runtime_dir_usable(&with(&real)), "real{suffix:?}");
        assert!(!runtime_dir_usable(&with(&link)), "link{suffix:?}");
    }
}

#[test]
fn a_link_a_file_or_a_missing_path_is_not_a_runtime_directory() {
    let temp = TempDir::new("runtime-unusable");
    let real = directory_with_mode(&temp, "real", 0o700);
    let link = temp.join("link");
    symlink(&real, &link).unwrap();
    let file = temp.write("file", b"x");

    assert!(runtime_dir_usable(&real));
    assert!(!runtime_dir_usable(&link));
    assert!(!runtime_dir_usable(&file));
    assert!(!runtime_dir_usable(&temp.join("missing")));
}

#[test]
fn a_runtime_directory_of_another_user_is_not_usable() {
    let root = Path::new("/");
    if owned_by_current_user(&std::fs::symlink_metadata(root).unwrap()) {
        crate::testkit::skip("`/` is owned by the user this test runs as");
        return;
    }
    assert!(!runtime_dir_usable(root));
}

#[test]
fn directories_below_a_root_are_created_private_from_the_root_down() {
    let temp = TempDir::new("below-root");
    let root = temp.join("inference-brain-1000");
    let leaf = root.join("slot-cache");

    assert!(ensure_below_roots(&leaf, std::slice::from_ref(&root)).unwrap());

    for path in [&root, &leaf] {
        let metadata = std::fs::symlink_metadata(path).unwrap();
        assert!(metadata.is_dir());
        assert_eq!(metadata.mode() & 0o7777, 0o700, "{}", path.display());
    }
}

#[test]
fn a_path_outside_every_root_is_an_explicit_setting_and_touches_nothing() {
    let temp = TempDir::new("outside-roots");
    let root = temp.join("inference-brain-1000");
    let explicit = temp.join("elsewhere/slot-cache");
    let sibling = temp.join("inference-brain-10000/slot-cache");
    let dotdot = root.join("../elsewhere");

    for dir in [
        &explicit,
        &sibling,
        &dotdot,
        &Path::new("relative").to_path_buf(),
    ] {
        assert!(!ensure_below_roots(dir, std::slice::from_ref(&root)).unwrap());
    }

    assert!(!root.exists());
    assert!(!temp.join("elsewhere").exists());
}

#[test]
fn a_squatted_root_is_refused_with_its_path_and_nothing_is_created_in_it() {
    let temp = TempDir::new("squatted-root");
    let real = directory_with_mode(&temp, "attacker-target", 0o700);
    let linked = temp.join("inference-brain-1000");
    symlink(&real, &linked).unwrap();
    let exposed = directory_with_mode(&temp, "inference-brain-1001", 0o777);

    for root in [&linked, &exposed] {
        let error =
            ensure_below_roots(&root.join("slot-cache"), std::slice::from_ref(root)).unwrap_err();
        assert!(
            error.to_string().contains(&root.display().to_string()),
            "{error}"
        );
        assert!(!root.join("slot-cache").exists());
    }
    assert!(
        !real.join("slot-cache").exists(),
        "a link is never followed"
    );
    assert_eq!(
        std::fs::symlink_metadata(&exposed).unwrap().mode() & 0o7777,
        0o777
    );
}

#[test]
fn a_leaf_with_group_bits_is_refused_even_below_a_good_root() {
    let temp = TempDir::new("exposed-leaf");
    let root = directory_with_mode(&temp, "inference-brain-1000", 0o700);
    let leaf = directory_with_mode(&temp, "inference-brain-1000/slot-cache", 0o750);

    let error = ensure_below_roots(&leaf, std::slice::from_ref(&root)).unwrap_err();

    assert!(
        matches!(&error, UserDirError::Exposed { path, .. } if *path == leaf),
        "{error}"
    );
    assert_eq!(
        std::fs::symlink_metadata(&leaf).unwrap().mode() & 0o7777,
        0o750
    );
}
