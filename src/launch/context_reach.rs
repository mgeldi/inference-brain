//! How far a model's memory may be stretched, by evidence: which family of the table
//! (`pairs/context.toml`) a row is, what the slider may offer past the trained length, how the
//! launch's own rope words stand to that offer, and what else an extended size needs.
//!
//! The owner's rule, binding: the upper end of a model's memory is per model. An extension is
//! offered only where the table holds a `yarn` record that lists the row's engine; a model with a
//! `native` record, or in no family, ends at the length its own file states. Engine capability
//! alone offers nothing.
//!
//! Start at [`offer`]. It is a pure function of the table, the resolved plan, the file's metadata
//! and the row's repository: it opens nothing and starts nothing, like its sibling `max_context`
//! (which reads the ceiling the launch's rope scaling gives the row; this module reads which
//! scaling the product itself would write). [`family_of`] is the match (section "Matching a row"
//! of the design): the row's own repository first, then the base model a header names, then a
//! name; a match counts only when the file agrees with the family on its context length and, when
//! both state one, its architecture, so that two models with one architecture string (Swift 1.5
//! and Edge0 145B are both `qwen4exp`) never share an entry.
//!
//! The stops of an extension are the original length times two, four, eight and so on, up to the
//! record's maximum; the scale a stop writes is the smallest power of two that covers it. A
//! maximum the *makers* state as a round figure just below a stop (1,000,000 or 1,010,000 against
//! 1,048,576) is that stop: the makers' own factor is 4.0. The table's `Basis` says who vouches.
//!
//! Which record speaks when several list the engine ([`record_for`]): the one that reaches
//! furthest (its last stop); of equals the model's makers (`Maker`) before a recorded run
//! (`Measured`) before the engine's own document (`Engine`), then the file's order. The one that
//! speaks is the one the page cites, so the sentence names the strongest source for that reach.
//!
//! Platform-neutral: no process, no socket, no path.

pub(crate) mod table;

use std::cmp::Reverse;

use crate::backend_kind::BackendKind;
use crate::backend_kind::fit_rules::{FitRule, KnobField};
use crate::backend_kind::knobs::Knob;
use crate::launch::knobs::KnobSource;
use crate::launch::lift::field_names;
use crate::launch::max_context;
use crate::launch::plan::LaunchPlan;
use crate::launch::resolve::profile_name;
use crate::model_file::gguf::GgufFacts;

use table::ROUND_FIGURE_PERCENT;
pub(crate) use table::{Basis, Family, Method, Reach, ReachTable};

/// The tokens of KV cache an extended size keeps on the card when the row states no window: the
/// engine makers' own setup rule from 64K of context up, and what every long run measured used.
pub(crate) const KV_WINDOW_TOKENS: u32 = 32_768;

/// The family of the table a row belongs to, `None` when the evidence names no family.
///
/// `repo` is the row's hub repository (`[models.source].repo`, else `model_ref`). The answer is
/// the first family, in the file's order, that the first of these keys names and whose guards
/// hold: the row's repository is one of its `repos`; else a base model the file names
/// (`general.base_model.<n>.repo_url`) is; else a name (`general.base_model.<n>.name`,
/// `general.name`) is one of its `names`; else the Qwen4 35B-A3B tokenizer and decoder geometry
/// identify that family. The guards: the file's `context_length` is the length
/// the family's files state, and the architecture agrees when both say one.
/// `general.architecture` alone never matches.
pub(crate) fn family_of<'t>(
    table: &'t ReachTable,
    facts: &GgufFacts,
    repo: Option<&str>,
) -> Option<&'t Family> {
    let by_repo = |family: &Family| repo.is_some_and(|repo| listed(&family.repos, repo));
    let by_base = |family: &Family| {
        facts
            .base_model_repos
            .iter()
            .filter_map(|url| hub_repo(url))
            .any(|repo| listed(&family.repos, repo))
    };
    let by_name = |family: &Family| {
        facts
            .base_model_names
            .iter()
            .chain(facts.name.iter())
            .any(|name| listed(&family.names, name))
    };
    let by_geometry = |family: &Family| family.id == "qwen4-35b-a3b" && facts.is_qwen4_35b_a3b();
    let keys: [&dyn Fn(&Family) -> bool; 4] = [&by_repo, &by_base, &by_name, &by_geometry];
    keys.iter().find_map(|key| {
        table
            .families()
            .iter()
            .find(|family| key(family) && agrees(family, facts))
    })
}

