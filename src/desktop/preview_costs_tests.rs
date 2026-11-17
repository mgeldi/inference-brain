//! The per-option memory prices of the model page (Task FT2): one read of the model file, the
//! estimate of **every** candidate launch beside it.
//!
//! The window prices each option of the preset cards, the placement segments, the cache-precision
//! segments and the look-ahead stepper. It asks once with a list of candidates and gets one
//! estimate, one verdict and one weight split per candidate, all from the same single read of the
//! artifact. These fixtures are the synthetic models the task names: a dense file, a
//! mixture-of-experts file whose routed experts can go to system memory, and a hybrid-attention
//! file that caches in a quarter of its layers.
//!
//! Every fixture file is built so that its tensors add up to the file on disk: the placement split
//! is priced from the tensor table, and the module prices nothing for an artifact whose tensors
//! do not account for the file it states (a split GGUF read shard by shard, a pack whose experts
//! live in another file).

use super::preview::{
    Estimate, MachineMemory, PreviewError, PreviewSource, Verdict, profile_preview,
};
use super::preview_costs::{
    CostCandidate, CostGap, CostOption, CostPreview, MAX_COST_CANDIDATES, profile_costs,
};
use crate::testkit::gguf::Gguf;
use crate::testkit::{TempDir, toml_path};
use std::path::PathBuf;

const MIB: u64 = 1_048_576;
/// The card. The engine's fixed allowance is 2,048 MiB, so a card that holds a model at all is a
/// card of a few GiB; the figures below are chosen so that the f16 cache does not fit it and the
/// compact caches do.
const CARD_MIB: u64 = 4_096;
/// The layers of every fixture model, and the layer the MTP head sits at.
const LAYERS: u64 = 8;
const DRAFT_LAYER: u64 = LAYERS;

/// `1 MiB` of F16 values: the tensors are sized from their dimensions and their type, so a fixture
/// names them in the units it wants to read back.
const F16: u32 = 1;

/// One tensor of `MIB` bytes: 512 × 1,024 values of two bytes.
const DENSE_TENSOR: [u64; 2] = [512, 1_024];
/// One tensor of `MIB / 2` bytes.
const HALF_TENSOR: [u64; 2] = [512, 512];
/// One layer's routed experts: 8 experts of a 512 × 128 matrix, `MIB` bytes a layer.
const EXPERT_TENSOR: [u64; 3] = [128, 512, 8];

/// The bytes of the tensors of one fixture file, in the units the tests read back.
///
/// `SHARED_MIB` is everything that names no transformer layer of the model: the two MiB of
/// embeddings and output, and the two MiB of the two draft (MTP) blocks at `blk.8` and `blk.9` — the
/// indices at or above `block_count`, which a launch loads with the look-ahead and a layer
/// offload leaves where it stands. The layer bytes are the four MiB of dense attention weight
/// (half a MiB in each of eight layers) and the eight MiB of routed experts (one MiB in each).
/// A draft block costs one MiB, so the look-ahead of one token is one MiB and of four tokens two.
const SHARED_MIB: u64 = 4;
const DRAFT_MIB: u64 = 2;
const DRAFT_BLOCKS: u64 = 2;
const LAYER_DENSE_MIB: u64 = 4;
const LAYER_EXPERT_MIB: u64 = 8;
const WHOLE_MIB: u64 = SHARED_MIB + LAYER_DENSE_MIB + LAYER_EXPERT_MIB;

/// One fixture model: `dense` has no routed experts and no draft head, `moe` has both, and `hybrid`
/// is the `moe` file whose layers attend every fourth.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Model {
    Dense,
    Moe,
    Hybrid,
    /// The `moe` file with a tensor table that costs no figure: a quantisation type the block
    /// table leaves out, which leaves the whole split unknown.
    Unweighable,
}

