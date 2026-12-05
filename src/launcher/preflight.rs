//! The OOM preflight of a launch: does the model fit this machine, asked before the running model
//! is touched. It reads the plan (the engine, the slots and how they share the context, the
//! cache it states, the projector it loads, whether the weights are partly offloaded) and
//! the memory the caller measured, and answers with one of
//! four verdicts. Judging samples nothing: the caller measures the machine (`read_memory` and
//! `MemoryFacts::sample`, outside the Supervisor lock) and weighs and reads the artifacts
//! (`weights_on_disk`, `projector_bytes` and the model file's metadata, in the one call
//! `judgeable_artifacts` a caller that judges takes). `read_memory` is that one measuring every
//! caller of the card shares: the card, the host, and the device memory of the process group that
//! is about to stop.
//!
//! The estimate is `launch::estimate`'s, and it is filled one way for every consumer:
//! [`LaunchFacts`] reads a plan into the launch's KV footprint, its cache types
//! (`launch::kv_precision`), the dimensions of the model's cache (`launch::kv_shape`, from the
//! file the caller read) and its weighed projector — the same function the fit of a `/models` row
//! (`launcher::fit`) and the desktop's profile preview call, which is why the three cannot state
//! different figures for one launch (`launcher::fit_tests` pins it). Only an
//! engine whose weights sit in VRAM, on a launch that keeps them there, is judged; for any other,
//! for a remote artifact, for a projector the card holds whose file is not there, and for memory
//! the host did not report, the answer is `Unknown`, which
//! never blocks. A `Warn` is an estimate above the VRAM the launch will have once the running
//! model has let go; a `Block` is weights above the whole VRAM and RAM of the machine together,
//! which the weights alone say and an unreadable projector never undoes.
//! `Replicated` KV (Strata, PolyStrata) is counted but never reached: those engines are not judged.
//!
//! A verdict with something to say has two forms of the same finding: `report` writes the sentence
//! the reply, the event and `ib doctor` carry, and `facts` the figures of it that the reply writes
//! as a typed object (`protocol::preflight`). The line is what says whether there is a finding at
//! all; the figures are total, so a refusal of a launch that cannot fit never waits on a figure.
//! Both forms are built from the same measuring, and every figure the host did not report is
//! absent from the object, never a zero.

use crate::backend_kind::BackendKind;
use crate::backend_kind::fit_rules::FitRule;
use crate::config::{Config, ModelConfig};
use crate::launch::estimate::{EstimateInput, EstimateParts};
use crate::launch::kv_precision::StatedCache;
use crate::launch::kv_shape::{Basis, KvShape};
use crate::launch::kv_size::KvSize;
use crate::launch::plan::{AdmissionFacts, LaunchPlan};
use crate::launch::projector::{self, ProjectorBytes};
use crate::launch::slots::{Pool, SlotPolicy};
use crate::launcher::fit::draft::DraftHead;
use crate::launcher::fit::flags::PlanFlags;
use crate::launcher::fit::resident::{auto_fit_verdict, resident_split};
use crate::launcher::plan::file_facts;
use crate::model_file::gguf;
use crate::model_file::gguf_weights::WeightBytes;
use crate::model_profile::{WeightPlacement, artifact_bytes, weight_placement};
use crate::platform::host::GpuProbe;
use crate::platform::machine::memory_total;
use crate::protocol::models::FitVerdict;
use crate::protocol::preflight::PreflightFacts;
use crate::units::Pid;

const BYTES_PER_MIB: u64 = 1_048_576;

/// The device memory of the process group the caller is about to stop, as far as the host said.
/// The two cases that carry no number ask different questions: a cold start has nothing to free,
/// and an outgoing process whose holding cannot be read leaves the memory a restart will have
/// unknown — `None` for one is not the absence the other reports.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Holding {
    /// No process runs: the caller named no outgoing group.
    #[default]
    Absent,
    /// A process runs, and the host did not say what it holds.
    Unreadable,
    /// It holds this many MiB on the card.
    Known(u64),
}

impl Holding {
    /// The MiB of it, `None` for a cold start and for a holding the host did not report: never a
    /// zero, which would read as a model that holds nothing.
    pub(crate) fn mib(self) -> Option<u64> {
        match self {
            Self::Known(mib) => Some(mib),
            Self::Absent | Self::Unreadable => None,
        }
    }
}

