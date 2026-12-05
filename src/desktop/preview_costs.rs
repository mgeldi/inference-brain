//! The memory price of **every** option of the model page, from one read of the model file.
//!
//! [`profile_costs`] is the window's question at the preset cards, the placement segments, the
//! cache-precision segments and the look-ahead stepper: it sends the row's key and a list of
//! candidate launches — each one the knob edits that option states — and answers one estimate, one
//! verdict and one weight split per candidate, in the order they were sent. The catalog is read
//! once, the artifact once (at [`Want::TensorWeights`], which is the deepest read any candidate
//! needs), and each candidate costs a lift, a candidate text, a plan and the same arithmetic the
//! profile preview answers with ([`preview::estimate_of`]). It starts nothing and writes nothing:
//! the preview's invariant, kept.
//!
//! ## What it costs, and who waits
//!
//! The page asks again at every staged edit, so the answer is the price of a slider step. Two things
//! make it quick. The read of the model file depends on the file alone and is kept per version of it
//! (`model_header::tensor_facts`: path, length and modification time). And the candidates are
//! independent of each other and CPU-bound (each one is the rewrite of one row, the read-back and
//! the load of the catalog text, about two milliseconds for a 150 KB catalog: the file's text is
//! parsed once for the whole list, `profile_edit::PreparedText`, and the one parse of each
//! candidate serves both its read-back and its load), so they are priced side by side on up to four
//! threads, the caller's among them (`side_by_side`: scoped threads, joined before the answer, each
//! taking the next candidate off one counter, so the answer is in the order they were sent whatever
//! thread priced them).
//!
//! ## What a price is
//!
//! The estimate is the daemon's, and an option whose launch keeps part of its weights in system
//! memory has no whole figure from it (`Estimate::total_mib` is `None` there, and the verdict is
//! `Unknown`, because the file's size says nothing about the share the engine moves up). Pricing a
//! *placement* option therefore needs the bytes of each layer, and the only place that holds them
//! is the file's own tensor-info table: `model_file::gguf_layers`, read for every candidate at
//! once. From it:
//!
//! - **Everything on the card**, and a launch that fits it: the card holds the file, system memory
//!   holds nothing.
//! - **`-ngl N`** (a layer count): llama.cpp keeps the **last** `N` layers on the card
//!   (`llm_build`'s `layer_first = n_layer - n_gpu_layers`), so the card holds the tensors that
//!   name no layer — the embeddings, the output, the draft blocks — and those layers, and system
//!   memory holds the layers it moved, with the **per-token cache of the layers it moved**
//!   (`launch::kv_shape` counts the caching layers in the range).
//! - **`--cpu-moe` / `--n-cpu-moe N`**: the routed experts of every layer, of the first `N`
//!   layers, stay in system memory. The cache stands on the card whole: it is the attention's, not
//!   the experts'.
//! - **Auto-Fit** (no layer count, the engine's fit on): the launch stands on the card when the
//!   estimate does; when it does not, the engine lowers the layer count until it fits, and the
//!   price says exactly how many layers that moves, counting the cache that follows them.
//!
//! The **look-ahead** is priced from the draft (MTP) blocks the file holds: one block a drafted
//! token, and no block the file does not have. The estimate counts the file whole, so the draft
//! figure says what the look-ahead of this launch takes of it.
//!
//! ## What is never a price
//!
//! An option the daemon cannot price is answered with the reason and no number, and the page shows
//! "–" with that reason: a candidate the engine refuses ([`CostGap::Refused`]); a cache it cannot
//! size ([`CostGap::CacheUnpriced`], a cache type the engine's table does not name, which is never
//! counted as f16); weights whose placement it cannot price ([`CostGap::WeightsUnpriced`], a file
//! that states no layer count, a tensor table that costs no figure, and an artifact whose tensors
//! do not account for the file it states — one shard of a split model and a pack that keeps its
//! experts in another file are the two that come up); and a placement a tensor rule of the row
//! decides by name ([`CostGap::OffloadRules`], `-ot`), which no rule of the daemon follows.
//! A card the host did not read prices the launch and gives no verdict: the GB of an option is a
//! fact of the file and the settings, the tone is a fact of the card.

