//! The argument tables a model's runtime modes (`ib mode`) use, named by the catalog's
//! `runtime_mode_profile`. A model has runtime modes only with a profile and on a backend that
//! restarts to change mode (`restart_modes`); `runtime_modes` holds the tables.
//!
//! A profile is a name and the rows of its table. Three names are built in — `qwen`, `qwen38` and
//! `qwen40b` — and their rows are Rust consts of `runtime_modes` (R-T096-2). A catalog, and a [user
//! catalog](super::user_catalog) too, may declare a profile as **data** (R-T096-1), in a table of
//! its own beside the rows:
//!
//! ```toml
//! [runtime_mode_profiles.card]
//! [[runtime_mode_profiles.card.modes]]
//! name = "coding"
//! reasoning = "on"
//! temperature = "0.6"
//! top_p = "0.95"
//! presence_penalty = "0.0"
//! history = "keep"
//! ```
//!
//! One `[[runtime_mode_profiles.<name>.modes]]` entry is one mode and carries exactly the fields of
//! a `ModeProfile` row of `runtime_modes`, with the words the built-in rows use: `name` and `label`
//! are names of a table (`label` defaults to `name`), `reasoning` is `on` or `off`, `effort` is
//! `low`, `medium` or `xhigh` and is optional, `history` is `keep`, `drop` or `request`, and
//! `temperature`, `top_p` and `presence_penalty` are the text the server receives (`0.80` stays
//! `0.80`, as in the built-in tables). A `label` is the name the launch reports, which the running
//! launch is known by and a role's mode is compared with, so it is the row's own name or another
//! row of the profile that launches exactly the same: an alias, as `instruct` of the built-in
//! `qwen38` table is an alias of `fast`.
//!
//! The load validates every word and every value with a typed `ConfigError` that names the profile
//! and the mode it is about, because the launch trusts what it read: `runtime_modes` builds a
//! mode's arguments out of these rows. A row's `runtime_mode_profile` resolves against the
//! built-ins plus the catalog's profiles; a name that is none of them is refused naming the names
//! that are, and a profile of a built-in name, in any case, is refused (R-T096-2).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::Deserialize;
use toml::Value;

use super::{Config, ConfigError};
use crate::ident::{self, IdentKind, MAX_KEY_BYTES};

/// The names of a mode table, in the order the built-in tables list them. A declared row's `name`
/// and `label` are one of these words; `manual` is not a name of a table — it takes parameters and
/// rides no row. `runtime_modes::ModeName` is the enum these words name, and a test of that module
/// pins the two lists against each other.
pub(crate) const DATA_MODE_WORDS: [&str; 5] = ["fast", "coding", "thinking", "deep", "instruct"];

/// The words of a row's `reasoning`, with what each names.
const REASONING_WORDS: [(&str, ModeReasoning); 2] =
    [("on", ModeReasoning::On), ("off", ModeReasoning::Off)];

/// The words of a row's `history`, with what each names: the row keeps the thinking of earlier
/// turns, drops it, or leaves the choice to the request.
const HISTORY_WORDS: [(&str, ModeHistory); 3] = [
    ("keep", ModeHistory::Keep),
    ("drop", ModeHistory::Drop),
    ("request", ModeHistory::Request),
];

/// The words of a row's `effort`: the reasoning effort the built-in tables write into the chat
/// template's kwargs.
const EFFORT_WORDS: [&str; 3] = ["low", "medium", "xhigh"];

/// Why a row's `label` is refused, in the text of the refusal.
const LABEL_NAMES_NO_ROW: &str = "names no mode of the profile: a label is the row's own name, or \
                                  the name of another row of the profile that launches the same";
const LABEL_NAMES_OTHER_LAUNCH: &str = "names a row of the profile that launches something else: a \
                                        label is the row's own name, or the name of another row \
                                        with the same reasoning, effort, sampler values and history";

/// What a word of a row must be, in the text of the refusal.
const MODE_EXPECTED: &str = "no mode of a table: the names are fast, coding, thinking, deep or \
                             instruct";
const REASONING_EXPECTED: &str = "not `on` or `off`";
const HISTORY_EXPECTED: &str = "not `keep`, `drop` or `request`";
const EFFORT_EXPECTED: &str = "not `low`, `medium` or `xhigh`";
const DECIMAL_EXPECTED: &str = "not a number written as text, such as `0.80`: a sampler value is \
                                the text the server receives";

/// A built-in profile: a name this build holds the table of. The word the catalog writes for it
/// deserializes to the variant, which is what `models::RuntimeModeProfile` publishes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum BuiltInProfile {
    Qwen,
    Qwen38,
    Qwen40b,
}

