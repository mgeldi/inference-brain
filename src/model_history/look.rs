//! The speed history read as it stands, for a reader that only looks: the profiles of the document
//! at a history path, through this module's own loader (`read_document` and its checks), without
//! the writer lock and without making a directory. The product's pair recommendation is that
//! reader (LU1): it shows how fast a model answered on this PC, and writes nothing.
//!
//! `read_profiles` is the whole module. A history that is not there answers with no profiles; a
//! file that cannot be read, is not a regular file, is over `MAX_DOCUMENT_BYTES` or does not
//! validate answers with the `HistoryError` that says why, which a reader that treats "no evidence"
//! as the answer discards. No lock of `super` is taken here, and no file is written.

use super::{
    Aggregate, HistoryError, ModelProfileHistory, ProfileKey, history_view, load_profiles,
    recorded_peak,
};
use std::collections::BTreeMap;
use std::path::Path;

#[cfg(test)]
mod tests;

/// The profiles the history at `path` holds. `Ok` with none for a file that is not there, and with
/// the stored profiles for a document that passes the loader's checks; `Err` for a file that cannot
/// be read as a history.
///
/// # Errors
///
/// The [`HistoryError`] of the read: an unreadable file, an oversized one, an unsupported schema or
/// a stored profile that fails its checks.
pub(crate) fn read_profiles(path: &Path) -> Result<Vec<ModelProfileHistory>, HistoryError> {
    let (stored, _saved_at_ms) = load_profiles(path)?;
    Ok(profiles(&stored))
}

/// The stored aggregates as the view each profile is shown with: the same rows `all_profiles` gives
/// a running daemon, from the same `Aggregate`s.
pub(super) fn profiles(stored: &BTreeMap<ProfileKey, Aggregate>) -> Vec<ModelProfileHistory> {
    stored
        .iter()
        .map(|(key, aggregate)| ModelProfileHistory {
            model: key.model.clone(),
            profile_id: key.profile_id.clone(),
            label: aggregate.label.clone(),
            history: history_view(aggregate),
            peak_vram_mib: recorded_peak(aggregate.peak_vram_mib),
        })
        .collect()
}
