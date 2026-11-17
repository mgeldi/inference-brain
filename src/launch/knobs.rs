//! What the arguments of a launch say about the knobs of its engine: a `Reading` per declared
//! field and occurrence, with the source that stated it (`KnobSource`), and the sets of them a
//! launch plan carries (`KnobValue` for the facts, `ResolvedKnobs` for the provenance).
//!
//! Readings come from the engine's `KnobDecl` rows (`EngineSpec::knobs`), once per source: the
//! row's keys and arguments, the preset's and the request's (`Sources`). A reading keeps the value
//! as it was written (`0.80` is not `0.8`, a JSON value is not parsed) and a flag no row lists has
//! none: reading never refuses a launch. Each row says how repeats combine (`Precedence`) and
//! whether a flag reads `on` or `off`; across sources the request beats the preset and the preset
//! beats the row, except for a field that accumulates.
//!
//! [`merge`] is what the sources say together. [`of_built`] is what the command the adapter
//! built says, which is what the server will be given: each reading is attributed to the
//! highest source that stated its value, `Default` when none did, and a reading some source stated
//! that the command does not carry at all comes back as dropped. [`values_of`] is the same
//! reading without sources, derivable from a built command alone.
//!
//! Rendering stays verbatim: nothing here changes an argument.
//!
//! A leaf of the catalog and of the backend adapters: it names `backend_kind`.

use super::argv::{option_occurrences, wrapped_occurrences};
use super::error::ArgSource;
use super::json_keys::has_key;
use crate::backend_kind::engine::{EngineBuild, EngineSpec};
use crate::backend_kind::features::{Feature, FeatureState};
use crate::backend_kind::knobs::{Knob, KnobDecl, Precedence, RawCarrier, RowKey, ValueRule};
use std::borrow::Cow;
use std::fmt;

/// Where a reading comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KnobSource {
    /// The raw arguments and v1 keys of a catalog row: what the row states and the typed profile
    /// does not.
    Raw,
    /// The typed profile of the row, rendered into the arguments the adapter gives the engine.
    /// A raw argument of the same field ranks above it (M-6).
    Row,
    Preset,
    Request,
    /// No source stated it: an option the adapter adds, a value it derives, or what the engine
    /// does when nothing says (`KnobDecl::default`).
    Default,
}

/// What a command says about one knob field, without where it came from. This is the fact a
/// plan keeps; it follows from the built command alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct KnobValue {
    pub(crate) knob: Knob,
    pub(crate) field: &'static str,
    /// As written: the token after the flag, or after the `=` of the inline form; `on` or `off`
    /// for a flag that stands alone.
    pub(crate) value: String,
}

/// What the arguments say about one knob field, and who said it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Reading {
    pub(crate) knob: Knob,
    pub(crate) field: &'static str,
    pub(crate) value: String,
    pub(crate) source: KnobSource,
}

impl Reading {
    fn new(decl: &KnobDecl, value: String, source: KnobSource) -> Self {
        Self {
            knob: decl.knob,
            field: decl.field,
            value,
            source,
        }
    }
}

/// Why an argument of a preset does not reach the engine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum IgnoredBecause {
    /// The backend takes nothing of a preset but its context option.
    Backend(&'static str),
    /// The row or the request sets the option itself, as written here, and that one counts.
    OverriddenBy(String),
    /// An earlier context option of the preset counts.
    Repeated,
    /// The value of the context option is not a number.
    NotANumber,
}

/// A fact about which source won a knob, or lost it. A launch outcome stays as it is; the notes
/// say so out loud instead of hiding it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PrecedenceNote {
    /// The preset states `option` and the adapter does not pass it on, for `reason`.
    PresetArgumentIgnored {
        preset: String,
        option: String,
        reason: IgnoredBecause,
    },
    /// A context option of `source` that is not the one the launch uses. llama.cpp's adapter
    /// takes the request's first context option, else the preset's, else the row's `context`,
    /// writes that one and drops every other, so that the one `-c` it writes is the one that counts.
    ContextOptionDropped { source: ArgSource, option: String },
    /// The row's `option` (the output length or a batch size) is not used because the preset has
    /// arguments, even when it sets none of these: llama.cpp's adapter then takes all of them from
    /// the preset.
    PresetShadowsRowOption { preset: String, option: String },
    /// The row's or the preset's `option` is not used because the request, or the runtime mode it
    /// carries, sets the option itself: the mode wins by deletion.
    ModeShadowsOption { option: String },
    /// The row states a field of `knob` both in its typed profile and as a raw argument: the raw
    /// argument comes later in the command and counts (M-6).
    RawOverridesTyped { knob: Knob },
    /// `option` is a prefix of several options of the engine, which its argument parser refuses;
    /// the rows do not read it as any of them.
    AmbiguousAbbreviation { option: String },
    /// `option` of `source` is left out of the command: upstream removed it, and every build that
    /// still read it did nothing with it (llama.cpp's `--defrag-thold`).
    RemovedOptionDropped { source: ArgSource, option: String },
}

impl PrecedenceNote {
    /// Whether `ib dry-run`, `ib launch` and `ib doctor` print this note. Only the notes the
    /// behaviour register lists are printed (Q4: vLLM's ignored preset arguments); the others
    /// describe an outcome that has always been silent, and stay on the plan until the register
    /// has a row that makes them output.
    pub(crate) fn is_printed(&self) -> bool {
        matches!(self, Self::PresetArgumentIgnored { .. })
    }
}