/// What the machine said when the card, the host and the outgoing process group were read, every
/// figure `None` when its read failed. `free_mib` is the card as it stands now; [`Self::free_after`]
/// is the figure a launch that follows this reading gets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct MemoryReading {
    /// Device memory of the first card.
    pub(crate) total_mib: Option<u64>,
    /// What is free on it now.
    pub(crate) free_mib: Option<u64>,
    /// The system memory of the host.
    pub(crate) ram_total_mib: Option<u64>,
    /// What the outgoing process group holds on the card.
    pub(crate) holding: Holding,
}

impl MemoryReading {
    /// The device memory a launch that follows this reading will have: what is free, plus what the
    /// outgoing group gives up, never more than the whole card. `None` when the card was not read,
    /// and when a process runs whose holding the host did not report.
    pub(crate) fn free_after(&self) -> Option<u64> {
        let free = self.free_mib?;
        match self.holding {
            Holding::Absent => Some(free),
            Holding::Unreadable => None,
            Holding::Known(held) => Some(
                free.saturating_add(held)
                    .min(self.total_mib.unwrap_or(u64::MAX)),
            ),
        }
    }
}

/// Reads the card through `gpu`, the system memory from the host, and the device memory of the
/// process group led by `outgoing`: what that model holds is what a restart of its launch frees.
/// The one measuring every caller judges against — the daemon's OOM preflight and the desktop's
/// profile preview alike. Takes as long as the GPU helper does, so the caller holds no lock; a read
/// that fails leaves its figures `None`. The outgoing group is asked only when the card itself was
/// read: without that figure the memory a restart will have is unknown anyway, and each ask is a
/// slow helper call.
pub(crate) fn read_memory(gpu: &dyn GpuProbe, outgoing: Option<Pid>) -> MemoryReading {
    // best effort: a card that cannot be read leaves its figures unknown, which never blocks.
    let card = gpu.memory_mib().ok();
    // One read of the outgoing process: its figure is both the free memory's second half and the
    // caller's `held` figure.
    let holding = match card.and(outgoing) {
        None => Holding::Absent,
        Some(pid) => match gpu.release_sample(pid) {
            Some((_, held)) => Holding::Known(held.get()),
            None => Holding::Unreadable,
        },
    };
    MemoryReading {
        total_mib: card.map(|card| card.total.get()),
        free_mib: card.map(|card| card.free.get()),
        ram_total_mib: memory_total().map(|bytes| bytes / BYTES_PER_MIB),
        holding,
    }
}

/// What the machine has, as far as the host said. Each figure is `None` when it could not be read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct MemoryFacts {
    /// Device memory of the first card in MiB.
    pub(crate) vram_total_mib: Option<u64>,
    /// The device memory the launch will have: what is free, plus what the model that is about
    /// to stop holds. `None` when a model runs and what it holds cannot be read.
    pub(crate) vram_free_mib: Option<u64>,
    /// The system memory of the host. Total, not available: a busy host (page cache, the model
    /// that is about to stop) must not make a launch look impossible.
    pub(crate) ram_total_mib: Option<u64>,
    /// The commit charge the host can still grant; `None` where it does not say (Linux).
    pub(crate) commit_free_mib: Option<u64>,
    /// The device memory the model that is about to stop holds on the card, as far as the host
    /// reported it: absent for a cold start (nothing runs) and for a process whose holding cannot
    /// be read. The same reading that makes [`Self::vram_free_mib`] known.
    pub(crate) engine_holds_mib: Option<u64>,
}

impl MemoryFacts {
    /// Reads the machine as [`read_memory`] does and states it as a preflight judges against it:
    /// the free figure is the card's, plus the outgoing group's holding, capped at the card.
    pub(crate) fn sample(gpu: &dyn GpuProbe, outgoing: Option<Pid>) -> Self {
        Self::of(&read_memory(gpu, outgoing))
    }

    /// The machine as a preflight judges against `reading`: the free figure is the card's, plus
    /// the outgoing group's holding, capped at the card ([`MemoryReading::free_after`]). The one
    /// place a reading becomes facts, for the preflight's own sample and for the verdict the
    /// control plane publishes beside each model row (`launcher::fit`).
    pub(crate) fn of(reading: &MemoryReading) -> Self {
        Self {
            vram_total_mib: reading.total_mib,
            vram_free_mib: reading.free_after(),
            ram_total_mib: reading.ram_total_mib,
            engine_holds_mib: reading.holding.mib(),
            commit_free_mib: None,
        }
    }

