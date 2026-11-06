//! The rows of a strict check as the snapshot carries them (PL1). The doctor's verdict is one line
//! of English; the window words its own page, so the report of a strict check that found models
//! answers one row per model with the reason's stable code, the file it names and the words beside
//! it. A check that passed, a check that found something else, and a plain check answer no rows.

use super::*;
use crate::doctor::{DoctorError, ModelFailure};
use crate::launch::LaunchError;
use crate::product::types::PreflightIssue;
use crate::testkit::TempDir;
use serde_json::json;

/// A validator that accepts every catalog, as a check that finds nothing does.
struct Accepts;

impl CatalogValidator for Accepts {
    fn validate(&self, _candidate: &Path) -> Result<(), Cause> {
        Ok(())
    }
}

/// A validator that answers as the library's own doctor does on a machine where a program is
/// missing and a worker pool entry names no model: the strict check fails with its verdict.
struct DoctorSaysNo;

impl CatalogValidator for DoctorSaysNo {
    fn validate(&self, _candidate: &Path) -> Result<(), Cause> {
        Ok(())
    }

    fn preflight(
        &self,
        _candidate: &Path,
        _model: Option<&str>,
        strict: bool,
    ) -> Result<String, Cause> {
        if !strict {
            return Ok("catalog loaded, 2 models".into());
        }
        Err(Cause::new(DoctorFailure::Report(DoctorError::Validation {
            failures: vec![
                ModelFailure::Launch {
                    model: "aster".into(),
                    source: LaunchError::ExecutableMissing {
                        model: "aster".into(),
                        program: "/runtimes/llama-cpp/server".into(),
                    },
                },
                ModelFailure::WorkerPool {
                    model: "borealis".into(),
                    problems: vec!["entry is not a model of the catalog".into()],
                },
            ],
        })))
    }
}

struct Workspace {
    tmp: TempDir,
    service: ProductService,
}

impl Workspace {
    fn with_validator(validator: Arc<dyn CatalogValidator>) -> Self {
        let tmp = TempDir::new("product-preflight");
        let paths = ProductPaths::from_root(tmp.join("app"));
        let service =
            ProductService::open_with_validator(paths, "unused-control-binary".into(), validator)
                .expect("a service on a temp root");
        let workspace = Self { tmp, service };
        workspace.write_catalog();
        workspace
    }

    /// A catalog that is configured, so the check runs and the verdict is the validator's.
    fn write_catalog(&self) {
        let weights = self.tmp.write("aster.gguf", "weights");
        std::fs::write(
            &self.service.inner.paths.catalog,
            format!(
                r#"
[settings]
default_model = "aster"

[[models]]
key = "aster"
file = {weights:?}
"#,
                weights = weights.display().to_string()
            ),
        )
        .expect("a catalog to check");
    }

    fn report(&self, strict: bool) -> PreflightReport {
        self.service
            .preflight(None, strict)
            .expect("the check answers a report, valid or not")
    }
}

#[test]
fn a_strict_check_that_names_models_answers_one_row_per_model() {
    let workspace = Workspace::with_validator(Arc::new(DoctorSaysNo));
    let report = workspace.report(true);

    let rows: Vec<(&str, &str, Option<&str>)> = report
        .issues
        .iter()
        .map(|issue| {
            (
                issue.model.as_str(),
                issue.code.as_str(),
                issue.path.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        vec![
            (
                "aster",
                "executable_missing",
                Some("/runtimes/llama-cpp/server")
            ),
            ("borealis", "worker_pool", None)
        ]
    );
    assert_eq!(
        report.issues[0].text,
        "model `aster` backend executable missing or not executable: /runtimes/llama-cpp/server",
        "the daemon's own sentence stays beside the code, for a window that has no words of its own"
    );
    assert_eq!(
        report.issues[1].text,
        "worker pool entry: entry is not a model of the catalog"
    );
    // The verdict's line is unchanged: the rows are the same findings, read as data.
    assert_eq!(
        report.output,
        "error: doctor validation failed: aster: model `aster` backend executable missing or not executable: /runtimes/llama-cpp/server; borealis: worker pool entry: entry is not a model of the catalog"
    );
    assert!(!report.valid);
}

#[test]
fn the_rows_carry_the_names_the_window_reads() {
    let workspace = Workspace::with_validator(Arc::new(DoctorSaysNo));
    let value = serde_json::to_value(workspace.report(true)).expect("the report is a document");

    assert_eq!(
        value["issues"][0],
        json!({
            "model": "aster",
            "code": "executable_missing",
            "path": "/runtimes/llama-cpp/server",
            "text": "model `aster` backend executable missing or not executable: /runtimes/llama-cpp/server"
        })
    );
    assert_eq!(value["issues"][1]["code"], json!("worker_pool"));
    assert_eq!(
        value["issues"][1].get("path"),
        None,
        "a row that names no file states no path"
    );
}

#[test]
fn a_check_that_found_nothing_answers_no_rows() {
    let workspace = Workspace::with_validator(Arc::new(Accepts));

    assert_eq!(workspace.report(true).issues, Vec::<PreflightIssue>::new());
    assert!(workspace.report(true).valid);
}

#[test]
fn a_plain_check_and_a_refusal_that_is_not_the_verdict_answer_no_rows() {
    let strict = Workspace::with_validator(Arc::new(DoctorSaysNo));

    assert_eq!(
        strict.report(false).issues,
        Vec::<PreflightIssue>::new(),
        "the plain check answers its lines, not rows"
    );

    struct Words;
    impl CatalogValidator for Words {
        fn validate(&self, _candidate: &Path) -> Result<(), Cause> {
            Ok(())
        }
        fn preflight(
            &self,
            _candidate: &Path,
            _model: Option<&str>,
            _strict: bool,
        ) -> Result<String, Cause> {
            Err(Cause::message("error: the catalog cannot be read"))
        }
    }
    let words = Workspace::with_validator(Arc::new(Words));

    assert_eq!(words.report(true).issues, Vec::<PreflightIssue>::new());
    assert_eq!(
        words.report(true).output,
        "error: the catalog cannot be read"
    );
}

#[test]
fn a_catalog_with_no_model_answers_no_rows() {
    let tmp = TempDir::new("product-preflight-empty");
    let paths = ProductPaths::from_root(tmp.join("app"));
    let service = ProductService::open_with_validator(
        paths,
        "unused-control-binary".into(),
        Arc::new(DoctorSaysNo),
    )
    .expect("a service on a temp root");

    let report = service
        .preflight(None, true)
        .expect("the report of a catalog with no model");

    assert_eq!(report.issues, Vec::<PreflightIssue>::new());
    assert_eq!(report.output, "No model is configured yet.");
}

#[test]
fn a_report_of_an_older_service_reads_with_no_rows() {
    let older = json!({ "valid": false, "checks": [], "output": "error: doctor validation failed: aster: model `aster` artifact missing: /models/aster" });
    let report: PreflightReport =
        serde_json::from_value(older).expect("a report without the rows reads");

    assert!(report.issues.is_empty());
}
