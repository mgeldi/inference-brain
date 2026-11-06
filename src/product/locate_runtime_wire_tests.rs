//! What the `locate_runtime` command puts on the wire, written once by the Rust types and read by
//! the window's own schema (`api/locate.ts`).
//!
//! The window reads each answer with a tolerant schema, and a tolerant reader would hide a key the
//! Rust side renamed. So the answers are written here from the real types — a folder with two
//! programs (one version read, one not), a folder with none, a folder with more than the answer
//! holds, a file the person picked, a search that was cut, a version held back while a model
//! serves and a Python environment — into `desktop/ui/src/api/wire/locate.json`, compared with
//! that file, and parsed by `locateWire.test.ts` (`desktop/ui/src/api/__tests__`). A Rust type that
//! changes fails here until the file is regenerated
//! (`cargo test --locked regenerate_locate_wire -- --ignored`), and the file then fails the schema
//! until they agree.

use super::locate_runtime::{Expects, LocatedRuntime, Picked, RuntimeCandidate, VersionHeldReason};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

fn wire_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("desktop/ui/src/api/wire/locate.json")
}

fn candidate(program: &str, runtime_dir: &str, version: Option<&str>) -> RuntimeCandidate {
    RuntimeCandidate {
        program: PathBuf::from(program),
        runtime_dir: PathBuf::from(runtime_dir),
        version: version.map(str::to_owned),
    }
}

/// An answer with no flag set.
fn answer(
    path: &str,
    picked: Picked,
    expects: Expects,
    expected: &str,
    candidates: Vec<RuntimeCandidate>,
) -> LocatedRuntime {
    LocatedRuntime {
        path: PathBuf::from(path),
        picked,
        expects,
        expected: vec![expected.to_owned()],
        candidates,
        more: false,
        cut: false,
        blocked: false,
        outside_environment: false,
        version_held: None,
    }
}

fn answers() -> Vec<LocatedRuntime> {
    let llama = |path, picked, candidates| {
        answer(path, picked, Expects::Program, "llama-server", candidates)
    };
    vec![
        llama(
            "/opt/engines/llama.cpp",
            Picked::Folder,
            vec![
                candidate(
                    "/opt/engines/llama.cpp/build/bin/llama-server",
                    "/opt/engines/llama.cpp/build/bin",
                    Some("b6871"),
                ),
                candidate(
                    "/opt/engines/llama.cpp/bin/llama-server",
                    "/opt/engines/llama.cpp/bin",
                    None,
                ),
            ],
        ),
        llama("/opt/engines/empty", Picked::Folder, Vec::new()),
        LocatedRuntime {
            more: true,
            ..llama(
                "/opt/engines/many",
                Picked::Folder,
                vec![candidate(
                    "/opt/engines/many/a/llama-server",
                    "/opt/engines/many/a",
                    Some("b1"),
                )],
            )
        },
        llama(
            "/opt/engines/custom/my-server",
            Picked::File,
            vec![candidate(
                "/opt/engines/custom/my-server",
                "/opt/engines/custom",
                None,
            )],
        ),
        LocatedRuntime {
            cut: true,
            blocked: true,
            ..llama("/opt/engines/huge", Picked::Folder, Vec::new())
        },
        LocatedRuntime {
            version_held: Some(VersionHeldReason::Model),
            ..llama(
                "/opt/engines/busy",
                Picked::Folder,
                vec![candidate(
                    "/opt/engines/busy/llama-server",
                    "/opt/engines/busy",
                    None,
                )],
            )
        },
        LocatedRuntime {
            version_held: Some(VersionHeldReason::Waiting),
            ..llama(
                "/opt/engines/waiting",
                Picked::Folder,
                vec![candidate(
                    "/opt/engines/waiting/llama-server",
                    "/opt/engines/waiting",
                    None,
                )],
            )
        },
        LocatedRuntime {
            blocked: true,
            outside_environment: true,
            ..answer(
                "/opt/engines/bare/bin/python",
                Picked::File,
                Expects::Environment,
                "python",
                Vec::new(),
            )
        },
        answer(
            "/opt/engines/strata",
            Picked::Folder,
            Expects::Environment,
            "python",
            vec![candidate(
                "/opt/engines/strata/.venv/bin/python",
                "/opt/engines/strata",
                None,
            )],
        ),
    ]
}

fn locate_wire() -> Value {
    json!({ "answers": answers() })
}

#[test]
fn the_locate_wire_file_is_what_the_rust_types_write() {
    let text = std::fs::read_to_string(wire_path()).expect("the locate wire file is there");
    let written: Value = serde_json::from_str(&text).expect("the locate wire file is JSON");
    assert_eq!(
        written,
        locate_wire(),
        "desktop/ui/src/api/wire/locate.json is not what the Rust types write: run \
         `cargo test --locked regenerate_locate_wire -- --ignored`, read the diff, and make the \
         front end's schema agree"
    );
}

#[test]
#[ignore = "rewrites desktop/ui/src/api/wire/locate.json from the Rust types"]
fn regenerate_locate_wire() {
    let mut text = serde_json::to_string_pretty(&locate_wire()).expect("the wire document");
    text.push('\n');
    std::fs::write(wire_path(), text).expect("write the wire file");
}

#[test]
fn the_answers_cover_what_the_window_must_read() {
    let wire = locate_wire();
    let list = wire["answers"].as_array().expect("a list");
    let picked = list
        .iter()
        .filter_map(|answer| answer["picked"].as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        picked,
        [
            "folder", "folder", "folder", "file", "folder", "folder", "folder", "file", "folder"
        ]
    );
    assert!(
        list.iter().any(|answer| answer["candidates"]
            .as_array()
            .is_some_and(|found| found.iter().any(|one| one["version"].is_null()))),
        "a program whose version was not read is written as a null"
    );
    for flag in ["more", "cut", "blocked", "outside_environment"] {
        assert!(
            list.iter().any(|answer| answer[flag] == true),
            "an answer with `{flag}` set"
        );
    }
    assert!(
        list.iter().any(|answer| answer["version_held"] == "model"),
        "an answer held back while a model serves"
    );
    assert!(
        list.iter()
            .any(|answer| answer["version_held"] == "waiting"),
        "an answer held back while the background service is not settled"
    );
    assert!(list.iter().any(|answer| answer["expects"] == "environment"));
    assert!(list.iter().any(|answer| answer["expects"] == "program"));
}
