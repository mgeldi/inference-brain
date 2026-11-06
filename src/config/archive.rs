//! The archived state of a row and the origin a download recorded: the two optional tables of a
//! catalog row (`[models.archive]` and `[models.source]`).
//!
//! An archived row is a card without its model: its data was deleted on purpose, so every reader
//! that would look at the weights must know the state and skip it. The presence of
//! [`ModelArchive`] **is** the state — there is no second flag to keep in step with it. The row
//! keeps every other key of itself (its knobs are the reference the owner kept), so these tables
//! say only what the archive changed: when it happened and how much it freed.
//!
//! [`ModelSource`] is the origin a re-download is asked for: the Hugging Face repository, the
//! revision it was taken at, the paths of the files inside the repository and the SHA-256 of each
//! (recorded by a download, written by the archive action when the owner confirmed an origin). A
//! card with no origin of its own has no `[models.source]` table at all: the absence is the answer,
//! never an empty table.
//!
//! The rules that span rows are here too, because they are rules *about* these tables:
//! [`Config::launchable_model`] (a start names a model, and an archived row is not one),
//! [`Config::archived`] and [`Config::archived_count`] (what the doctor's summary counts) and
//! [`Config::roles_naming_archived`] (a role naming an archived row is a warning, never a refusal).
//! [`ModelArchive::is_utc_rfc_3339`] is the one shape check the loader runs on the timestamp, so a
//! hand-written card with a word in that field is refused where it is read.

use serde::{Deserialize, Serialize};

use super::roles::Role;
use super::{Config, ConfigError, ModelConfig};

/// What a row was downloaded from: `[models.source]`, optional on any row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ModelSource {
    /// The repository as `owner/name`.
    pub(crate) repo: String,
    /// The commit or tag the files were taken at; `None` when no revision was recorded.
    #[serde(default)]
    pub(crate) revision: Option<String>,
    /// The paths inside the repository, as the download asked for them.
    pub(crate) files: Vec<String>,
    /// The SHA-256 of each file, in the order of [`Self::files`]; empty when none was recorded.
    #[serde(default)]
    pub(crate) sha256: Vec<String>,
}

impl ModelSource {
    /// Whether the digests match the files one for one: the only shape rule the loader runs, since
    /// a digest with no file behind it names nothing.
    pub(crate) fn digests_match_files(&self) -> bool {
        self.sha256.is_empty() || self.sha256.len() == self.files.len()
    }
}

/// The archived state of a row: `[models.archive]`, present exactly when the row is archived.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ModelArchive {
    /// When it happened, as UTC RFC 3339 to the whole second (`2026-11-04T09:12:31Z`).
    pub(crate) archived_at: String,
    /// The bytes that were deleted: `0` when the artifact was already gone, and when every file
    /// stayed because another row uses it.
    pub(crate) freed_bytes: u64,
}

/// The shape rules of the two tables of one row, run before the row becomes a `ModelConfig`: a
/// source whose digests and files do not match names a file it cannot check, and an archive whose
/// timestamp is not UTC to the second says nothing about when the data went. Each refusal names the
/// row, and the value that was not as stated.
pub(super) fn row_shape(
    key: &str,
    source: Option<&ModelSource>,
    archive: Option<&ModelArchive>,
) -> Result<(), ConfigError> {
    if let Some(source) = source
        && !source.digests_match_files()
    {
        return Err(ConfigError::SourceDigestCount {
            key: key.to_owned(),
            files: source.files.len(),
            digests: source.sha256.len(),
        });
    }
    if let Some(archive) = archive
        && !archive.is_utc_rfc_3339()
    {
        return Err(ConfigError::ArchivedTimestamp {
            key: key.to_owned(),
            value: archive.archived_at.clone(),
        });
    }
    Ok(())
}

impl ModelArchive {
    /// Whether `archived_at` is the shape the field states: a UTC date and time to the whole
    /// second, with the `Z` that says UTC. Fractional seconds are accepted; a named zone offset is
    /// not, because every timestamp this product writes is UTC.
    pub(crate) fn is_utc_rfc_3339(&self) -> bool {
        is_utc_second(&self.archived_at)
    }
}

/// The digits at `range`, exactly as many as the range names.
fn digits(text: &str, range: std::ops::Range<usize>) -> bool {
    text.get(range.clone()).is_some_and(|part| {
        part.len() == range.len() && part.bytes().all(|byte| byte.is_ascii_digit())
    })
}

/// The byte at `position` is `byte`.
fn at(text: &str, position: usize, byte: u8) -> bool {
    text.as_bytes().get(position) == Some(&byte)
}

