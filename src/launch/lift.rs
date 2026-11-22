//! The lift of raw arguments into the typed profile. A lift changes only the spelling
//! of a row, never what the engine does; where it cannot show that it refuses.
//!
//! An edit of one field moves its whole group (the `closure`, followed to its end: `kv.v` lifts
//! `kv.k`, the slots lift their three fields) out of the row's `args` and into the profile. Every
//! occurrence of a lifted flag leaves, in any spelling; every other token keeps value and place.
//! A token the profile has no word for stays raw, and so does a field whose order the typed
//! render cannot reproduce (`ordered`) or that a raw argument of another name sets too
//! (`carriers`); editing such a field is refused. A slot count the row does not state is the
//! engine's, and a lift never states it. A JSON object argument is edited key by key.
//! Lifting writes nothing: the caller renders the result and shows it first (Q9). The opposite
//! move, a field that leaves the row, is [`unset`].
//!
//! A leaf of the catalog and of the backend adapters: it names `backend_kind` and the profile.

use super::argv::{option_occurrences, wrapped_occurrences};
use super::json_keys::set_keys;
use super::knobs::{PrecedenceNote, RowKeys, ambiguous_prefixes, as_read, carrier_stated};
use super::resolve::{CELLS, Cell, cell_of, tokens_of};
use crate::backend_kind::capabilities::SlotContext;
use crate::backend_kind::engine::EngineSpec;
use crate::backend_kind::knobs::{Knob, KnobDecl, Precedence, RowKey, ValueRule};
use crate::config::schema_v2::SlotPolicy;
use crate::config::{ModelConfig, Profile};
use std::borrow::Cow;

mod unset;

pub(crate) use unset::unset;

/// The edit of one declared field. `value` is written the way the profile or the engine writes it
/// (`mtp` or `draft-mtp`, `fit` or `on`); the field's `ValueRule` judges the engine's spelling.
/// An edit of the slots' `context` states the context of one slot, the figure the profile keeps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct KnobEdit {
    pub(crate) knob: Knob,
    pub(crate) field: &'static str,
    pub(crate) value: String,
}

/// What a lift left of the row and what it took.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LiftResult {
    /// The row's arguments without the tokens that were lifted, in their order.
    pub(crate) args: Vec<String>,
    /// What left `args`, one entry per occurrence as it was written, in the order of `args`, and
    /// the row's `context` key when the profile now states it.
    pub(crate) lifted: Vec<String>,
    /// The row's `context` key, when its figure moved into the profile (`context_per_slot`): the
    /// key has to leave the row, which may state one of the two.
    pub(crate) context: Option<u32>,
    /// Raw arguments that overrode a typed value, which the lift took over.
    pub(crate) notes: Vec<PrecedenceNote>,
    /// The fields of the profile the lift set, in the order it set them: the edited field and
    /// every field it lifted with it. A caller that writes the profile into a file writes these
    /// and nothing else.
    pub(crate) writes: Vec<ProfileWrite>,
}

/// One field of the profile that a lift set: the name the catalog gives it (`sampling.temperature`,
/// `slots`) and the profile's words for the value, as the field's cell reads them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProfileWrite {
    pub(crate) field: &'static str,
    pub(crate) words: Vec<String>,
    /// The field is a list (a flag that repeats): `words` are its items, in order.
    pub(crate) list: bool,
}

impl LiftResult {
    /// The row `model` once the lift is written: the profile, the arguments that stay and the
    /// context the profile works out to. Rendering it (`RenderInput::of`) shows the launch the
    /// edit would give, before anything is written.
    pub(crate) fn edited_row(&self, model: &ModelConfig, profile: &Profile) -> ModelConfig {
        let context = profile
            .v1_context(model.backend_kind(), &self.args)
            .unwrap_or(model.context);
        ModelConfig {
            args: self.args.clone(),
            profile: Some(profile.clone()),
            context,
            ..model.clone()
        }
    }
}