impl fmt::Display for PrecedenceNote {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PresetArgumentIgnored {
                preset,
                option,
                reason,
            } => write!(formatter, "preset `{preset}` argument `{option}` {reason}"),
            Self::ContextOptionDropped { source, option } => write!(
                formatter,
                "{source} argument `{option}` is not used: the context is the first context option of the request, else of the preset, else the row's `context`"
            ),
            Self::PresetShadowsRowOption { preset, option } => write!(
                formatter,
                "the row's `{option}` is not used: preset `{preset}` has arguments, which replace the row's output length and batch sizes"
            ),
            Self::ModeShadowsOption { option } => write!(
                formatter,
                "`{option}` of the row or the preset is not used: the request (a runtime mode) sets it itself"
            ),
            Self::AmbiguousAbbreviation { option } => write!(
                formatter,
                "`{option}` is a prefix of several options of the engine, which refuses it: it is read as none of them"
            ),
            Self::RemovedOptionDropped { source, option } => write!(
                formatter,
                "{source} argument `{option}` is left out: the engine removed it, and it had no effect before"
            ),
            Self::RawOverridesTyped { knob } => write!(
                formatter,
                "the row's raw arguments state a {knob:?} option that its typed profile states too: the raw one comes later in the command"
            ),
        }
    }
}

impl fmt::Display for IgnoredBecause {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Backend(backend) => write!(
                formatter,
                "is ignored by {backend} (set it in the row's `args`)"
            ),
            Self::OverriddenBy(by) => write!(
                formatter,
                "is not used: the row or the request sets `{by}` itself"
            ),
            Self::Repeated => {
                formatter.write_str("is not used: an earlier context option of the preset counts")
            }
            Self::NotANumber => formatter.write_str("is not used: its value is not a number"),
        }
    }
}

/// A reading whose value needs a build feature that the build does not show to be there. The
/// value is read as written and nothing is refused (M-6); this says only that the build was not
/// seen to have what the value needs. `state` tells a feature the probe found missing from one
/// it could not read, or has not read yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Unverified {
    pub(crate) knob: Knob,
    pub(crate) field: &'static str,
    pub(crate) value: String,
    pub(crate) feature: Feature,
    pub(crate) state: FeatureState,
}

/// The readings of `readings` that need a feature `build` does not have (or has not been read
/// for), in the order of the readings and, for one reading, of the features it needs.
pub(crate) fn unverified_of(
    spec: &EngineSpec,
    build: &EngineBuild,
    readings: &[Reading],
) -> Vec<Unverified> {
    let mut unverified = Vec::new();
    for reading in readings {
        let declared = spec
            .knobs
            .iter()
            .find(|decl| (decl.knob, decl.field) == (reading.knob, reading.field));
        let needs = declared
            .into_iter()
            .flat_map(|decl| decl.needs_for(&reading.value));
        for feature in needs {
            let state = build.features.state(feature);
            if state != FeatureState::Present {
                unverified.push(Unverified {
                    knob: reading.knob,
                    field: reading.field,
                    value: reading.value.clone(),
                    feature,
                    state,
                });
            }
        }
    }
    unverified
}

/// A rule of the engine that a launch breaks (R-01 to R-18, and the R-02 and R-10 that are judged
/// over a fact of the model file). On a reading it is a warning: the launch is built as it always
/// was. Only a typed knob that breaks a rule is refused (`resolve::judge`), and a file rule is
/// never a refusal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Finding {
    /// The identifier of the rule in the knob mapping (`R-01`).
    pub(crate) rule: &'static str,
    /// Why the rule holds.
    pub(crate) why: &'static str,
    /// What the launch states that breaks it: `field = value` pairs, or for a file rule the
    /// numbers of the file.
    pub(crate) detail: String,
}

impl fmt::Display for Finding {
    /// The rule and what breaks it, as the one line a reporter prints. `why` states the rule in
    /// full and travels with the finding for the report that explains it.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.rule, self.detail)
    }
}

/// The readings of a launch plan, with provenance. A field that accumulates has one reading per
/// occurrence.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ResolvedKnobs {
    /// What the command reads, in the order the engine declares the fields.
    pub(crate) readings: Vec<Reading>,
    /// What a source stated and the command does not carry at all: the adapter dropped it.
    /// Empty for [`merge`], which has no command to compare with.
    pub(crate) dropped: Vec<Reading>,
    pub(crate) precedence: Vec<PrecedenceNote>,
    /// The readings that need a build feature the build was not seen to have.
    pub(crate) unverified: Vec<Unverified>,
    /// The rules of the engine the launch breaks: those its raw arguments state, and those judged
    /// over a fact of the model file (`LaunchPlan::record_file_rule_findings`, from the callers
    /// that read the file: `ib doctor`, `ib dry-run` and `ib launch`, never a plan resolved under
    /// the Supervisor lock). Kept on the plan; those three print the file rules as `note:` lines
    /// and the rest stay silent (the behaviour register lists no output for a finding of the
    /// arguments).
    pub(crate) findings: Vec<Finding>,
}

/// The keys of the catalog row that state a knob without being arguments.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RowKeys<'a> {
    /// The row's `context`, in tokens.
    pub(crate) context: Option<u32>,
    /// The row's `mmproj`, as the command names it (under the catalog's `model_dir`).
    pub(crate) mmproj: Option<&'a str>,
}

/// Everything that states a knob before an adapter turns it into a command. `Default` keeps a
/// source that is absent out of the way.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Sources<'a> {
    /// The arguments the row's typed profile renders into (source `Row`): they rank below the
    /// row's raw arguments, which come after them in the command.
    pub(crate) typed_row: &'a [String],
    pub(crate) row_args: &'a [String],
    pub(crate) row_keys: RowKeys<'a>,
    pub(crate) preset: &'a [String],
    pub(crate) request: &'a [String],
}

