//! The shared fixtures of the per-engine fit tests, in the module's own `tests.rs`.
//!
//! Every rule is judged from three things: a **resolved plan** (the row's placement flags, read
//! the way the estimate reads the cache types), the **artifact** on disk (its bytes, and for a
//! GGUF the split of its tensors), and a **machine** (the card's budget, its total, the host's
//! memory). This module builds all three, so a per-engine test states a row and its figures and
//! reads the verdict off the row the supervisor would publish.
//!
//! The catalog is `tests/fixtures/fit-catalog.toml`: a row per engine, with the placement flags
//! the rules read. The rows' artifacts are the test's own: a GGUF of an exact dense part and an
//! exact expert part is written with `testkit::Gguf`'s tensor records (the shape and the type
//! state the bytes; the tensor data is never written, and the reader never opens it), and a
//! directory artifact (vLLM, FreeToken) is a sparse file of an exact size.
//!
//! The figures of the model file come from the same read the daemon's memo performs
//! (`supervisor::kv_shapes`), reached here through `model_file::gguf` with `Want::TensorWeights`
//! — one read, the split summed over every shard — so a test that states a weight split states
//! what the file states.

use super::super::preflight::{LaunchFacts, projector_bytes};
use super::draft::draft_head_bytes;
use super::{LaunchFigures, launch_figures, row_fit};
use crate::backends::builds::EngineBuilds;
use crate::config::{Config, ModelConfig, parse_config};
use crate::launch::LaunchRequest;
use crate::launch::kv_shape::KvShape;
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::launcher::preflight::{Holding, MemoryFacts, MemoryReading};
use crate::model_file::gguf::{self, Want};
use crate::model_file::gguf_weights::WeightBytes;
use crate::protocol::gpu::{GpuBoardDto, GpuDto};
use crate::protocol::models::{FitDto, FitSplitDto, ModelRowDto};
use crate::testkit::{Gguf, TempDir};
use crate::units::Pid;

pub(crate) const CATALOG: &str = include_str!("../../../tests/fixtures/fit-catalog.toml");
pub(crate) const MIB: u64 = 1_048_576;

/// The catalog, with its model directory in `temp` and the row `key` carrying `args`.
pub(crate) fn catalog(temp: &TempDir, key: &str, args: &[&str]) -> Config {
    let mut config = parse_config(CATALOG).expect("the fixture catalog parses");
    // The rows write their paths under `${model_dir}`, a placeholder the catalog parse leaves in
    // the arguments as text: it moves with the model directory the test uses.
    let model_dir = temp.join("models");
    for model in &mut config.models {
        for arg in &mut model.args {
            *arg = arg.replace("${model_dir}", &model_dir.display().to_string());
        }
    }
    config.settings.model_dir = model_dir;
    if !args.is_empty() {
        let model = model_mut(&mut config, key);
        model.args = args.iter().map(ToString::to_string).collect();
    }
    config
}

pub(crate) fn model_mut<'a>(config: &'a mut Config, key: &str) -> &'a mut ModelConfig {
    config
        .models
        .iter_mut()
        .find(|model| model.key == key)
        .expect("the fixture catalog has the model")
}

/// The row's artifact path, as the supervisor keys its memo on it.
pub(crate) fn artifact(config: &Config, key: &str) -> std::path::PathBuf {
    let model = config.model(key).expect("the fixture has the model");
    config.settings.model_dir.join(&model.file)
}

/// A GGUF whose tensor-info names a dense part of `dense_mib` MiB and a routed-expert part of
/// `expert_mib` MiB (`0`: no expert tensor at all), over the cache dimensions of a model of 8
/// layers of 8 key/value heads of 128 values. The file is grown to `bytes` (sparse): a directory
/// of weights is not a tensor table, and the row's `artifact_bytes` is the file's size.
pub(crate) fn write_gguf(path: &std::path::Path, dense_mib: u64, expert_mib: u64, bytes: u64) {
    Model::new(dense_mib, expert_mib).write(path, bytes);
}

/// The parts a synthetic model file states, in MiB. The tensor data is never written: the shapes
/// and the types state the bytes, and the reader never opens the data.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Model {
    pub(crate) dense_mib: u64,
    /// Routed experts stored as half floats (`blk.0.ffn_gate_exps`).
    pub(crate) expert_mib: u64,
    /// The per-layer token-embedding table (`per_layer_token_embd.weight`, IQ4_NL), 0 for none.
    pub(crate) table_mib: u64,
    /// A second expert tensor at Q2_0 (`blk.0.ffn_down_exps`): 1152 MiB, the type a real pack
    /// stores its down-projection experts in.
    pub(crate) q2_0_experts: bool,
    /// A third expert tensor of a type id the weight table does not name.
    pub(crate) unnamed_type_expert: bool,
    /// `<arch>.expert_count`, the experts the metadata states.
    pub(crate) expert_count: Option<u64>,
}