    /// The machine's memory a launch's weights are measured against, when both of its totals are
    /// reported and `weights_mib` is more than the card and the host together hold: the figure
    /// the block rule names, `None` when the weights are within it and when either total is
    /// unknown. The one rule the preflight's `Block` and the fit of a model row share.
    pub(crate) fn exceeded_by(&self, weights_mib: u64) -> Option<u64> {
        let (Some(vram), Some(ram)) = (self.vram_total_mib, self.ram_total_mib) else {
            return None;
        };
        let machine_mib = vram.saturating_add(ram);
        (weights_mib > machine_mib).then_some(machine_mib)
    }

    /// The same machine with nothing running on it: the whole card is free. What `ib doctor`
    /// judges a catalog against, since it reports on the machine and not on today's load.
    pub(crate) fn emptied(self) -> Self {
        Self {
            vram_free_mib: self.vram_total_mib,
            engine_holds_mib: None,
            ..self
        }
    }
}

/// The weights of a launch that the size of its file says something about at all: an engine whose
/// weights sit on the card, and a file of at least 1 MiB (a smaller one is no model's weights).
/// `None` for a remote artifact, for a file that is not there, and for the engines that keep their
/// weights outside VRAM (Strata and PolyStrata place the experts in system memory, vLLM fetches
/// its weights into a share of the card). The one floor every judgement of a row's launch shares:
/// the preflight's, and the `fit` the control plane publishes beside each row of `/models`.
///
/// This is the **engine's** answer, the gate the OOM preflight judges with; a FreeToken launch the
/// adapter puts on the card is judged by its own rule, not by this one
/// ([`LaunchPlan::weights_on_the_card`]), and the row's `artifact_bytes` is published for
/// every engine whose artifact is local.
pub(crate) fn weights_on_the_card(kind: BackendKind, weights_bytes: Option<u64>) -> Option<u64> {
    card_weights(kind.capabilities().weights_in_vram, weights_bytes)
}

/// [`weights_on_the_card`] for the **launch's** own answer: a FreeToken row that states
/// no knob that moves weights stands them on its card, and the fit places them by the resident
/// arithmetic; a row that states such a knob or `--device`, and a row with no plan, do not. The
/// floor is the same 1 MiB: a smaller file is no model's weights.
pub(crate) fn card_weights(on_the_card: bool, weights_bytes: Option<u64>) -> Option<u64> {
    weights_bytes.filter(|bytes| on_the_card && *bytes >= BYTES_PER_MIB)
}

/// Where a launch puts its weights, as its engine's fit rule reads the plan.
///
/// llama.cpp and NInfer answer for the engine: their weights stand on the card, and the fit's
/// resident rule is the preflight's rule for the same launch. A FreeToken row answers for
/// itself — a built command that states none of the knobs that move weights off the card is a
/// **resident** launch on the card its `--gpu` names (the first where it names none), any other
/// FreeToken row is judged by no rule. Strata, PolyStrata and vLLM keep their weights out of the
/// resident estimate (their rules place them part on the card, part in system memory) and answer
/// the engine's `weights_in_vram`, which is false.
fn launch_weights_on_the_card(plan: &LaunchPlan) -> bool {
    let caps = plan.spec().caps;
    match caps.fit {
        FitRule::Stream(_) => PlanFlags::of_plan(plan).on_the_card,
        _ => caps.weights_in_vram,
    }
}

/// The weights of a launch the preflight measures against the machine: [`weights_on_the_card`],
/// and a launch that keeps them there. A launch that offloads part of them to system RAM is not
/// judged at all: the preflight answers `Unknown` and the switch goes ahead. The verdict the
/// control plane publishes beside a model row (`launcher::fit`) has a rule of its own for such a
/// launch, built on the same block rule ([`MemoryFacts::exceeded_by`]).
pub(crate) fn judged_weights_bytes(
    kind: BackendKind,
    weights_bytes: Option<u64>,
    offloads_weights: bool,
) -> Option<u64> {
    if offloads_weights {
        None
    } else {
        weights_on_the_card(kind, weights_bytes)
    }
}

/// The size on disk of the weights `model` loads from the catalog's model directory, for an engine
/// whose file size says something about the card (`weights_in_vram`) and a model that has a local
/// file; `None` for any other (a remote artifact, weights streamed from RAM) and for a file that
/// is not there.
pub(crate) fn weights_on_disk(config: &Config, model: &ModelConfig) -> Option<u64> {
    if !model.backend_kind().capabilities().weights_in_vram {
        return None;
    }
    artifact_bytes(&model.local_artifact(&config.settings.model_dir)?)
}