/// Why an edit could not be made.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum LiftError {
    #[error("{knob:?} has no field `{field}` on this engine")]
    UnknownField { knob: Knob, field: &'static str },
    #[error("`{value}` is not a value of `{field}`")]
    ValueRefused { field: &'static str, value: String },
    #[error("`{field}` has no place in the typed profile")]
    NoTypedForm { field: &'static str },
    #[error(
        "`{field}` cannot be written in the order its options have in `args` (the first rule that matches a tensor decides): edit `args`"
    )]
    OrderNotRepresentable { field: &'static str },
    #[error(
        "`{field}` is also set by `{option}` in `args`, and the later of the two wins: edit `args`"
    )]
    CarrierInTail {
        field: &'static str,
        option: &'static str,
    },
    #[error(
        "the row states no slot count, so the server picks it; state the count first (edit `slots`)"
    )]
    SlotCountUnstated,
    #[error("the slot count in `args` is not a count the server accepts: edit `args`")]
    SlotCountUnreadable,
    #[error(
        "`{field}` is set by `{option}` in `args`, which outranks the preset's context where the profile's figure would not: state the context with the row's `context` key"
    )]
    RawOutranksKey {
        field: &'static str,
        option: &'static str,
    },
    #[error(
        "`{option}` in `args` is a prefix of several options of the engine, one of them `{field}`'s: edit `args`"
    )]
    AmbiguousAbbreviation { field: &'static str, option: String },
}

/// The refusal of an edit as data: `code` is one stable word per reason, `field` and `option` the
/// names the window's words fill, and `text` the sentence the command line prints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Refusal {
    /// The reason as a stable word: `unknown_field`, `value_refused`, `no_typed_form`,
    /// `order_not_representable`, `carrier_in_tail`, `slot_count_unstated`,
    /// `slot_count_unreadable`, `raw_outranks_key`, `ambiguous_abbreviation`.
    pub(crate) code: &'static str,
    /// The profile field the sentence names, when it names one.
    pub(crate) field: Option<String>,
    /// The raw option the sentence names, when it names one.
    pub(crate) option: Option<String>,
    /// The library's own sentence, for a code the window has no words of its own for.
    pub(crate) text: String,
}

impl LiftError {
    /// The refusal as data a front end words in its own language (PL1): the window answers a German
    /// page in German and keeps `text` for a code it has no words for. One `code` per variant, and
    /// `text` is this error's own `Display`, so a refusal reads as it always did.
    pub(crate) fn refusal(&self) -> Refusal {
        let (code, field, option) = match self {
            Self::UnknownField { field, .. } => ("unknown_field", Some((*field).to_owned()), None),
            Self::ValueRefused { field, .. } => ("value_refused", Some((*field).to_owned()), None),
            Self::NoTypedForm { field } => ("no_typed_form", Some((*field).to_owned()), None),
            Self::OrderNotRepresentable { field } => {
                ("order_not_representable", Some((*field).to_owned()), None)
            }
            Self::CarrierInTail { field, option } => (
                "carrier_in_tail",
                Some((*field).to_owned()),
                Some((*option).to_owned()),
            ),
            Self::SlotCountUnstated => ("slot_count_unstated", None, None),
            Self::SlotCountUnreadable => ("slot_count_unreadable", None, None),
            Self::RawOutranksKey { field, option } => (
                "raw_outranks_key",
                Some((*field).to_owned()),
                Some((*option).to_owned()),
            ),
            Self::AmbiguousAbbreviation { field, option } => (
                "ambiguous_abbreviation",
                Some((*field).to_owned()),
                Some(option.clone()),
            ),
        };
        Refusal {
            code,
            field,
            option,
            text: self.to_string(),
        }
    }
}

/// A run of the row's arguments that one occurrence of a field takes.
struct Span {
    start: usize,
    len: usize,
    /// What the occurrence reads: the token after the flag or after the `=`, `on` or `off` for a
    /// flag that stands alone. `None` for a flag with nothing after it.
    value: Option<String>,
}

/// The occurrences of the field `decl` in `args` (the arguments as the engine reads their option
/// names), in argument order.
fn spans_of(decl: &KnobDecl, args: &[String]) -> Vec<Span> {
    let standing = |names: &[&str], reads: &str| -> Vec<Span> {
        args.iter()
            .enumerate()
            .filter(|(_, arg)| names.contains(&arg.as_str()))
            .map(|(start, _)| Span {
                start,
                len: 1,
                value: Some(reads.to_owned()),
            })
            .collect()
    };
    let mut spans = standing(decl.off, "off");
    if let Some(wrapper) = decl.wrapper {
        spans.extend(
            wrapped_occurrences(args, wrapper, decl.flags)
                .into_iter()
                .map(|one| Span {
                    start: one.start,
                    len: one.len,
                    value: one.value.map(str::to_owned),
                }),
        );
    } else if decl.value == ValueRule::Flag {
        spans.extend(standing(decl.flags, "on"));
    } else {
        for (start, value) in option_occurrences(args, decl.flags) {
            let split = args
                .get(start)
                .is_some_and(|arg| decl.flags.contains(&arg.as_str()));
            spans.push(Span {
                start,
                len: if split && value.is_some() { 2 } else { 1 },
                value: value.map(str::to_owned),
            });
        }
    }
    spans.sort_by_key(|span| span.start);
    spans
}

