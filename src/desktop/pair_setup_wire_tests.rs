//! What the recommended setup puts on the wire, written once by the Rust types and read by the
//! window's own schema (T-09Z3).
//!
//! The request is `setup_pair`'s argument, and the progress is `setup` of the driver job in the
//! product snapshot's `jobs`. The window reads both with tolerant schemas (`api/pairs.ts`), and a
//! tolerant reader would hide a key the Rust side renamed. So the document is written here from the
//! real types — a setup at every point the chain can be at, every state a part can take, every
//! reason it is skipped and every cause it fails for — into
//! `desktop/ui/src/api/wire/setup-progress.json`, compared with that file, and parsed by the
//! window's own test (`api/__tests__/setupProgressWire.test.ts`). A Rust type that changes fails
//! here until the file is regenerated (`cargo test --locked regenerate_setup_progress_wire --
//! --ignored`), and the file then fails the schema until they agree.

use crate::product::{
    FailBecause, JobSnapshot, JobStage, JobStatus, PairSetupRequest, PartState, PlacementKind,
    SetupPart, SetupProgress, SkipBecause,
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

fn wire_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("desktop/ui/src/api/wire/setup-progress.json")
}

fn progress(now: SetupPart, parts: [PartState; 3]) -> SetupProgress {
    let [engine, model, start] = parts;
    SetupProgress {
        now,
        engine,
        model,
        start,
        ..SetupProgress::begin("qwen3-8b", "Qwen3 8B")
    }
}

/// The driver job of a setup, as the product snapshot lists it.
fn job(status: JobStatus, setup: SetupProgress) -> JobSnapshot {
    JobSnapshot {
        id: "1762080000000-4242-7".to_owned(),
        label: "Set up Qwen3 8B with llama-cpp".to_owned(),
        stage: JobStage::Downloading,
        status,
        progress: Some(0.5),
        downloaded_bytes: 2_513_891_744,
        total_bytes: Some(5_027_783_488),
        message: "Downloading Qwen3-8B-Q4_K_M.gguf".to_owned(),
        log_path: PathBuf::from("logs/jobs/Set-up-Qwen3-8B-with-llama-cpp.log"),
        error: None,
        result: None,
        setup: Some(setup),
    }
}

fn running_with_engine_done() -> SetupProgress {
    SetupProgress {
        engine_version: Some("b11574".to_owned()),
        ..progress(
            SetupPart::Model,
            [PartState::Done, PartState::Running, PartState::Waiting],
        )
    }
}

fn failed(because: FailBecause, part: SetupPart) -> SetupProgress {
    let mut shown = SetupProgress {
        engine_version: Some("b11574".to_owned()),
        ..progress(
            part,
            [
                PartState::Skipped {
                    because: SkipBecause::AlreadyInstalled,
                },
                PartState::Waiting,
                PartState::Waiting,
            ],
        )
    };
    *shown.part_mut(part) = PartState::Failed { because };
    if part == SetupPart::Start {
        shown.model = PartState::Done;
        shown.model_key = Some("qwen3-8b".to_owned());
    }
    shown
}