/// The projector of `plan`'s launch, weighed: the path its command names and the engine's
/// offload switch are `launch::projector`'s reading, and the size of the file is this module's
/// measure of an artifact, the same `artifact_bytes` the weights get. A launch that names no
/// projector, one that keeps it off the card and one whose engine starts the reader on demand stand
/// for nothing on it. A launch that loads a
/// projector onto the card whose file is not there, or cannot be read, is `Unknown`: the estimate
/// says nothing then, as it does for weights it cannot weigh, and never counts a projector zero.
///
/// The path is the command's. A catalog row's `mmproj` reaches the command already joined under
/// `model_dir` by the adapter (`mmproj_path`); a raw `--mmproj rel.gguf` reaches the engine as
/// written and the engine resolves it against **its** working directory, which this function does
/// not know. A relative path is therefore `Unknown`, and never the file of the same name under
/// `model_dir` that the engine would not open.
pub(crate) fn projector_bytes(plan: &LaunchPlan) -> ProjectorBytes {
    let projector::Projector::OnCard(path) = projector::of(plan) else {
        return ProjectorBytes::Absent;
    };
    if !path.is_absolute() {
        return ProjectorBytes::Unknown;
    }
    ProjectorBytes::on_card(artifact_bytes(&path))
}

/// What the estimate of one launch counts, read off that launch's plan: the tokens of its KV
/// caches and how many of them there are, the cache types it states, the dimensions of the
/// model's cache where the caller read the model file, and the projector its card holds. The
/// **one** way an [`EstimateInput`] is filled, by the OOM preflight, by the fit of a `/models`
/// row (`launcher::fit`) and by the desktop's profile preview alike: the three cannot state a
/// different figure for one launch, because they read the same plan and do the same arithmetic.
///
/// The dimensions come from the model file (`launch::kv_shape`), which this module does not
/// read: the caller that holds no lock reads it and hands the shape in ([`Self::with_shape`]).
/// A caller that has none keeps the calibration, so the three agree on any launch whose file
/// they all read or none of them does.
///
/// A row whose launch the adapter refuses has no plan: its footprint is the catalog's `context`
/// once, its cache is the f16 precision the estimate is calibrated for, and its card holds no
/// projector of the launch's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LaunchFacts {
    /// The context tokens one KV cache of the launch holds.
    pub(crate) tokens: u64,
    /// How many such caches the launch keeps.
    pub(crate) copies: u64,
    /// The streams of the context one cache holds: a sliding-window cache keeps a window each.
    pub(crate) sequences: u64,
    /// The cache types the launch states, and the launch facts the engine's rules read.
    pub(crate) cache: StatedCache,
    /// The dimensions of the model's cache; the calibration where the file was not read.
    pub(crate) shape: KvShape,
    /// The projector its card holds, weighed.
    pub(crate) projector: ProjectorBytes,
    /// The flags of the launch its engine's fit rule reads, off the plan.
    pub(crate) flags: PlanFlags,
    /// The draft head its card holds (Strata's `--mtp` directory), weighed.
    pub(crate) draft_head: DraftHead,
    /// The bytes of the model's weights, split into the dense part and the routed experts, from
    /// the file the caller read: the parts the Pack rule places. `None` where the file was not
    /// read, is not a GGUF, states a tensor the format's table gives no figure for, or states
    /// experts it does not hold.
    pub(crate) weights: Option<WeightBytes>,
    /// PLE size from the native NInfer file when there is no GGUF tensor split.
    pub(crate) native_table_bytes: Option<u64>,
    /// Where **this launch** puts its weights, as its engine's rule reads the plan: a FreeToken
    /// row the adapter put on the card is a resident launch, and a row that states nothing is
    /// judged by no rule at all. `None` for a row with no plan, which is the engine's own answer.
    pub(crate) weights_on_the_card: Option<bool>,
}

impl LaunchFacts {
    /// The facts of a resolved `plan`: the footprint the preflight judges with and the cache the
    /// plan states, beside the `projector` the caller weighed.
    pub(crate) fn of_plan(plan: &LaunchPlan, projector: ProjectorBytes) -> Self {
        Self::of_row(Some(plan), 0, projector)
    }

    /// The facts of a model row: the plan's when the adapter built one, else the catalog's
    /// `context` once, at the f16 precision, with no projector of the launch's.
    pub(crate) fn of_row(
        plan: Option<&LaunchPlan>,
        context: u32,
        projector: ProjectorBytes,
    ) -> Self {
        let Some(plan) = plan else {
            return Self {
                tokens: u64::from(context),
                copies: 1,
                sequences: 1,
                projector,
                ..Self::default()
            };
        };
        let admission = plan.admission();
        let (tokens, copies) = kv_footprint(&admission);
        Self {
            tokens,
            copies,
            sequences: kv_sequences(&admission, copies),
            cache: StatedCache::of_plan(plan),
            shape: KvShape::CALIBRATION,
            projector,
            flags: PlanFlags::of_plan(plan),
            draft_head: DraftHead::Absent,
            weights: None,
            native_table_bytes: None,
            weights_on_the_card: Some(plan.weights_on_the_card()),
        }
    }