/// A whole field of the timestamp: its digits, and its value within the range the field takes.
fn field(text: &str, range: std::ops::Range<usize>, max: u32) -> bool {
    digits(text, range.clone())
        && text
            .get(range)
            .is_some_and(|part| part.parse::<u32>().is_ok_and(|value| value <= max))
}

/// `2026-11-04T09:12:31Z` and its fractional form, read as the fixed fields it is: the calendar
/// fields are held to their ranges, and a leap day is read as the shape it is (the loader asks the
/// shape of a timestamp it never computes with).
fn is_utc_second(text: &str) -> bool {
    if text.len() < 20
        || !digits(text, 0..4)
        || !at(text, 4, b'-')
        || !field(text, 5..7, 12)
        || !at(text, 7, b'-')
        || !field(text, 8..10, 31)
        || !at(text, 10, b'T')
        || !field(text, 11..13, 23)
        || !at(text, 13, b':')
        || !field(text, 14..16, 59)
        || !at(text, 16, b':')
        || !field(text, 17..19, 60)
    {
        return false;
    }
    let rest = &text[19..];
    rest == "Z"
        || (rest.len() > 2
            && rest.starts_with('.')
            && rest.ends_with('Z')
            && rest[1..rest.len() - 1]
                .bytes()
                .all(|byte| byte.is_ascii_digit()))
}

/// Refuses the catalog's default and fallback models when they are archived rows: an archived row
/// is a card kept as a reference, and a catalog cannot start, fall back to, or serve a card. The
/// check runs after the two settings have resolved (`validate_config`), so the refusal names the
/// row the name resolved to, not the spelling that was written.
pub(super) fn validate_archived_settings(config: &Config) -> Result<(), ConfigError> {
    let default = config.default_model()?;
    if default.is_archived() {
        return Err(ConfigError::DefaultModelArchived {
            model: default.key.clone(),
        });
    }
    let fallback = config.fallback_model()?;
    if fallback.is_archived() {
        return Err(ConfigError::FallbackModelArchived {
            model: fallback.key.clone(),
        });
    }
    Ok(())
}

/// What the rest of the catalog asks about these tables.
impl Config {
    /// The row `requested` names, when a **start** asks for it: the name resolves exactly as
    /// everywhere else, and an archived row is refused by its key. Every path that starts a model
    /// asks this (`launcher::validate_launch`), which is what makes "not launchable" one rule and
    /// not a check repeated at each door: the switch, the start, the routed switch of the public
    /// port, the tray, the approval sidecar and the probe. A reader that lists the catalog — the
    /// model list, the statistics, `ib dry-run` — asks [`Config::resolve_model`] and sees the row.
    pub(crate) fn launchable_model(&self, requested: &str) -> Result<&ModelConfig, ConfigError> {
        let model = self.resolve_model(requested)?;
        if model.is_archived() {
            return Err(ConfigError::ModelArchived {
                model: model.key.clone(),
            });
        }
        Ok(model)
    }

    /// The rows that are archived, in the catalog's order.
    pub(crate) fn archived(&self) -> Vec<&ModelConfig> {
        self.models
            .iter()
            .filter(|model| model.is_archived())
            .collect()
    }

    /// How many rows are archived: the number the doctor's summary states.
    pub(crate) fn archived_count(&self) -> usize {
        self.models
            .iter()
            .filter(|model| model.is_archived())
            .count()
    }

    /// The roles that name an archived row, as (role, model) pairs in name order: the role's model
    /// starts nowhere, which the doctor warns of and the loader refuses never to be.
    pub(crate) fn roles_naming_archived(&self) -> Vec<(&Role, &ModelConfig)> {
        self.archived()
            .into_iter()
            .flat_map(|model| {
                self.roles_of(&model.key)
                    .into_iter()
                    .map(move |role| (role, model))
            })
            .collect()
    }

    /// The key of the row the catalog uses as its default, resolved through the catalog's own
    /// name rules: what the archive action refuses to archive. `None` for a catalog that resolves
    /// no default (a name it does not have), which its loader already refuses.
    pub(crate) fn default_key(&self) -> Option<&str> {
        self.model(&self.settings.default_model)
            .map(|model| model.key.as_str())
    }

    /// The key of the row the catalog uses as its fallback, resolved the same way.
    pub(crate) fn fallback_key(&self) -> Option<&str> {
        self.model(self.fallback_model_key())
            .map(|model| model.key.as_str())
    }
}