fn wire() -> Value {
    let mut document = json!({
        "requests": [
            serde_json::to_value(PairSetupRequest {
                id: "qwen3-8b".to_owned(),
                context: 32_768,
                placement: PlacementKind::Card,
            }).expect("a request"),
            serde_json::to_value(PairSetupRequest {
                id: "qwen3-30b-a3b-instruct-2507".to_owned(),
                context: 16_384,
                placement: PlacementKind::ExpertsInMemory,
            }).expect("a request"),
            serde_json::to_value(PairSetupRequest {
                id: "qwen3-4b".to_owned(),
                context: 32_768,
                placement: PlacementKind::Processor,
            }).expect("a request"),
        ],
    });
    let jobs = [
        (
            "begin",
            job(
                JobStatus::Running,
                SetupProgress::begin("qwen3-8b", "Qwen3 8B"),
            ),
        ),
        (
            "model_running",
            job(JobStatus::Running, running_with_engine_done()),
        ),
        (
            "skips",
            job(
                JobStatus::Succeeded,
                SetupProgress {
                    model_key: Some("qwen3-8b".to_owned()),
                    engine_version: Some("b11574".to_owned()),
                    ..progress(
                        SetupPart::Start,
                        [
                            PartState::Skipped {
                                because: SkipBecause::AlreadyInstalled,
                            },
                            PartState::Skipped {
                                because: SkipBecause::AlreadyHere,
                            },
                            PartState::Skipped {
                                because: SkipBecause::AnotherModelRuns,
                            },
                        ],
                    )
                },
            ),
        ),
        (
            "found_in_folder",
            job(
                JobStatus::Succeeded,
                SetupProgress {
                    model_key: Some("qwen3-8b".to_owned()),
                    ..progress(
                        SetupPart::Start,
                        [
                            PartState::Done,
                            PartState::Skipped {
                                because: SkipBecause::FoundInModelsFolder,
                            },
                            PartState::Done,
                        ],
                    )
                },
            ),
        ),
        (
            "done",
            job(
                JobStatus::Succeeded,
                SetupProgress {
                    model_key: Some("qwen3-8b".to_owned()),
                    engine_version: Some("b11574".to_owned()),
                    ..progress(
                        SetupPart::Start,
                        [PartState::Done, PartState::Done, PartState::Done],
                    )
                },
            ),
        ),
        (
            "cancelled",
            job(
                JobStatus::Cancelled,
                progress(
                    SetupPart::Model,
                    [PartState::Done, PartState::Cancelled, PartState::Waiting],
                ),
            ),
        ),
    ];
    let failures = [
        FailBecause::Install,
        FailBecause::Download,
        FailBecause::AddRow,
        FailBecause::AddFound,
        FailBecause::OldCatalog,
        FailBecause::OtherFileThere,
        FailBecause::Prepare,
        FailBecause::Start,
        FailBecause::MemoryCheck,
    ];
    let map = document.as_object_mut().expect("an object");
    let mut jobs_map = serde_json::Map::new();
    for (name, shown) in jobs {
        jobs_map.insert(name.to_owned(), serde_json::to_value(shown).expect("a job"));
    }
    for because in failures {
        let part = match because {
            FailBecause::Install => SetupPart::Engine,
            FailBecause::Download
            | FailBecause::AddRow
            | FailBecause::AddFound
            | FailBecause::OldCatalog
            | FailBecause::OtherFileThere
            | FailBecause::Prepare => SetupPart::Model,
            FailBecause::Start | FailBecause::MemoryCheck => SetupPart::Start,
        };
        let mut shown = job(JobStatus::Failed, failed(because, part));
        shown.error = Some("huggingface.co answered 503 (Service Unavailable)".to_owned());
        let name = serde_json::to_value(because)
            .ok()
            .and_then(|word| word.as_str().map(|word| format!("failed_{word}")))
            .unwrap_or_default();
        jobs_map.insert(name, serde_json::to_value(shown).expect("a job"));
    }
    map.insert("jobs".to_owned(), Value::Object(jobs_map));
    document
}

#[test]
fn the_setup_progress_wire_file_is_what_the_rust_types_write() {
    let text = std::fs::read_to_string(wire_path()).expect("the setup progress wire file is there");
    let written: Value = serde_json::from_str(&text).expect("the setup progress wire file is JSON");
    assert_eq!(
        written,
        wire(),
        "desktop/ui/src/api/wire/setup-progress.json is not what the Rust types write: run \
         `cargo test --locked regenerate_setup_progress_wire -- --ignored`, read the diff, and \
         make the front end's schema agree"
    );
}

#[test]
#[ignore = "rewrites desktop/ui/src/api/wire/setup-progress.json from the Rust types"]
fn regenerate_setup_progress_wire() {
    let mut text = serde_json::to_string_pretty(&wire()).expect("the wire document");
    text.push('\n');
    std::fs::write(wire_path(), text).expect("write the wire file");
}

#[test]
fn every_job_reads_back_into_the_types_that_wrote_it_and_carries_its_progress() {
    let document = wire();
    let jobs = document["jobs"].as_object().expect("an object of jobs");
    assert!(jobs.len() >= 12);
    for (name, value) in jobs {
        let read: JobSnapshot =
            serde_json::from_value(value.clone()).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(
            &serde_json::to_value(&read).expect("a job"),
            value,
            "{name}"
        );
        assert!(read.setup.is_some(), "{name}");
    }
    for request in document["requests"].as_array().expect("requests") {
        let read: PairSetupRequest =
            serde_json::from_value(request.clone()).expect("a request reads back");
        assert_eq!(&serde_json::to_value(&read).expect("a request"), request);
    }
}

/// Every code in the document, found anywhere in it: the proof that the window has each to word.
fn found(document: &Value, key: &str, value: &str) -> bool {
    match document {
        Value::Object(map) => map
            .iter()
            .any(|(name, inner)| (name == key && inner == value) || found(inner, key, value)),
        Value::Array(items) => items.iter().any(|item| found(item, key, value)),
        _ => false,
    }
}

#[test]
fn the_document_has_every_code_the_window_must_word() {
    let document = wire();
    for (key, values) in [
        (
            "state",
            &[
                "waiting",
                "running",
                "done",
                "skipped",
                "failed",
                "cancelled",
            ][..],
        ),
        (
            "because",
            &[
                "already_installed",
                "already_here",
                "found_in_models_folder",
                "another_model_runs",
                "install",
                "download",
                "add_row",
                "add_found",
                "old_catalog",
                "other_file_there",
                "start",
                "memory_check",
            ],
        ),
        ("now", &["engine", "model", "start"]),
        ("placement", &["card", "experts_in_memory", "processor"]),
    ] {
        for value in values {
            assert!(
                found(&document, key, value),
                "{key} = {value} is not in the document"
            );
        }
    }
}
