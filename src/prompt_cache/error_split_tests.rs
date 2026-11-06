//! `CacheError` wraps one enum per area. A wrapped error reads, converts and chains exactly as
//! the flat variant did; `error::tests::error_text_is_unchanged` pins every text.
use super::*;
use std::error::Error as _;

fn io() -> io::Error {
    io::Error::other("denied")
}

/// One variant of each area, with the text it reported before the split.
fn one_of_each_area() -> Vec<(CacheError, &'static str)> {
    vec![
        (
            DirectoryError::NotADirectory.into(),
            "cache path must be a directory, not a symlink",
        ),
        (
            SaveError::WritebackWorkerPanicked.into(),
            "cache writeback worker panicked",
        ),
        (
            StagingError::NoPriorCheckpoint.into(),
            "no qualified prior checkpoint",
        ),
        (
            WritebackError::DestinationNotOwned.into(),
            "cache destination is not owned by inference",
        ),
        (
            CaptureError::NativeExportEmpty.into(),
            "native export did not write a state",
        ),
        (
            RequestError::NotObject.into(),
            "conversation request must be a JSON object",
        ),
        (
            ConversationArchiveError::SizeOverflow.into(),
            "cache size overflow",
        ),
        (
            LegacyError::MetadataNotRegular.into(),
            "legacy metadata is not a regular file",
        ),
        (
            TransactionError::ReplacementEmpty.into(),
            "durable capture replacement is empty",
        ),
    ]
}

#[test]
fn each_area_converts_into_the_cache_error_and_keeps_its_text() {
    for (error, text) in one_of_each_area() {
        assert_eq!(error.to_string(), text);
    }
}

#[test]
fn a_wrapped_area_error_keeps_the_cause_it_chains_to() {
    let error = CacheError::from(DirectoryError::ResolveDirectory(io()));
    let cause = error.source().expect("the I/O error is the cause");
    assert_eq!(cause.to_string(), "denied");
    assert!(cause.downcast_ref::<io::Error>().is_some());
}

#[test]
fn question_mark_lifts_an_area_error_without_a_map() {
    fn fails() -> Result<(), CacheError> {
        Err(StagingError::Headroom)?;
        Ok(())
    }
    let error = fails().unwrap_err();
    assert!(matches!(error, CacheError::Staging(StagingError::Headroom)));
    assert_eq!(
        error.to_string(),
        "insufficient RAM/tmpfs/disk headroom for strict capture bound"
    );
}

#[test]
fn a_failed_save_that_also_failed_to_clean_up_reports_both_across_areas() {
    let error = CacheError::CleanupFailed {
        error: Box::new(SaveError::WriteMetadata(io()).into()),
        cleanup: Box::new(DirectoryError::RemoveEntry(io()).into()),
    };
    assert_eq!(
        error.to_string(),
        "write metadata: denied; remove cache entry: denied"
    );
}