/// Whether `text` is one of `list`, case ignored.
fn listed(list: &[String], text: &str) -> bool {
    list.iter()
        .any(|item| item.eq_ignore_ascii_case(text.trim()))
}

/// The guards of a match: the architecture, the length the family's files state, and, for a family
/// that extends, a header that carries no rope scaling of its own from another original length.
///
/// The last one is llama.cpp's reading of `--rope-scale`: it *replaces* the factor the header
/// states, it does not multiply it. A file that already scales (a fine-tune or a re-conversion
/// that keeps the family's `context_length` and writes `rope.scaling.original_context_length`
/// itself) would have its own scaling silently replaced by the factor the slider writes from the
/// record's original. Such a file is no file of the family as the table knows it: no family, no
/// offer, and the slider ends at the length the file states.
fn agrees(family: &Family, facts: &GgufFacts) -> bool {
    let architecture = match (&family.architecture, &facts.architecture) {
        (Some(want), Some(found)) => want == found,
        _ => true,
    };
    let scaled_by_its_own = family.extends()
        && facts
            .rope_original_context
            .is_some_and(|original| original != family.trained_context);
    architecture && !scaled_by_its_own && facts.context_length == Some(family.header_length())
}

/// `owner/name` of a hub address (`https://huggingface.co/owner/name`, with or without a slash
/// behind it or a page below it), `None` for an address that is not the hub's.
fn hub_repo(url: &str) -> Option<&str> {
    let rest = url.trim();
    let rest = rest
        .strip_prefix("https://")
        .or_else(|| rest.strip_prefix("http://"))?;
    let (host, path) = rest.split_once('/')?;
    if !["huggingface.co", "www.huggingface.co", "hf.co"]
        .iter()
        .any(|hub| host.eq_ignore_ascii_case(hub))
    {
        return None;
    }
    let mut parts = path.splitn(3, '/');
    let (owner, name) = (parts.next()?, parts.next()?);
    let used = owner.len() + 1 + name.len();
    (!owner.is_empty() && !name.is_empty()).then(|| &path[..used])
}

/// How the launch's own rope words stand to what the slider writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RopeRow {
    /// The launch states none of the three rope fields.
    None,
    /// It states exactly what the slider would write at one of its stops.
    Managed,
    /// Anything else: linear, another original length, another scale, a method with no scale.
    Custom,
}

/// One size past the trained length and the scale it runs at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Stop {
    pub(crate) tokens: u64,
    /// The text for `rope.scale`: a whole number.
    pub(crate) scale: String,
}

/// An edit the slider sends along with an extended size, because the engine needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Companion {
    pub(crate) field: &'static str,
    pub(crate) value: String,
}

/// What the slider may write past the trained length for this model on this engine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Extension {
    pub(crate) original_context: u64,
    /// The last stop.
    pub(crate) max_tokens: u64,
    pub(crate) stops: Vec<Stop>,
    pub(crate) basis: Basis,
    /// The source states the factor of its recipe; `false`: the scale of a stop is worked out here.
    pub(crate) scale_stated: bool,
    pub(crate) source: String,
    pub(crate) companions: Vec<Companion>,
}

/// The family a row matched, for the page to name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FamilyRef {
    pub(crate) id: String,
    pub(crate) label: String,
    /// Whether the table holds a `yarn` record for the family at all, for any engine: where it
    /// does and the row has no extension, the reason is the engine, not the model.
    pub(crate) extends: bool,
}

