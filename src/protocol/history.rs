//! What the daemon recorded of the speed of each model: the health of the file it is kept in
//! (`history_persistence` of `GET /models`, `persistence` of `GET /stats`), the figures of one
//! model under one launch profile (`profiles` of `GET /stats`), and the view of a model with
//! the profile it is read under (`performance_history` of each `GET /models` row, `models` of
//! `GET /stats`).
//!
//! The model history (`model_history`, which is above this layer) turns its own types into
//! these (`model_history::wire`), and the supervisor builds the views. A key that the document
//! omits is an `Option` with `skip_serializing_if`; one that is `null` is not.
//!
//! The two of these that a client reads back — [`PerformanceHistoryDto`] and
//! [`HistoryPersistenceDto`] — are tolerant the way
//! [`HibernationPolicyDto`](super::hibernation::HibernationPolicyDto) is: what this build's own
//! layout describes is the typed form, and anything else (a word this build does not know, a key
//! it does not know, a value of the wrong type, `null`) stays the document it came as, the
//! `Other` form, which a proxy hands on unchanged.
use super::de::known_or_document;
use super::energy::ElectricityRateDto;
use crate::electricity::ElectricityTotals;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::path::PathBuf;

/// Whether the history can be written, and the last thing that went wrong.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PersistenceDto {
    pub status: PersistenceState,
    pub path: Option<PathBuf>,
    pub last_saved_ms: Option<u64>,
    /// Whether recorded figures are waiting to be written.
    pub dirty: bool,
    pub error: Option<HistoryErrorDto>,
}

impl PersistenceDto {
    /// The health of a history the daemon has not opened: no file, nothing to write, no failure.
    pub(crate) fn memory_only() -> Self {
        Self {
            status: PersistenceState::MemoryOnly,
            path: None,
            last_saved_ms: None,
            dirty: false,
            error: None,
        }
    }
}

/// The state of the history file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum PersistenceState {
    Writable,
    /// Another daemon owns the writer lock.
    ReadOnly,
    /// No file is configured.
    MemoryOnly,
    Error,
}

/// Why a history is not there: a stable `code`, and the text. An error that did not serialize
/// has the text only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct HistoryErrorDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    pub message: String,
}

impl HistoryErrorDto {
    /// The error of a model whose profile could not be derived.
    pub(crate) fn profile_unavailable(message: &str) -> Self {
        Self {
            code: Some("history_profile_unavailable".to_owned()),
            message: message.to_owned(),
        }
    }
}

/// What was measured under one profile.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct HistoryDto {
    pub prompt_tps: Option<f64>,
    pub decode_tps: Option<f64>,
    pub prompt_tokens: u64,
    pub decode_tokens: u64,
    pub prompt_seconds: f64,
    pub decode_seconds: f64,
    pub sessions: u64,
    pub last_used_ms: Option<u64>,
    /// Raw request electricity and its matched output; the tariff applies when it is shown.
    pub electricity: ElectricityTotals,
}

/// One model under one profile: what `GET /stats` lists for every profile it has figures for.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct ModelProfileHistoryDto {
    pub model: String,
    pub profile_id: String,
    pub label: String,
    #[serde(flatten)]
    pub history: HistoryDto,
    /// The most VRAM the model process was seen holding; `null` when unrecorded.
    pub peak_vram_mib: Option<u64>,
}

/// The view of one model: the profile it is read under, the figures for it, and how they stand.
///
/// The daemon writes the two first forms. A reader takes the third when a document is none of
/// them — the view of a newer daemon, or `null`, which is what a model row with no history has
/// always carried.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub(crate) enum PerformanceHistoryDto {
    Profiled(Box<ProfiledHistoryDto>),
    /// The profile could not be derived, so there is nothing to look the figures up under.
    NoProfile(Box<NoProfileHistoryDto>),
    /// A document this build does not read as its own, kept as it came.
    Other(Value),
}

