//! Runtime modes: the reasoning and sampling arguments a model is relaunched with when `ib mode`
//! (the control API's mode route) changes how it works.
//!
//! A mode is a name (`ModeName`: `fast`, `coding`, `thinking`, `deep`, `instruct`, or `manual`) and
//! a `ModeLaunch`: a label and the arguments for reasoning on or off, the chat template kwargs, the
//! sampler values and the reasoning budget. The presets are data: one table of `ModeProfile` rows
//! per profile, chosen by the catalog's `runtime_mode_profile`. Three tables are Rust consts
//! (`QWEN`, `QWEN38`, `QWEN40B`); a catalog may declare a profile of its own as data
//! (`runtime_mode_profiles`), validated at the load (T-096). A launch reads a row of either source
//! through `Mode`, which borrows a `ModeProfile` row of a const or a `config::ModeRow` of the
//! catalog; `rows` is the one door that turns a profile — built-in or the catalog's — into `Mode`s.
//! `manual` takes explicit `params`, checked against `MANUAL_PARAMS`, and refuses any other key.
//!
//! `mode_launch_for_request` is the entry from a parsed `protocol::requests::ModeRequest`: a preset mode may
//! carry `preserve_thinking` but no `params`. `supports_runtime_modes` says whether a model has
//! modes at all: a profile and a backend that applies a mode by restarting (`restart_modes`).
//! `split_mode_conflicting_args` removes from the catalog's and the preset's arguments the options
//! a mode sets, so that the mode wins.

#[cfg(test)]
use crate::backend_kind::BackendKind;
use crate::config::{
    BuiltInProfile, ModeHistory, ModeReasoning, ModeRow, ModelConfig, RuntimeModeProfile,
};
use crate::launch::argv::{
    ParamKind, ParamTypeError, Split, has_option, push_param, split_options,
};
use crate::protocol::models;
use crate::protocol::requests::{MANUAL_MODE, ModeRequest};
use overlay::ModeOverlay;
use serde_json::{Map, Value};
use std::fmt;
use std::str::FromStr;

pub(crate) mod overlay;

pub(crate) const PRESET_MODE_LABELS: [&str; 4] = ["fast", "coding", "thinking", "deep"];

/// Why a runtime-mode request could not become a launch.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ModeError {
    #[error("unknown mode `{mode}`; expected fast, coding, thinking, deep, instruct, or manual")]
    UnknownMode { mode: String },
    /// A name of a mode that the model's profile has no row for: a profile the catalog declared
    /// as data holds the rows it states, so the refusal lists those and not the names of the
    /// built-in tables (`available` is their names, in the order of the rows).
    #[error("mode `{mode}` is no mode of this model's profile; its modes are {available}")]
    NotInProfile { mode: String, available: String },
    #[error("model `{model}` has no supported runtime_mode_profile")]
    NoProfile { model: String },
    #[error("unsupported manual mode parameter `{key}`")]
    UnsupportedParam { key: String },
    /// A parameter has the wrong JSON type; manual mode is the context this error names.
    #[error("manual mode {0}")]
    ParamType(#[from] ParamTypeError),
    #[error("manual mode `reasoning` must be \"on\" or \"off\"")]
    ReasoningValue,
    #[error("manual mode `preserve_thinking` must be boolean")]
    PreserveNotBoolean,
    #[error("manual mode `reasoning_effort` must be a string")]
    EffortNotString,
    #[error("manual mode `reasoning_effort` must be low, medium, or xhigh")]
    EffortValue,
    #[error("manual mode needs at least one supported parameter")]
    NoParams,
}

/// The name a mode request carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ModeName {
    Fast,
    Coding,
    Thinking,
    Deep,
    Instruct,
    /// Parameters instead of a preset.
    Manual,
}

impl ModeName {
    /// Every name, in the order the error message lists them. A new variant goes here and into
    /// [`Self::as_str`].
    const ALL: [Self; 6] = [
        Self::Fast,
        Self::Coding,
        Self::Thinking,
        Self::Deep,
        Self::Instruct,
        Self::Manual,
    ];

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Fast => "fast",
            Self::Coding => "coding",
            Self::Thinking => "thinking",
            Self::Deep => "deep",
            Self::Instruct => "instruct",
            Self::Manual => MANUAL_MODE,
        }
    }
}

impl fmt::Display for ModeName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl FromStr for ModeName {
    type Err = ModeError;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|mode| mode.as_str() == name)
            .ok_or_else(|| ModeError::UnknownMode {
                mode: name.to_owned(),
            })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ModeLaunch {
    pub label: String,
    pub args: Vec<String>,
    pub preserve_thinking: Option<bool>,
}

const DEFAULT_REASONING_BUDGET: &str = "4096";
const DEFAULT_REASONING_BUDGET_MESSAGE: &str = "Considering the limited time by the user, I have to give the solution based on the thinking directly now.";

/// The launch a mode request asks for. The shape of the body was checked when it was parsed; the
/// mode name and the manual parameters are checked here, against the tables.
pub(crate) fn mode_launch_for_request(request: &ModeRequest) -> Result<ModeLaunch, ModeError> {
    match request {
        ModeRequest::Manual { params } => manual_mode_launch(params),
        ModeRequest::Preset {
            mode,
            preserve_thinking,
        } => {
            let mut launch = preset_mode_launch(mode)?;
            launch.preserve_thinking = *preserve_thinking;
            Ok(launch)
        }
    }
}

/// Whether a profile row fixes the thinking-history policy or leaves it to the request. The
/// row's argument form follows from this alone.
#[derive(Clone, Copy, PartialEq, Eq)]
enum History {
    /// The row keeps the thinking history. The template kwargs carry the policy and the
    /// arguments close with a reasoning budget.
    Keep,
    /// The row drops the thinking history. Same form as [`Self::Keep`].
    Drop,
    /// The request decides (keeping when it says nothing): a history flag follows
    /// `--reasoning`, the template kwargs also carry the reasoning `effort`, and there is no
    /// budget.
    FromRequest,
}

impl History {
    /// Whether the history is kept: the row's own policy, else the request's, and kept when the
    /// request says nothing.
    fn kept(self, request: Option<bool>) -> bool {
        match self {
            Self::Keep => true,
            Self::Drop => false,
            Self::FromRequest => request.unwrap_or(true),
        }
    }
}

/// The `--reasoning` value of a row. A reasoning row gets the default budget and its message;
/// a non-reasoning row gets a budget of `0`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reasoning {
    On,
    Off,
}

impl Reasoning {
    fn as_str(self) -> &'static str {
        match self {
            Self::On => "on",
            Self::Off => "off",
        }
    }

    /// The `--reasoning-budget` arguments that close a row with a fixed history.
    fn budget_args(self) -> Vec<String> {
        match self {
            Self::On => vec![
                "--reasoning-budget".to_string(),
                DEFAULT_REASONING_BUDGET.to_string(),
                "--reasoning-budget-message".to_string(),
                DEFAULT_REASONING_BUDGET_MESSAGE.to_string(),
            ],
            Self::Off => vec!["--reasoning-budget".to_string(), "0".to_string()],
        }
    }
}

/// One mode a runtime-mode profile accepts. A built-in row is `'static` text.
#[derive(Clone, Copy)]
pub(crate) struct ModeProfile {
    /// The spelling a request uses.
    name: ModeName,
    /// The label the launch reports: a second spelling of a mode reports the first.
    label: ModeName,
    reasoning: Reasoning,
    effort: Option<&'static str>,
    // The sampler values are the text the server receives: `0.80`, not `0.8`.
    temperature: &'static str,
    top_p: &'static str,
    presence_penalty: &'static str,
    history: History,
}