/// The values of `spans` that count, by the field's precedence.
fn counted(decl: &KnobDecl, spans: &[Span]) -> Vec<String> {
    let one = |span: Option<&Span>| -> Vec<String> {
        span.and_then(|span| span.value.clone())
            .into_iter()
            .collect()
    };
    match decl.precedence {
        Precedence::FirstWins => one(spans.first()),
        Precedence::LastWins => one(spans.last()),
        Precedence::Accumulate => spans.iter().filter_map(|span| span.value.clone()).collect(),
    }
}

/// The fields of the knob of `decl` that an edit of `decl` lifts: its `closure`, and the closure
/// of each of those, in the order the spec declares them.
fn group_of(spec: &EngineSpec, decl: &KnobDecl) -> Vec<&'static KnobDecl> {
    let mut names = vec![decl.field];
    let mut index = 0;
    while let Some(name) = names.get(index).copied() {
        index += 1;
        let declared = spec
            .knobs
            .iter()
            .find(|other| (other.knob, other.field) == (decl.knob, name));
        for next in declared.into_iter().flat_map(|other| other.closure) {
            if !names.contains(next) {
                names.push(next);
            }
        }
    }
    spec.knobs
        .iter()
        .filter(|other| other.knob == decl.knob && names.contains(&other.field))
        .collect()
}

/// An edit, checked: the field it names and the profile's word for the value.
struct Edit {
    field: &'static str,
    word: String,
}

fn check_edit(
    decl: &KnobDecl,
    cell: Option<&Cell>,
    edit: &KnobEdit,
    context: u32,
) -> Result<Edit, LiftError> {
    let written = decl.engine_word(&edit.value);
    // An empty engine word says the option is left out: the engine has no spelling for it.
    let accepted = if written.is_empty() {
        true
    } else if decl.value == ValueRule::Flag {
        matches!(written, "on" | "off")
    } else {
        decl.value.accepts(written, decl.typed_context(context))
    };
    let word = decl.profile_word(written).to_owned();
    let typed = cell.is_none_or(|cell| (cell.take)(&mut Profile::default(), &word));
    if accepted && typed {
        Ok(Edit {
            field: edit.field,
            word,
        })
    } else {
        Err(LiftError::ValueRefused {
            field: edit.field,
            value: edit.value.clone(),
        })
    }
}

/// The three fields that state how a launch splits its context between slots.
struct SlotDecls {
    context: &'static KnobDecl,
    count: &'static KnobDecl,
    unified: &'static KnobDecl,
    /// The server pads the context of one slot to a whole number of these tokens.
    block_tokens: u32,
}

impl SlotDecls {
    /// The three fields, for an engine that divides its context between slots and declares them.
    fn of(spec: &EngineSpec, decl: &KnobDecl) -> Option<Self> {
        let SlotContext::SplitEvenly { block_tokens, .. } = spec.caps.slot_context else {
            return None;
        };
        if decl.knob != Knob::Slots {
            return None;
        }
        let find = |field: &str| {
            spec.knobs
                .iter()
                .find(|other| (other.knob, other.field) == (Knob::Slots, field))
        };
        Some(Self {
            context: find("context")?,
            count: find("count")?,
            unified: find("unified")?,
            block_tokens,
        })
    }

    fn holds(&self, field: &str) -> bool {
        [self.context, self.count, self.unified]
            .iter()
            .any(|decl| decl.field == field)
    }
}

/// The occurrences of the three slot fields in the row.
struct SlotSpans {
    count: Vec<Span>,
    unified: Vec<Span>,
    context: Vec<Span>,
}

/// The slots as the profile states them.
struct Slots {
    count: u32,
    /// One KV pool for all slots, else an even split.
    pooled: bool,
    /// The context of one slot, when the total makes a whole figure of it.
    per_slot: Option<u32>,
}

/// What a row's `-np` states.
enum Stated {
    Nothing,
    /// The server's own count: `-1`, or any number that is not positive.
    Auto,
    Count(u32),
    Unreadable,
}