impl<'de> Deserialize<'de> for PerformanceHistoryDto {
    /// The view of the daemon, read back as the view: [`known_or_document`] of the profiled
    /// form, then of the form with no profile, and the document itself for every other body. A
    /// key the daemon writes and the document leaves out (the `electricity` of a view, which the
    /// dashboard reads out of the record of an older daemon) is what makes a document the
    /// document, and not a view with a hole in it.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let document = Value::deserialize(deserializer)?;
        if let Ok(profiled) = known_or_document::<ProfiledHistoryDto>(document.clone()) {
            return Ok(Self::Profiled(Box::new(profiled)));
        }
        if let Ok(without) = known_or_document::<NoProfileHistoryDto>(document.clone()) {
            return Ok(Self::NoProfile(Box::new(without)));
        }
        Ok(Self::Other(document))
    }
}

impl Default for PerformanceHistoryDto {
    /// A row with no history at all, which is what the document has always left out.
    fn default() -> Self {
        Self::Other(Value::Null)
    }
}

/// How the figures of a model under its profile stand.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum HistoryStatus {
    /// There are figures for this profile.
    Measured,
    /// There are none, but there are for another profile of the model.
    ProfileChanged,
    Unmeasured,
    /// The backend measures nothing, or the session cannot; `error` says which.
    Unavailable,
}

/// The profile a view is read under.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ProfileRefDto {
    pub id: String,
    pub label: String,
    pub source: ProfileSource,
}

/// Where the profile of a view comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum ProfileSource {
    /// The launch that is running.
    Active,
    /// The launch the default preset would make.
    ConfiguredDefault,
}

/// A view with its profile.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct ProfiledHistoryDto {
    pub model: String,
    pub status: HistoryStatus,
    pub profile: ProfileRefDto,
    pub history: Option<HistoryDto>,
    pub peak_vram_mib: Option<u64>,
    pub electricity: Option<ElectricityTotals>,
    /// The energy of a million answer tokens of the model, from `electricity`, priced when the
    /// daemon has a tariff. Written by the control plane at every publish.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub electricity_rate: Option<ElectricityRateDto>,
    /// How many other profiles of the model have figures.
    pub other_profiles: u64,
    pub error: Option<HistoryErrorDto>,
}

/// A view whose profile could not be derived: `unavailable`, with every figure `null`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct NoProfileHistoryDto {
    pub model: String,
    pub status: HistoryStatus,
    pub profile: Option<ProfileRefDto>,
    pub history: Option<HistoryDto>,
    pub peak_vram_mib: Option<u64>,
    pub other_profiles: u64,
    pub error: HistoryErrorDto,
}

impl NoProfileHistoryDto {
    /// The view of `model` whose profile could not be derived, for `message`.
    pub(crate) fn new(model: &str, message: &str) -> Self {
        Self {
            model: model.to_owned(),
            status: HistoryStatus::Unavailable,
            profile: None,
            history: None,
            peak_vram_mib: None,
            other_profiles: 0,
            error: HistoryErrorDto::profile_unavailable(message),
        }
    }
}

/// `models.history_persistence`: the health of the history file.
///
/// The daemon writes the `Known` form. A client reads `Other` for a document it does not know,
/// and hands it on as it came, exactly as [`HibernationPolicyDto`](super::hibernation::HibernationPolicyDto)
/// does for a policy.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub(crate) enum HistoryPersistenceDto {
    /// The health of this daemon's history file.
    Known(PersistenceDto),
    /// A document this build does not read as its own, kept as it came.
    Other(Value),
}

impl<'de> Deserialize<'de> for HistoryPersistenceDto {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let document = Value::deserialize(deserializer)?;
        Ok(known_or_document(document).map_or_else(Self::Other, Self::Known))
    }
}

impl Default for HistoryPersistenceDto {
    /// A list that says nothing about the history file.
    fn default() -> Self {
        Self::Other(Value::Null)
    }
}

impl From<PersistenceDto> for HistoryPersistenceDto {
    fn from(health: PersistenceDto) -> Self {
        Self::Known(health)
    }
}