impl BuiltInProfile {
    /// Every built-in profile, in the order the names of `sampling.preset` list them. A new variant
    /// goes here and into [`Self::as_str`].
    pub(crate) const ALL: [Self; 3] = [Self::Qwen, Self::Qwen38, Self::Qwen40b];

    /// The word the catalog writes for the profile, also the first part of a sampling preset name
    /// (`qwen38-deep`) and the word the model row publishes.
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Qwen => "qwen",
            Self::Qwen38 => "qwen38",
            Self::Qwen40b => "qwen40b",
        }
    }

    /// The built-in profile the word `word` names, if it names one.
    pub(crate) fn from_word(word: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|profile| profile.as_str() == word)
    }

    /// Whether `word` is a built-in name in some case (`Qwen38`, `QWEN`): not a name of a built-in
    /// table, but a near collision with one that a catalog does not get to take.
    fn is_spelling_of_any(word: &str) -> bool {
        Self::ALL
            .iter()
            .any(|profile| profile.as_str().eq_ignore_ascii_case(word))
    }
}

/// The built-in names as a refusal lists them: `` `qwen`, `qwen38` and `qwen40b` ``, from the one
/// list ([`BuiltInProfile::ALL`]) a new built-in joins.
pub(super) fn built_in_names() -> String {
    let quoted: Vec<String> = BuiltInProfile::ALL
        .iter()
        .map(|profile| format!("`{}`", profile.as_str()))
        .collect();
    match quoted.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => quoted.concat(),
    }
}

/// The profile of a model row: a built-in table, or one the catalog declared as data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RuntimeModeProfile {
    /// A table of this build.
    BuiltIn(BuiltInProfile),
    /// A profile of the catalog, shared with every row that names it.
    Declared(Arc<DeclaredProfile>),
    /// The word of the row, not yet resolved: what `build_models` stores, for
    /// [`Config::resolve_runtime_mode_profiles`] to replace with a profile of the catalog it ends
    /// up in — the layering is what makes a name of one file usable by a row of the other. A
    /// loaded `Config` never holds a row in this state: `validate_config` resolves every row or
    /// refuses the catalog, and ends on a `debug_assert!` that says so. The variant is the price
    /// of resolving after the layers merge, and `rows` answers no mode for it, so a row that
    /// slipped through would launch nothing rather than a guess.
    Unresolved(String),
}

impl RuntimeModeProfile {
    /// The name the catalog wrote for the profile: the word of a built-in, the table's key of a
    /// declared one, and the word of a row whose name is not resolved yet. It is the word the model
    /// row publishes, and the first part of its sampling preset names.
    pub(crate) fn word(&self) -> &str {
        match self {
            Self::BuiltIn(profile) => profile.as_str(),
            Self::Declared(profile) => &profile.name,
            Self::Unresolved(word) => word,
        }
    }
}

/// A profile the catalog declared: its name and the rows of its table, all validated at the load.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DeclaredProfile {
    pub name: String,
    pub modes: Vec<ModeRow>,
}

/// One mode of a declared profile, as the load typed it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ModeRow {
    /// The name a request uses.
    pub name: String,
    /// The name the launch reports: the row's own, unless it says otherwise.
    pub label: String,
    pub reasoning: ModeReasoning,
    pub effort: Option<String>,
    // The sampler values are the text the server receives: `0.80`, not `0.8`.
    pub temperature: String,
    pub top_p: String,
    pub presence_penalty: String,
    pub history: ModeHistory,
}

/// What a row says about reasoning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ModeReasoning {
    On,
    Off,
}

/// What a row says about the thinking history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ModeHistory {
    /// The row keeps the thinking of the earlier turns.
    Keep,
    /// The row drops it.
    Drop,
    /// The request decides, and keeps it when it says nothing.
    Request,
}

/// The table `[runtime_mode_profiles.<name>]`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawProfile {
    modes: Vec<RawModeRow>,
}

/// One `[[runtime_mode_profiles.<name>.modes]]` entry. The values are read as the file wrote them
/// and validated after, so that every refusal names the profile and the mode it is about.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawModeRow {
    name: String,
    label: Option<String>,
    reasoning: String,
    effort: Option<String>,
    temperature: Value,
    top_p: Value,
    presence_penalty: Value,
    history: String,
}