/// One mode of a profile, of either source: a row of a built-in table, or a row the catalog
/// declared as data. A launch reads its mode through this, so the two sources build arguments the
/// same way (T-096). The catalog's words are the load's to validate; a row of a word this build
/// has no name for is read as its own `name`, which is what the built-in row of one spelling of a
/// mode does, and the mode is then refused as one no table has.
#[derive(Clone, Copy)]
pub(crate) enum Mode<'a> {
    BuiltIn(&'a ModeProfile),
    Declared(&'a ModeRow),
}

impl<'a> Mode<'a> {
    /// The row of a built-in table.
    const fn built_in(row: &'a ModeProfile) -> Self {
        Self::BuiltIn(row)
    }

    /// The row a catalog declared.
    const fn declared(row: &'a ModeRow) -> Self {
        Self::Declared(row)
    }

    /// The spelling a request uses, when the row names one: a declared row of a word this build
    /// has no mode for — `manual`, above all, which rides no table — is no mode of it.
    fn name(self) -> Option<ModeName> {
        match self {
            Self::BuiltIn(row) => Some(row.name),
            Self::Declared(row) => named(&row.name).filter(|name| *name != ModeName::Manual),
        }
    }

    /// The label the launch reports for the mode `name`: a built-in row states its own, and a
    /// declared row reports its `label`, which is the row's name when the file leaves it out.
    fn label(self, name: ModeName) -> ModeName {
        match self {
            Self::BuiltIn(row) => row.label,
            Self::Declared(row) => named(&row.label).unwrap_or(name),
        }
    }

    fn reasoning(self) -> Reasoning {
        match self {
            Self::BuiltIn(row) => row.reasoning,
            Self::Declared(row) => match row.reasoning {
                ModeReasoning::On => Reasoning::On,
                ModeReasoning::Off => Reasoning::Off,
            },
        }
    }

    fn history(self) -> History {
        match self {
            Self::BuiltIn(row) => row.history,
            Self::Declared(row) => match row.history {
                ModeHistory::Keep => History::Keep,
                ModeHistory::Drop => History::Drop,
                ModeHistory::Request => History::FromRequest,
            },
        }
    }

    fn effort(self) -> Option<&'a str> {
        match self {
            Self::BuiltIn(row) => row.effort,
            Self::Declared(row) => row.effort.as_deref(),
        }
    }

    fn temperature(self) -> &'a str {
        match self {
            Self::BuiltIn(row) => row.temperature,
            Self::Declared(row) => &row.temperature,
        }
    }

    fn top_p(self) -> &'a str {
        match self {
            Self::BuiltIn(row) => row.top_p,
            Self::Declared(row) => &row.top_p,
        }
    }

    fn presence_penalty(self) -> &'a str {
        match self {
            Self::BuiltIn(row) => row.presence_penalty,
            Self::Declared(row) => &row.presence_penalty,
        }
    }
}

/// The mode a catalog row names, when its word is one: the load admits only the names of a table,
/// so `None` here is a catalog of another build's words, and the mode is refused as one no table
/// has rather than guessed at.
fn named(word: &str) -> Option<ModeName> {
    word.parse::<ModeName>().ok()
}

/// A row that keeps the thinking history.
const fn kept(
    name: ModeName,
    reasoning: Reasoning,
    temperature: &'static str,
    top_p: &'static str,
    presence_penalty: &'static str,
) -> ModeProfile {
    ModeProfile {
        name,
        label: name,
        reasoning,
        effort: None,
        temperature,
        top_p,
        presence_penalty,
        history: History::Keep,
    }
}

/// A row that drops the thinking history.
const fn dropped(
    name: ModeName,
    reasoning: Reasoning,
    temperature: &'static str,
    top_p: &'static str,
    presence_penalty: &'static str,
) -> ModeProfile {
    ModeProfile {
        history: History::Drop,
        ..kept(name, reasoning, temperature, top_p, presence_penalty)
    }
}

/// A row whose history policy comes with the request and whose mode is set by reasoning effort.
const fn by_effort(
    name: ModeName,
    reasoning: Reasoning,
    effort: Option<&'static str>,
    temperature: &'static str,
    top_p: &'static str,
) -> ModeProfile {
    ModeProfile {
        name,
        label: name,
        reasoning,
        effort,
        temperature,
        top_p,
        presence_penalty: "0.0",
        history: History::FromRequest,
    }
}

const QWEN: &[ModeProfile] = &[
    kept(ModeName::Coding, Reasoning::On, "0.6", "0.95", "0.0"),
    kept(ModeName::Thinking, Reasoning::On, "1.0", "0.95", "1.5"),
    kept(ModeName::Deep, Reasoning::On, "1.0", "0.95", "1.5"),
    kept(ModeName::Instruct, Reasoning::Off, "0.7", "0.80", "1.5"),
    kept(ModeName::Fast, Reasoning::Off, "0.7", "0.80", "1.5"),
];

/// The 40B dense variant: no thinking history, and thinking takes no presence penalty.
const QWEN40B: &[ModeProfile] = &[
    dropped(ModeName::Coding, Reasoning::On, "0.6", "0.95", "0.0"),
    dropped(ModeName::Thinking, Reasoning::On, "1.0", "0.95", "0.0"),
    dropped(ModeName::Deep, Reasoning::On, "1.0", "0.95", "0.0"),
    dropped(ModeName::Instruct, Reasoning::Off, "0.7", "0.80", "1.5"),
    dropped(ModeName::Fast, Reasoning::Off, "0.7", "0.80", "1.5"),
];

const QWEN38_FAST: ModeProfile = by_effort(ModeName::Fast, Reasoning::Off, None, "0.7", "0.80");

const QWEN38: &[ModeProfile] = &[
    QWEN38_FAST,
    ModeProfile {
        name: ModeName::Instruct,
        ..QWEN38_FAST
    },
    by_effort(ModeName::Coding, Reasoning::On, Some("low"), "0.6", "0.95"),
    by_effort(
        ModeName::Thinking,
        Reasoning::On,
        Some("medium"),
        "1.0",
        "0.95",
    ),
    by_effort(ModeName::Deep, Reasoning::On, Some("xhigh"), "1.0", "0.95"),
];

/// The row of `profile` that `name` asks for. A name no table has — `manual`, which takes
/// parameters and rides no row — is an unknown mode, as it always was; any other name that the
/// profile has no row for is refused listing the rows it has.
fn row_named<'a>(profile: &[Mode<'a>], name: ModeName) -> Result<Mode<'a>, ModeError> {
    let found = profile.iter().copied().find(|row| row.name() == Some(name));
    found.ok_or_else(|| {
        if name == ModeName::Manual {
            return ModeError::UnknownMode {
                mode: name.to_string(),
            };
        }
        let available: Vec<&str> = profile
            .iter()
            .filter_map(|row| row.name().map(ModeName::as_str))
            .collect();
        ModeError::NotInProfile {
            mode: name.to_string(),
            available: if available.is_empty() {
                "none".to_owned()
            } else {
                available.join(", ")
            },
        }
    })
}

/// The launch of `mode` in `profile`. `preserve` is the history policy of the request; it is
/// read by a row that does not fix its own, and defaults to keeping the history.
fn mode_launch(
    profile: &[Mode<'_>],
    mode: &str,
    preserve: Option<bool>,
) -> Result<ModeLaunch, ModeError> {
    let name = mode.parse::<ModeName>()?;
    let row = row_named(profile, name)?;
    let from_request = row.history() == History::FromRequest;
    let overlay = ModeOverlay::of(row, preserve);
    let preserve_thinking = overlay.reasoning.preserve.unwrap_or(true);
    let mut args = vec![
        "--reasoning".to_string(),
        row.reasoning().as_str().to_string(),
    ];
    if from_request {
        args.push(history_flag(preserve_thinking).to_string());
    }
    args.push("--chat-template-kwargs".to_string());
    args.push(chat_template_kwargs(preserve_thinking, row.effort()));
    args.extend(sampler_args(row));
    if !from_request {
        args.extend(row.reasoning().budget_args());
    }
    Ok(ModeLaunch {
        label: row.label(name).to_string(),
        args,
        preserve_thinking: from_request.then_some(preserve_thinking),
    })
}

/// The sampler values every row shares; a row sets the temperature, `top_p` and the presence
/// penalty.
const TOP_K: &str = "20";
const MIN_P: &str = "0.0";
const REPEAT_PENALTY: &str = "1.0";
const FREQUENCY_PENALTY: &str = "0.0";

/// The sampler options of a row, in the order the server is launched with them.
fn sampler_args(row: Mode<'_>) -> impl Iterator<Item = String> {
    [
        ("--temp", row.temperature()),
        ("--top-k", TOP_K),
        ("--top-p", row.top_p()),
        ("--min-p", MIN_P),
        ("--repeat-penalty", REPEAT_PENALTY),
        ("--presence-penalty", row.presence_penalty()),
        ("--frequency-penalty", FREQUENCY_PENALTY),
        ("--dry-multiplier", "0.0"),
        ("--mirostat", "0"),
    ]
    .into_iter()
    .flat_map(|(option, value)| [option.to_string(), value.to_string()])
}

fn history_flag(preserve_thinking: bool) -> &'static str {
    if preserve_thinking {
        "--reasoning-preserve"
    } else {
        "--no-reasoning-preserve"
    }
}

