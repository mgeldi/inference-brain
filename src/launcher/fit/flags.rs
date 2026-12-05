//! What the fit reads of a launch's flags, taken off the resolved plan.
//!
//! The flags a rule asks for are the engine's own data (`backend_kind::fit_rules`): a knob field
//! is read through [`LaunchPlan::command_states`], the way [`StatedCache::of_plan`] takes the
//! cache types, and a flag that is no knob of the engine through the built command's arguments
//! (`launch::argv`), in the `--flag value` and the `--flag=value` spelling alike. The
//! abbreviation of a long option is left unread — the engine reads it, the daemon's knob row says
//! so — except where the engine's own parser is documented to accept it. A flag the plan does not
//! state is `None`: the rule that needs it says nothing.
//!
//! [`StatedCache::of_plan`]: crate::launch::kv_precision::StatedCache::of_plan

use super::folder::{self, FolderReading};
use crate::backend_kind::fit_rules::{
    ExpertCache, ExpertHold, ExpertsRule, FitRule, KnobField, PackRule, PleIo, ShareRule,
    StreamRule,
};
use crate::launch::argv;
use crate::launch::plan::LaunchPlan;
use crate::model_profile::{WeightPlacement, weight_placement};
use crate::units::{f64_to_u64_saturating, saturating_u32};

/// The flags of a launch its engine's fit rule reads. Only the group of the engine's own rule is
/// filled; the others stay at their default, which no rule of another engine looks at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PlanFlags {
    /// `--vram-reserve-mib`: the device memory the engine leaves free.
    pub(crate) reserve_mib: Option<u64>,
    /// `--kv-resident`: the tokens of KV the engine keeps on the card.
    pub(crate) kv_resident: Option<u64>,
    /// `--expert-cache`: what the engine does with the routed experts. `None` on an engine that
    /// is not judged by the Pack rule.
    pub(crate) expert_cache: Option<ExpertCache>,
    /// How the experts the card's cache does not hold stand in system memory: the arena unless
    /// the row opts out of it.
    pub(crate) hold: Option<ExpertHold>,
    /// `--ple-io` as the engine reads it (`direct` when the row states none); `None` for a word
    /// the knob does not take.
    pub(crate) ple_io: Option<PleIo>,
    /// A field of the row puts weights where the model file does not say.
    pub(crate) unplaced: bool,
    /// `--gpu-memory-utilization`, as a permille of the card.
    pub(crate) permille: Option<u32>,
    /// The flag was **stated**, whether or not its word reads as a share: an engine's default
    /// stands in for a launch that states nothing, and never for a launch that states a figure
    /// the daemon cannot read.
    pub(crate) utilization_stated: bool,
    /// `--cpu-offload-gb`: the GiB of the weights the launch keeps in system memory.
    pub(crate) offload_gib: Option<u64>,
    /// `--cpu-offload-gb` was stated, whether or not its word is a whole number of GiB.
    pub(crate) offload_stated: bool,
    /// The model is spread over several cards, or the option that says so has a word the daemon
    /// cannot read: the weights are not one card's.
    pub(crate) spread: bool,
    /// The launch states no layer count and leaves llama.cpp's own fit on
    /// ([`WeightPlacement::AutoFit`]): the engine fills the card first and lowers the layers it
    /// puts there only as far as it must.
    pub(crate) auto_fit: bool,
    /// The plan lets the resident engine place the GGUF's PLE outside device memory.
    pub(crate) host_ple: bool,
    /// FreeToken reads a Qwen PLE table from disk by default, or pins it in RAM.
    pub(crate) stream_ple: Option<PleIo>,
    /// The launch stands on the card its `--gpu` names (the first where it names none) and
    /// nothing in the row moves weights.
    pub(crate) on_the_card: bool,
    /// The parts of a released model folder and the words that place them (the Folder rule);
    /// `None` for every other rule and for a folder the reading could not weigh.
    pub(crate) folder: Option<FolderReading>,
}

impl PlanFlags {
    /// What the plan states of the flags its engine's rule asks for.
    pub(crate) fn of_plan(plan: &LaunchPlan) -> Self {
        match plan.spec().caps.fit {
            FitRule::Resident => Self {
                host_ple: match plan.built().backend {
                    crate::backend_kind::BackendKind::LlamaCpp => {
                        !argv::has_option(&plan.built().args, "-ot")
                            && !argv::has_option(&plan.built().args, "--override-tensor")
                    }
                    crate::backend_kind::BackendKind::NInfer => {
                        crate::backends::ninfer::may_place_ple_off_card(&plan.built().args)
                    }
                    _ => false,
                },
                auto_fit: weight_placement(plan.built().backend, &plan.built().args)
                    == WeightPlacement::AutoFit,
                ..Self::default()
            },
            FitRule::Pack(pack) => Self::of_pack(plan, pack),
            FitRule::Share(share) => Self::of_share(plan, share),
            FitRule::Stream(stream) => Self::of_stream(plan, stream),
            FitRule::Folder(rule) => Self {
                folder: folder::read(rule, &plan.built().args),
                ..Self::default()
            },
        }
    }