/// The file of one fixture model, its tensors adding up to the bytes the file states.
fn artifact(model: Model) -> Vec<u8> {
    let mut document = Gguf::new()
        .string("general.architecture", "fixture")
        .number("fixture.context_length", 262_144)
        .number("fixture.block_count", LAYERS)
        .number("fixture.embedding_length", 512)
        .number("fixture.attention.head_count", 8)
        .number("fixture.attention.head_count_kv", 4)
        .number("fixture.attention.key_length", 128)
        .number("fixture.attention.value_length", 128);
    if model == Model::Hybrid {
        document = document
            .number("fixture.full_attention_interval", 4)
            .number("fixture.ssm.conv_kernel", 4)
            .number("fixture.ssm.state_size", 128)
            .number("fixture.ssm.group_count", 16)
            .number("fixture.ssm.inner_size", 6_144);
    }
    document = document
        .tensor("token_embd.weight", &DENSE_TENSOR, F16, 0)
        .tensor("output.weight", &DENSE_TENSOR, F16, 0);
    for layer in 0..LAYERS {
        document = document.tensor(&format!("blk.{layer}.attn_q.weight"), &HALF_TENSOR, F16, 0);
        if model != Model::Dense {
            document = document.tensor(
                &format!("blk.{layer}.ffn_gate_exps.weight"),
                &EXPERT_TENSOR,
                F16,
                0,
            );
        }
    }
    if model != Model::Dense {
        document = document.tensor(
            &format!("blk.{DRAFT_LAYER}.nextn.eh_proj.weight"),
            &DENSE_TENSOR,
            F16,
            0,
        );
        document = document.tensor(
            &format!("blk.{}.nextn.h.weight", DRAFT_LAYER + 1),
            &DENSE_TENSOR,
            F16,
            0,
        );
    }
    if model == Model::Unweighable {
        // A type the block table does not name: the whole split is an unknown, never a part sum.
        document = document.tensor("blk.0.attn_q.weight", &DENSE_TENSOR, 999, 0);
    }
    let weight_bytes = match model {
        Model::Dense => (SHARED_MIB - DRAFT_MIB + LAYER_DENSE_MIB) * MIB,
        Model::Hybrid | Model::Moe | Model::Unweighable => WHOLE_MIB * MIB,
    };
    document
        .tail(vec![0u8; usize::try_from(weight_bytes).expect("a few MiB")])
        .bytes()
}

/// A catalog of the fixture models, one row each, every row at the same context and cache.
const CATALOG: &str = r#"schema = 2

[settings]
default_model = "moe"
default_preset = "balanced"
default_port = 18081
model_dir = @MODELS@
prompt_cache = false

[backends.llama-cpp]
kind = "llama-cpp"
program = @PROGRAM@

[presets.balanced]
args = []

[[models]]
key = "moe"
file = "moe.gguf"
alias = "moe"
purpose = "test"
context = 131072
quant = "Q4"
kv = "f16"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = ["-ngl", "99"]

[[models]]
key = "autofit"
file = "moe.gguf"
alias = "autofit"
purpose = "test"
context = 131072
quant = "Q4"
kv = "f16"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = []

[[models]]
key = "dense"
file = "dense.gguf"
alias = "dense"
purpose = "test"
context = 131072
quant = "Q4"
kv = "f16"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = ["-ngl", "99"]

[[models]]
key = "hybrid"
file = "hybrid.gguf"
alias = "hybrid"
purpose = "test"
context = 131072
quant = "Q4"
kv = "f16"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = ["-ngl", "99"]

[[models]]
key = "unweighable"
file = "unweighable.gguf"
alias = "unweighable"
purpose = "test"
context = 131072
quant = "Q4"
kv = "f16"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = ["-ngl", "99"]

[[models]]
key = "overridden"
file = "moe.gguf"
alias = "overridden"
purpose = "test"
context = 131072
quant = "Q4"
kv = "f16"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = ["-ot", "FFN_UP=CPU"]
"#;

pub(super) struct Case {
    _dir: TempDir,
    pub(super) source: PreviewSource,
}