    /// The same facts over the dimensions of the model file the caller read: `None` (the file
    /// was not read, or states too little) keeps the calibration.
    pub(crate) fn with_shape(self, shape: Option<KvShape>) -> Self {
        Self {
            shape: shape.unwrap_or(KvShape::CALIBRATION),
            ..self
        }
    }

    /// The same facts over the draft head the caller weighed (`fit::draft::draft_head_bytes`).
    pub(crate) fn with_draft_head(self, draft_head: DraftHead) -> Self {
        Self { draft_head, ..self }
    }

    /// The same facts over the weight split of the model file the caller read: `None` (the file
    /// was not read, is no GGUF, states a tensor no figure costs, or states experts it does not
    /// hold) leaves the Pack rule with nothing to place, which is an unknown and never a guess.
    pub(crate) fn with_weights(self, weights: Option<WeightBytes>) -> Self {
        Self { weights, ..self }
    }

    /// The input table of a complete GGUF that this plan places outside device memory.
    pub(crate) fn host_table_bytes(&self, total_bytes: u64) -> u64 {
        let table = self
            .weights
            .filter(|weights| weights.total() <= total_bytes)
            .map(|weights| weights.table_bytes)
            .or(self.native_table_bytes);
        table
            .filter(|bytes| {
                (self.flags.host_ple || self.stream_ple().is_some()) && *bytes <= total_bytes
            })
            .unwrap_or(0)
    }

    /// FreeToken's PLE placement applies only to its Qwen GGUF loader and a measured table.
    pub(crate) fn stream_ple(&self) -> Option<crate::backend_kind::fit_rules::PleIo> {
        self.flags.stream_ple.filter(|_| {
            self.weights
                .is_some_and(|weights| weights.qwen4_35b && weights.table_bytes > 0)
        })
    }

    /// Where this launch puts its weights: the plan's answer when there was one, the engine's
    /// (`capabilities().weights_in_vram`) for a row whose launch the adapter refused.
    pub(crate) fn weights_on_the_card(&self, kind: BackendKind) -> bool {
        self.stream_ple().is_some()
            || self
                .weights_on_the_card
                .unwrap_or_else(|| kind.capabilities().weights_in_vram)
    }

    /// The KV cache of this launch's footprint, in MiB, sized the way the estimate sizes it: the
    /// cache types the plan states over the dimensions of the model file, for `tokens` cells of
    /// one cache and the launch's copies of it. `None` when the estimate cannot size the cache
    /// (a type the engine's table does not name). The fit's Pack and Share rules read a window
    /// of the footprint through this.
    pub(crate) fn kv_mib(&self, tokens: u64) -> Option<u64> {
        KvSize::of(&self.cache, &self.shape, self.sequences)
            .map(|size| size.mib(tokens, self.copies.max(1)))
    }

    /// [`Self::kv_mib`] for an engine whose artifact has no GGUF to size a cache from: `None`
    /// while the dimensions are the calibration's, one measured model's, which is a guess for
    /// every other model. The Share rule (vLLM) reads the cache so.
    pub(crate) fn sized_kv_mib(&self, tokens: u64) -> Option<u64> {
        (self.shape.basis != Basis::Calibration)
            .then(|| self.kv_mib(tokens))
            .flatten()
    }

    /// The launch's estimate in the parts a rail draws: the one arithmetic of `launch::estimate`
    /// over the weights on disk, the allowance, the cache and the projector.
    pub(crate) fn parts(
        &self,
        kind: BackendKind,
        weights_bytes: Option<u64>,
        offloads_weights: bool,
    ) -> EstimateParts {
        self.input(kind, weights_bytes, offloads_weights).parts()
    }

    /// The same estimate as a figure: [`Self::parts`]' total, for the tests that compare two
    /// launches by it. The check itself reads the parts (`LaunchPlan::verdict`).
    #[cfg(test)]
    pub(crate) fn estimate(
        &self,
        kind: BackendKind,
        weights_bytes: Option<u64>,
        offloads_weights: bool,
    ) -> Option<u64> {
        self.input(kind, weights_bytes, offloads_weights)
            .total_mib()
    }