    fn of_stream(plan: &LaunchPlan, stream: StreamRule) -> Self {
        if !stands_on_the_card(plan, stream) {
            return Self::default();
        }
        let ple = stated_knob(plan, &stream.ple_backend);
        Self {
            on_the_card: ple.is_none(),
            stream_ple: match ple {
                None | Some("disk") => Some(PleIo::Direct),
                Some("pinned") => Some(PleIo::Ram),
                _ => None,
            },
            ..Self::default()
        }
    }

    /// The Pack rule's readings: the knob fields of the row's placement, and how the experts the
    /// card does not hold are held.
    fn of_pack(plan: &LaunchPlan, pack: PackRule) -> Self {
        Self {
            reserve_mib: stated_knob(plan, &pack.reserve).and_then(whole),
            kv_resident: pack
                .kv_resident
                .as_ref()
                .and_then(|field| stated_knob(plan, field))
                .and_then(whole),
            expert_cache: Some(match pack.expert_cache.as_ref() {
                None => ExpertCache::Own,
                Some(field) => match stated_knob(plan, field) {
                    None => ExpertCache::Unstated,
                    Some(word) => ExpertCache::stated(word),
                },
            }),
            hold: Some(match pack.experts {
                ExpertsRule::FileCache => ExpertHold::FileCache,
                ExpertsRule::Arena { opt_out } => {
                    let opted_out = opt_out
                        .iter()
                        .any(|flag| stated_knob(plan, &flag.field) == Some(flag.word));
                    if opted_out {
                        ExpertHold::FileCache
                    } else {
                        ExpertHold::Arena
                    }
                }
            }),
            ple_io: match pack.ple_io.as_ref() {
                None => Some(PleIo::NotNamed),
                // The engine's default when the row states none: direct SSD reads.
                Some(field) => stated_knob(plan, field).map_or(Some(PleIo::Direct), PleIo::stated),
            },
            unplaced: pack
                .unplaced
                .iter()
                .any(|field| stated_knob(plan, field).is_some()),
            ..Self::default()
        }
    }

    /// The Share rule's readings: the share of the card, the offload, and whether the model is
    /// spread over several cards.
    fn of_share(plan: &LaunchPlan, share: ShareRule) -> Self {
        let utilization = stated_value(plan, share.utilization);
        let offload = stated_value(plan, share.offload);
        Self {
            permille: utilization.and_then(permille),
            utilization_stated: utilization.is_some(),
            offload_gib: offload.and_then(whole_gib),
            offload_stated: offload.is_some(),
            spread: spread_over_cards(plan, share.parallel),
            ..Self::default()
        }
    }
}

/// Does a FreeToken launch stand on its card (the one `--gpu` names, else the first), with every
/// weight there? `--gpu` is a device **index**: it says which card, not where the weights stand.
/// The launch is a resident one only while the row states none of the knobs that move weights off the card or
/// size a cache on it, and none of the options no source documents for this engine; any of
/// those leaves the placement to a rule nobody has sourced.
fn stands_on_the_card(plan: &LaunchPlan, stream: StreamRule) -> bool {
    let args = &plan.built().args;
    let moved = stream
        .placement
        .iter()
        .any(|field| stated_knob(plan, field).is_some());
    let unsourced = stream
        .unsourced
        .iter()
        .any(|option| argv::names_option_abbreviated(args, option));
    !moved && !unsourced
}

/// Whether the model is spread over more than one card: any of `options` states a count above
/// one, or a word that is no count. A launch that states none uses one card.
fn spread_over_cards(plan: &LaunchPlan, options: &[&str]) -> bool {
    argv::option_occurrences(&plan.built().args, options)
        .iter()
        .any(
            |(_, value)| match value.and_then(|word| word.parse::<u64>().ok()) {
                Some(count) => count > 1,
                None => true,
            },
        )
}

/// The value the plan states for a knob field of the row, off the built command.
pub(super) fn stated_knob<'a>(plan: &'a LaunchPlan, field: &KnobField) -> Option<&'a str> {
    plan.command_states(field.knob, field.field)
}

/// The value the built command states for a flag that is no knob of the engine, under any of its
/// spellings, the last occurrence counting: `option value` takes the next argument whatever it
/// is, `option=value` is one argument, an `option` with nothing after it states an empty value.
fn stated_value<'a>(plan: &'a LaunchPlan, options: &[&str]) -> Option<&'a str> {
    let (_, value) = *argv::option_occurrences(&plan.built().args, options).last()?;
    Some(value.unwrap_or(""))
}

/// A word as a whole number; anything else states no figure.
fn whole(word: &str) -> Option<u64> {
    word.parse().ok()
}

/// A word as a whole number of GiB: vLLM's `--cpu-offload-gb` takes a decimal, and a fraction of
/// a GiB is a figure of the row, not a rounding decision the fit gets to make — it states no
/// offload the daemon can place, which the Share rule reads as `unknown`, never as no offload.
fn whole_gib(word: &str) -> Option<u64> {
    let number = word.parse::<f64>().ok()?;
    (number.is_finite() && number >= 0.0 && number.fract() == 0.0)
        .then(|| f64_to_u64_saturating(number))
}

/// A utilization as a permille of the card: vLLM writes `0.90` for nine tenths. A word that is
/// not a decimal, and a share outside the card, state no figure.
fn permille(word: &str) -> Option<u32> {
    let share = word.parse::<f64>().ok()?;
    (share.is_finite() && (0.0..=1.0).contains(&share))
        .then(|| saturating_u32(f64_to_u64_saturating((share * 1_000.0).round())))
}