/// The whole answer: what the file says, what the table says and what the launch does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ContextReach {
    /// The file's `context_length`, before any rope scaling.
    pub(crate) trained_tokens: u64,
    pub(crate) row: RopeRow,
    pub(crate) family: Option<FamilyRef>,
    pub(crate) extension: Option<Extension>,
}

/// The offer for the row `plan` launches over the file `facts`, `None` when the file states no
/// length. `rope_locked`: one of the three rope knobs cannot take a typed edit (the page's gate),
/// so the slider cannot write them and offers nothing.
pub(crate) fn offer(
    table: &ReachTable,
    plan: &LaunchPlan,
    facts: &GgufFacts,
    repo: Option<&str>,
    rope_locked: bool,
) -> Option<ContextReach> {
    let trained_tokens = facts.context_length?;
    let family = family_of(table, facts, repo);
    let engine = plan.built().backend;
    let candidate = family
        .filter(|_| !rope_locked && has_typed_rope(engine))
        .and_then(|family| record_for(family, engine))
        .and_then(|reach| candidate_extension(reach, trained_tokens, plan));
    // What a launch that states no original length starts its scaling from: the file's own, else
    // the engine's compiled-in one (Strata's 262,144), else the length the file states
    // (`launch::max_context`).
    let default_original =
        max_context::unstated_original(facts, plan.spec().caps.rope_original_fixed, trained_tokens);
    let row = row_of(plan, candidate.as_ref(), default_original);
    Some(ContextReach {
        trained_tokens,
        row,
        family: family.map(|family| FamilyRef {
            id: family.id.clone(),
            label: family.label.clone(),
            extends: family.extends(),
        }),
        extension: candidate.filter(|_| row != RopeRow::Custom),
    })
}

/// Whether the engine declares the three rope fields with a typed place in the profile.
pub(crate) fn has_typed_rope(engine: BackendKind) -> bool {
    let declared = field_names(engine.spec());
    table::ROPE_FIELDS
        .iter()
        .all(|field| declared.contains(field))
}

/// The `yarn` record that lists `engine` and speaks for the row: the one whose last stop is
/// furthest (two records that give the same stops are equals, whatever their raw maxima: the
/// makers' 1,000,000 and the engine's 1,048,576 are both the stop 1,048,576); of equals the
/// makers' own before a recorded run before the engine's document, and then the first in the
/// file. The record the page cites is therefore the strongest source for the reach it offers.
fn record_for(family: &Family, engine: BackendKind) -> Option<&Reach> {
    let standing = |basis: Basis| match basis {
        Basis::Maker => 2_u8,
        Basis::Measured => 1,
        Basis::Engine => 0,
    };
    family
        .reach
        .iter()
        .enumerate()
        .filter(|(_, reach)| reach.method == Method::Yarn && reach.engines.contains(&engine))
        .max_by_key(|(index, reach)| {
            let furthest = reach
                .original_context
                .and_then(|original| {
                    stops_of(original, reach.max_context, reach.basis)
                        .last()
                        .map(|stop| stop.tokens)
                })
                .unwrap_or(0);
            (furthest, standing(reach.basis), Reverse(*index))
        })
        .map(|(_, reach)| reach)
}

/// The extension `reach` allows over a file of `trained` tokens, with the companions the engine
/// of `plan` needs that the launch does not state.
fn candidate_extension(reach: &Reach, trained: u64, plan: &LaunchPlan) -> Option<Extension> {
    let original = reach.original_context?;
    let stops: Vec<Stop> = stops_of(original, reach.max_context, reach.basis)
        .into_iter()
        .filter(|stop| stop.tokens > trained)
        .collect();
    let max_tokens = stops.last()?.tokens;
    Some(Extension {
        original_context: original,
        max_tokens,
        stops,
        basis: reach.basis,
        scale_stated: reach.scale_stated,
        source: reach.source.clone(),
        companions: companions_of(plan),
    })
}