/// The size of the Q2_0 expert tensor of [`Model`]: `[2048, 4096, 512]` at 64 values in 18
/// bytes is exactly this many MiB.
pub(crate) const Q2_0_EXPERT_MIB: u64 = 1_152;

impl Model {
    pub(crate) fn new(dense_mib: u64, expert_mib: u64) -> Self {
        Self {
            dense_mib,
            expert_mib,
            table_mib: 0,
            q2_0_experts: false,
            unnamed_type_expert: false,
            expert_count: None,
        }
    }

    pub(crate) fn table(self, table_mib: u64) -> Self {
        Self { table_mib, ..self }
    }

    pub(crate) fn q2_0_experts(self) -> Self {
        Self {
            q2_0_experts: true,
            ..self
        }
    }

    pub(crate) fn unnamed_type_expert(self) -> Self {
        Self {
            unnamed_type_expert: true,
            ..self
        }
    }

    pub(crate) fn expert_count(self, count: u64) -> Self {
        Self {
            expert_count: Some(count),
            ..self
        }
    }

    /// Writes the file, grown (sparse) to `bytes`.
    pub(crate) fn write(self, path: &std::path::Path, bytes: u64) {
        let mut file = Gguf::new()
            .string("general.architecture", "llama")
            .number("llama.context_length", 16_384)
            .number("llama.block_count", 8)
            .number("llama.embedding_length", 4_096)
            .number("llama.attention.head_count", 32)
            .number("llama.attention.head_count_kv", 8)
            .number("llama.attention.key_length", 128)
            .number("llama.attention.value_length", 128)
            .tensor("token_embd.weight", &[1_024, self.dense_mib * 512], F16, 0);
        if let Some(count) = self.expert_count {
            file = file.number("llama.expert_count", count);
        }
        if self.expert_mib > 0 {
            file = file.tensor(
                "blk.0.ffn_gate_exps.weight",
                &[1_024, self.expert_mib * 512],
                F16,
                0,
            );
        }
        if self.q2_0_experts {
            file = file.tensor("blk.0.ffn_down_exps.weight", &[2_048, 4_096, 512], Q2_0, 0);
        }
        if self.unnamed_type_expert {
            file = file.tensor("blk.1.ffn_down_exps.weight", &[64, 64], 99, 0);
        }
        if self.table_mib > 0 {
            // [4096, 4096 k] at IQ4_NL (32 values in 18 bytes) is 9 k MiB.
            file = file.tensor(
                "per_layer_token_embd.weight",
                &[4_096, self.table_mib / 9 * 4_096],
                IQ4_NL,
                0,
            );
        }
        write_bytes(path, &file.bytes(), bytes);
    }
}

/// The GGUF type id of a half-float tensor: two bytes a value, so a `[1024, n]` tensor is
/// exactly `n / 512` MiB.
const F16: u32 = 1;
/// IQ4_NL (id 20): 32 values in 18 bytes.
const IQ4_NL: u32 = 20;
/// Q2_0 (id 42): 64 values in 18 bytes.
const Q2_0: u32 = 42;

/// The MTP draft directory of a Strata row: `dense.bin` and `experts.bin` of the sizes a real
/// pack's are in proportion (64 and 192 MiB here), sparse files. Returns their sum in MiB.
pub(crate) const DRAFT_MIB: u64 = 256;

pub(crate) fn write_draft_head(config: &Config) {
    let directory = config.settings.model_dir.join("strata/mtp");
    std::fs::create_dir_all(&directory).expect("the draft directory");
    for (file, mib) in [("dense.bin", 64), ("experts.bin", 192)] {
        write_bytes(&directory.join(file), b"", mib * MIB);
    }
    // The two small files of a complete folder (`backends::strata_mtp`), below a MiB.
    for file in ["dense.txt", "draft_vocab.bin"] {
        std::fs::write(directory.join(file), b"draft").expect("a small draft file");
    }
}

/// A directory artifact of `bytes` (vLLM, FreeToken): one sparse file of the size.
pub(crate) fn write_dir(path: &std::path::Path, bytes: u64) {
    std::fs::create_dir_all(path).expect("the artifact's directory");
    write_bytes(&path.join("weights.bin"), b"", bytes);
}

fn write_bytes(path: &std::path::Path, head: &[u8], bytes: u64) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("the artifact's folder");
    }
    std::fs::write(path, head).expect("write the artifact");
    std::fs::File::options()
        .write(true)
        .open(path)
        .and_then(|file| crate::testkit::sized(&file, bytes.max(1)))
        .expect("size the artifact");
}

/// The plan of `key`'s default launch: the row's arguments, the default preset, no request.
pub(crate) fn plan(config: &Config, key: &str) -> LaunchPlan {
    let request = LaunchRequest {
        model: key.to_owned(),
        preset: config.settings.default_preset.clone(),
        port: None,
        extra_args: Vec::new(),
    };
    LaunchPlan::resolve(
        config,
        &EngineBuilds::static_only(),
        &request,
        LaunchRole::Preview,
    )
    .unwrap_or_else(|error| panic!("the fixture launch of {key} resolves: {error}"))
}