/// The catalog's declared profiles, by name.
pub(crate) fn build_mode_profiles(
    raw: BTreeMap<String, RawProfile>,
) -> Result<BTreeMap<String, Arc<DeclaredProfile>>, ConfigError> {
    raw.into_iter()
        .map(|(name, table)| {
            DeclaredProfile::built(&name, table).map(|profile| (name, Arc::new(profile)))
        })
        .collect()
}

impl DeclaredProfile {
    /// The profile of the table `raw`, with its name checked: a name follows the rules of every
    /// catalog name, and takes nothing of the built-in set (R-T096-2) in any case, because a
    /// built-in name is the word of a table this build holds, an override of it would be silent
    /// and `Qwen38` next to `qwen38` is a collision waiting to be misread.
    fn built(name: &str, raw: RawProfile) -> Result<Self, ConfigError> {
        ident::validate(
            IdentKind::Key("runtime mode profile name"),
            name,
            MAX_KEY_BYTES,
        )
        .map_err(|source| ConfigError::ModeProfileName {
            profile: name.to_owned(),
            source,
        })?;
        if BuiltInProfile::is_spelling_of_any(name) {
            return Err(ConfigError::ModeProfileBuiltInName {
                profile: name.to_owned(),
            });
        }
        if raw.modes.is_empty() {
            return Err(ConfigError::ModeProfileNoModes {
                profile: name.to_owned(),
            });
        }
        let modes = raw
            .modes
            .into_iter()
            .map(|row| ModeRow::built(name, row))
            .collect::<Result<Vec<_>, _>>()?;
        let mut seen = BTreeSet::new();
        for row in &modes {
            if !seen.insert(row.name.as_str()) {
                return Err(ConfigError::ModeProfileDuplicateMode {
                    profile: name.to_owned(),
                    mode: row.name.clone(),
                });
            }
        }
        for row in &modes {
            row.check_label(name, &modes)?;
        }
        Ok(Self {
            name: name.to_owned(),
            modes,
        })
    }
}

impl ModeRow {
    /// Whether this row launches what `other` does: the same reasoning, effort, sampler values
    /// and history, whatever the two are called. The sampler values are compared as the text the
    /// server receives, because that is what makes two launches the same.
    fn launches_like(&self, other: &Self) -> bool {
        self.reasoning == other.reasoning
            && self.effort == other.effort
            && self.temperature == other.temperature
            && self.top_p == other.top_p
            && self.presence_penalty == other.presence_penalty
            && self.history == other.history
    }

    /// The row's `label` is the name the launch reports, and the running launch is known by it: a
    /// role that asks the mode the label names is answered by that launch without a restart. So
    /// the label is the row's own name, or the name of a row of the same profile that launches
    /// exactly what this one does — a second spelling, never a second mode.
    fn check_label(&self, profile: &str, rows: &[Self]) -> Result<(), ConfigError> {
        if self.label == self.name {
            return Ok(());
        }
        let reason = match rows.iter().find(|other| other.name == self.label) {
            None => LABEL_NAMES_NO_ROW,
            Some(other) if !self.launches_like(other) => LABEL_NAMES_OTHER_LAUNCH,
            Some(_) => return Ok(()),
        };
        Err(ConfigError::ModeProfileLabel {
            profile: profile.to_owned(),
            mode: self.name.clone(),
            label: self.label.clone(),
            reason,
        })
    }

    /// The row `raw` of the profile `profile`, every field typed and refused by its name.
    fn built(profile: &str, raw: RawModeRow) -> Result<Self, ConfigError> {
        let mode = raw.name.clone();
        let at = At {
            profile,
            mode: &mode,
        };
        at.name_is(&DATA_MODE_WORDS, MODE_EXPECTED)?;
        let label = match raw.label.as_deref() {
            Some(label) => {
                at.word_of("label", label, &DATA_MODE_WORDS, MODE_EXPECTED)?;
                label.to_owned()
            }
            None => mode.clone(),
        };
        let reasoning = at.choice(
            "reasoning",
            &raw.reasoning,
            &REASONING_WORDS,
            REASONING_EXPECTED,
        )?;
        let history = at.choice("history", &raw.history, &HISTORY_WORDS, HISTORY_EXPECTED)?;
        let effort = raw
            .effort
            .as_deref()
            .map(|effort| -> Result<String, ConfigError> {
                at.word_of("effort", effort, &EFFORT_WORDS, EFFORT_EXPECTED)?;
                Ok(effort.to_owned())
            })
            .transpose()?;
        Ok(Self {
            name: raw.name,
            label,
            reasoning,
            effort,
            temperature: at.decimal("temperature", &raw.temperature)?,
            top_p: at.decimal("top_p", &raw.top_p)?,
            presence_penalty: at.decimal("presence_penalty", &raw.presence_penalty)?,
            history,
        })
    }
}