use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::launch::argv::{has_option, last_option_value};
use crate::launch::estimate::FIXED_MIB;
use crate::launch::kv_shape::KvShape;
use crate::launch::max_context;
use crate::launch::plan::LaunchPlan;
use crate::launcher::plan::file_facts::gguf_artifact;
use crate::launcher::preflight::weights_on_disk;
use crate::model_file::gguf::GgufFacts;
use crate::model_file::gguf_layers::WeightLayers;
use crate::model_profile::{WeightPlacement, weight_placement};
use crate::product::Cause;
use crate::profile_edit::{self, PreparedText};
use std::path::PathBuf;
use std::sync::Arc;

use super::model_header;
use super::preview::{
    Catalog, Estimate, GpuFacts, KnobEdit, MachineMemory, MaxContext, PreviewError, PreviewSource,
    RamFacts, Verdict, auto_fit, estimate_of, preview_plan, verdict,
};
use super::side_by_side;

/// The most candidates one call answers. Far more than a page draws options (the three presets,
/// four placements, the cache types of the engine and the depths of the look-ahead), and the bound
/// is what keeps one read of one file behind a page that misbehaves.
pub const MAX_COST_CANDIDATES: usize = 24;

/// One option the window wants priced: the id it names the answer by, and the knob edits that
/// spell the option out (the same pairs [`preview::profile_preview`] takes).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CostCandidate {
    /// The window's own name for the option, answered back beside its price.
    pub id: String,
    /// The knobs this option sets, as the catalog names them.
    pub edits: Vec<KnobEdit>,
}

/// Why an option has no price, in a stable word and, for a refusal, the library's own sentence.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum CostGap {
    /// The candidate is not an option of this engine: the library's sentence says which field and
    /// which value it refuses.
    Refused {
        /// The refusal as the preview words it.
        words: String,
    },
    /// The cache of that launch cannot be sized: a cache type the engine's table does not name,
    /// never f16.
    CacheUnpriced,
    /// The weights' placement cannot be priced: no layer count in the file, a tensor table that
    /// costs no figure, tensors that do not account for the file, or weights that were never
    /// weighed (a missing artifact).
    WeightsUnpriced,
    /// The row's raw arguments place tensors by name (`-ot`), which no rule of the daemon follows.
    OffloadRules,
    /// A part of the launch that cannot be weighed: the vision projector its card holds whose file
    /// is not there. The whole figure is unknown then, and the parts that were read stay read.
    Unweighed,
}

/// The price of one candidate launch: the estimate and verdict of that launch as the profile
/// preview answers them, beside where its weights stand.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CostOption {
    /// The id the window sent.
    pub id: String,
    /// The estimate of that launch, in the parts a rail draws. `Estimate::total_mib` says nothing
    /// for a launch that keeps weights in system memory, which is what `gpu_mib` is for.
    pub estimate: Estimate,
    /// The verdict on that launch against the card, as the rail's is worked out.
    pub verdict: Verdict,
    /// The device memory that launch costs: what the card holds, weights, cache, projector and
    /// allowance together. `None` when the option has no price.
    pub gpu_mib: Option<u64>,
    /// The weights that launch stands on the card.
    pub weights_gpu_mib: Option<u64>,
    /// The weights that launch leaves in system memory.
    pub weights_ram_mib: Option<u64>,
    /// The bytes of the draft (MTP) blocks that launch loads: the look-ahead's share of the file.
    /// `None` when the weights were never weighed.
    pub draft_mib: Option<u64>,
    /// Whether that launch leaves weights in system memory, by the engine's own fit or by the
    /// arguments.
    pub spills: bool,
    /// Why the option has no price, when it has none.
    pub gap: Option<CostGap>,
}

/// The prices of a list of candidate launches of one row, and the machine they are judged against.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CostPreview {
    /// The row every candidate was built on.
    pub model: String,
    /// The engine of that row, as the preview names it.
    pub engine: String,
    /// The card as the caller measured it.
    pub gpu: GpuFacts,
    /// The system memory as the caller measured it.
    pub ram: RamFacts,
    /// The most context the row's model can serve: where a window stops its ladder of sizes.
    pub max_context: Option<MaxContext>,
    /// One answer per candidate, in the order they were sent.
    pub options: Vec<CostOption>,
}