fn chat_template_kwargs(preserve_thinking: bool, effort: Option<&str>) -> String {
    match effort {
        Some(effort) => format!(
            "{{\"preserve_thinking\":{preserve_thinking},\"reasoning_effort\":\"{effort}\"}}"
        ),
        None => format!("{{\"preserve_thinking\":{preserve_thinking}}}"),
    }
}

pub(crate) fn preset_mode_launch(mode: &str) -> Result<ModeLaunch, ModeError> {
    mode_launch(
        &rows(&RuntimeModeProfile::BuiltIn(BuiltInProfile::Qwen)),
        mode,
        None,
    )
}

#[cfg(test)]
pub(crate) fn qwen38_mode_launch(
    mode: &str,
    preserve_thinking: bool,
) -> Result<ModeLaunch, ModeError> {
    mode_launch(
        &rows(&RuntimeModeProfile::BuiltIn(BuiltInProfile::Qwen38)),
        mode,
        Some(preserve_thinking),
    )
}

#[cfg(test)]
pub(crate) fn preset_mode_launch_for_model(
    model: &ModelConfig,
    mode: &str,
) -> Result<ModeLaunch, ModeError> {
    preset_mode_launch_for_model_with_preserve(model, mode, true)
}

pub(crate) fn preset_mode_launch_for_model_with_preserve(
    model: &ModelConfig,
    mode: &str,
    preserve_thinking: bool,
) -> Result<ModeLaunch, ModeError> {
    let Some(profile) = runtime_mode_profile(model) else {
        return Err(ModeError::NoProfile {
            model: model.key.clone(),
        });
    };
    profile_mode_launch(profile, mode, preserve_thinking)
}

/// The rows of a built-in profile's table.
pub(crate) fn table(profile: BuiltInProfile) -> &'static [ModeProfile] {
    match profile {
        BuiltInProfile::Qwen => QWEN,
        BuiltInProfile::Qwen38 => QWEN38,
        BuiltInProfile::Qwen40b => QWEN40B,
    }
}

/// The rows of a profile, of either source: the built-in table, or the rows the catalog declared.
/// A profile whose name was never resolved has no rows, so every mode of it is refused as one no
/// table has.
pub(crate) fn rows(profile: &RuntimeModeProfile) -> Vec<Mode<'_>> {
    match profile {
        RuntimeModeProfile::BuiltIn(profile) => {
            table(*profile).iter().map(Mode::built_in).collect()
        }
        RuntimeModeProfile::Declared(profile) => profile.modes.iter().map(Mode::declared).collect(),
        RuntimeModeProfile::Unresolved(_) => Vec::new(),
    }
}

/// The launch of `mode` from `profile`'s rows. `preserve_thinking` is read by the rows whose
/// history policy the request brings; a row that fixes its own leaves it alone.
pub(crate) fn profile_mode_launch(
    profile: &RuntimeModeProfile,
    mode: &str,
    preserve_thinking: bool,
) -> Result<ModeLaunch, ModeError> {
    mode_launch(&rows(profile), mode, Some(preserve_thinking))
}

/// The profile whose rows `ib mode` uses on `model`: its catalog profile, when its backend
/// applies a mode by restarting. `None` is a model with no runtime modes.
pub(crate) fn runtime_mode_profile(model: &ModelConfig) -> Option<&RuntimeModeProfile> {
    model
        .runtime_mode_profile
        .as_ref()
        .filter(|_| supports_runtime_modes(model))
}

impl From<BuiltInProfile> for models::RuntimeModeProfile {
    fn from(profile: BuiltInProfile) -> Self {
        match profile {
            BuiltInProfile::Qwen => Self::Qwen,
            BuiltInProfile::Qwen38 => Self::Qwen38,
            BuiltInProfile::Qwen40b => Self::Qwen40b,
        }
    }
}

/// The built-in profile a daemon published the word of, when this build has its table: `None` for
/// a word it does not know, a name of a catalog among them.
pub(crate) fn known_profile(published: models::RuntimeModeProfile) -> Option<BuiltInProfile> {
    match published {
        models::RuntimeModeProfile::Qwen => Some(BuiltInProfile::Qwen),
        models::RuntimeModeProfile::Qwen38 => Some(BuiltInProfile::Qwen38),
        models::RuntimeModeProfile::Qwen40b => Some(BuiltInProfile::Qwen40b),
        models::RuntimeModeProfile::Unknown => None,
    }
}

pub(crate) fn supports_runtime_modes(model: &ModelConfig) -> bool {
    model.backend_kind().capabilities().restart_modes && model.runtime_mode_profile.is_some()
}

/// The mode names this model's launch can apply: the names of its profile's table, when its
/// backend applies a mode by restarting, and no name at all for a model with no profile or a
/// backend that takes its mode per request. These are the names `POST /mode` accepts and the names
/// a role's `mode` is checked against (`host_config::mode_is_supported` asks the same door), and
/// the routing view carries them as the fact a role's mode is refused against (R-7). `manual` is
/// no name of a table: it takes parameters, not a preset, and rides no launch of its own.
pub(crate) fn applicable_mode_names(model: &ModelConfig) -> Vec<String> {
    if !supports_runtime_modes(model) {
        return Vec::new();
    }
    runtime_mode_profile(model)
        .map(|profile| {
            rows(profile)
                .into_iter()
                .filter_map(|row| row.name())
                .map(|name| name.as_str().to_owned())
                .collect()
        })
        .unwrap_or_default()
}

/// `args` without the options the mode (or any request argument) sets itself.
#[cfg(test)]
pub(crate) fn filter_mode_conflicting_args(args: &[String], mode_args: &[String]) -> Vec<String> {
    split_mode_conflicting_args(args, mode_args).kept
}

/// [`filter_mode_conflicting_args`], saying which options it took out: one per occurrence, in the
/// order the arguments had them, the reasoning-preserve flags after the rest.
pub(crate) fn split_mode_conflicting_args(args: &[String], mode_args: &[String]) -> Split {
    let conflicts = MODE_OPTIONS
        .iter()
        .copied()
        .filter(|option| has_option(mode_args, option))
        .collect::<Vec<_>>();
    let mut split = split_options(args, &conflicts);
    if mode_args
        .iter()
        .any(|arg| REASONING_PRESERVE_FLAGS.contains(&arg.as_str()))
    {
        let taken: Vec<String> = split
            .kept
            .iter()
            .filter(|arg| REASONING_PRESERVE_FLAGS.contains(&arg.as_str()))
            .cloned()
            .collect();
        split
            .kept
            .retain(|arg| !REASONING_PRESERVE_FLAGS.contains(&arg.as_str()));
        split.removed.extend(taken);
    }
    split
}

/// The manual parameters that become one `--flag value` each, in the order they are passed.
const MANUAL_PARAMS: [(&str, &str, ParamKind); 11] = [
    ("temperature", "--temp", ParamKind::Float),
    ("top_p", "--top-p", ParamKind::Float),
    ("top_k", "--top-k", ParamKind::Unsigned),
    ("min_p", "--min-p", ParamKind::Float),
    ("repeat_penalty", "--repeat-penalty", ParamKind::Float),
    ("presence_penalty", "--presence-penalty", ParamKind::Float),
    ("frequency_penalty", "--frequency-penalty", ParamKind::Float),
    ("dry_multiplier", "--dry-multiplier", ParamKind::Float),
    ("mirostat", "--mirostat", ParamKind::Unsigned),
    (
        "reasoning_budget",
        "--reasoning-budget",
        ParamKind::Unsigned,
    ),
    (
        "reasoning_budget_message",
        "--reasoning-budget-message",
        ParamKind::Text,
    ),
];