    fn input(
        &self,
        kind: BackendKind,
        weights_bytes: Option<u64>,
        offloads_weights: bool,
    ) -> EstimateInput {
        EstimateInput {
            kind,
            weights_bytes: weights_bytes.map(|total| total - self.host_table_bytes(total)),
            offloads_weights,
            weights_on_the_card: self.weights_on_the_card(kind),
            tokens: self.tokens,
            copies: self.copies,
            kv: KvSize::of(&self.cache, &self.shape, self.sequences),
            projector: self.projector,
        }
    }
}

/// How a launch looks against the memory of the machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PreflightVerdict {
    /// It should fit the free VRAM.
    Fits,
    /// The estimate exceeds the free VRAM, though the weights alone fit the machine.
    Warn { estimate_mib: u64, free_mib: u64 },
    /// The weights alone exceed the VRAM and the RAM of the machine together.
    Block { weights_mib: u64, machine_mib: u64 },
    /// Not enough is known to say.
    Unknown,
}

/// What the reply line gains when the request overrode a block: the line, then this. The
/// terminal dashboard reads it to say that a model started over the preflight.
pub(crate) const OVERRODE_TAIL: &str = "; the request overrode it";

/// The verdict on one launch, with the model it is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Preflight {
    pub(crate) model: String,
    pub(crate) verdict: PreflightVerdict,
}

impl Preflight {
    /// The line the reply, the event and `ib doctor` carry: for `Warn` and `Block` only.
    pub(crate) fn report(&self) -> Option<String> {
        let model = &self.model;
        match self.verdict {
            PreflightVerdict::Warn {
                estimate_mib,
                free_mib,
            } => Some(format!(
                "model {model} may not fit: it needs about {estimate_mib} MiB of VRAM and {free_mib} MiB are available to it"
            )),
            PreflightVerdict::Block {
                weights_mib,
                machine_mib,
            } => Some(format!(
                "model {model} cannot fit: its weights alone are {weights_mib} MiB and the machine has {machine_mib} MiB of VRAM and RAM together"
            )),
            PreflightVerdict::Fits | PreflightVerdict::Unknown => None,
        }
    }

    /// The numbers of this check: what the verdict measured and the machine it measured it
    /// against. Every verdict has them — they are total, so a refusal can never be gated on a
    /// figure the host did not report. What makes a finding a reply's is its line
    /// ([`Self::report`]): a launch that fits, or is not judged, says nothing and writes no
    /// object. Of the verdict's own figures only a warning states an estimate; a block states the
    /// weights the verdict judged, not a re-reading of the bytes. `weights_bytes` is what the
    /// check weighed, the same measure the verdict judged.
    pub(crate) fn facts(&self, memory: &MemoryFacts, weights_bytes: u64) -> PreflightFacts {
        let (estimate_mib, available_mib, weights_mib) = match self.verdict {
            PreflightVerdict::Warn {
                estimate_mib,
                free_mib,
            } => (
                Some(estimate_mib),
                Some(free_mib),
                Some(weights_bytes / BYTES_PER_MIB),
            ),
            // A block rests on the two totals: its weights are the verdict's figure and what is
            // free may be unknown, which is no reason to let the launch through.
            PreflightVerdict::Block { weights_mib, .. } => {
                (None, memory.vram_free_mib, Some(weights_mib))
            }
            // Nothing to say, so no estimate and no free memory to state; the weights and the
            // machine are what the check measured.
            PreflightVerdict::Fits | PreflightVerdict::Unknown => (
                None,
                memory.vram_free_mib,
                Some(weights_bytes / BYTES_PER_MIB),
            ),
        };
        PreflightFacts {
            model: self.model.clone(),
            estimate_mib,
            available_mib,
            weights_mib,
            vram_total_mib: memory.vram_total_mib,
            ram_total_mib: memory.ram_total_mib,
            engine_holds_mib: memory.engine_holds_mib,
        }
    }

    /// Whether the verdict refuses the launch unless the request overrides it.
    pub(crate) fn blocks(&self) -> bool {
        matches!(self.verdict, PreflightVerdict::Block { .. })
    }
}

/// What a caller that judges a launch weighs and reads of its files: the size of its weights
/// on disk, the projector its card holds, and the dimensions of the model's cache from the file's
/// metadata (`None` when the file was not read or states too little).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct JudgedFiles {
    pub(crate) weights_bytes: u64,
    pub(crate) table_bytes: Option<u64>,
    pub(crate) projector: ProjectorBytes,
    pub(crate) shape: Option<KvShape>,
}