/// The catalog, the machine and the artifact of one row, read **once** for a list of candidates.
struct Row {
    key: String,
    catalog: Catalog,
    /// The catalog file, kept to load each candidate's parse the way the daemon loads its own
    /// (`Config::load_parsed`: the load `PreparedConfigEdit::loaded_candidate` does, from a parse
    /// that is in hand).
    path: PathBuf,
    /// The file's text, parsed once: every candidate's edits are made on it.
    text: PreparedText,
    machine: MachineMemory,
    /// The plan of the row as it is saved: every candidate's launch names its artifact.
    baseline: LaunchPlan,
    /// The metadata of that artifact, read at `Want::TensorWeights` once for the whole list (and
    /// once per version of the file: `model_header`), and `None` when the launch names no file that
    /// reads as a GGUF, or the file is not there, or it does not parse: an unknown, which is no
    /// figure and never a zero.
    facts: Option<Arc<GgufFacts>>,
}

/// The prices of `candidates` for the row `model_key` of `source`'s catalog, and nothing written.
///
/// # Errors
///
/// [`PreviewError::TooManyCandidates`] for a list over [`MAX_COST_CANDIDATES`], refused before
/// anything is read; the other [`PreviewError`]s as for [`preview::profile_preview`], for the row
/// and the catalog. A candidate that is not an option of the engine is no error: it is answered
/// with [`CostGap::Refused`].
pub fn profile_costs(
    source: &PreviewSource,
    model_key: &str,
    candidates: &[CostCandidate],
) -> Result<CostPreview, PreviewError> {
    if candidates.len() > MAX_COST_CANDIDATES {
        return Err(PreviewError::TooManyCandidates {
            count: candidates.len(),
            max: MAX_COST_CANDIDATES,
        });
    }
    let row = Row::open(source, model_key)?;
    // the candidates are independent: priced side by side, answered in the order they were sent
    let options = side_by_side::in_order(
        candidates,
        side_by_side::workers_for(candidates.len()),
        |candidate| row.price(candidate),
    );
    Ok(CostPreview {
        model: model_key.to_owned(),
        engine: row.catalog.row.backend_kind().as_str().to_owned(),
        gpu: row.machine.gpu_facts(),
        ram: row.machine.ram_facts(),
        max_context: row
            .facts
            .as_deref()
            .and_then(|facts| max_context::of_plan(&row.baseline, facts))
            .map(MaxContext::from),
        options,
    })
}

impl Row {
    /// The one read of the row: its catalog text, its saved plan, and the metadata of the model
    /// file that plan names, at the depth the deepest candidate needs.
    fn open(source: &PreviewSource, model_key: &str) -> Result<Self, PreviewError> {
        let (mut catalog, _) = Catalog::read(source, model_key)?;
        let text = catalog.prepared_text()?;
        let baseline = preview_plan(&catalog.config, &catalog.row)?;
        let facts = gguf_artifact(&baseline)
            .and_then(|path| model_header::tensor_facts(&path))
            .or_else(|| model_header::native_facts(&baseline));
        Ok(Self {
            key: model_key.to_owned(),
            path: source.catalog().to_path_buf(),
            machine: *source.machine(),
            catalog,
            text,
            baseline,
            facts,
        })
    }

    /// The price of one candidate: its launch as the preview builds it, and the placement of its
    /// weights beside the estimate. A candidate that is not an option of this engine is answered
    /// with the library's refusal, and costs no more than the words of it.
    fn price(&self, candidate: &CostCandidate) -> CostOption {
        match self.launch(candidate) {
            Ok(option) => option,
            Err(error) => CostOption {
                id: candidate.id.clone(),
                estimate: Estimate::default(),
                verdict: Verdict::Unknown,
                gpu_mib: None,
                weights_gpu_mib: None,
                weights_ram_mib: None,
                draft_mib: None,
                spills: false,
                gap: Some(CostGap::Refused {
                    words: error.to_string(),
                }),
            },
        }
    }

