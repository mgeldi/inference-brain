//! The history as the control API serves it: the conversions from the history's own views to the
//! types of `protocol::history`. The supervisor builds `GET /stats` and the `performance_history`
//! of `GET /models` from these.

use super::{HistoryError, HistoryView, ModelProfileHistory, PersistenceStatus, PersistenceView};
use crate::protocol::history::{
    HistoryDto, HistoryErrorDto, ModelProfileHistoryDto, PersistenceDto, PersistenceState,
};

impl From<&HistoryError> for HistoryErrorDto {
    fn from(error: &HistoryError) -> Self {
        Self {
            code: Some(error.code().to_owned()),
            message: error.to_string(),
        }
    }
}

impl From<PersistenceStatus> for PersistenceState {
    fn from(status: PersistenceStatus) -> Self {
        match status {
            PersistenceStatus::Writable => Self::Writable,
            PersistenceStatus::ReadOnly => Self::ReadOnly,
            PersistenceStatus::MemoryOnly => Self::MemoryOnly,
            PersistenceStatus::Error => Self::Error,
        }
    }
}

impl From<&PersistenceView> for PersistenceDto {
    fn from(view: &PersistenceView) -> Self {
        Self {
            status: view.status.into(),
            path: view.path.clone(),
            last_saved_ms: view.last_saved_ms,
            dirty: view.dirty,
            error: view.error.as_ref().map(HistoryErrorDto::from),
        }
    }
}

impl From<&HistoryView> for HistoryDto {
    fn from(view: &HistoryView) -> Self {
        Self {
            prompt_tps: view.prompt_tps,
            decode_tps: view.decode_tps,
            prompt_tokens: view.prompt_tokens,
            decode_tokens: view.decode_tokens,
            prompt_seconds: view.prompt_seconds,
            decode_seconds: view.decode_seconds,
            sessions: view.sessions,
            last_used_ms: view.last_used_ms,
            electricity: view.electricity.clone(),
        }
    }
}

impl From<&ModelProfileHistory> for ModelProfileHistoryDto {
    fn from(profile: &ModelProfileHistory) -> Self {
        Self {
            model: profile.model.clone(),
            profile_id: profile.profile_id.clone(),
            label: profile.label.clone(),
            history: HistoryDto::from(&profile.history),
            peak_vram_mib: profile.peak_vram_mib,
        }
    }
}

#[cfg(test)]
mod tests;