impl LaunchPlan {
    /// The preflight of this launch with the cache sized by the calibration: weights of
    /// `weights_bytes` on disk (`None` for a remote artifact or one that cannot be measured) and a
    /// projector of `projector` on its card (`projector_bytes`, `Absent` for a launch that loads
    /// none), judged against `memory`. A file under 1 MiB is no model's weights: it is not
    /// judged. The callers that judge a launch have read the model file and use
    /// [`Self::preflight_shaped`]; this is the form a test states a launch over the calibration in.
    #[cfg(test)]
    pub(crate) fn preflight(
        &self,
        weights_bytes: Option<u64>,
        projector: ProjectorBytes,
        memory: &MemoryFacts,
    ) -> Preflight {
        self.preflight_shaped(weights_bytes, projector, None, memory)
    }

    /// The preflight of this launch over the dimensions of the model file (`shape`, as
    /// [`KvShape::of`] reads them; `None` keeps the calibration).
    #[cfg(test)]
    pub(crate) fn preflight_shaped(
        &self,
        weights_bytes: Option<u64>,
        projector: ProjectorBytes,
        shape: Option<KvShape>,
        memory: &MemoryFacts,
    ) -> Preflight {
        let files = weights_bytes.map(|weights_bytes| JudgedFiles {
            weights_bytes,
            table_bytes: None,
            shape,
            projector,
        });
        self.preflight_files(files.as_ref(), memory)
    }

    /// Judge the full disk size against combined memory and the device-resident weights against VRAM.
    pub(crate) fn preflight_files(
        &self,
        files: Option<&JudgedFiles>,
        memory: &MemoryFacts,
    ) -> Preflight {
        Preflight {
            model: self.built().model_key.clone(),
            verdict: files.map_or(PreflightVerdict::Unknown, |files| {
                self.verdict(files, memory)
            }),
        }
    }

    /// Where this launch puts its weights, as its engine's fit rule reads the built command: the
    /// answer the row's estimate is gated on. The OOM preflight's own gate stays the
    /// engine's (`judged_weights_bytes`): the preflight judges no launch of these engines.
    pub(crate) fn weights_on_the_card(&self) -> bool {
        launch_weights_on_the_card(self)
    }

    /// The weights of this launch if it can be judged at all: [`judged_weights_bytes`] on the
    /// engine of the built command and the launch's own offload state.
    fn judged_weights(&self, weights_bytes: Option<u64>) -> Option<u64> {
        judged_weights_bytes(
            self.built().backend,
            weights_bytes,
            self.facts().offloads_weights,
        )
    }

    /// The size on disk of the weights of this launch when it is worth measuring the machine
    /// for it (`judged_weights`); `None` for a launch that can only be `Unknown`.
    pub(crate) fn judgeable_weights(&self, config: &Config) -> Option<u64> {
        let model = config.model(&self.built().model_key)?;
        self.judged_weights(weights_on_disk(config, model))
    }

    /// The files of this launch, weighed and read against `config`, when it is worth measuring
    /// the machine for it at all: its `judgeable_weights` beside the projector its card holds and
    /// the dimensions of the model's cache. One call for a caller that judges the launch — the
    /// daemon's switch, `ib doctor` — so the estimate is never fed weights without its projector
    /// or its cache. **This reads the model file**, like [`LaunchPlan::judge_model_file`], and so
    /// for callers that hold no lock.
    pub(crate) fn judgeable_artifacts(&self, config: &Config) -> Option<JudgedFiles> {
        let weights_bytes = self.judgeable_weights(config)?;
        let projector = projector_bytes(self);
        let mut files = JudgedFiles {
            weights_bytes,
            projector,
            shape: None,
            table_bytes: None,
        };
        let host_ple = PlanFlags::of_plan(self).host_ple;
        if host_ple && let Some(path) = file_facts::gguf_artifact(self) {
            let reads = gguf::read_weight_shards(&path);
            files.shape = match reads.first().and_then(Option::as_ref) {
                Some(first) => KvShape::of(first),
                None => file_facts::read_metadata(self)
                    .as_ref()
                    .and_then(KvShape::of),
            };
            files.table_bytes = reads
                .into_iter()
                .collect::<Option<Vec<_>>>()
                .and_then(|shards| gguf::weights_of_shards(&shards))
                .filter(|parts| parts.total() <= weights_bytes)
                .map(|parts| parts.table_bytes);
            return Some(files);
        }
        if self.built().backend == BackendKind::NInfer && host_ple {
            files.table_bytes = self
                .facts()
                .model_artifact
                .as_deref()
                .map(std::path::Path::new)
                .and_then(crate::model_file::ninfer::ple_bytes);
        }
        files.shape = file_facts::read_metadata(self)
            .as_ref()
            .and_then(KvShape::of);
        Some(files)
    }