/// One row of one profile: what the words of its refusals name, so that a person reading the error
/// knows which table and which mode of it the file has to fix.
struct At<'a> {
    profile: &'a str,
    mode: &'a str,
}

impl At<'_> {
    /// The refusal of one field of this row: the key, the value the file wrote and what the field
    /// takes, in one sentence. The variant carries three words, as small as the catalog's other
    /// refusals.
    fn refusal(&self, key: &str, value: &str, expected: &'static str) -> ConfigError {
        ConfigError::ModeProfileValue {
            profile: self.profile.to_owned(),
            mode: self.mode.to_owned(),
            problem: format!("`{key}` `{value}` is {expected}"),
        }
    }

    /// The row's own `name` field: refused when it names no mode of a table.
    fn name_is(&self, words: &[&str], expected: &'static str) -> Result<(), ConfigError> {
        self.word_of("name", self.mode, words, expected)
    }

    /// A word field, refused naming this row's profile and mode.
    fn word_of(
        &self,
        key: &'static str,
        value: &str,
        words: &[&str],
        expected: &'static str,
    ) -> Result<(), ConfigError> {
        if words.contains(&value) {
            return Ok(());
        }
        Err(self.refusal(key, value, expected))
    }

    /// A field whose word names one of `words`: what it names, or the refusal.
    fn choice<T: Copy>(
        &self,
        key: &'static str,
        value: &str,
        words: &[(&str, T)],
        expected: &'static str,
    ) -> Result<T, ConfigError> {
        match words.iter().find(|(word, _)| *word == value) {
            Some((_, chosen)) => Ok(*chosen),
            None => Err(self.refusal(key, value, expected)),
        }
    }

    /// A sampler value: the text the server is handed. A string that reads as a finite number
    /// keeps its spelling (`0.80` stays `0.80`); a whole number is its digits; a TOML float is
    /// refused, because the parsed value no longer remembers how the file wrote it.
    fn decimal(&self, key: &'static str, value: &Value) -> Result<String, ConfigError> {
        let text = match value {
            Value::String(text) if text.parse::<f64>().is_ok_and(f64::is_finite) => {
                Some(text.to_owned())
            }
            Value::Integer(number) => Some(number.to_string()),
            _ => None,
        };
        text.ok_or_else(|| self.refusal(key, &value.to_string(), DECIMAL_EXPECTED))
    }
}

impl Config {
    /// Every name a row's `runtime_mode_profile` may use: the built-ins, in the order their tables
    /// are listed, then the profiles this catalog declares, in name order. What the refusal of an
    /// unknown name lists.
    pub(crate) fn mode_profile_names(&self) -> Vec<String> {
        BuiltInProfile::ALL
            .iter()
            .map(|profile| profile.as_str().to_owned())
            .chain(self.runtime_mode_profiles.keys().cloned())
            .collect()
    }

    /// Whether every row's profile is resolved: the state a validated catalog is in, which
    /// `validate_config` checks when it ends (see [`RuntimeModeProfile::Unresolved`]).
    pub(super) fn runtime_mode_profiles_resolved(&self) -> bool {
        self.models.iter().all(|model| {
            !matches!(
                model.runtime_mode_profile,
                Some(RuntimeModeProfile::Unresolved(_))
            )
        })
    }

    /// Resolves every row's profile name against the built-ins and the profiles this catalog
    /// declares, and refuses a name neither answers, listing the names (R-T096-2). A row of a
    /// [user catalog](super::user_catalog) is resolved against the catalog it ends up in, which is
    /// what makes a profile of one file usable by a row of the other.
    pub(crate) fn resolve_runtime_mode_profiles(&mut self) -> Result<(), ConfigError> {
        let names = self.mode_profile_names().join(", ");
        for model in &mut self.models {
            let word = match &model.runtime_mode_profile {
                Some(RuntimeModeProfile::Unresolved(word)) => word.clone(),
                _ => continue,
            };
            let resolved = BuiltInProfile::from_word(&word)
                .map(RuntimeModeProfile::BuiltIn)
                .or_else(|| {
                    self.runtime_mode_profiles
                        .get(&word)
                        .map(|profile| RuntimeModeProfile::Declared(Arc::clone(profile)))
                })
                .ok_or_else(|| ConfigError::UnknownModeProfile {
                    model: model.key.clone(),
                    profile: word.clone(),
                    available: names.clone(),
                })?;
            model.runtime_mode_profile = Some(resolved);
        }
        Ok(())
    }
}