fn stated_count(spans: &[Span]) -> Stated {
    let Some(span) = spans.last() else {
        return Stated::Nothing;
    };
    // The server rejects `0`, and takes any negative number for its own count.
    match span
        .value
        .as_deref()
        .and_then(|text| text.parse::<i64>().ok())
    {
        None | Some(0) => Stated::Unreadable,
        Some(number) if number < 0 => Stated::Auto,
        Some(number) => u32::try_from(number).map_or(Stated::Unreadable, Stated::Count),
    }
}

/// The whole number a checked edit of a slot field carries.
fn figure(word: &str) -> Option<u32> {
    word.parse().ok()
}

/// The context one slot gets of a total, if the profile can say it: all of it where the slots
/// share a pool, else an even share that is a whole number of blocks (the server pads to them,
/// and a share that is not one is not a figure the profile can state).
fn per_slot_of(total: Option<u32>, count: u32, pooled: bool, block: u32) -> Option<u32> {
    let total = total?;
    if pooled {
        return Some(total);
    }
    let share = total.checked_div(count)?;
    (share * count == total && share.checked_rem(block) == Some(0)).then_some(share)
}

/// The state of a lift in progress; nothing reaches the caller's profile until it is done.
struct Lifting<'a> {
    spec: &'a EngineSpec,
    /// The row's arguments as written, and as the engine reads their option names.
    args: &'a [String],
    matched: Cow<'a, [String]>,
    keys: &'a RowKeys<'a>,
    next: Profile,
    /// The profile at the start, to tell a raw argument that overrides a typed value.
    before: Profile,
    /// The runs of `args` that left, as start and length.
    taken: Vec<(usize, usize)>,
    /// Arguments rewritten in place (a JSON object whose key was edited).
    rewritten: Vec<(usize, String)>,
    /// Arguments added at the end.
    appended: Vec<String>,
    /// The cells whose raw tokens were lifted so far.
    lifted: Vec<&'static Cell>,
    /// The row's `context` key moved into the profile.
    context: Option<u32>,
    notes: Vec<PrecedenceNote>,
    /// The profile fields set so far.
    wrote: Vec<ProfileWrite>,
}

impl<'a> Lifting<'a> {
    fn new(
        spec: &'a EngineSpec,
        args: &'a [String],
        keys: &'a RowKeys<'a>,
        profile: &Profile,
    ) -> Self {
        Self {
            spec,
            args,
            matched: as_read(spec, args),
            keys,
            next: profile.clone(),
            before: profile.clone(),
            taken: Vec::new(),
            rewritten: Vec::new(),
            appended: Vec::new(),
            lifted: Vec::new(),
            context: None,
            notes: Vec::new(),
            wrote: Vec::new(),
        }
    }

    /// Notes that the field of `cell` was set to `words`.
    fn wrote(&mut self, cell: &Cell, words: Vec<String>) {
        let list = words.first().is_some_and(|word| {
            // A field that holds a list keeps both words when it takes the same one twice.
            let mut probe = Profile::default();
            (cell.take)(&mut probe, word);
            (cell.take)(&mut probe, word);
            cell.state(self.spec, &probe).len() > 1
        });
        self.wrote.push(ProfileWrite {
            field: cell.name,
            words,
            list,
        });
    }

    fn spans(&self, decl: &KnobDecl) -> Vec<Span> {
        spans_of(decl, &self.matched)
    }

    fn take(&mut self, spans: &[Span]) {
        self.taken
            .extend(spans.iter().map(|span| (span.start, span.len)));
    }

    /// Notes that a raw token overrode what the profile stated for a field of `knob`.
    fn note_override(&mut self, knob: Knob) {
        let note = PrecedenceNote::RawOverridesTyped { knob };
        if !self.notes.contains(&note) {
            self.notes.push(note);
        }
    }

    /// Whether the cells lifted so far still state what they stated in `next`.
    fn others_unmoved(&self, next: &Profile) -> bool {
        self.lifted
            .iter()
            .all(|cell| cell.state(self.spec, next) == cell.state(self.spec, &self.next))
    }