impl Case {
    pub(super) fn new() -> Self {
        let dir = TempDir::new("desktop-preview-costs");
        let text = CATALOG
            .replace("@MODELS@", &toml_path(&dir.join("models")))
            .replace(
                "@PROGRAM@",
                &toml_path(&dir.join("bin").join("llama-server")),
            );
        dir.write("models/moe.gguf", artifact(Model::Moe));
        dir.write("models/dense.gguf", artifact(Model::Dense));
        dir.write("models/hybrid.gguf", artifact(Model::Hybrid));
        dir.write("models/unweighable.gguf", artifact(Model::Unweighable));
        let catalog: PathBuf = dir.write("catalog.toml", text.as_bytes());
        let machine = MachineMemory {
            gpu_total_mib: Some(CARD_MIB),
            gpu_free_mib: Some(CARD_MIB),
            gpu_held_by_model_mib: Some(0),
            ram_total_mib: Some(96_000),
            ram_free_mib: Some(90_000),
        };
        Self {
            _dir: dir,
            source: PreviewSource::new(&catalog, machine),
        }
    }

    /// The prices of `candidates` for one row.
    fn costs(
        &self,
        model: &str,
        candidates: &[CostCandidate],
    ) -> Result<CostPreview, PreviewError> {
        profile_costs(&self.source, model, candidates)
    }

    /// Writes the fixture file of `model` over `models/<name>`: the rows that name that file price
    /// another file from now on.
    pub(super) fn overwrite(&self, name: &str, model: Model) {
        self._dir.write(format!("models/{name}"), artifact(model));
    }

    /// The same candidates, expected to answer.
    pub(super) fn priced(&self, model: &str, candidates: &[CostCandidate]) -> CostPreview {
        self.costs(model, candidates)
            .unwrap_or_else(|error| panic!("the costs of {model} answer: {error}"))
    }

    fn option<'a>(&self, preview: &'a CostPreview, id: &str) -> &'a CostOption {
        preview
            .options
            .iter()
            .find(|option| option.id == id)
            .unwrap_or_else(|| panic!("the answer names {id}"))
    }
}

/// One candidate, with the knob edits that spell the option out.
pub(super) fn candidate(id: &str, edits: &[(&str, &str)]) -> CostCandidate {
    CostCandidate {
        id: id.to_owned(),
        edits: edits
            .iter()
            .map(|(field, value)| crate::desktop::preview::KnobEdit {
                field: (*field).to_owned(),
                value: (*value).to_owned(),
            })
            .collect(),
    }
}

/// The cache-precision options of the Expert row.
pub(super) fn kv_candidates() -> Vec<CostCandidate> {
    [
        ("kv:f16", "f16"),
        ("kv:q8_0", "q8_0"),
        ("kv:q4_0", "q4_0"),
        ("kv:unlisted", "q9_9"),
    ]
    .into_iter()
    .map(|(id, kind)| candidate(id, &[("kv.k", kind), ("kv.v", kind)]))
    .collect()
}

/// The placement options of the Expert row, at the compact cache that fits.
pub(super) fn placement_candidates() -> Vec<CostCandidate> {
    vec![
        candidate(
            "place:fit",
            &[
                ("kv.k", "q8_0"),
                ("kv.v", "q8_0"),
                ("placement.mode", "fit"),
            ],
        ),
        candidate(
            "place:gpu",
            &[
                ("kv.k", "q8_0"),
                ("kv.v", "q8_0"),
                ("placement.mode", "manual"),
                ("placement.gpu_layers", "all"),
            ],
        ),
        candidate(
            "place:layers",
            &[
                ("kv.k", "q8_0"),
                ("kv.v", "q8_0"),
                ("placement.mode", "manual"),
                ("placement.gpu_layers", "4"),
            ],
        ),
        candidate(
            "place:experts",
            &[
                ("kv.k", "q8_0"),
                ("kv.v", "q8_0"),
                ("placement.mode", "manual"),
                ("placement.moe_experts_in_ram", "on"),
            ],
        ),
    ]
}

