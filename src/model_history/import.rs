//! Folds a schema 1 speed history into the launches of the current catalog: the logic behind
//! `ib import-history`.
//!
//! The history keys its measurements by (model, profile id), and a profile id is a hash of the
//! launch, so a history written under another build of the engine or by another writer holds
//! several ids for what the catalog launches today, all with the same label. `fold_history` pools
//! them. A stored profile whose model is a catalog row with a current launch, and whose label is
//! the label of that launch, moves to the launch's id: sessions, tokens, seconds and the
//! electricity block are summed, and `peak_vram_mib` and `last_used_ms` take the maximum. Every
//! other profile (another label, or a model the catalog does not have) is kept as it was, under
//! its own id; the daemon shows it as `other_profiles`. The price is the one a shared label
//! names: runs of different engine builds that state the same label are pooled.
//!
//! Pure: documents in, document and report out, no I/O. Start at [`fold_history`]. The files
//! around it (read, check, write) are `import_files`.
//!
//! What a reader must not break: the output is what the writer would have written (sorted by
//! model and id, `DOCUMENT_VERSION`, `saved_at_ms` of the input) and loads through the same
//! validation as a history file at daemon start; the sums are conserved (checked, never wrapped);
//! the same document with the same launches folds to itself.

use super::{
    AddDelta, Counter, DOCUMENT_VERSION, HistoryError, MAX_MODEL_BYTES, MAX_PROFILE_LABEL_BYTES,
    MAX_PROFILES, ProfileKey, StoredDocument, StoredProfile, checked_seconds_add,
    validate_electricity, validate_profile_id, validate_stored_profile, validate_text,
};
use crate::electricity::ElectricityTotals;
use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

/// The only `schema_version` the fold reads.
const SOURCE_SCHEMA: u32 = 1;

/// The launch a catalog row starts with by default, as the history keys it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CurrentLaunch {
    pub model: String,
    pub profile_id: String,
    pub label: String,
}

/// Why a history could not be folded. Nothing is produced for any of them.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ImportError {
    #[error("only a schema 1 speed history can be imported; this one is schema {version}")]
    UnsupportedSchema { version: u32 },
    #[error("the history lists model {model} profile {profile_id} twice")]
    DuplicateProfile { model: String, profile_id: String },
    #[error(
        "model {model:?} profile {profile_id:?}: the label is {bytes} bytes, more than the {limit} the history keeps"
    )]
    LabelTooLong {
        model: String,
        profile_id: String,
        bytes: usize,
        limit: usize,
    },
    #[error("the history lists {count} profiles, more than the {limit} it can keep")]
    TooManyProfiles { count: usize, limit: usize },
    #[error("model {model:?} profile {profile_id:?}: {source}")]
    InvalidProfile {
        model: String,
        profile_id: String,
        #[source]
        source: Box<HistoryError>,
    },
    #[error("the launch of model {model:?} cannot be a history profile: {source}")]
    InvalidLaunch {
        model: String,
        #[source]
        source: Box<HistoryError>,
    },
    #[error("the launches name model {model} twice")]
    DuplicateLaunch { model: String },
    /// A profile that stays under its old id holds the id the launch has today, with another
    /// label: the daemon would refuse that pair, so pooling beside it would hide the clash.
    #[error(
        "model {model} profile {profile_id}: the history keeps the label {kept:?} under the id the launch has today, whose label is {current:?}"
    )]
    IdentityConflict {
        model: String,
        profile_id: String,
        kept: String,
        current: String,
    },
    /// The sums of the fold do not fit a counter. Pooling profiles adds nothing the totals of the
    /// whole history do not, so the totals are summed first and a pool cannot be the one to fail.
    #[error("the counters of the history add up to more than a counter holds: {source}")]
    Overflow {
        #[source]
        source: HistoryError,
    },
}

/// The counters the fold sums. Before and after the fold they are equal, which is its check.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Counters {
    pub sessions: u64,
    pub prompt_tokens: u64,
    pub decode_tokens: u64,
    pub prompt_seconds: f64,
    pub decode_seconds: f64,
    pub electricity: ElectricityTotals,
}

impl Counters {
    fn of(profile: &StoredProfile) -> Self {
        Self {
            sessions: profile.sessions,
            prompt_tokens: profile.prompt_tokens,
            decode_tokens: profile.decode_tokens,
            prompt_seconds: profile.prompt_seconds,
            decode_seconds: profile.decode_seconds,
            electricity: profile.electricity.clone(),
        }
    }