/// Every occurrence of the declaration's spellings in `args`, in argument order. `None` is a
/// value flag at the very end, with nothing after it.
fn occurrences(decl: &KnobDecl, args: &[String]) -> Vec<Option<String>> {
    let mut found: Vec<(usize, Option<String>)> = Vec::new();
    if let Some(wrapper) = decl.wrapper {
        let wrapped = wrapped_occurrences(args, wrapper, decl.flags);
        found.extend(
            wrapped
                .into_iter()
                .map(|one| (one.start, one.value.map(str::to_owned))),
        );
    } else if decl.value == ValueRule::Flag {
        found.extend(standing(args, decl.flags, "on"));
    } else {
        for (index, value) in option_occurrences(args, decl.flags) {
            found.push((index, value.map(str::to_owned)));
        }
    }
    found.extend(standing(args, decl.off, "off"));
    found.sort_by_key(|(index, _)| *index);
    found.into_iter().map(|(_, value)| value).collect()
}

/// The arguments that are exactly one of `spellings`, each reading `reads`.
fn standing(args: &[String], spellings: &[&str], reads: &str) -> Vec<(usize, Option<String>)> {
    let is_spelling = |arg: &String| spellings.contains(&arg.as_str());
    args.iter()
        .enumerate()
        .filter(|(_, arg)| is_spelling(arg))
        .map(|(index, _)| (index, Some(reads.to_owned())))
        .collect()
}

/// The values of `found` that count, by the declaration's precedence.
fn pick(precedence: Precedence, found: &[Option<String>]) -> Vec<String> {
    match precedence {
        Precedence::FirstWins => found.first().cloned().flatten().into_iter().collect(),
        Precedence::LastWins => found.last().cloned().flatten().into_iter().collect(),
        Precedence::Accumulate => found.iter().flatten().cloned().collect(),
    }
}

/// The readings of `decl` in one list of arguments, in any of its spellings and in the
/// `--flag value` or `--flag=value` form.
fn read_decl(decl: &KnobDecl, args: &[String], source: KnobSource) -> Vec<Reading> {
    pick(decl.precedence, &occurrences(decl, args))
        .into_iter()
        .map(|value| Reading::new(decl, value, source))
        .collect()
}

/// The readings `args` give for the knobs `spec` declares, in declaration order, each tagged with
/// `source`.
pub(crate) fn read_source(spec: &EngineSpec, args: &[String], source: KnobSource) -> Vec<Reading> {
    let args = as_read(spec, args);
    spec.knobs
        .iter()
        .flat_map(|decl| read_decl(decl, &args, source))
        .collect()
}

/// The long options the rows of `spec` declare, spelled with hyphens, once each.
fn long_options(spec: &EngineSpec) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for flag in spec
        .knobs
        .iter()
        .flat_map(|decl| decl.flags.iter().chain(decl.off))
    {
        let name = flag.replace('_', "-");
        if flag.starts_with("--") && !found.contains(&name) {
            found.push(name);
        }
    }
    found
}

/// The options of `universe` that `name` is a proper prefix of (none when `name` is one of them).
fn prefixed_by<'a>(universe: &'a [String], name: &str) -> Vec<&'a String> {
    let probe = name.replace('_', "-");
    if name.len() <= 2 || universe.contains(&probe) {
        return Vec::new();
    }
    universe
        .iter()
        .filter(|flag| flag.starts_with(&probe))
        .collect()
}

/// What the engine reads the long option `name` as: with `_` as `-` where the engine takes it so
/// (`EngineSpec::long_option_underscores`), and a unique prefix of a declared option as that option
/// where the parser takes it so (`long_option_prefixes`). A prefix of several is the engine's
/// error and stays as written.
fn read_name(spec: &EngineSpec, universe: &[String], name: &str) -> String {
    let hyphenated = if spec.long_option_underscores {
        name.replace('_', "-")
    } else {
        name.to_owned()
    };
    if spec.long_option_prefixes
        && let [only] = prefixed_by(universe, name)[..]
    {
        return only.clone();
    }
    hyphenated
}

/// `args` with the long option names spelled the way the engine reads them: llama.cpp reads `_`
/// in the name of a `--` option as `-` (`--n_cpu_moe` is `--n-cpu-moe`), and an `argparse`
/// parser reads a unique prefix as the option (`--max-running` is `--max-running-requests`), so
/// for an engine that does either (`EngineSpec::long_option_underscores`, `long_option_prefixes`)
/// the names are matched in that form. Only the name part of a token that starts with `--`
/// changes (never an inline value), token for token, so the positions of a match are the
/// positions in `args`. Anything else is returned as it is.
pub(crate) fn as_read<'a>(spec: &EngineSpec, args: &'a [String]) -> Cow<'a, [String]> {
    if !(spec.long_option_underscores || spec.long_option_prefixes) {
        return Cow::Borrowed(args);
    }
    let universe = long_options(spec);
    let read = |arg: &String| -> String {
        if !arg.starts_with("--") {
            return arg.clone();
        }
        let name = arg.split_once('=').map_or(arg.as_str(), |(name, _)| name);
        format!("{}{}", read_name(spec, &universe, name), &arg[name.len()..])
    };
    let changed: Vec<String> = args.iter().map(read).collect();
    if changed == args {
        Cow::Borrowed(args)
    } else {
        Cow::Owned(changed)
    }
}

/// The carrier of `decl` that `args` state, if one does: an occurrence of the carrier's option
/// whose JSON object has the carrier's key. An object that cannot be read states the key when
/// `unreadable` says so: a lift is cautious and counts it, a render that would leave a typed
/// knob out does not, because it cannot see what the object says.
pub(crate) fn carrier_stated(
    decl: &KnobDecl,
    args: &[String],
    unreadable: bool,
) -> Option<&'static RawCarrier> {
    decl.carriers.iter().find(|carrier| {
        let found = option_occurrences(args, carrier.flags);
        found.iter().any(|(_, value)| {
            value.is_some_and(|text| has_key(text, carrier.key).unwrap_or(unreadable))
        })
    })
}

