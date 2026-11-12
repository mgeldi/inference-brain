//! The `member_missing` code of a lifecycle refusal: the launch stopped because a file inside the
//! model's folder that its engine needs is not there (a PolyStrata tokenizer folder without its
//! `vocab.json`).
//!
//! The words name the file and the engine's own tool, in English, for the log; the window branches
//! on this code instead and words the refusal in its own language (rule 3). The code is read from
//! the typed [`ArtifactError`] behind the control category, found by walking the `source()` chain,
//! as `archived` reads its own; the category and the words stay what they were.

use crate::backend_kind::artifacts::ArtifactError;
use crate::control_error::ControlError;
use crate::launch::LaunchError;

/// The `error_code` of a refusal whose model lacks a file its engine needs.
pub(crate) use crate::protocol::error::MEMBER_MISSING;

/// Whether `error` refused because a file of the model's folder is missing.
pub(crate) fn is_member_missing(error: &ControlError) -> bool {
    std::iter::successors(error.inner(), |cause| std::error::Error::source(*cause)).any(|cause| {
        let missing = |error: &ArtifactError| {
            matches!(
                error,
                ArtifactError::MissingMember { .. } | ArtifactError::MissingStrataMember { .. }
            )
        };
        cause.downcast_ref::<ArtifactError>().is_some_and(missing)
            || cause.downcast_ref::<LaunchError>().is_some_and(
                |error| matches!(error, LaunchError::Artifact(inner) if missing(inner)),
            )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn missing() -> LaunchError {
        LaunchError::Artifact(ArtifactError::MissingMember {
            key: "poly".to_owned(),
            label: "PolyStrata tokenizer",
            member: std::path::PathBuf::from("tokenizer/vocab.json"),
            hint: "",
        })
    }

    #[test]
    fn a_start_whose_model_lacks_a_file_of_its_folder_is_coded() {
        let refused = ControlError::launch(missing());
        assert!(is_member_missing(&refused));
        let (_, body) = super::super::outcome(Err(refused));
        let body: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body["error_code"], MEMBER_MISSING);
        assert!(!is_member_missing(&ControlError::launch(
            LaunchError::UnknownPreset {
                preset: "x".to_owned()
            }
        )));
    }
}