    /// The facts of this launch's estimate: its KV footprint, its cache types and its projector,
    /// all read off the plan the launch resolved to, over the calibrated cache. A caller that read
    /// the model file adds the dimensions with [`LaunchFacts::with_shape`].
    pub(crate) fn estimate_facts(&self, projector: ProjectorBytes) -> LaunchFacts {
        LaunchFacts::of_plan(self, projector)
    }

    fn verdict(&self, files: &JudgedFiles, memory: &MemoryFacts) -> PreflightVerdict {
        let Some(weights_bytes) = self.judged_weights(Some(files.weights_bytes)) else {
            return PreflightVerdict::Unknown;
        };
        let (kind, weights_mib) = (self.built().backend, weights_bytes / BYTES_PER_MIB);
        if let Some(machine_mib) = memory.exceeded_by(weights_mib) {
            return PreflightVerdict::Block {
                weights_mib,
                machine_mib,
            };
        }
        let facts = LaunchFacts {
            native_table_bytes: files.table_bytes,
            ..self.estimate_facts(files.projector).with_shape(files.shape)
        };
        let parts = facts.parts(kind, Some(weights_bytes), self.facts().offloads_weights);
        match (parts.total_mib, memory.vram_free_mib) {
            (Some(estimate_mib), Some(free_mib)) if estimate_mib > free_mib => {
                if self.completes_in_system_memory(
                    &parts,
                    facts.host_table_bytes(weights_bytes),
                    memory,
                ) {
                    // The engine's own fit moves layers and their cache to system memory and
                    // loads: the row's `system_memory` says so, and a "may not fit" would not.
                    return PreflightVerdict::Unknown;
                }
                PreflightVerdict::Warn {
                    estimate_mib,
                    free_mib,
                }
            }
            (Some(_), Some(_)) => PreflightVerdict::Fits,
            _ => PreflightVerdict::Unknown,
        }
    }

    /// Whether this launch leaves the layer count to llama.cpp's fit and the fit's answer for
    /// `parts` against `memory` is `system_memory`: the one verdict of the row (`launcher::fit`)
    /// and of this check for such a launch, said once, by the row.
    fn completes_in_system_memory(
        &self,
        parts: &EstimateParts,
        table_bytes: u64,
        memory: &MemoryFacts,
    ) -> bool {
        let mut split = resident_split(parts);
        split.weights_ram_mib = Some(table_bytes / BYTES_PER_MIB);
        weight_placement(self.built().backend, &self.built().args) == WeightPlacement::AutoFit
            && auto_fit_verdict(&split, memory) == FitVerdict::SystemMemory
    }
}

/// The context tokens one KV cache of a launch holds, and how many such caches there are: every
/// slot of an engine that replicates the context has its own; a shared pool is one cache of the
/// pool's size; a context divided among the slots adds up to the whole; any other launch holds
/// the context once.
///
/// The `Replicated` arm has no judging consumer today: Strata and PolyStrata replicate, and their
/// weights are mapped from RAM (`weights_in_vram` is false), so they are never judged. It stays so
/// that the day an engine both replicates and keeps its weights on the card is estimated correctly.
/// Do not judge those two by their file size: a 100 GiB file runs on a 92 GiB host. The desktop
/// preview reads the pair for the cache figure of a row it is only showing, and judges nothing.
pub(crate) fn kv_footprint(admission: &AdmissionFacts) -> (u64, u64) {
    let slots = u64::from(admission.effective_slots.unwrap_or(1).max(1));
    let ceiling = u64::from(admission.request_ceiling.unwrap_or(0));
    match (admission.policy, admission.pool) {
        (Some(SlotPolicy::Replicated), _) => (ceiling, slots),
        (_, Pool::Tokens(tokens)) => (tokens, 1),
        (Some(SlotPolicy::SplitEvenly), _) => (ceiling.saturating_mul(slots), 1),
        _ => (ceiling, 1),
    }
}

/// The streams of the context one KV cache of a launch holds: the slots of a cache they share,
/// and one for each replica of an engine that replicates the context.
fn kv_sequences(admission: &AdmissionFacts, copies: u64) -> u64 {
    if copies > 1 {
        1
    } else {
        u64::from(admission.effective_slots.unwrap_or(1).max(1))
    }
}