    /// The launch of one candidate, as [`preview::profile_preview`] builds it: the lift of its
    /// edits into the row's text, the text loaded the way the daemon loads it, the plan of that
    /// row, and the estimate and verdict of that plan.
    fn launch(&self, candidate: &CostCandidate) -> Result<CostOption, PreviewError> {
        let spec = self.catalog.row.backend_kind().spec();
        let lifted = profile_edit::lift_all(spec, &self.catalog.file, &candidate.edits)?;
        // the parse that read the candidate back is the one the load lays its layers over
        let edited = self.text.candidate_text(&self.catalog.file, &lifted)?;
        let after = Config::load_parsed(&self.path, edited.parsed).map_err(|source| {
            PreviewError::Candidate {
                source: Cause::new(source),
            }
        })?;
        let row = after
            .resolve_model(&self.key)
            .map_err(|error| PreviewError::Candidate {
                source: Cause::new(error),
            })?
            .clone();
        let plan = preview_plan(&after, &row)?;
        let weights_bytes = weights_on_disk(&after, &row);
        let estimate = estimate_of(&after, &row, &plan, self.facts.as_deref());
        let placement = price_placement(
            &plan,
            self.facts.as_deref(),
            &estimate,
            &self.machine,
            weights_bytes,
        );
        Ok(CostOption {
            id: candidate.id.clone(),
            verdict: verdict(&estimate, &self.machine, auto_fit(&plan)),
            estimate,
            spills: placement.spills,
            gpu_mib: placement.gpu_mib,
            weights_gpu_mib: placement.weights_gpu_mib,
            weights_ram_mib: placement.weights_ram_mib,
            draft_mib: placement.draft_mib,
            gap: placement.gap,
        })
    }
}

/// The engine's allowance the launch carries: the estimate states it only where it states the
/// weights, and a launch that leaves weights in system memory needs the same 2 GiB on the card
/// (the fit's rules count it the same way, `launch::estimate::FIXED_MIB`).
fn allowance(estimate: &Estimate) -> u64 {
    estimate.engine_mib.max(FIXED_MIB)
}

/// What one launch's weights cost, and where they stand.
struct Priced {
    /// The device memory the launch costs, weights, cache, projector and allowance together.
    gpu_mib: Option<u64>,
    weights_gpu_mib: Option<u64>,
    weights_ram_mib: Option<u64>,
    draft_mib: Option<u64>,
    spills: bool,
    gap: Option<CostGap>,
}

impl Priced {
    /// A price the daemon cannot give, with the reason and no number.
    fn unpriced(draft_mib: Option<u64>, spills: bool, gap: CostGap) -> Self {
        Self {
            gpu_mib: None,
            weights_gpu_mib: None,
            weights_ram_mib: None,
            draft_mib,
            spills,
            gap: Some(gap),
        }
    }

    /// An offloading launch whose parts are filled in by [`Self::split`].
    fn offloading(draft_mib: Option<u64>) -> Self {
        Self {
            gpu_mib: None,
            weights_gpu_mib: None,
            weights_ram_mib: None,
            draft_mib,
            spills: true,
            gap: None,
        }
    }

    /// Every weight on the card: the launch the estimate states whole, and the weights it states.
    /// A cache the estimate cannot size leaves the launch's figure unknown, which is the reason
    /// the option has no price.
    fn resident(estimate: &Estimate, weights_mib: u64, draft_mib: Option<u64>) -> Self {
        let (gap, gpu_mib) = match estimate.total_mib {
            Some(total) => (None, Some(total)),
            None => (
                Some(if estimate.kv_mib.is_none() {
                    CostGap::CacheUnpriced
                } else {
                    CostGap::Unweighed
                }),
                None,
            ),
        };
        Self {
            gpu_mib,
            weights_gpu_mib: Some(weights_mib),
            weights_ram_mib: Some(0),
            draft_mib,
            spills: false,
            gap,
        }
    }

    /// The weights split between the card and system memory: `moved` bytes of them in system
    /// memory, with the cache of the layers that moved following them onto it.
    fn into_split(
        mut self,
        file_bytes: u64,
        moved_bytes: u64,
        moved_cache_mib: u64,
        estimate: &Estimate,
    ) -> Self {
        let kept = file_bytes.saturating_sub(moved_bytes);
        self.weights_gpu_mib = Some(kept / BYTES_PER_MIB);
        self.weights_ram_mib = Some(moved_bytes / BYTES_PER_MIB);
        self.spills = true;
        self.gpu_mib = match (estimate.kv_mib, estimate.projector_mib) {
            (Some(kv), Some(projector)) => Some(
                kept / BYTES_PER_MIB
                    + kv.saturating_sub(moved_cache_mib)
                    + projector
                    + allowance(estimate),
            ),
            (None, _) => {
                self.gap = Some(CostGap::CacheUnpriced);
                None
            }
            (_, None) => {
                self.gap = Some(CostGap::Unweighed);
                None
            }
        };
        self
    }
}