/// The stops from `original` up to `max`: twice, four times, eight times and so on while below
/// the maximum, then the last, which is the maximum itself or, for a record of the model's makers,
/// the multiple a round figure just below it stands for. The scale of a stop is the power of two
/// that covers it. Only the makers round: a figure of an engine's document or of a recorded run is
/// the measured length, and is never offered as a longer one.
pub(crate) fn stops_of(original: u64, max: u64, basis: Basis) -> Vec<Stop> {
    let mut stops = Vec::new();
    if max <= original {
        return stops;
    }
    let mut scale: u64 = 2;
    while let Some(full) = original.checked_mul(scale) {
        let last = full >= max;
        let tokens = if last && !(basis == Basis::Maker && is_round_below(max, full)) {
            max
        } else {
            full
        };
        stops.push(Stop {
            tokens,
            scale: scale.to_string(),
        });
        if last {
            break;
        }
        scale = scale.saturating_mul(2);
    }
    stops
}

/// Whether `max` is a round figure just below the stop `full`: the makers' "up to 1,000,000" for
/// a factor of four.
fn is_round_below(max: u64, full: u64) -> bool {
    full.saturating_sub(max).saturating_mul(100) <= full.saturating_mul(ROUND_FIGURE_PERCENT)
}

/// The edits an extended size comes with: the engine's fit rule names a window of the KV cache
/// (`--kv-resident`) and the launch states none. Where the engine's rule names no window, none.
pub(crate) fn companions_of(plan: &LaunchPlan) -> Vec<Companion> {
    let FitRule::Pack(rule) = plan.spec().caps.fit else {
        return Vec::new();
    };
    let Some(KnobField { knob, field }) = rule.kv_resident else {
        return Vec::new();
    };
    let stated = plan.command_states(knob, field).is_some();
    profile_name(knob, field)
        .filter(|_| !stated)
        .map(|name| Companion {
            field: name,
            value: KV_WINDOW_TOKENS.to_string(),
        })
        .into_iter()
        .collect()
}

/// Whether the row's own words state `field`: its typed profile or its own arguments. A word that
/// comes from a preset (or a request, or an adapter's default) is not the row's: going back takes
/// out the row's words and leaves those. A plan made from a built command has no per-source
/// readings and cannot tell, so it counts as the row's.
fn is_the_rows_own(plan: &LaunchPlan, field: &str) -> bool {
    plan.knobs()
        .readings
        .iter()
        .rev()
        .find(|reading| reading.knob == Knob::Rope && reading.field == field)
        .is_none_or(|reading| matches!(reading.source, KnobSource::Row | KnobSource::Raw))
}

/// How the launch's rope words stand to the offer: none stated, exactly a stop of the row's own
/// words, or anything else. `default_original` is the length a launch that states no
/// `--yarn-orig-ctx` starts from (`max_context::unstated_original`).
fn row_of(plan: &LaunchPlan, offered: Option<&Extension>, default_original: u64) -> RopeRow {
    let stated = |field: &str| plan.command_states(Knob::Rope, field);
    let (scaling, scale, original) = (
        stated("scaling"),
        stated("scale"),
        stated("original_context"),
    );
    if scaling.is_none() && scale.is_none() && original.is_none() {
        return RopeRow::None;
    }
    let Some(offered) = offered else {
        return RopeRow::Custom;
    };
    let scale = scale.and_then(|text| text.parse::<f64>().ok());
    let at_a_stop = scale.is_some_and(|scale| {
        offered
            .stops
            .iter()
            .filter_map(|stop| stop.scale.parse::<f64>().ok())
            .any(|stop| (stop - scale).abs() < f64::EPSILON)
    });
    let original_ok = original.map_or(default_original, |text| text.parse::<u64>().unwrap_or(0))
        == offered.original_context;
    let own = ["scaling", "scale", "original_context"]
        .into_iter()
        .filter(|field| stated(field).is_some())
        .all(|field| is_the_rows_own(plan, field));
    if scaling == Some("yarn") && at_a_stop && original_ok && own {
        RopeRow::Managed
    } else {
        RopeRow::Custom
    }
}