#[test]
fn the_window_prices_every_cache_precision_of_the_row_in_one_read() {
    let case = Case::new();
    // Empty the read tally of this thread: the batch must read the artifact once, not once per
    // candidate, which is the whole point of asking with a list.
    crate::launcher::plan::file_facts::reads();

    let preview = case.priced("moe", &kv_candidates());
    let reads = crate::launcher::plan::file_facts::reads();
    assert_eq!(
        reads.len(),
        1,
        "one read of the model file prices every option"
    );

    assert_eq!(preview.model, "moe");
    assert_eq!(preview.engine, "llama-cpp");
    assert_eq!(preview.gpu.total_mib, Some(CARD_MIB));
    assert_eq!(preview.options.len(), 4);

    let full = case.option(&preview, "kv:f16");
    assert_eq!(full.estimate.kv_mib, Some(2_048), "16 KiB a token at f16");
    assert_eq!(
        full.estimate.total_mib,
        Some(WHOLE_MIB + 2_048 + 2_048),
        "the file, the allowance and the cache"
    );
    assert_eq!(
        full.verdict,
        Verdict::NoFit {
            shortfall_mib: WHOLE_MIB + 2_048 + 2_048 - CARD_MIB
        },
        "the full-precision cache is over the card"
    );
    assert_eq!(full.gpu_mib, full.estimate.total_mib);
    assert_eq!(full.weights_gpu_mib, Some(WHOLE_MIB));
    assert_eq!(full.weights_ram_mib, Some(0));
    assert!(!full.spills);
    assert_eq!(full.gap, None);

    let compact = case.option(&preview, "kv:q8_0");
    assert_eq!(compact.estimate.kv_mib, Some(1_088));
    assert_eq!(compact.verdict, Verdict::Fits { free_mib: CARD_MIB });
    assert_eq!(compact.gpu_mib, Some(WHOLE_MIB + 2_048 + 1_088));

    let small = case.option(&preview, "kv:q4_0");
    assert_eq!(small.estimate.kv_mib, Some(576));
    assert_eq!(small.verdict, Verdict::Fits { free_mib: CARD_MIB });

    // A cache type the engine's table does not name: the estimate sizes no cache for it and never
    // falls back to f16, so the option has no price. It is answered with the reason, and the page
    // shows "–" with that reason on hover.
    let unlisted = case.option(&preview, "kv:unlisted");
    assert_eq!(unlisted.estimate.kv_mib, None, "never counted as f16");
    assert_eq!(unlisted.estimate.total_mib, None);
    assert_eq!(unlisted.verdict, Verdict::Unknown);
    assert_eq!(unlisted.gpu_mib, None);
    assert_eq!(
        unlisted.weights_gpu_mib,
        Some(WHOLE_MIB),
        "the weights of a resident launch are known whatever the cache costs"
    );
    assert_eq!(unlisted.gap, Some(CostGap::CacheUnpriced));
}

#[test]
fn the_cost_of_one_option_is_the_preview_of_the_same_launch() {
    // The batch is not a second arithmetic: the option that matches a plain preview carries the
    // very estimate and verdict that preview answers.
    let case = Case::new();
    let preview = case.priced("moe", &kv_candidates());
    let full = case.option(&preview, "kv:f16");
    let edits = [
        crate::desktop::preview::KnobEdit {
            field: "kv.k".to_owned(),
            value: "f16".to_owned(),
        },
        crate::desktop::preview::KnobEdit {
            field: "kv.v".to_owned(),
            value: "f16".to_owned(),
        },
    ];
    let single = profile_preview(&case.source, "moe", &edits).expect("the row previews");
    let Estimate {
        weights_mib,
        kv_mib,
        projector_mib,
        engine_mib,
        other_mib,
        total_mib,
    } = single.estimate;
    assert_eq!(full.estimate.weights_mib, weights_mib);
    assert_eq!(full.estimate.kv_mib, kv_mib);
    assert_eq!(full.estimate.projector_mib, projector_mib);
    assert_eq!(full.estimate.engine_mib, engine_mib);
    assert_eq!(full.estimate.other_mib, other_mib);
    assert_eq!(full.estimate.total_mib, total_mib);
    assert_eq!(full.verdict, single.verdict);
}

