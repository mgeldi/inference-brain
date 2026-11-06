//! The control directory in a per-user default location (`$XDG_RUNTIME_DIR/inference-brain` or
//! `/tmp/inference-brain-<uid>`): created private, refused (never repaired) when someone else
//! prepared it. The locations are injected (`platform::paths::use_roots`), so nothing is made
//! below the real `/tmp` or `XDG_RUNTIME_DIR`.
use crate::daemon::error::BindError;
use crate::daemon::listener::prepare_daemon_listener;
use crate::daemon::lock::daemon_lock_path;
use crate::platform::fs::{UserDirError, effective_uid, use_effective_uid};
use crate::platform::paths::use_roots;
use crate::testkit::TempDir;
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::Path;

fn mode_of(path: &Path) -> u32 {
    fs::symlink_metadata(path).unwrap().mode() & 0o7777
}

fn directory_with_mode(path: &Path, mode: u32) {
    fs::create_dir(path).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

#[test]
fn a_missing_default_control_directory_is_created_private_with_a_private_socket() {
    let temp = TempDir::new("daemon-default");
    let root = temp.join("inference-brain-1000");
    let socket = root.join("control.sock");
    let _roots = use_roots(vec![root.clone()]);

    let (_lock, _listener) = prepare_daemon_listener(&socket).unwrap();

    assert_eq!(mode_of(&root), 0o700);
    assert_eq!(mode_of(&socket), 0o600);
    assert_eq!(mode_of(&daemon_lock_path(&socket)), 0o600);
}

#[test]
fn a_default_control_directory_open_to_others_is_refused_and_left_as_it_is() {
    let temp = TempDir::new("daemon-default-exposed");
    let root = temp.join("inference-brain-1000");
    directory_with_mode(&root, 0o755);
    let socket = root.join("control.sock");
    let _roots = use_roots(vec![root.clone()]);

    let error = prepare_daemon_listener(&socket).unwrap_err();

    assert!(
        matches!(
            &error,
            BindError::UserDirectory(UserDirError::Exposed { path, mode: 0o755 }) if *path == root
        ),
        "{error}"
    );
    assert!(error.to_string().contains(&root.display().to_string()));
    assert_eq!(mode_of(&root), 0o755, "a refused directory is not chmod-ed");
    assert!(
        !daemon_lock_path(&socket).exists() && !socket.exists(),
        "nothing is created in a refused directory"
    );
}

#[test]
fn a_default_control_directory_that_is_a_link_is_refused_and_not_followed() {
    let temp = TempDir::new("daemon-default-link");
    let elsewhere = temp.join("elsewhere");
    directory_with_mode(&elsewhere, 0o700);
    let root = temp.join("inference-brain-1000");
    symlink(&elsewhere, &root).unwrap();
    let _roots = use_roots(vec![root.clone()]);

    let error = prepare_daemon_listener(&root.join("control.sock")).unwrap_err();

    assert!(
        matches!(&error, BindError::UserDirectory(UserDirError::NotADirectory { path }) if *path == root),
        "{error}"
    );
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
}

#[test]
fn a_default_control_directory_of_another_user_is_refused() {
    // `/` belongs to root: standing in for a directory a stranger created first.
    let stranger = Path::new("/");
    if fs::symlink_metadata(stranger).unwrap().uid() == effective_uid() {
        crate::testkit::skip("`/` is owned by the user this test runs as");
        return;
    }
    let _roots = use_roots(vec![stranger.to_path_buf()]);

    let error = prepare_daemon_listener(&stranger.join("control.sock")).unwrap_err();

    assert!(
        matches!(
            &error,
            BindError::UserDirectory(UserDirError::Foreign { .. })
        ),
        "{error}"
    );
    assert!(
        error.to_string().contains("owned by another user"),
        "{error}"
    );
}

#[test]
fn a_directory_the_operator_named_is_not_held_to_the_default_rule() {
    let temp = TempDir::new("daemon-explicit");
    let default_root = temp.join("inference-brain-1000");
    let explicit = temp.join("operator");
    directory_with_mode(&explicit, 0o755);
    let socket = explicit.join("control.sock");
    let _roots = use_roots(vec![default_root.clone()]);

    let (_lock, _listener) = prepare_daemon_listener(&socket).unwrap();

    assert_eq!(
        mode_of(&explicit),
        0o755,
        "an existing named directory is not touched"
    );
    assert!(!default_root.exists());
}

#[test]
fn a_directory_the_operator_named_that_others_can_write_is_refused_and_left_as_it_is() {
    let temp = TempDir::new("daemon-explicit-open");
    let explicit = temp.join("operator");
    directory_with_mode(&explicit, 0o777);
    let socket = explicit.join("control.sock");
    let _roots = use_roots(vec![temp.join("inference-brain-1000")]);

    let error = prepare_daemon_listener(&socket).unwrap_err();

    assert!(
        matches!(
            &error,
            BindError::UserDirectory(UserDirError::Writable { path, mode: 0o777 }) if *path == explicit
        ),
        "{error}"
    );
    assert_eq!(
        mode_of(&explicit),
        0o777,
        "a refused directory is not chmod-ed"
    );
    assert!(!daemon_lock_path(&socket).exists() && !socket.exists());
}

/// The squatting attack on the old shared default: another account creates `/tmp/inference-brain`
/// first, and an older `app.toml` or script still names `/tmp/inference-brain/control.sock`
/// explicitly. The daemon must refuse that directory, not bind in it. The stranger is this
/// process claiming another user id, so the directory is "someone else's" for the owner check.
#[test]
fn a_shared_directory_that_a_stranger_made_first_is_refused_before_anything_is_bound() {
    let Some(stranger) = other_user() else { return };
    let temp = TempDir::new("daemon-legacy-squat");
    let squatted = temp.join("inference-brain");
    directory_with_mode(&squatted, 0o1777);
    let socket = squatted.join("control.sock");
    let _roots = use_roots(vec![temp.join("inference-brain-1000")]);
    let _stranger = use_effective_uid(stranger);

    let error = prepare_daemon_listener(&socket).unwrap_err();

    assert!(
        matches!(
            &error,
            BindError::UserDirectory(UserDirError::Foreign { path }) if *path == squatted
        ),
        "{error}"
    );
    assert_eq!(mode_of(&squatted), 0o1777);
    assert_eq!(
        fs::read_dir(&squatted).unwrap().count(),
        0,
        "no lock, no socket in a directory that is refused"
    );
}

#[test]
fn a_directory_the_operator_named_that_is_a_link_is_refused_and_not_followed() {
    let temp = TempDir::new("daemon-explicit-link");
    let elsewhere = temp.join("elsewhere");
    directory_with_mode(&elsewhere, 0o700);
    let explicit = temp.join("operator");
    symlink(&elsewhere, &explicit).unwrap();
    let _roots = use_roots(vec![temp.join("inference-brain-1000")]);

    let error = prepare_daemon_listener(&explicit.join("control.sock")).unwrap_err();

    assert!(
        matches!(&error, BindError::UserDirectory(UserDirError::NotADirectory { path }) if *path == explicit),
        "{error}"
    );
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
}

#[test]
fn a_missing_directory_the_operator_named_is_created_private_with_a_private_socket() {
    let temp = TempDir::new("daemon-explicit-missing");
    let explicit = temp.join("operator/run");
    let socket = explicit.join("control.sock");
    let _roots = use_roots(vec![temp.join("inference-brain-1000")]);

    let (_lock, _listener) = prepare_daemon_listener(&socket).unwrap();

    assert_eq!(mode_of(&explicit), 0o700);
    assert_eq!(mode_of(&socket), 0o600);
}

#[test]
fn a_refused_directory_names_the_way_out() {
    let temp = TempDir::new("daemon-way-out");
    let explicit = temp.join("operator");
    directory_with_mode(&explicit, 0o777);
    let _roots = use_roots(vec![temp.join("inference-brain-1000")]);

    let error = prepare_daemon_listener(&explicit.join("control.sock")).unwrap_err();

    let text = error.to_string();
    assert!(text.contains(&explicit.display().to_string()), "{text}");
    assert!(text.contains("INFERENCE_BRAIN_SOCKET"), "{text}");
}

/// A user id that is neither this user's nor root's.
fn other_user() -> Option<u32> {
    let own = effective_uid();
    if own == 0 {
        crate::testkit::skip("root trusts every owner, so no user is a stranger to it");
        return None;
    }
    Some(own + 1)
}