/// A note for each long option of the sources of a launch that is a prefix of several options of
/// the engine (see [`ambiguous_prefixes`]), once each.
pub(crate) fn abbreviation_notes(spec: &EngineSpec, sources: &Sources<'_>) -> Vec<PrecedenceNote> {
    let mut notes: Vec<PrecedenceNote> = Vec::new();
    let lists = [sources.row_args, sources.preset, sources.request];
    for option in lists.iter().flat_map(|args| ambiguous_prefixes(spec, args)) {
        let note = PrecedenceNote::AmbiguousAbbreviation { option };
        if !notes.contains(&note) {
            notes.push(note);
        }
    }
    notes
}

/// The long options of `args` that are a prefix of several options the rows declare, which an
/// `argparse` parser refuses, and which the rows therefore leave as written.
pub(crate) fn ambiguous_prefixes(spec: &EngineSpec, args: &[String]) -> Vec<String> {
    if !spec.long_option_prefixes {
        return Vec::new();
    }
    let universe = long_options(spec);
    let mut found: Vec<String> = Vec::new();
    for arg in args.iter().filter(|arg| arg.starts_with("--")) {
        let name = arg.split_once('=').map_or(arg.as_str(), |(name, _)| name);
        if prefixed_by(&universe, name).len() > 1 && !found.iter().any(|seen| seen == name) {
            found.push(name.to_owned());
        }
    }
    found
}

/// What `args` say about the knobs `spec` declares, without sources.
pub(crate) fn values_of(spec: &EngineSpec, args: &[String]) -> Vec<KnobValue> {
    read_source(spec, args, KnobSource::Default)
        .into_iter()
        .map(|reading| KnobValue {
            knob: reading.knob,
            field: reading.field,
            value: reading.value,
        })
        .collect()
}

/// What the row's key states for `decl`.
fn row_key_value(decl: &KnobDecl, keys: &RowKeys<'_>) -> Option<String> {
    match decl.row_key? {
        RowKey::Context => keys.context.map(|context| context.to_string()),
        RowKey::Mmproj => keys.mmproj.map(str::to_owned),
    }
}

/// Everything the sources state for `decl`, lowest rank first.
struct Stated {
    /// The row's key, the row's arguments, the preset's, the request's. Within one list of
    /// arguments the declaration's precedence has already chosen.
    readings: Vec<Reading>,
    /// The first reading is the row's key, which is no token a command could carry.
    keyed: bool,
}

fn stated(decl: &KnobDecl, sources: &Sources<'_>) -> Stated {
    let key = row_key_value(decl, &sources.row_keys);
    let keyed = key.is_some();
    let mut found: Vec<Reading> = key
        .into_iter()
        .map(|value| Reading::new(decl, value, KnobSource::Raw))
        .collect();
    let lists = [
        (sources.typed_row, KnobSource::Row),
        (sources.row_args, KnobSource::Raw),
        (sources.preset, KnobSource::Preset),
        (sources.request, KnobSource::Request),
    ];
    for (args, source) in lists {
        found.extend(read_decl(decl, args, source));
    }
    Stated {
        readings: found,
        keyed,
    }
}

/// What the sources of a launch say together: for each declared field the reading of the
/// highest source that states it (the request, else the preset, else the row's arguments, else
/// its key), or every reading in order for a field that accumulates.
pub(crate) fn merge(spec: &EngineSpec, sources: &Sources<'_>) -> ResolvedKnobs {
    let sources = as_read_sources(spec, sources);
    let mut merged = ResolvedKnobs::default();
    for decl in spec.knobs {
        let mut found = stated(decl, &sources.view()).readings;
        if decl.precedence != Precedence::Accumulate {
            found = found.pop().into_iter().collect();
        }
        merged.readings.extend(found);
    }
    merged
}

/// The four lists of a `Sources`, as the engine reads their option names.
struct ReadSources<'a> {
    typed_row: Cow<'a, [String]>,
    row_args: Cow<'a, [String]>,
    preset: Cow<'a, [String]>,
    request: Cow<'a, [String]>,
    row_keys: RowKeys<'a>,
}

fn as_read_sources<'a>(spec: &EngineSpec, sources: &Sources<'a>) -> ReadSources<'a> {
    ReadSources {
        typed_row: as_read(spec, sources.typed_row),
        row_args: as_read(spec, sources.row_args),
        preset: as_read(spec, sources.preset),
        request: as_read(spec, sources.request),
        row_keys: sources.row_keys,
    }
}

impl ReadSources<'_> {
    fn view(&self) -> Sources<'_> {
        Sources {
            typed_row: &self.typed_row,
            row_args: &self.row_args,
            row_keys: self.row_keys,
            preset: &self.preset,
            request: &self.request,
        }
    }
}

/// The stated reading that `value` of the built command is attributed to: the highest source that
/// stated it and is not attributed yet, or for an accumulating field the first one in order.
fn attribute(decl: &KnobDecl, stated: &[Reading], used: &[bool], value: &str) -> Option<usize> {
    let mut candidates =
        (0..stated.len()).filter(|&index| !used[index] && stated[index].value == value);
    match decl.precedence {
        Precedence::Accumulate => candidates.next(),
        Precedence::FirstWins | Precedence::LastWins => candidates.next_back(),
    }
}