#[test]
fn a_launch_that_offloads_states_where_its_weights_stand() {
    let case = Case::new();
    let preview = case.priced("moe", &placement_candidates());

    // "Everything on the card" stands every weight on it: the card holds the file.
    let card = case.option(&preview, "place:gpu");
    assert_eq!(card.weights_gpu_mib, Some(WHOLE_MIB));
    assert_eq!(card.weights_ram_mib, Some(0));
    assert!(!card.spills);
    assert_eq!(card.gap, None);
    // Auto-Fit on a row that states its layers is not an option this engine takes at all: its own
    // rule says which, and the answer carries the sentence.
    let fit = case.option(&preview, "place:fit");
    assert_eq!(fit.gpu_mib, None);
    let CostGap::Refused { words } = fit.gap.clone().expect("the refusal is the reason") else {
        panic!("the engine's rule names itself: {fit:?}");
    };
    assert!(words.contains("R-03"), "the engine's own rule: {words}");

    // "4 layers of 8": llama.cpp keeps the **last** four on the card. The card then holds the
    // tensors outside the layers (the embeddings, the output and the draft blocks) and the layers
    // it kept; the cache of the layers it moved follows them into system memory.
    let layers = case.option(&preview, "place:layers");
    assert_eq!(
        layers.weights_gpu_mib,
        Some(SHARED_MIB + (LAYER_DENSE_MIB + LAYER_EXPERT_MIB) / 2),
        "the last four layers and everything that names none"
    );
    assert_eq!(
        layers.weights_ram_mib,
        Some((LAYER_DENSE_MIB + LAYER_EXPERT_MIB) / 2),
        "the first four layers"
    );
    assert!(layers.spills, "part of the file stays in system memory");
    // The cache halves with the layers that moved; the weights and the allowance stand on the card.
    let cache = 1_088;
    assert_eq!(
        layers.gpu_mib,
        Some(SHARED_MIB + (LAYER_DENSE_MIB + LAYER_EXPERT_MIB) / 2 + cache / 2 + 2_048)
    );

    // "MoE experts in RAM" moves the routed experts and nothing else: the dense attention weights,
    // the embeddings and the cache stand on the card.
    let experts = case.option(&preview, "place:experts");
    assert_eq!(experts.weights_gpu_mib, Some(WHOLE_MIB - LAYER_EXPERT_MIB));
    assert_eq!(experts.weights_ram_mib, Some(LAYER_EXPERT_MIB));
    assert!(experts.spills);
    assert_eq!(
        experts.gpu_mib,
        Some(WHOLE_MIB - LAYER_EXPERT_MIB + 1_088 + 2_048),
        "the cache of a launch that moves experts stays whole on the card"
    );
    // A launch the estimate places in system memory states no whole figure and gives no verdict:
    // the price of the option is the split, and the card's verdict is the setting's own.
    assert_eq!(experts.estimate.total_mib, None);
    assert_eq!(experts.verdict, Verdict::Unknown);
}

#[test]
fn auto_fit_prices_the_layers_the_engine_will_move() {
    // The row at f16: 16 MiB of file, the allowance and a 2,048 MiB cache, four MiB past a card of
    // 4,096 MiB. llama.cpp's own fit lowers the layer count until the launch fits it, so the
    // verdict is `tight` and not `nofit`, and the price says what the fit moves.
    let case = Case::new();
    let preview = case.priced("autofit", &[candidate("place:fit", &[])]);
    let fit = case.option(&preview, "place:fit");

    assert_eq!(
        fit.verdict,
        Verdict::Tight { free_mib: CARD_MIB },
        "the fit moves layers instead of failing the start"
    );
    assert!(
        fit.spills,
        "the launch ends with part of the file in system memory"
    );
    // The first layer is 1.5 MiB of weights and a quarter of the 2,048 MiB cache: the card is
    // under the limit after moving one, so the answer moves exactly one.
    assert_eq!(
        fit.weights_gpu_mib,
        Some(WHOLE_MIB - 2),
        "the first layer's 1.5 MiB leaves 14 MiB of the file on the card"
    );
    assert_eq!(fit.weights_ram_mib, Some(1));
    assert_eq!(fit.gpu_mib, Some(WHOLE_MIB - 2 + (2_048 - 256) + 2_048));
    assert_eq!(fit.gap, None);
}

