//! The table `pairs/context.toml` as data: the families of models, how a row is matched to one, and
//! the records of how far each family's memory is known to reach, with the rules the shipped file
//! is held to. Start at [`ReachTable::parse`].
//!
//! A file that does not parse, speaks another schema or breaks a rule is refused whole: a caller
//! that cannot read the table offers no extension at all, which is the safe answer (the owner's
//! rule: the upper end of a model's memory is per model, by evidence). The rules are the ones of
//! `docs/configuration.md`, section "The context table"; each variant of [`Rule`] is one of them.
//!
//! The text is the caller's (`product::pairs::reach` embeds the shipped file); this module opens
//! nothing. The rules that need something outside the file (a candidate id of `pairs/candidates.toml`,
//! a path of this repository for a measured record) are checked by the tests of the caller that
//! holds that something.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::backend_kind::BackendKind;
use crate::launch::lift::field_names;

/// The one version of this format this build reads.
pub(crate) const SCHEMA: u32 = 1;
/// The shortest and the longest trained length a family may state.
const TRAINED_RANGE: std::ops::RangeInclusive<u64> = 1_024..=4_294_967_295;
/// The longest label and the longest quote, in characters.
const MAX_LABEL: usize = 60;
const MAX_QUOTE: usize = 300;
/// A maximum a *maker* states within this many percent below a stop is that stop: the makers' "up to
/// 1,000,000" for the factor of four they give (4 x 262,144 = 1,048,576). A figure just *above* a
/// stop is refused by the table ([`Rule::RoundAbove`]): it would need the next power of two, a
/// factor no source states.
pub(crate) const ROUND_FIGURE_PERCENT: u64 = 5;
/// The profile fields of the rope scaling: the three an engine must declare to be offered an
/// extension.
pub(crate) const ROPE_FIELDS: [&str; 3] = ["rope.scaling", "rope.scale", "rope.original_context"];

/// What a record says about the length.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Method {
    /// The length the makers state is the model's own: nothing longer is described.
    Native,
    /// A longer memory through YaRN rope scaling, from the original length.
    Yarn,
}

/// Who vouches for a record.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Basis {
    /// The model's makers state it: the model card, the paper, the shipped configuration.
    Maker,
    /// The engine's makers document the recipe for this model.
    Engine,
    /// A run recorded in this repository.
    Measured,
}

/// One record of how far a family's memory is known to reach, and the source that says so.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Reach {
    pub(crate) method: Method,
    /// The longest memory the source supports, tokens.
    pub(crate) max_context: u64,
    /// `yarn` only: the length the correction starts from (`--yarn-orig-ctx`).
    #[serde(default)]
    pub(crate) original_context: Option<u64>,
    /// The engines the source covers, or for a maker record the engines that take the recipe's three
    /// parameters as they are (`rope.scaling`, `rope.scale`, `rope.original_context`): that is this
    /// product's inference from the engines having the words, where the source names no engine.
    pub(crate) engines: Vec<BackendKind>,
    pub(crate) basis: Basis,
    /// An `https://` address of the primary source; for a measured record a path of this
    /// repository.
    pub(crate) source: String,
    /// The sentence of the source that carries the claim.
    pub(crate) quote: String,
    /// `yarn` only: whether the source states the factor (`rope_type yarn, factor 4.0`). `false`
    /// where it says only "extendable up to" a length and the factor is derived here (the page then
    /// says so and does not credit the makers with it).
    #[serde(default = "scale_is_stated")]
    pub(crate) scale_stated: bool,
    /// The day the source was read, `YYYY-MM-DD`.
    pub(crate) checked: String,
    /// What the record does not say, for a reader of the file (a derived figure, a method the
    /// engines lack).
    #[serde(default)]
    pub(crate) note: Option<String>,
}

/// One family of models: the length its files state, how a row is matched to it, and its records.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Family {
    /// A catalog-key shaped name, unique in the file.
    pub(crate) id: String,
    /// The name the page shows.
    pub(crate) label: String,
    /// The length the makers train the model at: the start of every extension.
    pub(crate) trained_context: u64,
    /// The `<arch>.context_length` the model files of the family state when it is not the trained
    /// length (Qwen3: the files say 40,960, the makers train 32,768); the guard of the match.
    #[serde(default)]
    pub(crate) header_context: Option<u64>,
    /// `general.architecture` of the family's files; a guard of the match when the header states one.
    #[serde(default)]
    pub(crate) architecture: Option<String>,
    /// Hub repositories, `owner/name`: the base model, its quantisations, fine-tunes and packs.
    #[serde(default)]
    pub(crate) repos: Vec<String>,
    /// Names as a header writes them (`general.base_model.<n>.name`, `general.name`), whole.
    #[serde(default)]
    pub(crate) names: Vec<String>,
    /// Ids of `pairs/candidates.toml` that are this family: test glue.
    #[serde(default)]
    pub(crate) candidates: Vec<String>,
    /// What the file says about this family beyond its records.
    #[serde(default)]
    pub(crate) note: Option<String>,
    pub(crate) reach: Vec<Reach>,
}