const BYTES_PER_MIB: u64 = 1_048_576;

/// The device memory, the weight split and the look-ahead's share of one candidate launch.
///
/// The estimate says where a launch that offloads puts its weights only as "not on the card"; this
/// reads the file's own layer table for the figure, on the rules the module header states, and
/// answers [`CostGap`] when the file cannot be read that way.
/// The device memory, the weight split and the look-ahead's share of one candidate launch.
///
/// The estimate says where a launch that offloads puts its weights only as "not on the card"; this
/// reads the file's own layer table for the figure, on the rules the module header states, and
/// answers [`CostGap`] when the file cannot be read that way.
fn price_placement(
    plan: &LaunchPlan,
    facts: Option<&GgufFacts>,
    estimate: &Estimate,
    machine: &MachineMemory,
    weights_bytes: Option<u64>,
) -> Priced {
    let args = plan.built().args.as_slice();
    let parts = Parts {
        args,
        layers: facts.and_then(|facts| facts.weight_layers.as_ref()),
        facts,
        estimate,
        draft: draft_mib(plan, facts.and_then(|facts| facts.weight_layers.as_ref())),
        file_bytes: weights_bytes.filter(|bytes| *bytes > 0),
    };
    // No weights to place: a remote row, a missing artifact, an empty file.
    let Some(file_bytes) = parts.file_bytes else {
        return Priced::unpriced(
            parts.draft,
            plan.facts().offloads_weights,
            CostGap::WeightsUnpriced,
        );
    };
    if plan.facts().offloads_weights {
        price_offloaded(&parts, file_bytes)
    } else {
        price_resident(plan, &parts, file_bytes, machine)
    }
}

/// The parts of one candidate the placement rules read: the arguments of its built command, the
/// layer table of the file it names, its estimate, the look-ahead's share, and the size of the
/// file on disk.
struct Parts<'a> {
    args: &'a [String],
    layers: Option<&'a WeightLayers>,
    facts: Option<&'a GgufFacts>,
    estimate: &'a Estimate,
    draft: Option<u64>,
    /// The bytes of the weights on disk, and `None` when they were never weighed.
    file_bytes: Option<u64>,
}

/// A launch that leaves part of its weights in system memory because the **arguments** say so:
/// `-ot` (a rule the daemon does not follow), `--cpu-moe` / `--n-cpu-moe N` (the routed experts),
/// or a layer count below the model's (`-ngl`). An expert offload moves the routed experts and
/// leaves the cache where it stands; a layer offload moves whole layers, and the cache of the
/// layers it moved with them.
fn price_offloaded(parts: &Parts, file_bytes: u64) -> Priced {
    if states(parts.args, &["-ot", "--override-tensor"]) {
        return Priced::unpriced(parts.draft, true, CostGap::OffloadRules);
    }
    let Some(layers) = parts
        .layers
        .filter(|layers| layers.accounts_for(file_bytes))
    else {
        return Priced::unpriced(parts.draft, true, CostGap::WeightsUnpriced);
    };
    let (moved_bytes, moved_from, moved_to) = if states(parts.args, &["--cpu-moe", "-cmoe"]) {
        (layers.experts(), 0, 0)
    } else {
        let count = option_value(parts.args, &["--n-cpu-moe", "-ncmoe"])
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0);
        if count > 0 {
            (layers.moved_experts(0, count), 0, 0)
        } else {
            // llama.cpp keeps the **last** `n` layers on the card, so the layers it moved are the
            // first `block_count - n`.
            let kept = option_value(parts.args, &["-ngl", "--gpu-layers", "--n-gpu-layers"])
                .and_then(|value| value.parse::<i64>().ok())
                .unwrap_or(0);
            let first = layers
                .layers()
                .saturating_sub(u64::try_from(kept).unwrap_or(0));
            (layers.moved(0, first), 0, first)
        }
    };
    Priced::offloading(parts.draft).into_split(
        file_bytes,
        moved_bytes,
        moved_cache(parts.facts, parts.estimate, moved_from, moved_to),
        parts.estimate,
    )
}