#[test]
fn a_dense_file_moves_no_experts_and_costs_no_look_head() {
    let case = Case::new();
    let preview = case.priced(
        "dense",
        &[
            candidate(
                "place:experts",
                &[
                    ("placement.mode", "manual"),
                    ("placement.moe_experts_in_ram", "on"),
                ],
            ),
            candidate("spec:mtp", &[("speculative.mode", "mtp")]),
        ],
    );
    let experts = case.option(&preview, "place:experts");
    assert_eq!(
        experts.weights_gpu_mib,
        Some(6),
        "the whole 6 MiB file stays on the card: it has no routed experts"
    );
    assert_eq!(experts.weights_ram_mib, Some(0));
    let spec = case.option(&preview, "spec:mtp");
    assert_eq!(
        spec.draft_mib,
        Some(0),
        "the file holds no draft blocks, so the look-ahead costs nothing of it"
    );
}

#[test]
fn the_look_head_costs_the_blocks_the_file_holds() {
    // The fixture file holds two draft blocks of one MiB. One drafted token loads one of them;
    // four drafted tokens load both, and no more, whatever the depth asks for.
    let case = Case::new();
    let base = [
        ("kv.k", "q8_0"),
        ("kv.v", "q8_0"),
        ("placement.mode", "manual"),
        ("placement.gpu_layers", "all"),
    ];
    let mut candidates = vec![candidate(
        "spec:off",
        &[("speculative.mode", "off"), ("speculative.depth", "4")],
    )];
    for depth in ["1", "3", "8"] {
        candidates.push(candidate(
            &format!("spec:mtp:{depth}"),
            &[("speculative.mode", "mtp"), ("speculative.depth", depth)],
        ));
    }
    for candidate in &mut candidates {
        for (field, value) in base {
            candidate.edits.push(crate::desktop::preview::KnobEdit {
                field: field.to_owned(),
                value: value.to_owned(),
            });
        }
    }
    let preview = case.priced("moe", &candidates);

    assert_eq!(case.option(&preview, "spec:off").draft_mib, Some(0));
    assert_eq!(
        case.option(&preview, "spec:mtp:1").draft_mib,
        Some(1),
        "one drafted token, one block"
    );
    assert_eq!(
        case.option(&preview, "spec:mtp:3").draft_mib,
        Some(DRAFT_BLOCKS),
        "as many blocks as the file holds"
    );
    assert_eq!(
        case.option(&preview, "spec:mtp:8").draft_mib,
        Some(DRAFT_BLOCKS)
    );
    // The weights of a resident launch stand on the card in every one of them.
    for option in &preview.options {
        assert_eq!(option.weights_gpu_mib, Some(WHOLE_MIB), "{}", option.id);
        assert_eq!(option.weights_ram_mib, Some(0), "{}", option.id);
        assert_eq!(option.gap, None, "{}", option.id);
    }
}