/// The figures of the artifact at `path`, the way the daemon's memo reads them: its bytes, and
/// for a file named like a GGUF the cache dimensions and the split of its tensors.
pub(crate) fn artifact_facts(
    path: &std::path::Path,
) -> (Option<u64>, Option<KvShape>, Option<WeightBytes>) {
    let bytes = crate::model_profile::artifact_bytes(path);
    if path.is_dir() {
        return (bytes, None, crate::model_file::directory_weights::of(path));
    }
    let shards: Vec<_> = crate::backend_kind::artifacts::artifact_files(path)
        .iter()
        .map(|shard| gguf::read(shard, Want::TensorWeights).ok())
        .collect();
    let shape = shards
        .first()
        .and_then(Option::as_ref)
        .and_then(KvShape::of);
    let weights = shards
        .into_iter()
        .collect::<Option<Vec<_>>>()
        .and_then(|shards| gguf::weights_of_shards(&shards));
    (bytes, shape, weights)
}

/// The row the supervisor publishes for `key`: the figures of its default launch, over the
/// artifact on disk, and the parts and the rule the plane judges.
pub(crate) fn figures_of(config: &Config, key: &str) -> (ModelRowDto, LaunchPlan, LaunchFigures) {
    let model = config.model(key).expect("the fixture has the model");
    let kind = model.backend_kind();
    let plan = plan(config, key);
    let (bytes, shape, weights) = artifact_facts(&artifact(config, key));
    let figures = launch_figures(
        kind,
        bytes,
        plan.facts().offloads_weights,
        &facts(&plan, shape, weights),
    );
    let row = ModelRowDto {
        key: key.to_owned(),
        backend_kind: kind.as_str().to_owned(),
        context: model.context,
        artifact_bytes: bytes,
        offloads_weights: plan.facts().offloads_weights,
        vram_estimate_mib: figures.estimate_mib,
        fit_launch: figures.launch(),
        ..ModelRowDto::default()
    };
    (row, plan, figures)
}

/// The launch's facts: the plan's footprint, cache types and placement flags, over the
/// dimensions and the weight split of the file the caller read.
pub(crate) fn facts(
    plan: &LaunchPlan,
    shape: Option<KvShape>,
    weights: Option<WeightBytes>,
) -> LaunchFacts {
    LaunchFacts::of_plan(plan, projector_bytes(plan))
        .with_shape(shape)
        .with_weights(weights)
        .with_draft_head(draft_head_bytes(plan))
}

/// The parts of the row's launch: the split it publishes beside its verdict.
pub(crate) fn parts(fit: &FitDto) -> FitSplitDto {
    fit.split.expect("the row states its parts")
}

/// The verdict of `row` against `memory`.
pub(crate) fn verdict_of(row: &ModelRowDto, memory: &MemoryFacts) -> FitDto {
    row_fit(row, memory)
}

/// A machine of `card` MiB with `free` of it free, the model that runs in the state `holding`
/// (the preflight's own reading: absent, unreadable, or this many MiB held), and `ram` MiB of
/// system memory. `None` is a read the host did not make, which is what makes a verdict `unknown`
/// and never a guess.
pub(crate) fn machine(
    card: Option<u64>,
    free: Option<u64>,
    holding: Holding,
    ram: Option<u64>,
) -> MemoryFacts {
    MemoryFacts::of(&MemoryReading {
        total_mib: card,
        free_mib: free,
        ram_total_mib: ram,
        holding,
    })
}

/// The board a Windows PC serves while a model runs: `nvidia-smi` under WDDM names the model's
/// process and attributes no memory to it, and the card has `used_mib` of `total_mib` in use.
pub(crate) fn board_naming_no_memory(total_mib: u32, used_mib: u32) -> GpuDto {
    GpuDto::Board(Box::new(GpuBoardDto {
        available: true,
        cached: false,
        index: 0,
        name: "Synthetic Board".to_string(),
        gpu_utilization_pct: 7,
        memory_utilization_pct: 2,
        memory_total_mib: total_mib,
        memory_used_mib: used_mib,
        memory_free_mib: total_mib.saturating_sub(used_mib),
        temperature_c: 33,
        power_draw_w: 102.4,
        power_limit_w: 600.0,
        model_pid: Some(Pid::from(17_300)),
        model_memory_mib: None,
        model_rss_mib: None,
        model_mapped_mib: None,
        model_disk_only_mib: None,
        approval_pid: None,
        approval_memory_mib: None,
        share: crate::protocol::gpu::ModelShareDto::default(),
        graphics_clock_mhz: None,
        memory_clock_mhz: None,
        throttle: None,
        energy_mj: None,
        processes: None,
    }))
}

/// The machine every per-engine test starts from: a 32 GiB card with 30000 MiB free and nothing
/// running on it, and 64 GiB of system memory.
pub(crate) fn roomy() -> MemoryFacts {
    machine(Some(32_768), Some(30_000), Holding::Absent, Some(65_536))
}