/// What the built command reads of `decl`, and which readings the sources stated that the
/// command does not carry.
fn settle(decl: &KnobDecl, stated: &Stated, built_args: &[String]) -> (Vec<Reading>, Vec<Reading>) {
    let found = occurrences(decl, built_args);
    let key_overridden = stated.keyed && stated.readings.len() > 1;
    let stated = stated.readings.as_slice();
    let mut used = vec![false; stated.len()];
    let mut readings = Vec::new();
    for value in pick(decl.precedence, &found) {
        let from = attribute(decl, stated, &used, &value);
        if let Some(index) = from {
            used[index] = true;
        }
        let source = from.map_or(KnobSource::Default, |index| stated[index].source);
        readings.push(Reading::new(decl, value, source));
    }
    if let (true, Some(default)) = (readings.is_empty(), decl.default) {
        readings.push(Reading::new(decl, default.to_owned(), KnobSource::Default));
    }
    let carried = |value: &String| found.iter().flatten().any(|present| present == value);
    // A row key is no token: once a higher source states the field it is overridden, not dropped.
    let dropped = stated
        .iter()
        .enumerate()
        .filter(|(index, reading)| !(carried(&reading.value) || key_overridden && *index == 0))
        .map(|(_, reading)| reading.clone())
        .collect();
    (readings, dropped)
}