/// The default of [`Reach::scale_stated`]: a source states its factor.
fn scale_is_stated() -> bool {
    true
}

impl Family {
    /// Whether the table holds a `yarn` record for the family, for any engine.
    pub(crate) fn extends(&self) -> bool {
        self.reach.iter().any(|reach| reach.method == Method::Yarn)
    }

    /// The `context_length` the family's model files state.
    pub(crate) fn header_length(&self) -> u64 {
        self.header_context.unwrap_or(self.trained_context)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReachFile {
    schema: u32,
    #[serde(default)]
    family: Vec<Family>,
}

/// The families of the table, in the order of the file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ReachTable {
    families: Vec<Family>,
}

/// Why a table is refused. Nothing is partly read.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ReachError {
    #[error("the context table does not parse: {source}")]
    Parse {
        #[source]
        source: toml::de::Error,
    },
    #[error("the context table is schema {found}; this build reads schema {SCHEMA}")]
    Schema { found: u32 },
    #[error("family `{family}`: {rule}")]
    Family { family: String, rule: Rule },
    #[error("{what} is in two families: `{first}` and `{second}`")]
    Twice {
        what: String,
        first: String,
        second: String,
    },
}

/// One rule of the table a family or a record breaks.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub(crate) enum Rule {
    #[error("the id is not a catalog key or is used twice")]
    Id,
    #[error("the label is empty or longer than {MAX_LABEL} characters")]
    Label,
    #[error("the trained length is outside 1024 to 4294967295")]
    TrainedRange,
    #[error("the header length is below the trained length or past 4294967295")]
    HeaderRange,
    #[error("it names no repository and no name")]
    NoKey,
    #[error("`{0}` is not a repository of the form owner/name")]
    Repo(String),
    #[error("a name is empty")]
    Name,
    #[error("it has no record")]
    NoRecord,
    #[error(
        "record {index}: a native record's maximum is the trained length and it states no original length"
    )]
    Native { index: usize },
    #[error(
        "record {index}: a yarn record's maximum is above the trained length, at most 4294967295, and its original length is the trained length"
    )]
    Yarn { index: usize },
    #[error(
        "record {index}: the maximum is within 5 % above a stop of the original length, which would need the next power of two as its factor: state the stop itself or a figure below it"
    )]
    RoundAbove { index: usize },
    #[error("record {index}: no engine, or a yarn engine that has no typed rope fields")]
    Engines { index: usize },
    #[error(
        "record {index}: the source is no https address (a measured record names a path of this repository)"
    )]
    Source { index: usize },
    #[error("record {index}: the quote is empty or longer than {MAX_QUOTE} characters")]
    Quote { index: usize },
    #[error("record {index}: the date is no YYYY-MM-DD")]
    Checked { index: usize },
}

impl ReachTable {
    /// The families of `text`, held to the rules of the table.
    ///
    /// # Errors
    ///
    /// [`ReachError`]: the text does not parse, another schema, or a rule broken (the first).
    pub(crate) fn parse(text: &str) -> Result<Self, ReachError> {
        let file: ReachFile =
            toml::from_str(text).map_err(|source| ReachError::Parse { source })?;
        if file.schema != SCHEMA {
            return Err(ReachError::Schema { found: file.schema });
        }
        let table = Self {
            families: file.family,
        };
        table.check()?;
        Ok(table)
    }

    /// The families, in the file's order.
    pub(crate) fn families(&self) -> &[Family] {
        &self.families
    }

    fn check(&self) -> Result<(), ReachError> {
        let mut ids: Vec<&str> = Vec::new();
        for family in &self.families {
            let rule = family_rule(family, &ids);
            ids.push(&family.id);
            if let Some(rule) = rule {
                return Err(ReachError::Family {
                    family: family.id.clone(),
                    rule,
                });
            }
        }
        self.unique("a repository", |family| &family.repos)?;
        self.unique("a name", |family| &family.names)
    }

    /// No value of the lists `of` picks (compared without case) is in two families.
    fn unique<'a>(
        &'a self,
        what: &str,
        of: impl Fn(&'a Family) -> &'a [String],
    ) -> Result<(), ReachError> {
        let mut seen: BTreeMap<String, &str> = BTreeMap::new();
        let values = self
            .families
            .iter()
            .flat_map(|family| of(family).iter().map(move |value| (value, family)));
        for (value, family) in values {
            let Some(first) = seen.insert(value.to_ascii_lowercase(), &family.id) else {
                continue;
            };
            if first != family.id {
                return Err(ReachError::Twice {
                    what: format!("{what} `{value}`"),
                    first: first.to_owned(),
                    second: family.id.clone(),
                });
            }
        }
        Ok(())
    }
}

