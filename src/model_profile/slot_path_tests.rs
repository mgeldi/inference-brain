//! Where saved prompt states go is not a speed: the speed-history profile ignores
//! `--slot-save-path`, so moving the cache directory (a per-user default, a catalog edit, an
//! environment override) keeps the history of the row. The prompt-cache identity is the other
//! way round: it keeps the path, because the states live in that directory.
use super::*;
use crate::backend_kind::BackendKind;
use crate::units::Port;

fn command(args: &[&str]) -> LaunchCommand {
    LaunchCommand {
        program: "/nonexistent/inference-profile-test-runtime".into(),
        args: args.iter().map(ToString::to_string).collect(),
        env: vec![],
        model_key: "model".to_string(),
        port: Port::from(8000),
        backend: BackendKind::LlamaCpp,
        backend_label: "llama.cpp".to_string(),
    }
}

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(ToString::to_string).collect()
}

const ARTIFACT: &str = "/nonexistent/model.gguf";

#[test]
fn the_slot_save_path_is_not_part_of_the_speed_profile() {
    let artifact = Path::new(ARTIFACT);
    let without = from_launch(&command(&["-c", "8192", "-t", "8"]), artifact, None);

    for args in [
        vec![
            "-c",
            "8192",
            "--slot-save-path",
            "/tmp/inference-brain-1000/slot-cache",
            "-t",
            "8",
        ],
        vec![
            "-c",
            "8192",
            "-t",
            "8",
            "--slot-save-path",
            "/srv/another/cache",
        ],
        vec!["--slot-save-path=/home/user/cache", "-c", "8192", "-t", "8"],
        vec!["-c", "8192", "-t", "8", "--slot-save-path="],
        vec!["--slot-save-path", "", "-c", "8192", "-t", "8"],
    ] {
        assert_eq!(
            from_launch(&command(&args), artifact, None),
            without,
            "{args:?}"
        );
    }
}

#[test]
fn only_the_slot_save_path_is_dropped_from_the_speed_profile() {
    let artifact = Path::new(ARTIFACT);
    let base = from_launch(&command(&["-c", "8192"]), artifact, None);

    // The staging transport (its own option), the context and an unknown option still count.
    for args in [
        vec!["-c", "8192", "--slot-save-stage-path", "/stage"],
        vec!["-c", "16384", "--slot-save-path", "/x"],
        vec!["-c", "8192", "--slot-save-paths", "/x"],
        vec!["-c", "8192", "--slot-save-path-extra=/x"],
    ] {
        assert_ne!(
            from_launch(&command(&args), artifact, None).id,
            base.id,
            "{args:?}"
        );
    }
}

#[test]
fn both_spellings_are_dropped_with_their_value_and_nothing_else() {
    assert_eq!(
        crate::identity::without_slot_save_path(&strings(&[
            "-c",
            "8192",
            "--slot-save-path",
            "/a",
            "-t",
            "8",
            "--slot-save-path=/b",
            "--metrics",
        ])),
        strings(&["-c", "8192", "-t", "8", "--metrics"])
    );
    // The value of an option that happens to look like the name is not a name.
    assert_eq!(
        crate::identity::without_slot_save_path(&strings(&["--alias", "--slot-save-path-x"])),
        strings(&["--alias", "--slot-save-path-x"])
    );
}

#[test]
fn the_cache_identity_keeps_the_slot_save_path() {
    let one = strings(&[
        "-c",
        "8192",
        "--slot-save-path",
        "/tmp/inference-brain-1000/slot-cache",
    ]);
    let other = strings(&[
        "-c",
        "8192",
        "--slot-save-path",
        "/tmp/inference-brain-1001/slot-cache",
    ]);
    let inline = strings(&[
        "-c",
        "8192",
        "--slot-save-path=/tmp/inference-brain-1000/slot-cache",
    ]);
    let none = strings(&["-c", "8192"]);

    assert_ne!(
        crate::identity::fingerprint(&one),
        crate::identity::fingerprint(&other)
    );
    assert_ne!(
        crate::identity::fingerprint(&one),
        crate::identity::fingerprint(&none)
    );
    // The same directory spelled either way is the same state.
    assert_eq!(
        crate::identity::fingerprint(&one),
        crate::identity::fingerprint(&inline)
    );
}