/// The manual parameters that need more than a flag and a value.
const MANUAL_STRUCTURED_FIELDS: [&str; 3] = ["reasoning", "reasoning_effort", "preserve_thinking"];

fn is_manual_field(key: &str) -> bool {
    MANUAL_STRUCTURED_FIELDS.contains(&key) || MANUAL_PARAMS.iter().any(|(field, ..)| *field == key)
}

fn manual_mode_launch(params: &Map<String, Value>) -> Result<ModeLaunch, ModeError> {
    if let Some(key) = params.keys().find(|key| !is_manual_field(key)) {
        return Err(ModeError::UnsupportedParam { key: key.clone() });
    }

    let mut args = Vec::new();
    for (key, flag, kind) in MANUAL_PARAMS {
        push_param(&mut args, params, key, flag, kind)?;
    }
    if let Some(reasoning) = params.get("reasoning") {
        let reasoning = reasoning.as_str().ok_or(ModeError::ReasoningValue)?;
        if reasoning != "on" && reasoning != "off" {
            return Err(ModeError::ReasoningValue);
        }
        args.push("--reasoning".to_string());
        args.push(reasoning.to_string());
    }
    let mut chat_template_kwargs = serde_json::Map::new();
    let preserve_thinking = if let Some(preserve) = params.get("preserve_thinking") {
        let preserve = preserve.as_bool().ok_or(ModeError::PreserveNotBoolean)?;
        chat_template_kwargs.insert("preserve_thinking".to_string(), Value::Bool(preserve));
        args.push(history_flag(preserve).to_string());
        Some(preserve)
    } else {
        None
    };
    if let Some(reasoning_effort) = params.get("reasoning_effort") {
        let reasoning_effort = reasoning_effort
            .as_str()
            .ok_or(ModeError::EffortNotString)?;
        if !matches!(reasoning_effort, "low" | "medium" | "xhigh") {
            return Err(ModeError::EffortValue);
        }
        chat_template_kwargs.insert(
            "reasoning_effort".to_string(),
            Value::String(reasoning_effort.to_string()),
        );
    }
    if !chat_template_kwargs.is_empty() {
        args.push("--chat-template-kwargs".to_string());
        args.push(Value::Object(chat_template_kwargs).to_string());
    }
    if args.is_empty() {
        return Err(ModeError::NoParams);
    }
    Ok(ModeLaunch {
        label: "manual".to_string(),
        args,
        preserve_thinking,
    })
}

pub(crate) fn preserve_thinking_from_args(args: &[String]) -> Option<bool> {
    args.iter().rev().find_map(|arg| match arg.as_str() {
        "--reasoning-preserve" => Some(true),
        "--no-reasoning-preserve" => Some(false),
        _ => None,
    })
}

const MODE_OPTIONS: [&str; 13] = [
    "--reasoning",
    "--reasoning-budget",
    "--reasoning-budget-message",
    "--chat-template-kwargs",
    "--temp",
    "--top-k",
    "--top-p",
    "--min-p",
    "--repeat-penalty",
    "--presence-penalty",
    "--frequency-penalty",
    "--dry-multiplier",
    "--mirostat",
];