    /// The option of a raw argument the engine reads as the same setting as `decl`, if the row
    /// has one: moving the field ahead of it would change which of the two wins.
    fn carrier_in_tail(&self, decl: &KnobDecl) -> Option<&'static str> {
        carrier_stated(decl, &self.matched, true).and_then(|carrier| carrier.flags.first().copied())
    }

    /// The figure of the row's `context` key, when it is what states the field `decl` (the
    /// per-request ceiling of an engine that names one) and the profile has not taken it yet.
    fn key_states(&self, decl: &KnobDecl) -> Option<u32> {
        let keyed = decl.row_key == Some(RowKey::Context);
        self.keys
            .context
            .filter(|_| keyed && self.before.context_per_slot.is_none())
    }

    /// Notes that the figure of the `context` key moved into the profile with the field `decl`,
    /// which the row must drop: it may state its context in one place.
    fn key_moves(&mut self, decl: &KnobDecl) {
        self.context = self.context.or(self.key_states(decl));
    }

    /// An abbreviation in the tail that the engine refuses as ambiguous and that could be an
    /// option of `decl` (it is a prefix of one of its flags): moving the field cannot be shown
    /// to change nothing.
    fn abbreviated_in_tail(&self, decl: &KnobDecl) -> Option<String> {
        let ambiguous = ambiguous_prefixes(self.spec, self.args);
        ambiguous.into_iter().find(|name| {
            let probe = name.replace('_', "-");
            decl.flags
                .iter()
                .any(|flag| flag.replace('_', "-").starts_with(&probe))
        })
    }

    /// Lifts the raw occurrences of one field into its cell, if the profile can state them as
    /// written: every word must parse and the cell must state back exactly the engine's words. A
    /// field that accumulates is left raw when the profile already states values for it, because
    /// the typed render would put the raw ones before or after them in a different order. A field
    /// that the row's `context` key states, and no argument does, is lifted from the key.
    fn lift_field(&mut self, decl: &KnobDecl, cell: &'static Cell) {
        let spans = self.spans(decl);
        let typed_before = !cell.state(self.spec, &self.before).is_empty();
        let key = self.key_states(decl).map(|context| context.to_string());
        let stays = (spans.is_empty() && key.is_none())
            || spans.iter().any(|span| span.value.is_none())
            || (typed_before && decl.precedence == Precedence::Accumulate)
            || self.carrier_in_tail(decl).is_some();
        if stays {
            return;
        }
        let values = if spans.is_empty() {
            key.into_iter().collect()
        } else {
            counted(decl, &spans)
        };
        let mut next = self.next.clone();
        (cell.clear)(&mut next);
        let parsed = values
            .iter()
            .all(|value| (cell.take)(&mut next, decl.profile_word(value)));
        let stated = cell.state(self.spec, &next);
        let shown: Vec<String> = stated
            .iter()
            .map(|word| decl.engine_word(word).to_owned())
            .collect();
        // A word the typed render cannot write would turn a row that launches into one that does not.
        let writable = stated.iter().all(|word| tokens_of(decl, word).is_some());
        // A value outside the domain of the option would be refused where the catalog loads.
        let context = self.keys.context.unwrap_or(0);
        let in_domain = decl.value == ValueRule::Flag
            || values
                .iter()
                .all(|value| decl.value.accepts(value, context));
        if !parsed || !writable || !in_domain || shown != values || !self.others_unmoved(&next) {
            return;
        }
        if typed_before {
            self.note_override(decl.knob);
        }
        self.key_moves(decl);
        self.next = next;
        self.lifted.push(cell);
        let words = values
            .iter()
            .map(|value| decl.profile_word(value).to_owned())
            .collect();
        self.wrote(cell, words);
        self.take(&spans);
    }

    /// Whether the occurrences of the group's `ordered` fields, in the order of the arguments,
    /// are in the order the typed render writes them (the spec's, then the occurrence's).
    fn ordered_ok(&self, group: &[&KnobDecl]) -> bool {
        let mut seen: Vec<(usize, usize)> = group
            .iter()
            .filter(|decl| decl.ordered)
            .enumerate()
            .flat_map(|(rank, decl)| {
                self.spans(decl)
                    .into_iter()
                    .map(move |span| (span.start, rank))
            })
            .collect();
        seen.sort_unstable();
        seen.iter().map(|(_, rank)| rank).is_sorted()
    }

    /// Whether a field of the group that accumulates has typed values and raw ones both: the
    /// raw ones stay in the tail, after the typed, so the others of the group cannot move ahead
    /// of them.
    fn typed_and_raw_accumulate(&self, group: &[&KnobDecl]) -> bool {
        group.iter().any(|decl| {
            let typed = cell_of(decl.knob, decl.field)
                .is_some_and(|cell| !cell.state(self.spec, &self.before).is_empty());
            decl.ordered
                && decl.precedence == Precedence::Accumulate
                && typed
                && !self.spans(decl).is_empty()
        })
    }

    /// Lifts the group of the edited field, then sets the field to the edited value. The edit is
    /// refused where the field cannot be moved without changing what the engine does.
    fn lift_group(&mut self, decl: &KnobDecl, edit: &Edit) -> Result<(), LiftError> {
        let group = group_of(self.spec, decl);
        let in_order = self.ordered_ok(&group);
        if decl.ordered && !in_order {
            return Err(LiftError::OrderNotRepresentable { field: edit.field });
        }
        let ordered = in_order && !self.typed_and_raw_accumulate(&group);
        if let Some(option) = self.carrier_in_tail(decl) {
            return Err(LiftError::CarrierInTail {
                field: edit.field,
                option,
            });
        }
        if let Some(option) = self.abbreviated_in_tail(decl) {
            return Err(LiftError::AmbiguousAbbreviation {
                field: edit.field,
                option,
            });
        }
        // An option the edit leaves out (`off` of a method) leaves the options that depend on it
        // as written: lifting them would state a value the engine refuses without it.
        let leaves_out = decl.engine_word(&edit.word).is_empty();
        let slots = SlotDecls::of(self.spec, decl);
        for member in &group {
            let in_slots = slots
                .as_ref()
                .is_some_and(|slots| slots.holds(member.field));
            let skipped = member.field == decl.field
                || in_slots
                || (member.ordered && !ordered)
                || leaves_out;
            if let Some(cell) = cell_of(member.knob, member.field).filter(|_| !skipped) {
                self.lift_field(member, cell);
            }
        }
        match (slots, cell_of(decl.knob, decl.field)) {
            (Some(slots), _) if slots.holds(decl.field) => self.lift_slots(&slots, edit),
            (_, Some(cell)) => self.set_field(decl, cell, edit),
            _ => Ok(()),
        }
    }

    /// Sets the edited field; every raw occurrence of it is replaced.
    fn set_field(&mut self, decl: &KnobDecl, cell: &Cell, edit: &Edit) -> Result<(), LiftError> {
        let spans = self.spans(decl);
        if decl.outranks_preset && !spans.is_empty() {
            let option = decl.flags.first().copied().unwrap_or_default();
            return Err(LiftError::RawOutranksKey {
                field: edit.field,
                option,
            });
        }
        if !spans.is_empty() && !cell.state(self.spec, &self.before).is_empty() {
            self.note_override(decl.knob);
        }
        self.key_moves(decl);
        self.take(&spans);
        (cell.clear)(&mut self.next);
        (cell.take)(&mut self.next, &edit.word);
        self.wrote(cell, vec![edit.word.clone()]);
        Ok(())
    }

    /// The slots the row states. The row's `-c` is the total, so the per-slot figure
    /// follows from the count and the policy. A count that is absent is the server's own: four
    /// slots, in one pool whatever the switches say; a stated count splits the context evenly
    /// unless the unified switch pools it.
    fn read_slots(&self, spans: &SlotSpans, block: u32) -> Slots {
        let absent = self
            .spec
            .caps
            .parallel_slots
            .and_then(|capability| capability.default_when_absent);
        let auto_count = absent.map_or(1, |absent| absent.count);
        let forced_pool = absent.is_some_and(|absent| absent.forces_unified_kv);
        let typed = (
            self.next.slots,
            self.next.slot_policy,
            self.next.context_per_slot,
        );
        let (count, explicit) = match stated_count(&spans.count) {
            Stated::Count(count) => (count, true),
            Stated::Nothing => (typed.0.unwrap_or(auto_count), typed.0.is_some()),
            Stated::Auto | Stated::Unreadable => (auto_count, false),
        };
        let switched = spans
            .unified
            .last()
            .and_then(|span| span.value.as_deref())
            .map(|value| value == "on");
        let pooled = (forced_pool && !explicit)
            || switched.unwrap_or(typed.1 == Some(SlotPolicy::SharedPool));
        let total = self.keys.context.or_else(|| {
            let first = spans.context.first()?;
            first.value.as_deref()?.parse().ok()
        });
        let stated_here = !(spans.count.is_empty() && spans.unified.is_empty());
        let derived = per_slot_of(total, count, pooled, block);
        Slots {
            count,
            pooled,
            per_slot: if stated_here {
                derived
            } else {
                typed.2.or(derived)
            },
        }
    }

    /// Lifts the slots as a triple and sets the edited one. Where the context does not
    /// come out as a whole figure per slot the context stays the row's. A row that states no
    /// count runs the engine's own, which a lift never states: an edit of the context then sets
    /// the figure of the pool and leaves the count to the engine, and an edit of the policy is
    /// refused, since without a count it would change nothing.
    fn lift_slots(&mut self, decls: &SlotDecls, edit: &Edit) -> Result<(), LiftError> {
        let spans = SlotSpans {
            count: self.spans(decls.count),
            unified: self.spans(decls.unified),
            context: self.spans(decls.context),
        };
        let stated = stated_count(&spans.count);
        let engine_picks =
            matches!(stated, Stated::Nothing | Stated::Auto) && self.next.slots.is_none();
        match edit.field {
            "count" => {}
            _ if matches!(stated, Stated::Unreadable) => {
                return Err(LiftError::SlotCountUnreadable);
            }
            "context" if engine_picks => {
                self.set_pool(decls, &spans, edit);
                return Ok(());
            }
            _ if engine_picks => return Err(LiftError::SlotCountUnstated),
            _ => {}
        }
        let mut slots = self.read_slots(&spans, decls.block_tokens);
        match edit.field {
            "count" => slots.count = edit.word.parse().unwrap_or(slots.count),
            "unified" => slots.pooled = edit.word == SlotPolicy::SharedPool.as_str(),
            _ => slots.per_slot = figure(&edit.word).or(slots.per_slot),
        }
        let typed = self.next.clone();
        let stated_here = !(spans.count.is_empty() && spans.unified.is_empty());
        if stated_here && (typed.slots.is_some() || typed.slot_policy.is_some()) {
            self.note_override(Knob::Slots);
        }
        let policy = if slots.pooled {
            SlotPolicy::SharedPool
        } else {
            SlotPolicy::SplitEvenly
        };
        self.next.slots = Some(slots.count);
        self.next.slot_policy = Some(policy);
        self.next.context_per_slot = slots.per_slot.or(typed.context_per_slot);
        self.take(&spans.count);
        self.take(&spans.unified);
        self.wrote_slot(decls.count, vec![slots.count.to_string()]);
        self.wrote_slot(decls.unified, vec![policy.as_str().to_owned()]);
        if let Some(per_slot) = slots.per_slot {
            self.wrote_slot(decls.context, vec![per_slot.to_string()]);
            self.take(&spans.context);
            self.context = typed.context_per_slot.map_or(self.keys.context, |_| None);
        }
        Ok(())
    }

    /// Notes that the field `decl` of the slots was set to `words`.
    fn wrote_slot(&mut self, decl: &KnobDecl, words: Vec<String>) {
        if let Some(cell) = cell_of(decl.knob, decl.field) {
            self.wrote(cell, words);
        }
    }

    /// Sets the context of the pool a row without a slot count runs, and nothing else.
    fn set_pool(&mut self, decls: &SlotDecls, spans: &SlotSpans, edit: &Edit) {
        let before = self.next.context_per_slot;
        self.next.context_per_slot = figure(&edit.word);
        self.wrote_slot(decls.context, vec![edit.word.clone()]);
        self.take(&spans.context);
        self.context = before.map_or(self.keys.context, |_| None);
    }

    /// Sets keys of the JSON object argument of `decl` in the row, in place; the row gets the
    /// argument when it has none.
    fn edit_blob(&mut self, decl: &KnobDecl, edit: &KnobEdit) -> Result<(), LiftError> {
        let spans = self.spans(decl);
        let Some(span) = spans.iter().rev().find(|span| span.value.is_some()) else {
            let flag = decl.flags.first().copied().unwrap_or_default();
            self.appended = vec![flag.to_owned(), edit.value.clone()];
            return Ok(());
        };
        let current = span.value.as_deref().unwrap_or_default();
        let edited = set_keys(current, &edit.value).ok_or_else(|| LiftError::ValueRefused {
            field: edit.field,
            value: edit.value.clone(),
        })?;
        let token = if span.len == 2 {
            (span.start + 1, edited)
        } else {
            let arg = self.args.get(span.start).map(String::as_str);
            let flag = arg
                .and_then(|arg| arg.split_once('='))
                .map_or("", |(flag, _)| flag);
            (span.start, format!("{flag}={edited}"))
        };
        self.rewritten.push(token);
        Ok(())
    }

    /// The caller's profile, the arguments that stay and the account of the lift.
    fn finish(mut self, profile: &mut Profile) -> LiftResult {
        *profile = std::mem::take(&mut self.next);
        self.taken.sort_unstable();
        self.taken.dedup();
        let mut lifted: Vec<String> = self
            .taken
            .iter()
            .filter_map(|&(start, len)| self.args.get(start..start + len))
            .map(|run| run.join(" "))
            .collect();
        lifted.extend(self.context.map(|context| format!("context = {context}")));
        let gone = |index: usize| {
            self.taken
                .iter()
                .any(|&(start, len)| (start..start + len).contains(&index))
        };
        let mut args: Vec<String> = self
            .args
            .iter()
            .enumerate()
            .filter(|(index, _)| !gone(*index))
            .map(|(index, arg)| {
                let rewrite = self.rewritten.iter().find(|(at, _)| *at == index);
                rewrite.map_or_else(|| arg.clone(), |(_, text)| text.clone())
            })
            .collect();
        args.extend(self.appended);
        LiftResult {
            args,
            lifted,
            context: self.context,
            notes: self.notes,
            writes: self.wrote,
        }
    }
}

