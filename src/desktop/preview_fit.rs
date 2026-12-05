//! The daemon's fit of the launch a preview stages: the parts its engine's rule places and the
//! verdict on them, worked out as the model list works them out for the saved row
//! (`supervisor::views` → `launcher::fit::launch_figures`, judged by `launcher::fit::launch_fit`).
//!
//! The preview's estimate is the resident arithmetic, which says nothing for a launch that keeps
//! part of its weights in system memory (Strata's experts, PolyStrata's, a FreeToken row that
//! streams). The window drew the saved row's fit for such a row and "cannot say yet" for every
//! other memory size on the slider, so no step but the saved one was judged. The same parts for the
//! staged launch judge each step by the rule that judges the row once it is saved.

use crate::backend_kind::artifacts::artifact_files;
use crate::config::{Config, ModelConfig};
use crate::launch::kv_shape::KvShape;
use crate::launch::plan::LaunchPlan;
use crate::launch::projector::ProjectorBytes;
use crate::launcher::fit::draft::draft_head_bytes;
use crate::launcher::fit::{launch_figures, launch_fit};
use crate::launcher::preflight::{Holding, LaunchFacts, MemoryFacts, MemoryReading};
use crate::model_file::gguf::{self, GgufFacts};
use crate::model_file::gguf_weights::WeightBytes;
use crate::protocol::models::FitDto;

use super::preview::MachineMemory;

/// The fit of `plan`, the staged launch of `row` in the candidate catalog `after`, on the machine
/// and with the projector `counted` names: `None` where the rule has nothing to place (no file on disk, a row no rule judges), which the
/// window reads as the unknown it is.
pub(crate) fn staged_fit(
    after: &Config,
    row: &ModelConfig,
    plan: &LaunchPlan,
    facts: Option<&GgufFacts>,
    counted: (&MachineMemory, ProjectorBytes),
) -> Option<FitDto> {
    let (machine, projector) = counted;
    let artifact = row.local_artifact(&after.settings.model_dir)?;
    let bytes = crate::model_profile::artifact_bytes(&artifact);
    let launch = LaunchFacts {
        native_table_bytes: crate::model_file::ninfer::ple_bytes(&artifact),
        ..LaunchFacts::of_row(Some(plan), row.context, projector)
            .with_shape(facts.and_then(KvShape::of))
            .with_weights(weights_of(&artifact, facts))
            .with_draft_head(draft_head_bytes(plan))
    };
    let figures = launch_figures(
        row.backend_kind(),
        bytes,
        plan.facts().offloads_weights,
        &launch,
    );
    let fit = launch_fit(figures.launch(), &memory_of(machine));
    fit.split.is_some().then_some(fit)
}

/// The split of the model's weights over every shard, as the model list reads it
/// (`supervisor::kv_shapes`): `None` for a file that is no GGUF or a shard that does not parse.
pub(super) fn weights_of(
    artifact: &std::path::Path,
    facts: Option<&GgufFacts>,
) -> Option<WeightBytes> {
    if !gguf::named_gguf(artifact) || !artifact.is_file() {
        return None;
    }
    if facts.is_some_and(|first| first.architecture.as_deref() == Some("qwen4exp")) {
        let shards = artifact_files(artifact)
            .iter()
            .map(|shard| super::model_header::tensor_facts(shard))
            .collect::<Option<Vec<_>>>()?;
        return gguf::weights_of_shards(&shards);
    }
    let shards = gguf::read_weight_shards(artifact)
        .into_iter()
        .collect::<Option<Vec<_>>>()?;
    gguf::weights_of_shards(&shards)
}

/// The machine the preview was given, as the fit judges it: a restart frees what the running model
/// holds.
fn memory_of(machine: &MachineMemory) -> MemoryFacts {
    MemoryFacts::of(&MemoryReading {
        total_mib: machine.gpu_total_mib,
        free_mib: machine.gpu_free_mib,
        ram_total_mib: machine.ram_total_mib,
        holding: machine
            .gpu_held_by_model_mib
            .map_or(Holding::Absent, Holding::Known),
    })
}