const REASONING_PRESERVE_FLAGS: [&str; 2] = ["--reasoning-preserve", "--no-reasoning-preserve"];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::mode_launch_from_body;

    #[test]
    fn runtime_profile_remains_stable_when_names_and_hints_change() {
        let mut model = qwen38_model();
        let expected = preset_mode_launch_for_model(&model, "deep").unwrap();
        model.key = "renamed".to_string();
        model.file = "weights.gguf".to_string();
        model.alias = "renamed-alias".to_string();
        model.hint = "no architectural hints".to_string();
        assert!(supports_runtime_modes(&model));
        assert_eq!(
            preset_mode_launch_for_model(&model, "deep").unwrap(),
            expected
        );
    }

    #[test]
    fn runtime_mode_without_a_profile_is_an_error_not_a_panic() {
        let mut model = qwen38_model();
        model.runtime_mode_profile = None;

        let error = preset_mode_launch_for_model_with_preserve(&model, "deep", true).unwrap_err();

        assert_eq!(
            error.to_string(),
            format!(
                "model `{}` has no supported runtime_mode_profile",
                model.key
            )
        );
    }

    #[test]
    fn suggestive_model_names_without_profile_do_not_enable_runtime_modes() {
        let mut model = qwen38_model();
        model.runtime_mode_profile = None;
        assert!(!supports_runtime_modes(&model));
        assert!(preset_mode_launch_for_model(&model, "deep").is_err());
    }

    #[test]
    fn runtime_mode_coding_generates_qwen_launch_args() {
        let launch = preset_mode_launch("coding").unwrap();

        assert_eq!(launch.label, "coding");
        assert_arg_pair(&launch.args, "--reasoning", "on");
        assert_arg_pair(&launch.args, "--temp", "0.6");
        assert_arg_pair(&launch.args, "--top-p", "0.95");
        assert_arg_pair(&launch.args, "--presence-penalty", "0.0");
        assert_arg_pair(&launch.args, "--reasoning-budget", "4096");
        assert!(
            launch
                .args
                .iter()
                .any(|arg| arg == "--reasoning-budget-message")
        );
        assert_arg_pair(
            &launch.args,
            "--chat-template-kwargs",
            "{\"preserve_thinking\":true}",
        );
    }

    #[test]
    fn runtime_mode_instruct_turns_reasoning_off() {
        let launch = preset_mode_launch("instruct").unwrap();

        assert_eq!(launch.label, "instruct");
        assert_arg_pair(&launch.args, "--reasoning", "off");
        assert_arg_pair(&launch.args, "--temp", "0.7");
        assert_arg_pair(&launch.args, "--top-p", "0.80");
        assert_arg_pair(&launch.args, "--presence-penalty", "1.5");
        assert_arg_pair(&launch.args, "--reasoning-budget", "0");
    }

    #[test]
    fn qwen40b_runtime_modes_follow_card_settings() {
        let model = ModelConfig {
            key: "dense-reasoning-test".to_string(),
            display_name: "Qwen 3.6 40B · IQ4_NL · 192K".to_string(),
            file: "../../Downloads/dense-reasoning.gguf".to_string(),
            model_ref: None,
            mmproj: None,
            alias: "dense-reasoning-alias".to_string(),
            served_model_id: None,
            purpose: "custom-thinking-coding".to_string(),
            context: 65536,
            quant: "IQ4_NL".to_string(),
            kv: "K=q8_0,V=turbo4".to_string(),
            backend: "raw turboquant".to_string(),
            hint: "40B dense Qwen3.6 variant".to_string(),
            traits: Vec::new(),
            capabilities: Vec::new(),
            routing_status: "manual".to_string(),
            preferred_roles: Vec::new(),
            task_horizons: Vec::new(),
            architecture: String::new(),
            active_parameters_b: None,
            speed_tier: "unknown".to_string(),
            env: Vec::new(),
            prompt_cache: None,
            readiness_timeout_ms: None,
            runtime_mode_profile: Some(RuntimeModeProfile::BuiltIn(BuiltInProfile::Qwen40b)),
            args: Vec::new(),
            backend_runtime: "llama-cpp".to_string(),
            backend_kind: BackendKind::LlamaCpp,
            profile: None,
            source: None,
            archive: None,
        };

        let thinking = preset_mode_launch_for_model(&model, "thinking").unwrap();
        assert_arg_pair(&thinking.args, "--reasoning", "on");
        assert_arg_pair(&thinking.args, "--temp", "1.0");
        assert_arg_pair(&thinking.args, "--top-p", "0.95");
        assert_arg_pair(&thinking.args, "--presence-penalty", "0.0");
        assert_arg_pair(&thinking.args, "--reasoning-budget", "4096");
        assert_arg_pair(
            &thinking.args,
            "--chat-template-kwargs",
            "{\"preserve_thinking\":false}",
        );

        let coding = preset_mode_launch_for_model(&model, "coding").unwrap();
        assert_arg_pair(&coding.args, "--temp", "0.6");
        assert_arg_pair(&coding.args, "--presence-penalty", "0.0");

        let instruct = preset_mode_launch_for_model(&model, "instruct").unwrap();
        assert_arg_pair(&instruct.args, "--reasoning", "off");
        assert_arg_pair(&instruct.args, "--temp", "0.7");
        assert_arg_pair(&instruct.args, "--top-p", "0.80");
        assert_arg_pair(&instruct.args, "--presence-penalty", "1.5");
    }

    #[test]
    fn runtime_mode_manual_accepts_only_typed_supported_params() {
        let launch = mode_launch_from_body(
            r#"{"mode":"manual","params":{"temperature":0.55,"top_p":0.92,"top_k":30,"presence_penalty":0.25,"reasoning":"off","reasoning_budget":1234,"preserve_thinking":false}}"#,
        )
        .unwrap();

        assert_eq!(launch.label, "manual");
        assert_arg_pair(&launch.args, "--temp", "0.55");
        assert_arg_pair(&launch.args, "--top-p", "0.92");
        assert_arg_pair(&launch.args, "--top-k", "30");
        assert_arg_pair(&launch.args, "--presence-penalty", "0.25");
        assert_arg_pair(&launch.args, "--reasoning", "off");
        assert_arg_pair(&launch.args, "--reasoning-budget", "1234");
        assert_arg_pair(
            &launch.args,
            "--chat-template-kwargs",
            "{\"preserve_thinking\":false}",
        );
    }

    #[test]
    fn runtime_mode_manual_rejects_unknown_params() {
        let error = mode_launch_from_body(
            r#"{"mode":"manual","params":{"temperature":0.5,"rope_scale":2}}"#,
        )
        .unwrap_err()
        .to_string();

        assert!(error.contains("unsupported manual mode parameter `rope_scale`"));
    }

    #[test]
    fn runtime_mode_conflict_filter_removes_old_sampling_args() {
        let launch = preset_mode_launch("thinking").unwrap();
        let filtered = filter_mode_conflicting_args(
            &[
                "-c".to_string(),
                "200000".to_string(),
                "--temp".to_string(),
                "0.6".to_string(),
                "--top-p".to_string(),
                "0.80".to_string(),
                "--presence-penalty".to_string(),
                "0.0".to_string(),
                "--parallel".to_string(),
                "1".to_string(),
            ],
            &launch.args,
        );

        assert!(filtered.windows(2).any(|pair| pair == ["-c", "200000"]));
        assert!(filtered.windows(2).any(|pair| pair == ["--parallel", "1"]));
        assert!(!filtered.iter().any(|arg| arg == "--temp"));
        assert!(!filtered.iter().any(|arg| arg == "--top-p"));
        assert!(!filtered.iter().any(|arg| arg == "--presence-penalty"));
    }

    #[test]
    fn runtime_mode_conflict_filter_removes_sampler_only_manual_args() {
        let launch =
            mode_launch_from_body(r#"{"mode":"manual","params":{"temperature":0.55}}"#).unwrap();
        let filtered = filter_mode_conflicting_args(
            &[
                "--temp".to_string(),
                "0.6".to_string(),
                "--top-p".to_string(),
                "0.95".to_string(),
                "--reasoning".to_string(),
                "on".to_string(),
            ],
            &launch.args,
        );

        assert!(!filtered.iter().any(|arg| arg == "--temp"));
        assert!(filtered.windows(2).any(|pair| pair == ["--top-p", "0.95"]));
        assert!(
            filtered
                .windows(2)
                .any(|pair| pair == ["--reasoning", "on"])
        );
    }

    #[test]
    fn qwen38_llama_cpp_profiles_support_runtime_modes() {
        assert!(supports_runtime_modes(&qwen38_model()));
    }

    #[test]
    fn ornith_llama_cpp_profiles_support_runtime_modes() {
        let mut model = qwen38_model();
        model.key = "vision-test".to_string();
        model.file = "vision/model.gguf".to_string();
        model.alias = "inference-brain,vision-alias".to_string();

        assert!(supports_runtime_modes(&model));
    }

    #[test]
    fn ninfer_qwen38_profiles_do_not_support_restart_backed_modes() {
        let mut model = qwen38_model();
        model.backend_kind = BackendKind::NInfer;
        model.backend = "NInfer".to_string();

        assert!(!supports_runtime_modes(&model));
    }

    #[test]
    fn qwen38_fast_mode_disables_reasoning_but_keeps_default_history_policy() {
        let launch = preset_mode_launch_for_model(&qwen38_model(), "fast").unwrap();

        assert_eq!(launch.label, "fast");
        assert_arg_pair(&launch.args, "--reasoning", "off");
        assert_arg_pair(&launch.args, "--temp", "0.7");
        assert_arg_pair(&launch.args, "--top-p", "0.80");
        assert_arg_pair(&launch.args, "--presence-penalty", "0.0");
        assert_arg_pair(
            &launch.args,
            "--chat-template-kwargs",
            "{\"preserve_thinking\":true}",
        );
        assert!(launch.args.iter().any(|arg| arg == "--reasoning-preserve"));
        assert!(!launch.args.iter().any(|arg| arg == "--reasoning-budget"));
    }

    #[test]
    fn qwen38_coding_mode_uses_low_reasoning_with_default_history_policy() {
        let launch = preset_mode_launch_for_model(&qwen38_model(), "coding").unwrap();

        assert_eq!(launch.label, "coding");
        assert_arg_pair(&launch.args, "--reasoning", "on");
        assert_arg_pair(&launch.args, "--temp", "0.6");
        assert_arg_pair(&launch.args, "--presence-penalty", "0.0");
        assert_arg_pair(
            &launch.args,
            "--chat-template-kwargs",
            "{\"preserve_thinking\":true,\"reasoning_effort\":\"low\"}",
        );
        assert!(launch.args.iter().any(|arg| arg == "--reasoning-preserve"));
    }

    #[test]
    fn qwen38_thinking_mode_uses_medium_reasoning_with_history() {
        let launch = preset_mode_launch_for_model(&qwen38_model(), "thinking").unwrap();

        assert_eq!(launch.label, "thinking");
        assert_arg_pair(&launch.args, "--reasoning", "on");
        assert_arg_pair(&launch.args, "--temp", "1.0");
        assert_arg_pair(&launch.args, "--presence-penalty", "0.0");
        assert_arg_pair(
            &launch.args,
            "--chat-template-kwargs",
            "{\"preserve_thinking\":true,\"reasoning_effort\":\"medium\"}",
        );
        assert!(launch.args.iter().any(|arg| arg == "--reasoning-preserve"));
    }

    #[test]
    fn qwen38_deep_mode_uses_xhigh_reasoning_with_history() {
        let launch = preset_mode_launch_for_model(&qwen38_model(), "deep").unwrap();

        assert_eq!(launch.label, "deep");
        assert_arg_pair(&launch.args, "--reasoning", "on");
        assert_arg_pair(&launch.args, "--temp", "1.0");
        assert_arg_pair(&launch.args, "--presence-penalty", "0.0");
        assert_arg_pair(
            &launch.args,
            "--chat-template-kwargs",
            "{\"preserve_thinking\":true,\"reasoning_effort\":\"xhigh\"}",
        );
        assert!(launch.args.iter().any(|arg| arg == "--reasoning-preserve"));
    }

    #[test]
    fn qwen38_history_policy_is_independent_from_reasoning_effort() {
        let coding =
            preset_mode_launch_for_model_with_preserve(&qwen38_model(), "coding", false).unwrap();
        let deep =
            preset_mode_launch_for_model_with_preserve(&qwen38_model(), "deep", false).unwrap();

        assert_arg_pair(
            &coding.args,
            "--chat-template-kwargs",
            "{\"preserve_thinking\":false,\"reasoning_effort\":\"low\"}",
        );
        assert_arg_pair(
            &deep.args,
            "--chat-template-kwargs",
            "{\"preserve_thinking\":false,\"reasoning_effort\":\"xhigh\"}",
        );
        assert!(
            coding
                .args
                .iter()
                .any(|arg| arg == "--no-reasoning-preserve")
        );
        assert!(deep.args.iter().any(|arg| arg == "--no-reasoning-preserve"));
    }

    #[test]
    fn preset_request_accepts_an_independent_history_policy() {
        let launch = mode_launch_from_body(r#"{"mode":"deep","preserve_thinking":false}"#).unwrap();

        assert_eq!(launch.label, "deep");
        assert_eq!(launch.preserve_thinking, Some(false));
    }

    #[test]
    fn qwen38_instruct_is_a_fast_mode_alias() {
        let fast = preset_mode_launch_for_model(&qwen38_model(), "fast").unwrap();
        let instruct = preset_mode_launch_for_model(&qwen38_model(), "instruct").unwrap();

        assert_eq!(instruct.label, "fast");
        assert_eq!(instruct.args, fast.args);
    }

    #[test]
    fn manual_mode_accepts_supported_reasoning_effort_with_preserve_setting() {
        let launch = mode_launch_from_body(
            r#"{"mode":"manual","params":{"reasoning_effort":"xhigh","preserve_thinking":false}}"#,
        )
        .unwrap();

        let kwargs = launch
            .args
            .windows(2)
            .find(|pair| pair[0] == "--chat-template-kwargs")
            .map(|pair| serde_json::from_str::<Value>(&pair[1]).unwrap())
            .expect("chat-template kwargs");
        assert_eq!(kwargs["reasoning_effort"], "xhigh");
        assert_eq!(kwargs["preserve_thinking"], false);
        assert_eq!(
            launch
                .args
                .iter()
                .filter(|arg| *arg == "--chat-template-kwargs")
                .count(),
            1
        );
    }

    #[test]
    fn manual_mode_rejects_unsupported_reasoning_effort() {
        let error =
            mode_launch_from_body(r#"{"mode":"manual","params":{"reasoning_effort":"high"}}"#)
                .unwrap_err()
                .to_string();

        assert!(error.contains("low, medium, or xhigh"));
    }

    #[test]
    fn mode_conflict_filter_removes_reasoning_history_flags_without_eating_next_arg() {
        let filtered = filter_mode_conflicting_args(
            &[
                "--reasoning-preserve".to_string(),
                "--temp".to_string(),
                "1.0".to_string(),
                "--parallel".to_string(),
                "1".to_string(),
            ],
            &["--no-reasoning-preserve".to_string()],
        );

        assert!(!filtered.iter().any(|arg| arg == "--reasoning-preserve"));
        assert!(filtered.windows(2).any(|pair| pair == ["--temp", "1.0"]));
        assert!(filtered.windows(2).any(|pair| pair == ["--parallel", "1"]));
    }

    fn qwen38_model() -> ModelConfig {
        ModelConfig {
            key: "cached-vision-test".to_string(),
            display_name: "Qwen 3.8 27B · Q6_K_XL · 150K · Vision".to_string(),
            file: "Qwen3.8-27B-UD-Q6_K_XL/Qwen3.8-27B-UD-Q6_K_XL.gguf".to_string(),
            model_ref: None,
            mmproj: None,
            alias: "cached-vision-alias,cached-vision-mode".to_string(),
            served_model_id: None,
            purpose: "qwen3.8-max-quality-150k".to_string(),
            context: 150_000,
            quant: "UD-Q6_K_XL".to_string(),
            kv: "K=q8_0,V=turbo3,draft K=q8_0,V=turbo3".to_string(),
            backend: "raw turboquant quality draft-mtp ngram-mod".to_string(),
            hint: "Qwen3.8 quality".to_string(),
            traits: Vec::new(),
            capabilities: vec!["coding".to_string(), "reasoning".to_string()],
            routing_status: "qualified".to_string(),
            preferred_roles: Vec::new(),
            task_horizons: Vec::new(),
            architecture: "dense".to_string(),
            active_parameters_b: Some(27),
            speed_tier: "medium".to_string(),
            env: Vec::new(),
            prompt_cache: None,
            readiness_timeout_ms: None,
            runtime_mode_profile: Some(RuntimeModeProfile::BuiltIn(BuiltInProfile::Qwen38)),
            args: Vec::new(),
            backend_runtime: "llama-cpp".to_string(),
            backend_kind: BackendKind::LlamaCpp,
            profile: None,
            source: None,
            archive: None,
        }
    }

    const BUDGET_MESSAGE: &str = "Considering the limited time by the user, I have to give the solution based on the thinking directly now.";
    const UNKNOWN_MODE: &str =
        "unknown mode `bogus`; expected fast, coding, thinking, deep, instruct, or manual";

    /// `(profile, mode as asked, label, preserve_thinking, arguments)`, captured from the
    /// arguments the three hand-written builders produced before the profiles became tables.
    /// `profile` is how the mode is asked for: the bare `qwen` preset, a model with the
    /// `qwen40b` or `qwen38` runtime-mode profile, or `qwen38` with the history policy off.
    type ModeCase = (
        &'static str,
        &'static str,
        &'static str,
        Option<bool>,
        &'static [&'static str],
    );

    #[rustfmt::skip]
    const MODE_ARGUMENTS: &[ModeCase] = &[
        ("qwen", "coding", "coding", None, &[
            "--reasoning", "on", "--chat-template-kwargs", r#"{"preserve_thinking":true}"#,
            "--temp", "0.6", "--top-k", "20", "--top-p", "0.95", "--min-p", "0.0",
            "--repeat-penalty", "1.0", "--presence-penalty", "0.0", "--frequency-penalty", "0.0",
            "--dry-multiplier", "0.0", "--mirostat", "0", "--reasoning-budget", "4096",
            "--reasoning-budget-message", BUDGET_MESSAGE,
        ]),
        ("qwen40b", "coding", "coding", None, &[
            "--reasoning", "on", "--chat-template-kwargs", r#"{"preserve_thinking":false}"#,
            "--temp", "0.6", "--top-k", "20", "--top-p", "0.95", "--min-p", "0.0",
            "--repeat-penalty", "1.0", "--presence-penalty", "0.0", "--frequency-penalty", "0.0",
            "--dry-multiplier", "0.0", "--mirostat", "0", "--reasoning-budget", "4096",
            "--reasoning-budget-message", BUDGET_MESSAGE,
        ]),
        ("qwen38", "coding", "coding", Some(true), &[
            "--reasoning", "on", "--reasoning-preserve",
            "--chat-template-kwargs", r#"{"preserve_thinking":true,"reasoning_effort":"low"}"#,
            "--temp", "0.6", "--top-k", "20", "--top-p", "0.95", "--min-p", "0.0",
            "--repeat-penalty", "1.0", "--presence-penalty", "0.0", "--frequency-penalty", "0.0",
            "--dry-multiplier", "0.0", "--mirostat", "0",
        ]),
        ("qwen38-no-history", "coding", "coding", Some(false), &[
            "--reasoning", "on", "--no-reasoning-preserve",
            "--chat-template-kwargs", r#"{"preserve_thinking":false,"reasoning_effort":"low"}"#,
            "--temp", "0.6", "--top-k", "20", "--top-p", "0.95", "--min-p", "0.0",
            "--repeat-penalty", "1.0", "--presence-penalty", "0.0", "--frequency-penalty", "0.0",
            "--dry-multiplier", "0.0", "--mirostat", "0",
        ]),
        ("qwen", "thinking", "thinking", None, &[
            "--reasoning", "on", "--chat-template-kwargs", r#"{"preserve_thinking":true}"#,
            "--temp", "1.0", "--top-k", "20", "--top-p", "0.95", "--min-p", "0.0",
            "--repeat-penalty", "1.0", "--presence-penalty", "1.5", "--frequency-penalty", "0.0",
            "--dry-multiplier", "0.0", "--mirostat", "0", "--reasoning-budget", "4096",
            "--reasoning-budget-message", BUDGET_MESSAGE,
        ]),
        ("qwen40b", "thinking", "thinking", None, &[
            "--reasoning", "on", "--chat-template-kwargs", r#"{"preserve_thinking":false}"#,
            "--temp", "1.0", "--top-k", "20", "--top-p", "0.95", "--min-p", "0.0",
            "--repeat-penalty", "1.0", "--presence-penalty", "0.0", "--frequency-penalty", "0.0",
            "--dry-multiplier", "0.0", "--mirostat", "0", "--reasoning-budget", "4096",
            "--reasoning-budget-message", BUDGET_MESSAGE,
        ]),
        ("qwen38", "thinking", "thinking", Some(true), &[
            "--reasoning", "on", "--reasoning-preserve",
            "--chat-template-kwargs", r#"{"preserve_thinking":true,"reasoning_effort":"medium"}"#,
            "--temp", "1.0", "--top-k", "20", "--top-p", "0.95", "--min-p", "0.0",
            "--repeat-penalty", "1.0", "--presence-penalty", "0.0", "--frequency-penalty", "0.0",
            "--dry-multiplier", "0.0", "--mirostat", "0",
        ]),
        ("qwen38-no-history", "thinking", "thinking", Some(false), &[
            "--reasoning", "on", "--no-reasoning-preserve",
            "--chat-template-kwargs", r#"{"preserve_thinking":false,"reasoning_effort":"medium"}"#,
            "--temp", "1.0", "--top-k", "20", "--top-p", "0.95", "--min-p", "0.0",
            "--repeat-penalty", "1.0", "--presence-penalty", "0.0", "--frequency-penalty", "0.0",
            "--dry-multiplier", "0.0", "--mirostat", "0",
        ]),
        ("qwen", "deep", "deep", None, &[
            "--reasoning", "on", "--chat-template-kwargs", r#"{"preserve_thinking":true}"#,
            "--temp", "1.0", "--top-k", "20", "--top-p", "0.95", "--min-p", "0.0",
            "--repeat-penalty", "1.0", "--presence-penalty", "1.5", "--frequency-penalty", "0.0",
            "--dry-multiplier", "0.0", "--mirostat", "0", "--reasoning-budget", "4096",
            "--reasoning-budget-message", BUDGET_MESSAGE,
        ]),
        ("qwen40b", "deep", "deep", None, &[
            "--reasoning", "on", "--chat-template-kwargs", r#"{"preserve_thinking":false}"#,
            "--temp", "1.0", "--top-k", "20", "--top-p", "0.95", "--min-p", "0.0",
            "--repeat-penalty", "1.0", "--presence-penalty", "0.0", "--frequency-penalty", "0.0",
            "--dry-multiplier", "0.0", "--mirostat", "0", "--reasoning-budget", "4096",
            "--reasoning-budget-message", BUDGET_MESSAGE,
        ]),
        ("qwen38", "deep", "deep", Some(true), &[
            "--reasoning", "on", "--reasoning-preserve",
            "--chat-template-kwargs", r#"{"preserve_thinking":true,"reasoning_effort":"xhigh"}"#,
            "--temp", "1.0", "--top-k", "20", "--top-p", "0.95", "--min-p", "0.0",
            "--repeat-penalty", "1.0", "--presence-penalty", "0.0", "--frequency-penalty", "0.0",
            "--dry-multiplier", "0.0", "--mirostat", "0",
        ]),
        ("qwen38-no-history", "deep", "deep", Some(false), &[
            "--reasoning", "on", "--no-reasoning-preserve",
            "--chat-template-kwargs", r#"{"preserve_thinking":false,"reasoning_effort":"xhigh"}"#,
            "--temp", "1.0", "--top-k", "20", "--top-p", "0.95", "--min-p", "0.0",
            "--repeat-penalty", "1.0", "--presence-penalty", "0.0", "--frequency-penalty", "0.0",
            "--dry-multiplier", "0.0", "--mirostat", "0",
        ]),
        ("qwen", "instruct", "instruct", None, &[
            "--reasoning", "off", "--chat-template-kwargs", r#"{"preserve_thinking":true}"#,
            "--temp", "0.7", "--top-k", "20", "--top-p", "0.80", "--min-p", "0.0",
            "--repeat-penalty", "1.0", "--presence-penalty", "1.5", "--frequency-penalty", "0.0",
            "--dry-multiplier", "0.0", "--mirostat", "0", "--reasoning-budget", "0",
        ]),
        ("qwen40b", "instruct", "instruct", None, &[
            "--reasoning", "off", "--chat-template-kwargs", r#"{"preserve_thinking":false}"#,
            "--temp", "0.7", "--top-k", "20", "--top-p", "0.80", "--min-p", "0.0",
            "--repeat-penalty", "1.0", "--presence-penalty", "1.5", "--frequency-penalty", "0.0",
            "--dry-multiplier", "0.0", "--mirostat", "0", "--reasoning-budget", "0",
        ]),
        ("qwen38", "instruct", "fast", Some(true), &[
            "--reasoning", "off", "--reasoning-preserve",
            "--chat-template-kwargs", r#"{"preserve_thinking":true}"#, "--temp", "0.7",
            "--top-k", "20", "--top-p", "0.80", "--min-p", "0.0", "--repeat-penalty", "1.0",
            "--presence-penalty", "0.0", "--frequency-penalty", "0.0", "--dry-multiplier", "0.0",
            "--mirostat", "0",
        ]),
        ("qwen38-no-history", "instruct", "fast", Some(false), &[
            "--reasoning", "off", "--no-reasoning-preserve",
            "--chat-template-kwargs", r#"{"preserve_thinking":false}"#, "--temp", "0.7",
            "--top-k", "20", "--top-p", "0.80", "--min-p", "0.0", "--repeat-penalty", "1.0",
            "--presence-penalty", "0.0", "--frequency-penalty", "0.0", "--dry-multiplier", "0.0",
            "--mirostat", "0",
        ]),
        ("qwen38-no-history", "fast", "fast", Some(false), &[
            "--reasoning", "off", "--no-reasoning-preserve",
            "--chat-template-kwargs", r#"{"preserve_thinking":false}"#, "--temp", "0.7",
            "--top-k", "20", "--top-p", "0.80", "--min-p", "0.0", "--repeat-penalty", "1.0",
            "--presence-penalty", "0.0", "--frequency-penalty", "0.0", "--dry-multiplier", "0.0",
            "--mirostat", "0",
        ]),
        ("qwen", "fast", "fast", None, &[
            "--reasoning", "off", "--chat-template-kwargs", r#"{"preserve_thinking":true}"#,
            "--temp", "0.7", "--top-k", "20", "--top-p", "0.80", "--min-p", "0.0",
            "--repeat-penalty", "1.0", "--presence-penalty", "1.5", "--frequency-penalty", "0.0",
            "--dry-multiplier", "0.0", "--mirostat", "0", "--reasoning-budget", "0",
        ]),
        ("qwen40b", "fast", "fast", None, &[
            "--reasoning", "off", "--chat-template-kwargs", r#"{"preserve_thinking":false}"#,
            "--temp", "0.7", "--top-k", "20", "--top-p", "0.80", "--min-p", "0.0",
            "--repeat-penalty", "1.0", "--presence-penalty", "1.5", "--frequency-penalty", "0.0",
            "--dry-multiplier", "0.0", "--mirostat", "0", "--reasoning-budget", "0",
        ]),
        ("qwen38", "fast", "fast", Some(true), &[
            "--reasoning", "off", "--reasoning-preserve",
            "--chat-template-kwargs", r#"{"preserve_thinking":true}"#, "--temp", "0.7",
            "--top-k", "20", "--top-p", "0.80", "--min-p", "0.0", "--repeat-penalty", "1.0",
            "--presence-penalty", "0.0", "--frequency-penalty", "0.0", "--dry-multiplier", "0.0",
            "--mirostat", "0",
        ]),
    ];

    fn mode_for(profile: &str, mode: &str) -> Result<ModeLaunch, ModeError> {
        let model = |runtime_mode_profile| ModelConfig {
            runtime_mode_profile: Some(runtime_mode_profile),
            ..qwen38_model()
        };
        match profile {
            "qwen" => preset_mode_launch(mode),
            "qwen40b" => preset_mode_launch_for_model(
                &model(RuntimeModeProfile::BuiltIn(BuiltInProfile::Qwen40b)),
                mode,
            ),
            "qwen38" => preset_mode_launch_for_model_with_preserve(
                &model(RuntimeModeProfile::BuiltIn(BuiltInProfile::Qwen38)),
                mode,
                true,
            ),
            "qwen38-no-history" => preset_mode_launch_for_model_with_preserve(
                &model(RuntimeModeProfile::BuiltIn(BuiltInProfile::Qwen38)),
                mode,
                false,
            ),
            other => unreachable!("unknown profile {other}"),
        }
    }

    #[test]
    fn mode_arguments_are_unchanged() {
        for (profile, mode, label, preserve_thinking, args) in MODE_ARGUMENTS {
            let launch = mode_for(profile, mode).unwrap();
            assert_eq!(launch.label, *label, "{profile} {mode}: label");
            assert_eq!(
                launch.preserve_thinking, *preserve_thinking,
                "{profile} {mode}: preserve_thinking"
            );
            assert_eq!(launch.args, args.to_vec(), "{profile} {mode}: arguments");
        }
        for profile in ["qwen", "qwen40b", "qwen38", "qwen38-no-history"] {
            assert_eq!(
                mode_for(profile, "bogus").unwrap_err().to_string(),
                UNKNOWN_MODE,
                "{profile}"
            );
        }
    }

    #[test]
    fn manual_mode_arguments_and_errors_are_unchanged() {
        let all = r#"{"mode":"manual","params":{"temperature":1.0,"top_p":0.9,"top_k":40,"min_p":0.05,"repeat_penalty":1.1,"presence_penalty":0,"frequency_penalty":0.5,"dry_multiplier":0.8,"mirostat":2,"reasoning_budget":512,"reasoning_budget_message":"stop","reasoning":"on","preserve_thinking":true,"reasoning_effort":"medium"}}"#;
        let launch = mode_launch_from_body(all).unwrap();
        assert_eq!(launch.label, "manual");
        assert_eq!(launch.preserve_thinking, Some(true));
        assert_eq!(
            launch.args,
            [
                "--temp",
                "1",
                "--top-p",
                "0.9",
                "--top-k",
                "40",
                "--min-p",
                "0.05",
                "--repeat-penalty",
                "1.1",
                "--presence-penalty",
                "0",
                "--frequency-penalty",
                "0.5",
                "--dry-multiplier",
                "0.8",
                "--mirostat",
                "2",
                "--reasoning-budget",
                "512",
                "--reasoning-budget-message",
                "stop",
                "--reasoning",
                "on",
                "--reasoning-preserve",
                "--chat-template-kwargs",
                r#"{"preserve_thinking":true,"reasoning_effort":"medium"}"#,
            ]
        );
        for (body, error) in [
            (r#"{"temperature":"hot"}"#, "`temperature` must be numeric"),
            (r#"{"top_p":"x"}"#, "`top_p` must be numeric"),
            (r#"{"min_p":null}"#, "`min_p` must be numeric"),
            (
                r#"{"repeat_penalty":true}"#,
                "`repeat_penalty` must be numeric",
            ),
            (
                r#"{"presence_penalty":[]}"#,
                "`presence_penalty` must be numeric",
            ),
            (
                r#"{"frequency_penalty":"a"}"#,
                "`frequency_penalty` must be numeric",
            ),
            (
                r#"{"dry_multiplier":"a"}"#,
                "`dry_multiplier` must be numeric",
            ),
            (r#"{"top_k":1.5}"#, "`top_k` must be an unsigned integer"),
            (r#"{"top_k":-1}"#, "`top_k` must be an unsigned integer"),
            (
                r#"{"mirostat":"a"}"#,
                "`mirostat` must be an unsigned integer",
            ),
            (
                r#"{"reasoning_budget":"a"}"#,
                "`reasoning_budget` must be an unsigned integer",
            ),
            (
                r#"{"reasoning_budget_message":5}"#,
                "`reasoning_budget_message` must be a string",
            ),
        ] {
            let body = format!(r#"{{"mode":"manual","params":{body}}}"#);
            assert_eq!(
                mode_launch_from_body(&body).unwrap_err().to_string(),
                format!("manual mode {error}"),
                "{body}"
            );
        }
        for (body, error) in [
            (
                r#"{"mode":"manual","params":{"reasoning":"maybe"}}"#,
                r#"manual mode `reasoning` must be "on" or "off""#,
            ),
            (
                r#"{"mode":"manual","params":{"preserve_thinking":"yes"}}"#,
                "manual mode `preserve_thinking` must be boolean",
            ),
            (
                r#"{"mode":"manual","params":{"reasoning_effort":1}}"#,
                "manual mode `reasoning_effort` must be a string",
            ),
            (
                r#"{"mode":"manual","params":{}}"#,
                "manual mode needs at least one supported parameter",
            ),
            (
                r#"{"mode":"manual"}"#,
                "manual mode needs object field `params`",
            ),
            (
                r#"{"mode":"coding","params":{}}"#,
                "preset mode requests must not include manual params",
            ),
            (
                r#"{"mode":"coding","preserve_thinking":1}"#,
                "preset mode `preserve_thinking` must be boolean",
            ),
            (r#"{"mode":7}"#, "mode body needs string field `mode`"),
        ] {
            assert_eq!(
                mode_launch_from_body(body).unwrap_err().to_string(),
                error,
                "{body}"
            );
        }
    }

    fn assert_arg_pair(args: &[String], option: &str, value: &str) {
        assert!(
            args.windows(2).any(|pair| pair == [option, value]),
            "missing arg pair {option} {value:?} in {args:?}"
        );
    }

    #[test]
    fn error_text_is_unchanged() {
        let cases = [
            (
                ModeError::UnknownMode {
                    mode: "bogus".to_owned(),
                },
                UNKNOWN_MODE.to_owned(),
            ),
            (
                ModeError::NoProfile {
                    model: "m".to_owned(),
                },
                "model `m` has no supported runtime_mode_profile".to_owned(),
            ),
            (
                ModeError::UnsupportedParam {
                    key: "x".to_owned(),
                },
                "unsupported manual mode parameter `x`".to_owned(),
            ),
            (
                ModeError::ParamType(ParamTypeError {
                    key: "top_k".to_owned(),
                    expected: "an unsigned integer",
                }),
                "manual mode `top_k` must be an unsigned integer".to_owned(),
            ),
            (
                ModeError::ReasoningValue,
                r#"manual mode `reasoning` must be "on" or "off""#.to_owned(),
            ),
            (
                ModeError::PreserveNotBoolean,
                "manual mode `preserve_thinking` must be boolean".to_owned(),
            ),
            (
                ModeError::EffortNotString,
                "manual mode `reasoning_effort` must be a string".to_owned(),
            ),
            (
                ModeError::EffortValue,
                "manual mode `reasoning_effort` must be low, medium, or xhigh".to_owned(),
            ),
            (
                ModeError::NoParams,
                "manual mode needs at least one supported parameter".to_owned(),
            ),
        ];
        for (error, expected) in cases {
            assert_eq!(error.to_string(), expected);
        }
    }

    #[test]
    fn mode_names_round_trip_through_display_and_from_str() {
        // The exhaustive match fails to compile for a variant that `ALL` does not list.
        let position = |name: ModeName| match name {
            ModeName::Fast => 0,
            ModeName::Coding => 1,
            ModeName::Thinking => 2,
            ModeName::Deep => 3,
            ModeName::Instruct => 4,
            ModeName::Manual => 5,
        };
        for (index, name) in ModeName::ALL.into_iter().enumerate() {
            assert_eq!(position(name), index);
            assert_eq!(name.to_string().parse::<ModeName>().unwrap(), name);
        }
        assert_eq!(ModeName::Instruct.to_string(), "instruct");
        assert!("Fast".parse::<ModeName>().is_err());
    }
}

#[cfg(test)]
mod data_profile_tests;

#[cfg(test)]
mod limits_tests;

#[cfg(test)]
mod overlay_tests;

#[cfg(test)]
mod profile_wire_tests;