#[test]
fn an_option_the_tensor_table_cannot_price_says_so() {
    // The `unweighable` file's tensor table costs no figure (a quantisation type the block table
    // leaves out), so the split has no price: a part-known sum is never a price.
    let case = Case::new();
    let preview = case.priced("unweighable", &placement_candidates());
    let card = case.option(&preview, "place:gpu");
    assert_eq!(
        card.weights_gpu_mib,
        Some(WHOLE_MIB),
        "a launch that moves nothing needs no tensor table"
    );
    assert_eq!(card.weights_ram_mib, Some(0));
    assert_eq!(card.gap, None);
    for id in ["place:layers", "place:experts"] {
        let option = case.option(&preview, id);
        assert_eq!(option.weights_gpu_mib, None, "{id}");
        assert_eq!(option.weights_ram_mib, None, "{id}");
        assert_eq!(option.gpu_mib, None, "{id}");
        assert_eq!(option.gap, Some(CostGap::WeightsUnpriced), "{id}");
    }
}

#[test]
fn a_tensor_rule_the_daemon_does_not_price_names_itself() {
    // A row whose raw arguments place tensors by name (`-ot FFN_UP=CPU`) is offloaded by a rule
    // the estimate does not follow: the page gets no number for its placement options, and the
    // reason that it cannot say.
    let case = Case::new();
    let preview = case.priced("overridden", &placement_candidates());
    for option in &preview.options {
        assert_eq!(option.weights_gpu_mib, None, "{}", option.id);
        assert_eq!(option.gpu_mib, None, "{}", option.id);
    }
    // Choosing Auto-Fit on a row that places tensors by name is not an option this engine takes:
    // its own rule says so, and the answer carries the rule's sentence.
    let fit = case.option(&preview, "place:fit");
    let CostGap::Refused { words } = fit.gap.clone().expect("the refusal is the reason") else {
        panic!("the engine's rule names itself: {fit:?}");
    };
    assert!(words.contains("R-03"), "the engine's own rule: {words}");
    for id in ["place:gpu", "place:layers", "place:experts"] {
        let option = case.option(&preview, id);
        assert!(option.spills, "{}: the row offloads", option.id);
        assert_eq!(option.gap, Some(CostGap::OffloadRules), "{}", option.id);
    }
    // The options that do not touch placement are priced as the row has them.
    // An option that leaves the placement alone is priced for its cache and not for the card: the
    // row's tensor rule holds the weights wherever it says, and nothing prices that.
    let kv = case.priced("overridden", &kv_candidates());
    assert_eq!(case.option(&kv, "kv:q8_0").estimate.kv_mib, Some(1_088));
    assert_eq!(case.option(&kv, "kv:q8_0").gap, Some(CostGap::OffloadRules));
    assert_eq!(case.option(&kv, "kv:q8_0").gpu_mib, None);
}

#[test]
fn a_hybrid_model_is_priced_over_the_layers_that_hold_a_cache() {
    let case = Case::new();
    let preview = case.priced("hybrid", &kv_candidates());
    let full = case.option(&preview, "kv:f16");
    let dense = Case::new().priced("moe", &kv_candidates());
    let dense_kv = case
        .option(&dense, "kv:f16")
        .estimate
        .kv_mib
        .expect("the dense model's cache is sized");
    // Two of the model's eight layers attend, so its per-token cache is the dense model's quarter,
    // beside the fixed state of the six that do not: smaller than half of a launch that caches in
    // every layer, and more than the quarter the layers alone would give.
    let hybrid_kv = full.estimate.kv_mib.expect("the cache is sized at all");
    assert!(
        hybrid_kv < dense_kv / 2,
        "{hybrid_kv} MiB of cache is not the 8-layer figure {dense_kv} MiB"
    );
    assert!(
        hybrid_kv > dense_kv / 8,
        "{hybrid_kv} MiB carries the state of the layers that hold no cache"
    );
    assert_eq!(
        full.estimate.total_mib,
        Some(WHOLE_MIB + 2_048 + hybrid_kv),
        "the whole figure is the file, the allowance and this model's cache"
    );

    // Moving the first four layers moves the caching layer among them: half the per-token cache
    // follows the weights, and the state of the layers that do not attend stays on the card.
    let moved = case.priced("hybrid", &placement_candidates());
    let layers = case.option(&moved, "place:layers");
    assert_eq!(layers.weights_gpu_mib, Some(SHARED_MIB + 6));
    assert_eq!(layers.weights_ram_mib, Some(6));
    let kv = layers
        .estimate
        .kv_mib
        .expect("the cache of a context is a fact of it");
    assert_eq!(
        layers.gpu_mib,
        Some(SHARED_MIB + 6 + (kv - kv / 2) + 2_048),
        "half the caching layers moved, so half the cache follows them, and the card keeps the allowance"
    );
}