    /// Adds `other`; a counter that would not fit is an error, and `self` is then unfinished.
    fn add(&mut self, other: &Self) -> Result<(), HistoryError> {
        self.sessions = checked_sum(self.sessions, other.sessions, Counter::Sessions)?;
        self.prompt_tokens = checked_sum(
            self.prompt_tokens,
            other.prompt_tokens,
            Counter::PromptTokens,
        )?;
        self.decode_tokens = checked_sum(
            self.decode_tokens,
            other.decode_tokens,
            Counter::DecodeTokens,
        )?;
        self.prompt_seconds = checked_seconds_add(self.prompt_seconds, other.prompt_seconds)?;
        self.decode_seconds = checked_seconds_add(self.decode_seconds, other.decode_seconds)?;
        self.electricity
            .add_delta(&ElectricityTotals::default(), &other.electricity)?;
        validate_electricity(&self.electricity)
    }

    fn store(self, profile: &mut StoredProfile) {
        profile.sessions = self.sessions;
        profile.prompt_tokens = self.prompt_tokens;
        profile.decode_tokens = self.decode_tokens;
        profile.prompt_seconds = self.prompt_seconds;
        profile.decode_seconds = self.decode_seconds;
        profile.electricity = self.electricity;
    }
}

fn checked_sum(left: u64, right: u64, counter: Counter) -> Result<u64, HistoryError> {
    left.checked_add(right)
        .ok_or(HistoryError::CounterOverflow(counter))
}

/// What the fold did, for the person who runs it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ImportReport {
    /// Catalog rows whose current profile received history.
    pub rows_merged: usize,
    /// Stored profiles pooled into those rows (one that already held the current id included).
    pub profiles_folded: usize,
    /// Stored profiles left as they were, under their own id.
    pub profiles_kept: usize,
    pub before: Counters,
    pub after: Counters,
}

impl ImportReport {
    pub(crate) fn profiles_in(&self) -> usize {
        self.profiles_folded + self.profiles_kept
    }

    pub(crate) fn profiles_out(&self) -> usize {
        self.rows_merged + self.profiles_kept
    }
}

/// The folded document, and what was done to get it.
pub(super) struct Folded {
    pub(super) document: StoredDocument,
    pub(super) report: ImportReport,
}

/// One profile of the result: a stored one kept as it was, or the pool of those that folded
/// into a launch.
struct Slot {
    profile: StoredProfile,
    members: usize,
    folded: bool,
}

impl Slot {
    fn kept(profile: StoredProfile) -> Self {
        Self {
            profile,
            members: 1,
            folded: false,
        }
    }

    fn pooled(mut profile: StoredProfile, launch: &CurrentLaunch) -> Self {
        profile.profile_id.clone_from(&launch.profile_id);
        Self {
            profile,
            members: 1,
            folded: true,
        }
    }

    /// Takes in the counters and the maxima of `other`.
    fn absorb(&mut self, other: &StoredProfile) -> Result<(), HistoryError> {
        let mut counters = Counters::of(&self.profile);
        counters.add(&Counters::of(other))?;
        counters.store(&mut self.profile);
        self.profile.last_used_ms = self.profile.last_used_ms.max(other.last_used_ms);
        self.profile.peak_vram_mib = self.profile.peak_vram_mib.max(other.peak_vram_mib);
        self.members += 1;
        Ok(())
    }
}

/// Folds `document`, a schema 1 history, into the profiles of `launches`.
pub(super) fn fold_history(
    document: StoredDocument,
    launches: &[CurrentLaunch],
) -> Result<Folded, ImportError> {
    if document.schema_version != SOURCE_SCHEMA {
        return Err(ImportError::UnsupportedSchema {
            version: document.schema_version,
        });
    }
    let launches = index_launches(launches)?;
    let stored = index_profiles(document.profiles)?;
    let before = sum_counters(stored.values())?;
    let slots = pool(stored, &launches)?;
    for slot in slots.values() {
        validate_stored_profile(&slot.profile).map_err(|source| invalid(&slot.profile, source))?;
    }
    let after = sum_counters(slots.values().map(|slot| &slot.profile))?;
    let folded = slots.values().filter(|slot| slot.folded);
    let report = ImportReport {
        rows_merged: folded.clone().count(),
        profiles_folded: folded.map(|slot| slot.members).sum(),
        profiles_kept: slots.values().filter(|slot| !slot.folded).count(),
        before,
        after,
    };
    let profiles = slots.into_values().map(|slot| slot.profile).collect();
    let document = StoredDocument {
        schema_version: DOCUMENT_VERSION,
        saved_at_ms: document.saved_at_ms,
        profiles,
    };
    Ok(Folded { document, report })
}