/// Lifts the group of the field `edit` names out of the row's `row_args` into `profile`, and sets
/// the field to the edited value. `keys` holds the row's `context`, which the slots need: it is
/// the total the per-slot context is worked out from. A lift changes only the spelling of the
/// row, never what the engine does: where it cannot show that it is refused, and `profile` is as
/// it was.
pub(crate) fn lift(
    spec: &EngineSpec,
    row_args: &[String],
    profile: &mut Profile,
    edit: &KnobEdit,
    keys: &RowKeys<'_>,
) -> Result<LiftResult, LiftError> {
    let decl = spec
        .knobs
        .iter()
        .find(|decl| (decl.knob, decl.field) == (edit.knob, edit.field))
        .ok_or(LiftError::UnknownField {
            knob: edit.knob,
            field: edit.field,
        })?;
    let cell = cell_of(decl.knob, decl.field);
    let json = decl.value == ValueRule::JsonObject;
    if cell.is_none() && !json {
        return Err(LiftError::NoTypedForm { field: edit.field });
    }
    let checked = check_edit(decl, cell, edit, keys.context.unwrap_or(0))?;
    let mut lifting = Lifting::new(spec, row_args, keys, profile);
    if json {
        lifting.edit_blob(decl, edit)?;
    } else {
        lifting.lift_group(decl, &checked)?;
    }
    Ok(lifting.finish(profile))
}

