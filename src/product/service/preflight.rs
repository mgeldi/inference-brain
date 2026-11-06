//! The strict check's findings as the rows the window draws (PL1). The doctor's verdict names the
//! models that do not launch in one line, and the line is the launch's English sentence; the window
//! words its own page, so it needs the kind of each failure. The product keeps the typed error
//! behind the words it shows (`Cause`), and this module reads the rows out of it — the doctor's
//! strict verdict answers one row per model, every other failure answers none and the window shows
//! the sentence as it always did. It writes nothing.

use crate::doctor::ModelIssue;
use crate::product::types::PreflightIssue;
use std::error::Error;

/// The rows of a failed check, from the typed error behind its words. A failure the doctor did not
/// answer with its strict verdict has none.
pub(super) fn issues_of(error: &(dyn Error + 'static)) -> Vec<PreflightIssue> {
    let typed = match error.downcast_ref::<super::DoctorFailure>() {
        Some(super::DoctorFailure::Report(doctor)) => doctor.issues(),
        Some(super::DoctorFailure::Catalog(_)) | None => return Vec::new(),
    };
    typed.into_iter().map(PreflightIssue::from).collect()
}

impl From<ModelIssue> for PreflightIssue {
    /// The doctor's row as the snapshot's: the same key, code, file and words, the code a window
    /// maps to its own language.
    fn from(issue: ModelIssue) -> Self {
        Self {
            model: issue.model,
            code: issue.code.to_owned(),
            path: issue.path,
            text: issue.text,
        }
    }
}