/// A launch that stands its weights on the card, and the Auto-Fit launch that moves layers of its
/// own: the estimate states the whole figure for both, and the layers an Auto-Fit launch moves come
/// from the file's table (the engine lowers its layer count until the launch fits the memory it
/// will have).
fn price_resident(
    plan: &LaunchPlan,
    parts: &Parts,
    file_bytes: u64,
    machine: &MachineMemory,
) -> Priced {
    let Some(weights_mib) = parts.estimate.weights_mib else {
        return Priced::unpriced(parts.draft, false, CostGap::WeightsUnpriced);
    };
    let over = match (parts.estimate.total_mib, machine.available_mib()) {
        (Some(total), Some(target)) => total.saturating_sub(target),
        _ => 0,
    };
    let placement = weight_placement(plan.built().backend, parts.args);
    if placement != WeightPlacement::AutoFit || over == 0 {
        let mut price = Priced::resident(parts.estimate, weights_mib, parts.draft);
        price.weights_ram_mib = Some((file_bytes / BYTES_PER_MIB).saturating_sub(weights_mib));
        return price;
    }
    let Some(layers) = parts
        .layers
        .filter(|layers| layers.accounts_for(file_bytes))
    else {
        return Priced::unpriced(parts.draft, true, CostGap::WeightsUnpriced);
    };
    let moved = layers_to_move(layers, parts.facts, parts.estimate, file_bytes, machine);
    Priced::offloading(parts.draft).into_split(
        file_bytes,
        layers.moved(0, moved),
        moved_cache(parts.facts, parts.estimate, 0, moved),
        parts.estimate,
    )
}

/// The layers an Auto-Fit launch moves to bring its device memory under `target`: the smallest
/// count for which the card holds what is left, and every layer of the model when none does.
fn layers_to_move(
    layers: &WeightLayers,
    facts: Option<&GgufFacts>,
    estimate: &Estimate,
    file_bytes: u64,
    machine: &MachineMemory,
) -> u64 {
    let total = layers.layers();
    let Some(target) = machine.available_mib() else {
        return 0;
    };
    let fixed = allowance(estimate) + estimate.projector_mib.unwrap_or(0);
    for moved in 1..=total {
        let kept = file_bytes.saturating_sub(layers.moved(0, moved)) / BYTES_PER_MIB;
        let cache = estimate
            .kv_mib
            .unwrap_or(0)
            .saturating_sub(moved_cache(facts, estimate, 0, moved));
        if kept.saturating_add(cache).saturating_add(fixed) <= target {
            return moved;
        }
    }
    total
}

/// The part of the launch's cache that stands in system memory with the layers in `from .. to`:
/// the whole cache in the proportion of its **caching** layers that moved. The recurrent state of
/// a hybrid model follows its layers in the same proportion, which is the smaller of the two
/// shares: the card is never credited with more than the launch holds there.
fn moved_cache(facts: Option<&GgufFacts>, estimate: &Estimate, from: u64, to: u64) -> u64 {
    let kv = estimate.kv_mib.unwrap_or(0);
    if to <= from || kv == 0 {
        return 0;
    }
    let Some(shape) = facts.and_then(KvShape::of) else {
        return 0;
    };
    let caching = shape.kv_layers().max(1);
    let moved = shape.caching_in(from, to).min(caching);
    kv.saturating_mul(moved) / caching
}

/// The bytes of the draft (MTP) blocks this launch loads: one block a drafted token, and no block
/// the file does not hold. A launch that does not run an MTP head loads none.
fn draft_mib(plan: &LaunchPlan, layers: Option<&WeightLayers>) -> Option<u64> {
    let layers = layers?;
    let args = plan.built().args.as_slice();
    let mode = option_value(args, &["--spec-type"])?;
    if !mode.to_ascii_lowercase().contains("mtp") {
        return Some(0);
    }
    let depth = option_value(args, &["--spec-draft-n-max", "--draft-n-max"])
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(0);
    Some(layers.draft_used(depth) / BYTES_PER_MIB)
}

/// The value the last spelling of `flags` states, in the argument list of the built command.
fn option_value(args: &[String], flags: &[&str]) -> Option<String> {
    last_option_value(args, flags)
}

/// Whether `args` state any of `flags` (a flag that stands alone, such as `--cpu-moe`, or an
/// option that places tensors by name, such as `-ot`).
fn states(args: &[String], flags: &[&str]) -> bool {
    flags.iter().any(|flag| has_option(args, flag))
}