/// Whether the engine `spec` declares the field the cell is the profile's place for.
fn declared_by(spec: &EngineSpec, cell: &Cell) -> bool {
    spec.knobs
        .iter()
        .any(|decl| (decl.knob, decl.field) == (cell.knob, cell.field))
}

/// The fields of the profile an edit can name on the engine `spec`, as the catalog writes them
/// (`sampling.temperature`, `slots`): the places of the profile that the engine has a declared
/// field for, each once, in the order of the table that lift and render share.
pub(crate) fn field_names(spec: &EngineSpec) -> Vec<&'static str> {
    let mut names: Vec<&'static str> = Vec::new();
    for cell in CELLS.iter().filter(|cell| declared_by(spec, cell)) {
        if !names.contains(&cell.name) {
            names.push(cell.name);
        }
    }
    names
}

/// The edit that sets the profile field `field` (a name of [`field_names`]) to `value`, `None`
/// when the engine has no such field. Where two declared fields write the same place (a count of
/// layers and the flag for all of them), the first that takes the value is the one edited. A
/// switch is `on` or `off` to the cells, and `true` or `false` as the catalog writes a boolean:
/// either is taken, as the cells' word.
pub(crate) fn edit_of(spec: &EngineSpec, field: &str, value: &str) -> Option<KnobEdit> {
    let named: Vec<&Cell> = CELLS
        .iter()
        .filter(|cell| cell.name == field && declared_by(spec, cell))
        .collect();
    let switch = match value {
        "true" => "on",
        "false" => "off",
        other => other,
    };
    let takes = |word: &str| {
        named
            .iter()
            .copied()
            .find(|cell| (cell.take)(&mut Profile::default(), word))
    };
    let (cell, word) = match (takes(value), takes(switch)) {
        (Some(cell), _) => (cell, value),
        (None, Some(cell)) => (cell, switch),
        (None, None) => (named.first().copied()?, value),
    };
    Some(KnobEdit {
        knob: cell.knob,
        field: cell.field,
        value: word.to_owned(),
    })
}
