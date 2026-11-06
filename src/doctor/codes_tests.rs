//! The strict check's findings as rows (PL1): one row per model, each with the stable code of its
//! reason, the file the reason names, and the daemon's own sentence kept beside it. A run that
//! failed for another reason answers no rows, because its sentence is the whole answer.

use super::DoctorError;
use super::ModelFailure;
use crate::backend_kind::artifacts::ArtifactError;
use crate::launch::LaunchError;

fn launch(model: &str, source: LaunchError) -> DoctorError {
    DoctorError::Validation {
        failures: vec![ModelFailure::Launch {
            model: model.to_owned(),
            source,
        }],
    }
}

#[test]
fn a_missing_program_is_one_row_with_its_code_and_its_path() {
    let error = launch(
        "aster",
        LaunchError::ExecutableMissing {
            model: "aster".to_owned(),
            program: "/runtimes/llama-cpp/server".into(),
        },
    );
    let issues = error.issues();

    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].model, "aster");
    assert_eq!(issues[0].code, "executable_missing");
    assert_eq!(
        issues[0].path.as_deref(),
        Some("/runtimes/llama-cpp/server")
    );
    assert_eq!(
        issues[0].text,
        "model `aster` backend executable missing or not executable: /runtimes/llama-cpp/server"
    );
}

#[test]
fn a_missing_model_file_names_the_file_it_wants() {
    let error = launch(
        "cinder",
        LaunchError::Artifact(ArtifactError::ModelMissing {
            key: "cinder".to_owned(),
            kind: "file",
            path: "~/.models/cinder/cinder.gguf".to_owned(),
        }),
    );
    let issues = error.issues();

    assert_eq!(issues[0].code, "model_file_missing");
    assert_eq!(
        issues[0].path.as_deref(),
        Some("~/.models/cinder/cinder.gguf")
    );
    assert_eq!(
        issues[0].text,
        "model `cinder` requires a model file: ~/.models/cinder/cinder.gguf"
    );
}

#[test]
fn a_missing_model_directory_is_the_code_a_window_words_for_a_directory() {
    let error = launch(
        "delta",
        LaunchError::Artifact(ArtifactError::ModelMissing {
            key: "delta".to_owned(),
            kind: "directory",
            path: "/models/delta".to_owned(),
        }),
    );
    let issues = error.issues();

    assert_eq!(
        issues[0].code, "model_directory_missing",
        "the kind of the artifact is in the code, so the window never says 'file' for a directory"
    );
    assert_eq!(issues[0].path.as_deref(), Some("/models/delta"));
}

#[test]
fn a_missing_artifact_and_one_that_is_not_executable_have_their_own_codes() {
    let missing = launch(
        "dune",
        LaunchError::Artifact(ArtifactError::Missing {
            key: "dune".to_owned(),
            label: "artifact",
            path: "/models/dune".to_owned(),
        }),
    );
    let inert = launch(
        "dune",
        LaunchError::Artifact(ArtifactError::NotExecutable {
            key: "dune".to_owned(),
            label: "engine",
            path: "/runtimes/dune/server".to_owned(),
        }),
    );

    assert_eq!(missing.issues()[0].code, "artifact_missing");
    assert_eq!(inert.issues()[0].code, "artifact_not_executable");
    assert_eq!(
        inert.issues()[0].path.as_deref(),
        Some("/runtimes/dune/server")
    );
}

#[test]
fn a_catalog_that_names_no_artifact_is_its_own_code_with_no_path() {
    let error = launch(
        "elf",
        LaunchError::Artifact(ArtifactError::NoModelArtifact {
            key: "elf".to_owned(),
        }),
    );
    let issues = error.issues();

    assert_eq!(issues[0].code, "no_model_artifact");
    assert_eq!(issues[0].path, None);
    assert_eq!(issues[0].text, "model `elf` launch has no model artifact");
}

#[test]
fn a_worker_pool_entry_is_one_row_that_keeps_its_words() {
    let error = DoctorError::Validation {
        failures: vec![ModelFailure::WorkerPool {
            model: "borealis".to_owned(),
            problems: vec!["entry is not a model of the catalog".to_owned()],
        }],
    };
    let issues = error.issues();

    assert_eq!(issues[0].model, "borealis");
    assert_eq!(issues[0].code, "worker_pool");
    assert_eq!(issues[0].path, None);
    assert_eq!(
        issues[0].text,
        "worker pool entry: entry is not a model of the catalog"
    );
}

#[test]
fn a_reason_this_build_has_no_code_for_is_other_and_keeps_its_sentence() {
    let error = launch("gale", LaunchError::ZeroContext { family: "Strata" });
    let issues = error.issues();

    assert_eq!(issues[0].code, "other");
    assert_eq!(issues[0].path, None);
    assert_eq!(issues[0].text, "Strata context must be greater than zero");
}

#[test]
fn a_catalog_failure_is_its_own_code() {
    let error = launch(
        "ice",
        LaunchError::Config(crate::config::ConfigError::EmptyModelKey),
    );
    let issues = error.issues();

    assert_eq!(issues[0].code, "config");
    assert_eq!(issues[0].text, "model key must not be empty");
}

#[test]
fn the_strict_verdict_of_three_models_is_three_rows_in_its_order() {
    let error = DoctorError::Validation {
        failures: vec![
            ModelFailure::Launch {
                model: "aster".to_owned(),
                source: LaunchError::ExecutableMissing {
                    model: "aster".to_owned(),
                    program: "/runtimes/llama-cpp/server".into(),
                },
            },
            ModelFailure::WorkerPool {
                model: "borealis".to_owned(),
                problems: vec!["entry is not a model of the catalog".to_owned()],
            },
            ModelFailure::Launch {
                model: "cinder".to_owned(),
                source: LaunchError::Artifact(ArtifactError::ModelMissing {
                    key: "cinder".to_owned(),
                    kind: "file",
                    path: "/models/cinder.gguf".to_owned(),
                }),
            },
        ],
    };

    let issues = error.issues();
    let rows: Vec<(&str, &str)> = issues
        .iter()
        .map(|issue| (issue.model.as_str(), issue.code))
        .collect();
    assert_eq!(
        rows,
        vec![
            ("aster", "executable_missing"),
            ("borealis", "worker_pool"),
            ("cinder", "model_file_missing")
        ]
    );
    // The verdict line is unchanged: the rows are the same findings, not a new text.
    assert_eq!(
        error.to_string(),
        "doctor validation failed: aster: model `aster` backend executable missing or not executable: /runtimes/llama-cpp/server; borealis: worker pool entry: entry is not a model of the catalog; cinder: model `cinder` requires a model file: /models/cinder.gguf"
    );
}

#[test]
fn a_run_that_failed_before_the_verdict_answers_no_rows() {
    assert_eq!(DoctorError::TooManySelectors.issues(), Vec::new());
    assert_eq!(
        DoctorError::StrictWithInventory.issues(),
        Vec::new(),
        "a flag the report does not take is no model's finding"
    );
}