/// The readings of the command the adapter built, which is what the server will be given, with
/// the source of each and the readings the command lacks. A value is attributed to the highest
/// source that stated it. When two sources state the very value the command carries once, the
/// command alone cannot say which one it came from: the higher one is credited, unless the
/// caller leaves the other out of `sources`.
pub(crate) fn of_built(
    spec: &EngineSpec,
    sources: &Sources<'_>,
    built_args: &[String],
) -> ResolvedKnobs {
    let mut settled = ResolvedKnobs::default();
    let sources = as_read_sources(spec, sources);
    let built_args = as_read(spec, built_args);
    for decl in spec.knobs {
        let (readings, dropped) = settle(decl, &stated(decl, &sources.view()), &built_args);
        settled.readings.extend(readings);
        settled.dropped.extend(dropped);
    }
    settled
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend_kind::BackendKind;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(ToString::to_string).collect()
    }

    /// One row of every value rule, a first-wins context with a row key, an accumulating field,
    /// a switch with an off spelling, a field that is only a row key plus an off spelling and a
    /// field with a default, on an engine that is otherwise vLLM's.
    const SYNTHETIC: &[KnobDecl] = &[
        KnobDecl {
            precedence: Precedence::FirstWins,
            row_key: Some(RowKey::Context),
            ..KnobDecl::new(
                Knob::Slots,
                "context",
                &["-c", "--ctx-size"],
                ValueRule::UInt { min: 1, max: None },
            )
        },
        KnobDecl::new(
            Knob::Slots,
            "count",
            &["--parallel", "-np"],
            ValueRule::UInt {
                min: 1,
                max: Some(8),
            },
        ),
        KnobDecl::new(
            Knob::Sampling,
            "temperature",
            &["--temp"],
            ValueRule::Float { min: 0.0, max: 2.0 },
        ),
        KnobDecl::new(
            Knob::Reasoning,
            "mode",
            &["--reasoning"],
            ValueRule::OneOf(&["on", "off"]),
        ),
        KnobDecl {
            off: &["--no-kv-unified"],
            ..KnobDecl::new(
                Knob::Slots,
                "unified",
                &["--kv-unified", "-kvu"],
                ValueRule::Flag,
            )
        },
        KnobDecl::new(
            Knob::Reasoning,
            "budget",
            &["--budget"],
            ValueRule::UIntBelowContext,
        ),
        KnobDecl::new(
            Knob::Kv,
            "resident",
            &["--resident"],
            ValueRule::UIntAtMostContext,
        ),
        KnobDecl::new(Knob::Reasoning, "template", &["--kwargs"], ValueRule::Text),
        KnobDecl {
            precedence: Precedence::Accumulate,
            ..KnobDecl::new(
                Knob::Slots,
                "tensors",
                &["-ot", "--override-tensor"],
                ValueRule::Text,
            )
        },
        KnobDecl {
            off: &["--no-mmproj"],
            row_key: Some(RowKey::Mmproj),
            ..KnobDecl::new(Knob::Slots, "mmproj", &[], ValueRule::Text)
        },
        KnobDecl {
            default: Some("4"),
            ..KnobDecl::new(Knob::Slots, "running", &["--running"], ValueRule::NonEmpty)
        },
    ];

    fn synthetic() -> EngineSpec {
        EngineSpec {
            knobs: SYNTHETIC,
            ..*BackendKind::Vllm.spec()
        }
    }

    fn vllm() -> &'static EngineSpec {
        BackendKind::Vllm.spec()
    }

    fn field_values(readings: &[Reading]) -> Vec<(&'static str, &str)> {
        readings
            .iter()
            .map(|reading| (reading.field, reading.value.as_str()))
            .collect()
    }

    fn sourced(readings: &[Reading]) -> Vec<(&'static str, &str, KnobSource)> {
        readings
            .iter()
            .map(|reading| (reading.field, reading.value.as_str(), reading.source))
            .collect()
    }

    #[test]
    fn a_float_keeps_its_spelling() {
        let readings = read_source(
            &synthetic(),
            &args(&["--temp", "0.80", "--parallel", "04"]),
            KnobSource::Raw,
        );
        assert_eq!(
            field_values(&readings),
            [("count", "04"), ("temperature", "0.80")]
        );
    }

    #[test]
    fn inline_and_repeated_forms_are_read_last_wins() {
        let list = args(&[
            "--max-num-seqs",
            "4",
            "--max_num_seqs=8",
            "--kv-cache-dtype",
            "fp8",
            "--kv-cache-dtype=auto",
        ]);
        let readings = read_source(vllm(), &list, KnobSource::Request);
        assert_eq!(field_values(&readings), [("count", "8"), ("dtype", "auto")]);
        assert!(readings.iter().all(|r| r.source == KnobSource::Request));
        // The reverse order reads the other way round: the position decides, not the spelling.
        let reversed = args(&["--max-num-seqs=8", "--max_num_seqs", "4"]);
        let count = read_source(vllm(), &reversed, KnobSource::Raw);
        assert_eq!(field_values(&count), [("count", "4")]);
    }

    #[test]
    fn every_vllm_flag_reads_in_its_underscore_twin() {
        for decl in vllm().knobs {
            let hyphenated = decl
                .flags
                .iter()
                .filter(|flag| flag.trim_start_matches('-').contains('-'));
            for flag in hyphenated {
                let twin = format!("--{}", flag.trim_start_matches('-').replace('-', "_"));
                assert!(decl.flags.contains(&twin.as_str()), "{flag} has no twin");
                let inline = [format!("{twin}=x"), format!("{flag}=y")];
                let readings = read_source(vllm(), &inline, KnobSource::Raw);
                assert_eq!(field_values(&readings), [(decl.field, "y")], "{flag}");
                let spaced = [twin.clone(), "z".to_owned()];
                let readings = read_source(vllm(), &spaced, KnobSource::Raw);
                assert_eq!(field_values(&readings), [(decl.field, "z")], "{twin}");
            }
        }
    }

    #[test]
    fn a_first_wins_field_reads_the_first_occurrence_and_the_others_the_last() {
        let list = args(&["-c", "8", "--ctx-size=16", "--parallel", "1", "-np", "2"]);
        let readings = read_source(&synthetic(), &list, KnobSource::Raw);
        assert_eq!(field_values(&readings), [("context", "8"), ("count", "2")]);
    }

    #[test]
    fn an_accumulating_field_reads_every_occurrence_in_order() {
        let row = args(&["-ot", "A", "--override-tensor=B"]);
        let request = args(&["-ot", "C"]);
        let own = read_source(&synthetic(), &row, KnobSource::Raw);
        assert_eq!(field_values(&own), [("tensors", "A"), ("tensors", "B")]);
        let merged = merge(
            &synthetic(),
            &Sources {
                row_args: &row,
                request: &request,
                ..Sources::default()
            },
        );
        assert_eq!(
            sourced(&merged.readings),
            [
                ("tensors", "A", KnobSource::Raw),
                ("tensors", "B", KnobSource::Raw),
                ("tensors", "C", KnobSource::Request),
            ]
        );
    }

    #[test]
    fn a_switch_reads_on_or_off_and_the_later_spelling_wins() {
        let read = |list: &[&str]| {
            let readings = read_source(&synthetic(), &args(list), KnobSource::Raw);
            readings
                .iter()
                .map(|reading| (reading.field, reading.value.clone()))
                .collect::<Vec<_>>()
        };
        let unified = |value: &str| vec![("unified", value.to_owned())];
        assert_eq!(read(&["-kvu"]), unified("on"));
        assert_eq!(read(&["--kv-unified"]), unified("on"));
        assert_eq!(read(&["--no-kv-unified"]), unified("off"));
        assert_eq!(read(&["-kvu", "--no-kv-unified"]), unified("off"));
        assert_eq!(read(&["--no-kv-unified", "--kv-unified"]), unified("on"));
        // A standing flag never takes the next argument, and only the exact token counts.
        let with_count = read(&["-kvu", "--parallel", "2"]);
        assert_eq!(
            with_count,
            [("count", "2".to_owned()), ("unified", "on".to_owned())]
        );
        assert!(read(&["--kv-unified=1"]).is_empty());
    }

    #[test]
    fn an_off_spelling_overrides_a_row_key_and_neither_reads_nothing() {
        let keyed = |list: &[&str], mmproj| {
            let row = args(list);
            let sources = Sources {
                row_args: &row,
                row_keys: RowKeys {
                    mmproj,
                    ..RowKeys::default()
                },
                ..Sources::default()
            };
            let merged = merge(&synthetic(), &sources);
            sourced(&merged.readings)
                .into_iter()
                .map(|(field, value, source)| (field, value.to_owned(), source))
                .collect::<Vec<_>>()
        };
        let path = Some("vision/mmproj.gguf");
        let raw = |value: &str| vec![("mmproj", value.to_owned(), KnobSource::Raw)];
        assert_eq!(keyed(&[], path), raw("vision/mmproj.gguf"));
        assert_eq!(keyed(&["--no-mmproj"], path), raw("off"));
        assert_eq!(keyed(&["--no-mmproj"], None), raw("off"));
        assert!(keyed(&[], None).is_empty());
    }

    #[test]
    fn an_unknown_flag_has_no_reading_and_is_never_refused() {
        let list = args(&[
            "--tensor-parallel-size",
            "2",
            "--max-model-len-extra=9",
            "--dtype",
            "bfloat16",
            "--enforce-eager",
        ]);
        assert!(read_source(vllm(), &list, KnobSource::Raw).is_empty());
        let sources = Sources {
            row_args: &list,
            preset: &list,
            request: &list,
            ..Sources::default()
        };
        assert_eq!(merge(vllm(), &sources), ResolvedKnobs::default());
        assert_eq!(of_built(vllm(), &sources, &list), ResolvedKnobs::default());
    }

    #[test]
    fn a_value_outside_its_rule_is_still_read_as_written() {
        let list = args(&[
            "--temp",
            "9.5",
            "--parallel",
            "99",
            "--reasoning",
            "maybe",
            "--budget",
            "0",
            "--resident",
            "-3",
            "--kwargs",
            r#"{"enable_thinking":false}"#,
        ]);
        let readings = read_source(&synthetic(), &list, KnobSource::Raw);
        assert_eq!(
            field_values(&readings),
            [
                ("count", "99"),
                ("temperature", "9.5"),
                ("mode", "maybe"),
                ("budget", "0"),
                ("resident", "-3"),
                ("template", r#"{"enable_thinking":false}"#),
            ]
        );
    }

    #[test]
    fn a_value_flag_with_nothing_after_it_has_no_reading() {
        let readings = read_source(vllm(), &args(&["--max-num-seqs"]), KnobSource::Raw);
        assert!(readings.is_empty());
    }

    #[test]
    fn the_highest_source_wins_each_field_and_the_row_key_ranks_below_its_arguments() {
        let row = args(&["-c", "100", "--parallel", "2", "--kv-unified"]);
        let preset = args(&["-c", "200", "-c", "250", "--parallel", "3"]);
        let request = args(&["--parallel", "4", "--parallel", "5"]);
        let keys = RowKeys {
            context: Some(50),
            ..RowKeys::default()
        };
        let all = Sources {
            row_args: &row,
            row_keys: keys,
            preset: &preset,
            request: &request,
            ..Sources::default()
        };
        assert_eq!(
            sourced(&merge(&synthetic(), &all).readings),
            [
                ("context", "200", KnobSource::Preset),
                ("count", "5", KnobSource::Request),
                ("unified", "on", KnobSource::Raw),
            ]
        );
        let row_only = Sources {
            row_args: &row,
            row_keys: keys,
            ..Sources::default()
        };
        let merged = merge(&synthetic(), &row_only);
        assert_eq!(
            sourced(&merged.readings)[0],
            ("context", "100", KnobSource::Raw)
        );
        let key_only = Sources {
            row_keys: keys,
            ..Sources::default()
        };
        let merged = merge(&synthetic(), &key_only);
        assert_eq!(
            sourced(&merged.readings),
            [("context", "50", KnobSource::Raw)]
        );
    }

    #[test]
    fn a_built_command_attributes_each_value_to_the_source_that_stated_it() {
        let row = args(&["--max-num-seqs", "16"]);
        let request = args(&["--kv-cache-dtype=fp8"]);
        let sources = Sources {
            row_args: &row,
            request: &request,
            ..Sources::default()
        };
        let built = args(&[
            "serve",
            "m",
            "--max-model-len",
            "4096",
            "--max-num-seqs",
            "16",
            "--kv-cache-dtype=fp8",
        ]);
        let settled = of_built(vllm(), &sources, &built);
        assert_eq!(
            sourced(&settled.readings),
            [
                ("ceiling", "4096", KnobSource::Default),
                ("count", "16", KnobSource::Raw),
                ("dtype", "fp8", KnobSource::Request),
            ]
        );
        assert!(settled.dropped.is_empty());
    }

    #[test]
    fn a_stated_reading_the_command_does_not_carry_is_dropped() {
        // The preset states 16, the row 8; the adapter passes on the row's only.
        let row = args(&["--max-num-seqs", "8"]);
        let preset = args(&["--max-num-seqs", "16"]);
        let sources = Sources {
            row_args: &row,
            preset: &preset,
            ..Sources::default()
        };
        let settled = of_built(vllm(), &sources, &args(&["serve", "--max-num-seqs", "8"]));
        assert_eq!(
            sourced(&settled.readings),
            [("count", "8", KnobSource::Raw)]
        );
        assert_eq!(
            sourced(&settled.dropped),
            [("count", "16", KnobSource::Preset)]
        );
        // Where the preset is the only one to state it, nothing reads it either.
        let only = Sources {
            preset: &preset,
            ..Sources::default()
        };
        let settled = of_built(vllm(), &only, &args(&["serve"]));
        assert!(settled.readings.is_empty());
        assert_eq!(
            sourced(&settled.dropped),
            [("count", "16", KnobSource::Preset)]
        );
    }

    #[test]
    fn a_shadowed_reading_the_command_carries_is_not_dropped() {
        let row = args(&["--max-num-seqs", "8"]);
        let preset = args(&["--max-num-seqs", "16"]);
        let sources = Sources {
            row_args: &row,
            preset: &preset,
            ..Sources::default()
        };
        let built = args(&["--max-num-seqs", "8", "--max-num-seqs", "16"]);
        let settled = of_built(vllm(), &sources, &built);
        assert_eq!(
            sourced(&settled.readings),
            [("count", "16", KnobSource::Preset)]
        );
        assert!(settled.dropped.is_empty());
    }

    #[test]
    fn a_row_key_a_higher_source_overrides_is_not_dropped() {
        let keys = RowKeys {
            context: Some(4096),
            ..RowKeys::default()
        };
        let context = |sources: &Sources<'_>, built: &[&str]| {
            let settled = of_built(&synthetic(), sources, &args(built));
            let read = settled
                .readings
                .into_iter()
                .filter(|reading| reading.field == "context")
                .map(|reading| (reading.value, reading.source))
                .collect::<Vec<_>>();
            (read, settled.dropped)
        };
        let preset = args(&["-c", "8192"]);
        let with_preset = Sources {
            row_keys: keys,
            preset: &preset,
            ..Sources::default()
        };
        let (read, dropped) = context(&with_preset, &["-c", "8192"]);
        assert_eq!(read, [("8192".to_owned(), KnobSource::Preset)]);
        assert!(dropped.is_empty());
        // Carried by value, the key is the source; alone and absent from the command, it is dropped.
        let key_only = Sources {
            row_keys: keys,
            ..Sources::default()
        };
        let (read, dropped) = context(&key_only, &["-c", "4096"]);
        assert_eq!(read, [("4096".to_owned(), KnobSource::Raw)]);
        assert!(dropped.is_empty());
        let (read, dropped) = context(&key_only, &[]);
        assert!(read.is_empty());
        assert_eq!(sourced(&dropped), [("context", "4096", KnobSource::Raw)]);
    }

    #[test]
    fn a_note_reads_as_a_sentence_with_its_reason() {
        let note = |reason| PrecedenceNote::PresetArgumentIgnored {
            preset: "fast".to_owned(),
            option: "-c".to_owned(),
            reason,
        };
        let text = |reason| note(reason).to_string();
        assert_eq!(
            text(IgnoredBecause::Backend("vLLM")),
            "preset `fast` argument `-c` is ignored by vLLM (set it in the row's `args`)"
        );
        assert_eq!(
            text(IgnoredBecause::OverriddenBy("--max_model_len".to_owned())),
            "preset `fast` argument `-c` is not used: the row or the request sets `--max_model_len` itself"
        );
        assert_eq!(
            text(IgnoredBecause::Repeated),
            "preset `fast` argument `-c` is not used: an earlier context option of the preset counts"
        );
        assert_eq!(
            text(IgnoredBecause::NotANumber),
            "preset `fast` argument `-c` is not used: its value is not a number"
        );
    }

    #[test]
    fn a_value_the_adapter_changed_reads_as_the_built_one_from_default() {
        let preset = args(&["--max-model-len", "1000"]);
        let sources = Sources {
            preset: &preset,
            ..Sources::default()
        };
        let settled = of_built(vllm(), &sources, &args(&["--max-model-len", "2000"]));
        assert_eq!(
            sourced(&settled.readings),
            [("ceiling", "2000", KnobSource::Default)]
        );
        assert_eq!(
            sourced(&settled.dropped),
            [("ceiling", "1000", KnobSource::Preset)]
        );
    }

    #[test]
    fn accumulated_occurrences_are_attributed_in_order() {
        let row = args(&["-ot", "A"]);
        let request = args(&["-ot", "C"]);
        let sources = Sources {
            row_args: &row,
            request: &request,
            ..Sources::default()
        };
        let built = args(&["-ot", "A", "-ot", "B", "-ot", "C"]);
        let settled = of_built(&synthetic(), &sources, &built);
        let tensors: Vec<_> = sourced(&settled.readings)
            .into_iter()
            .filter(|(field, ..)| *field == "tensors")
            .collect();
        assert_eq!(
            tensors,
            [
                ("tensors", "A", KnobSource::Raw),
                ("tensors", "B", KnobSource::Default),
                ("tensors", "C", KnobSource::Request),
            ]
        );
    }

    #[test]
    fn a_declared_default_reads_only_when_nothing_is_in_the_command() {
        let running = |built: &[&str]| {
            let settled = of_built(&synthetic(), &Sources::default(), &args(built));
            settled
                .readings
                .into_iter()
                .filter(|reading| reading.field == "running")
                .map(|reading| (reading.value, reading.source))
                .collect::<Vec<_>>()
        };
        assert_eq!(running(&[]), [("4".to_owned(), KnobSource::Default)]);
        assert_eq!(
            running(&["--running", "2"]),
            [("2".to_owned(), KnobSource::Default)]
        );
        // A command carries no default; the facts do not invent one.
        let values = values_of(&synthetic(), &[]);
        assert!(values.iter().all(|value| value.field != "running"));
    }

    #[test]
    fn the_facts_are_the_readings_of_the_built_command_without_sources() {
        let built = args(&["serve", "--max-num-seqs", "8", "--generation-config=vllm"]);
        let values = values_of(vllm(), &built);
        let readings = read_source(vllm(), &built, KnobSource::Raw);
        assert_eq!(values.len(), 2);
        assert_eq!(values.len(), readings.len());
        for (value, reading) in values.iter().zip(&readings) {
            assert_eq!(
                (value.knob, value.field, &value.value),
                (reading.knob, reading.field, &reading.value)
            );
        }
    }

    /// `-c` is in the rows of llama.cpp and `--max-model-len` in vLLM's, and in no row of any other
    /// engine: they read nothing there, and the only reading an engine has of such a command is
    /// the declared default of a row.
    #[test]
    fn foreign_options_read_nothing_on_an_engine_whose_rows_do_not_list_them() {
        let list = args(&["-c", "8", "--max-model-len", "4"]);
        let sources = Sources {
            row_args: &list,
            preset: &list,
            request: &list,
            ..Sources::default()
        };
        for kind in BackendKind::ALL
            .into_iter()
            .filter(|kind| !matches!(kind, BackendKind::Vllm | BackendKind::LlamaCpp))
        {
            let spec = kind.spec();
            assert!(read_source(spec, &list, KnobSource::Raw).is_empty());
            assert!(values_of(spec, &list).is_empty());
            assert_eq!(merge(spec, &sources), ResolvedKnobs::default());
            let built = of_built(spec, &sources, &list);
            assert!(built.dropped.is_empty() && built.precedence.is_empty());
            let defaults: Vec<&str> = spec.knobs.iter().filter_map(|decl| decl.default).collect();
            let read: Vec<&str> = built.readings.iter().map(|r| r.value.as_str()).collect();
            assert_eq!(read, defaults, "{}", kind.as_str());
            assert!(
                built
                    .readings
                    .iter()
                    .all(|r| r.source == KnobSource::Default)
            );
            if defaults.is_empty() {
                assert_eq!(built, ResolvedKnobs::default(), "{}", kind.as_str());
            }
        }
    }
}
