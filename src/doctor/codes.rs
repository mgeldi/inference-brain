//! The strict check's findings as data (PL1). The doctor's verdict names every model that does not
//! launch in one line, and the line is the launch's English sentence. A window that words its own
//! page needs the *kind* of each failure, never its words: `ModelIssue` is that — the key the
//! doctor names the model by, the reason's stable code, the file the sentence names, and the
//! daemon's own sentence for a code a front end has no words of its own for.
//!
//! A leaf of `doctor`: it reads `ModelFailure` and the launch's error and answers the product
//! service, which puts the rows into its report. It writes nothing and starts nothing.

use super::{DoctorError, ModelFailure};

/// One model the strict check names, as data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ModelIssue {
    /// The key the doctor names the model by.
    pub(crate) model: String,
    /// The reason as a stable word: `executable_missing`, `model_file_missing`,
    /// `artifact_missing`, `artifact_not_executable`, `no_model_artifact`, `kernels_not_cached`, `kernels_jit_off`,
    /// `member_missing`, `worker_pool`, `config`, `other`.
    pub(crate) code: &'static str,
    /// The file the sentence names, when it names one.
    pub(crate) path: Option<String>,
    /// The daemon's own sentence, without the model's key in front of it.
    pub(crate) text: String,
}

impl DoctorError {
    /// The strict verdict's failures as rows. Every other failure of a run answers none, because
    /// its sentence is the whole answer and a front end shows it as it always did.
    pub(crate) fn issues(&self) -> Vec<ModelIssue> {
        match self {
            Self::Validation { failures } => failures.iter().map(ModelFailure::issue).collect(),
            _ => Vec::new(),
        }
    }
}

impl ModelFailure {
    /// The failure as one row: its model, the code of its reason, the file it names, its words.
    fn issue(&self) -> ModelIssue {
        let (model, code, path, text) = match self {
            Self::Launch { model, source } => (
                model.clone(),
                source.code(),
                source.path(),
                source.to_string(),
            ),
            Self::WorkerPool { model, problems } => {
                (model.clone(), "worker_pool", None, pool_reason(problems))
            }
        };
        ModelIssue {
            model,
            code,
            path,
            text,
        }
    }
}

/// The worker pool's reason, in the one place that words it: the verdict line prints `{model}: `
/// before it, and a front end words the code.
pub(super) fn pool_reason(problems: &[String]) -> String {
    format!("worker pool entry: {}", problems.join(", "))
}
