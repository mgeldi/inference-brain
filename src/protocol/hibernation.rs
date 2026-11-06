//! The two documents inside `hibernation`, the part of `GET /status` (and the body of
//! `GET /hibernation`) that tells whether the daemon may put the model to sleep: the policy it
//! runs under, and what its conversation archive holds.
//!
//! A daemon writes the `Known` form of each. A client reads the `Known` form only when this build
//! writes the document back exactly as it came; anything else (a key this build does not know, a
//! `null` or a value of the wrong type, a word it does not know) stays what it came as, the
//! `Other` form. So a newer daemon's policy neither hides the status nor changes in a proxy, and
//! a client that edits the policy sees the same documents as one that reads the persisted file.
use super::de::known_or_document;
use super::status::wire_enum;
use crate::hibernation_policy::HibernationPolicy;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

wire_enum! {
    /// Whether the archive's quota is enforced yet.
    CacheEnforcement {
        Enforced = "enforced",
        /// The archive directory could not be checked; `error` says why.
        Pending = "pending",
    }
}

/// `hibernation.policy`: the opt-in, machine-local preferences.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub(crate) enum HibernationPolicyDto {
    /// The persisted preferences, as the daemon writes them.
    Known(HibernationPolicy),
    /// What a newer daemon wrote, or anything else, as it came.
    Other(Value),
}

impl<'de> Deserialize<'de> for HibernationPolicyDto {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let document = Value::deserialize(deserializer)?;
        Ok(known_or_document(document).map_or_else(Self::Other, Self::Known))
    }
}

impl From<&HibernationPolicy> for HibernationPolicyDto {
    fn from(policy: &HibernationPolicy) -> Self {
        Self::Known(policy.clone())
    }
}

impl HibernationPolicyDto {
    /// The preferences this document states, for a client that edits and saves them: read as the
    /// persisted file is read, so a document it would refuse (a key it does not know, a `null`,
    /// a value of the wrong type) gives `None`, and one that leaves keys out gets their defaults.
    pub(crate) fn to_policy(&self) -> Option<HibernationPolicy> {
        match self {
            Self::Known(policy) => Some(policy.clone()),
            Self::Other(document) => serde_json::from_value(document.clone()).ok(),
        }
    }
}

/// `hibernation.cache_usage`: the conversations the archive holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub(crate) enum CacheUsageDto {
    /// The document of the daemon.
    Known(CacheCountsDto),
    /// Any other document, as it came.
    Other(Value),
}

impl<'de> Deserialize<'de> for CacheUsageDto {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let document = Value::deserialize(deserializer)?;
        Ok(known_or_document(document).map_or_else(Self::Other, Self::Known))
    }
}

/// The counts of the archive. Before the archive has been looked at there are only the two
/// counts; afterwards the document also says whether the quota is enforced and carries the last
/// error.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CacheCountsDto {
    pub contexts: u64,
    pub bytes: u64,
    /// Absent until the archive has been looked at: `error` and `enforcement` come together.
    #[serde(flatten)]
    pub measured: Option<CacheMeasuredDto>,
}

/// What a look at the archive adds to the counts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CacheMeasuredDto {
    pub error: Option<String>,
    pub enforcement: CacheEnforcement,
}