#[test]
fn one_candidate_that_is_not_an_option_of_the_engine_is_answered_apart() {
    let case = Case::new();
    let mut candidates = kv_candidates();
    candidates.push(candidate(
        "bad:experts",
        &[
            ("placement.mode", "manual"),
            ("placement.moe_experts_in_ram", "-2"),
        ],
    ));
    let preview = case.priced("moe", &candidates);
    let bad = case.option(&preview, "bad:experts");
    assert_eq!(bad.gpu_mib, None);
    assert_eq!(bad.verdict, Verdict::Unknown);
    let CostGap::Refused { words } = bad.gap.clone().expect("the refusal is the reason") else {
        panic!("a refused edit says so: {bad:?}");
    };
    assert!(
        words.contains("moe_experts_in_ram") || words.contains("-2"),
        "the library's own sentence names the field it refuses: {words}"
    );
    // The options that are sound are answered as they were.
    assert_eq!(
        case.option(&preview, "kv:q8_0").verdict,
        Verdict::Fits { free_mib: CARD_MIB }
    );
}

#[test]
fn the_list_of_candidates_is_bounded_and_answered_in_order() {
    let case = Case::new();
    let many: Vec<CostCandidate> = (0..=MAX_COST_CANDIDATES)
        .map(|index| {
            candidate(
                &format!("kv:{index}"),
                &[("kv.k", "q8_0"), ("kv.v", "q8_0")],
            )
        })
        .collect();
    let error = case
        .costs("moe", &many)
        .expect_err("a list over the bound is refused");
    assert!(
        matches!(error, PreviewError::TooManyCandidates { .. }),
        "the refusal names the bound: {error}"
    );
    assert!(
        error.to_string().contains(&MAX_COST_CANDIDATES.to_string()),
        "the refusal names the bound in words: {error}"
    );

    let exact: Vec<CostCandidate> = many[..MAX_COST_CANDIDATES].to_vec();
    let preview = case.priced("moe", &exact);
    assert_eq!(preview.options.len(), MAX_COST_CANDIDATES);
    for (index, option) in preview.options.iter().enumerate() {
        assert_eq!(
            option.id,
            format!("kv:{index}"),
            "the answer is in the order it was asked"
        );
    }
}

#[test]
fn a_card_the_host_did_not_read_prices_the_launch_and_gives_no_verdict() {
    // No board: the estimate is a fact of the file and the settings, and the verdict is not. The
    // page shows the GB of each option and no tone, which is the rail's rule again.
    let dir = TempDir::new("desktop-preview-costs-no-card");
    let text = CATALOG
        .replace("@MODELS@", &toml_path(&dir.join("models")))
        .replace(
            "@PROGRAM@",
            &toml_path(&dir.join("bin").join("llama-server")),
        );
    dir.write("models/moe.gguf", artifact(Model::Moe));
    let catalog: PathBuf = dir.write("catalog.toml", text.as_bytes());
    let source = PreviewSource::new(&catalog, MachineMemory::default());
    let preview = profile_costs(&source, "moe", &kv_candidates()).expect("the row prices");
    let full = preview
        .options
        .iter()
        .find(|option| option.id == "kv:f16")
        .expect("the candidate is answered");
    assert_eq!(full.estimate.total_mib, Some(WHOLE_MIB + 2_048 + 2_048));
    assert_eq!(full.gpu_mib, Some(WHOLE_MIB + 2_048 + 2_048));
    assert_eq!(full.verdict, Verdict::Unknown);
    assert_eq!(full.gap, None);
    assert_eq!(preview.gpu.total_mib, None);
}