/// The first rule `family` breaks, `taken` being the ids before it.
fn family_rule(family: &Family, taken: &[&str]) -> Option<Rule> {
    if !is_key(&family.id) || taken.contains(&family.id.as_str()) {
        return Some(Rule::Id);
    }
    let label = family.label.chars().count();
    if family.label.trim().is_empty() || label > MAX_LABEL {
        return Some(Rule::Label);
    }
    if !TRAINED_RANGE.contains(&family.trained_context) {
        return Some(Rule::TrainedRange);
    }
    if family
        .header_context
        .is_some_and(|header| header < family.trained_context || header > *TRAINED_RANGE.end())
    {
        return Some(Rule::HeaderRange);
    }
    if family.repos.is_empty() && family.names.is_empty() {
        return Some(Rule::NoKey);
    }
    if let Some(repo) = family.repos.iter().find(|repo| !is_repo(repo)) {
        return Some(Rule::Repo(repo.clone()));
    }
    if family.names.iter().any(|name| name.trim().is_empty()) {
        return Some(Rule::Name);
    }
    if family.reach.is_empty() {
        return Some(Rule::NoRecord);
    }
    family
        .reach
        .iter()
        .enumerate()
        .find_map(|(index, reach)| reach_rule(family, reach, index))
}

/// The first rule record `index` of `family` breaks.
fn reach_rule(family: &Family, reach: &Reach, index: usize) -> Option<Rule> {
    let sound = match reach.method {
        Method::Native => {
            reach.max_context == family.trained_context && reach.original_context.is_none()
        }
        Method::Yarn => {
            reach.max_context > family.trained_context
                && reach.max_context <= *TRAINED_RANGE.end()
                && reach.original_context == Some(family.trained_context)
        }
    };
    if !sound {
        return Some(match reach.method {
            Method::Native => Rule::Native { index },
            Method::Yarn => Rule::Yarn { index },
        });
    }
    if reach.method == Method::Yarn && just_above_a_stop(family.trained_context, reach.max_context)
    {
        return Some(Rule::RoundAbove { index });
    }
    let typed = |kind: &BackendKind| {
        let declared = field_names(kind.spec());
        ROPE_FIELDS.iter().all(|field| declared.contains(field))
    };
    let engines = !reach.engines.is_empty()
        && (reach.method == Method::Native || reach.engines.iter().all(typed));
    if !engines {
        return Some(Rule::Engines { index });
    }
    let source = match reach.basis {
        Basis::Measured => is_repository_path(&reach.source),
        Basis::Maker | Basis::Engine => is_https(&reach.source),
    };
    if !source {
        return Some(Rule::Source { index });
    }
    let quote = reach.quote.chars().count();
    if reach.quote.trim().is_empty() || quote > MAX_QUOTE {
        return Some(Rule::Quote { index });
    }
    (!is_date(&reach.checked)).then_some(Rule::Checked { index })
}

/// Whether `max` is a figure just *above* one of the stops twice, four times, eight times... the
/// `original` length ([`ROUND_FIGURE_PERCENT`] or less above it, and above it).
fn just_above_a_stop(original: u64, max: u64) -> bool {
    let mut stop = original;
    while let Some(next) = stop.checked_mul(2) {
        stop = next;
        if max > stop && max.saturating_mul(100) <= stop.saturating_mul(100 + ROUND_FIGURE_PERCENT)
        {
            return true;
        }
        if stop >= max {
            break;
        }
    }
    false
}

/// A catalog key: lower-case letters, digits, `.`, `-` and `_`, starting with a letter or digit.
fn is_key(text: &str) -> bool {
    let mut chars = text.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric())
        && text.len() <= 64
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '-' | '_'))
}

/// A hub repository, `owner/name`, two non-empty parts of hub characters.
fn is_repo(text: &str) -> bool {
    let Some((owner, name)) = text.split_once('/') else {
        return false;
    };
    let part = |part: &str| {
        !part.is_empty()
            && !part.starts_with('.')
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    };
    part(owner) && part(name)
}

fn is_https(text: &str) -> bool {
    text.strip_prefix("https://")
        .is_some_and(|rest| rest.contains('.') && !rest.contains(char::is_whitespace))
}

/// A relative path inside this repository, without a way out of it.
fn is_repository_path(text: &str) -> bool {
    !text.is_empty()
        && !text.contains("://")
        && !text.starts_with(['/', '\\'])
        && !text.split(['/', '\\']).any(|part| part == "..")
        && !text.contains(char::is_whitespace)
}

/// `YYYY-MM-DD`, with a month and a day that exist (every month up to 31 days: a date is read, not
/// computed).
fn is_date(text: &str) -> bool {
    let parts: Vec<&str> = text.split('-').collect();
    let [year, month, day] = parts.as_slice() else {
        return false;
    };
    let number = |part: &str, width: usize| {
        (part.len() == width && part.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| part.parse::<u32>().ok())
            .flatten()
    };
    matches!(
        (number(year, 4), number(month, 2), number(day, 2)),
        (Some(_), Some(1..=12), Some(1..=31))
    )
}