/// The launches by model; each model has one, and each must be a profile the history can hold.
fn index_launches(
    launches: &[CurrentLaunch],
) -> Result<BTreeMap<&str, &CurrentLaunch>, ImportError> {
    let mut indexed = BTreeMap::new();
    for launch in launches {
        let check = validate_text("model", &launch.model, MAX_MODEL_BYTES)
            .and_then(|()| validate_profile_id(&launch.profile_id))
            .and_then(|()| validate_text("profile label", &launch.label, MAX_PROFILE_LABEL_BYTES));
        if let Err(source) = check {
            return Err(ImportError::InvalidLaunch {
                model: launch.model.clone(),
                source: Box::new(source),
            });
        }
        if indexed.insert(launch.model.as_str(), launch).is_some() {
            return Err(ImportError::DuplicateLaunch {
                model: launch.model.clone(),
            });
        }
    }
    Ok(indexed)
}

/// The stored profiles by key, in the order the writer keeps them; each one checked as a history
/// file at daemon start checks it.
fn index_profiles(
    profiles: Vec<StoredProfile>,
) -> Result<BTreeMap<ProfileKey, StoredProfile>, ImportError> {
    if profiles.len() > MAX_PROFILES {
        return Err(ImportError::TooManyProfiles {
            count: profiles.len(),
            limit: MAX_PROFILES,
        });
    }
    let mut indexed = BTreeMap::new();
    for profile in profiles {
        if profile.label.len() > MAX_PROFILE_LABEL_BYTES {
            return Err(ImportError::LabelTooLong {
                model: profile.model,
                profile_id: profile.profile_id,
                bytes: profile.label.len(),
                limit: MAX_PROFILE_LABEL_BYTES,
            });
        }
        validate_stored_profile(&profile).map_err(|source| invalid(&profile, source))?;
        let key = ProfileKey {
            model: profile.model.clone(),
            profile_id: profile.profile_id.clone(),
        };
        if let Some(twin) = indexed.insert(key, profile) {
            return Err(ImportError::DuplicateProfile {
                model: twin.model,
                profile_id: twin.profile_id,
            });
        }
    }
    Ok(indexed)
}

fn invalid(profile: &StoredProfile, source: HistoryError) -> ImportError {
    ImportError::InvalidProfile {
        model: profile.model.clone(),
        profile_id: profile.profile_id.clone(),
        source: Box::new(source),
    }
}

fn sum_counters<'a>(
    profiles: impl Iterator<Item = &'a StoredProfile>,
) -> Result<Counters, ImportError> {
    let mut total = Counters::default();
    for profile in profiles {
        total
            .add(&Counters::of(profile))
            .map_err(|source| ImportError::Overflow { source })?;
    }
    Ok(total)
}

/// Moves each stored profile to its place in the result, in key order, so that the sums are
/// taken in the same order whatever order the file listed them in.
fn pool(
    stored: BTreeMap<ProfileKey, StoredProfile>,
    launches: &BTreeMap<&str, &CurrentLaunch>,
) -> Result<BTreeMap<ProfileKey, Slot>, ImportError> {
    let mut slots = BTreeMap::new();
    for (key, profile) in stored {
        let launch = launches
            .get(key.model.as_str())
            .filter(|launch| launch.label == profile.label);
        match launch {
            Some(launch) => fold_into(&mut slots, launch, profile)?,
            None => keep(&mut slots, key, profile)?,
        }
    }
    Ok(slots)
}

fn fold_into(
    slots: &mut BTreeMap<ProfileKey, Slot>,
    launch: &CurrentLaunch,
    profile: StoredProfile,
) -> Result<(), ImportError> {
    let key = ProfileKey {
        model: launch.model.clone(),
        profile_id: launch.profile_id.clone(),
    };
    match slots.entry(key) {
        Entry::Vacant(vacant) => {
            vacant.insert(Slot::pooled(profile, launch));
            Ok(())
        }
        Entry::Occupied(mut occupied) if occupied.get().folded => occupied
            .get_mut()
            .absorb(&profile)
            .map_err(|source| ImportError::Overflow { source }),
        Entry::Occupied(occupied) => Err(ImportError::IdentityConflict {
            model: launch.model.clone(),
            profile_id: launch.profile_id.clone(),
            kept: occupied.get().profile.label.clone(),
            current: launch.label.clone(),
        }),
    }
}

fn keep(
    slots: &mut BTreeMap<ProfileKey, Slot>,
    key: ProfileKey,
    profile: StoredProfile,
) -> Result<(), ImportError> {
    match slots.entry(key) {
        Entry::Vacant(vacant) => {
            vacant.insert(Slot::kept(profile));
            Ok(())
        }
        Entry::Occupied(occupied) => Err(ImportError::IdentityConflict {
            model: profile.model,
            profile_id: profile.profile_id,
            kept: profile.label,
            current: occupied.get().profile.label.clone(),
        }),
    }
}
