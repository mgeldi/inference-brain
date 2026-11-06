//! The old shared default control socket, named by an `app.toml` an older installer wrote or by
//! `INFERENCE_BRAIN_SOCKET`, is read as "the default": the per-user one. Any other value is the
//! operator's and stays as written. The mapping itself is pinned on `socket_of`, which a test
//! process may call; a test process that asks the program for the mapping of the old shared
//! default is refused, because it resolves to the live socket of the person's session.
use super::legacy_socket::{notice, resolve_socket_setting, socket_from, socket_of};
use super::user_runtime::default_control_socket;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

const LEGACY: &str = "/tmp/inference-brain/control.sock";

#[test]
fn the_old_shared_default_resolves_to_the_per_user_default() {
    let resolved = socket_of(PathBuf::from(LEGACY));

    assert_eq!(resolved, default_control_socket());
    assert_ne!(resolved, Path::new(LEGACY));
    // The same path spelled with a doubled or trailing separator is the same path.
    assert_eq!(
        socket_of(PathBuf::from("/tmp//inference-brain/control.sock")),
        default_control_socket()
    );
}

#[test]
#[should_panic = "a test reached the person's real control socket"]
fn a_test_process_is_refused_the_old_shared_default_socket() {
    let _ = resolve_socket_setting(PathBuf::from(LEGACY));
}

#[test]
fn any_other_socket_is_the_operators_and_stays_as_written() {
    for value in [
        "/tmp/inference-brain/other.sock",
        "/tmp/inference-brain-1000/control.sock",
        "/tmp/inference-brain/sub/control.sock",
        "/run/user/1000/inference-brain/control.sock",
        "control.sock",
        "/srv/ib/control.sock",
    ] {
        assert_eq!(
            resolve_socket_setting(PathBuf::from(value)),
            Path::new(value),
            "{value}"
        );
    }
}

#[test]
fn an_environment_value_is_read_the_same_way_and_an_unset_one_is_not_a_setting() {
    // The legacy value of the environment goes through the same refusal as the file's, so its
    // mapping is pinned on the mapping alone.
    assert_eq!(socket_of(PathBuf::from(LEGACY)), default_control_socket());
    assert_eq!(
        socket_from(Some(OsString::from("/srv/ib/control.sock"))),
        Some(PathBuf::from("/srv/ib/control.sock"))
    );
    assert_eq!(socket_from(None), None);
}

#[test]
fn the_notice_names_the_old_and_the_new_socket_and_the_way_to_keep_one_of_your_own() {
    let replacement = Path::new("/run/user/1000/inference-brain/control.sock");

    let text = notice(replacement);

    assert!(text.contains(LEGACY), "{text}");
    assert!(text.contains(&replacement.display().to_string()), "{text}");
    assert!(text.contains("INFERENCE_BRAIN_SOCKET"), "{text}");
    assert!(text.contains("app.toml"), "{text}");
}
