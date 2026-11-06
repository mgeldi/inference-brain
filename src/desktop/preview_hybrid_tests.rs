//! The profile preview of a **hybrid-attention** model: the window's memory card sizes its cache
//! over the layers that hold one, not over every layer the file counts. The row's model is the
//! synthetic `qwen35` of `launch::kv_hybrid_tests` — 64 layers, every fourth attending with 4
//! key/value heads of 256 values, `full_attention_interval = 4` and the `ssm.*` dimensions of the
//! state the other 48 hold — at a 131,072-token context and f16: 64 KiB a token is 8,192 MiB,
//! where counting all 64 layers gave 32,768 MiB, and the 48 recurrent layers add the state of
//! every stream the launch runs — 4 x 149 MiB at llama.cpp's own default slot count. A row of the
//! same dimensions that states none of those keys is sized as it always was.

use super::preview::{MachineMemory, PreviewSource, ProfilePreview, Verdict, profile_preview};
use crate::testkit::gguf::Gguf;
use crate::testkit::{TempDir, toml_path};
use std::path::PathBuf;

const MIB: u64 = 1_048_576;
/// The context the two rows serve, and the bytes of the state one sequence of the model holds.
const TOKENS: u64 = 131_072;
/// The 48 recurrent layers of the model, at the f32 rows of the file's own `ssm.*` dimensions:
/// `(4 - 1) x (6144 + 2 x 16 x 128) + 128 x 6144` values, 4 bytes each.
const STATE_BYTES: u64 = 48 * ((4 - 1) * (6_144 + 2 * 16 * 128) + 128 * 6_144) * 4;
/// The streams the launch runs: llama.cpp's own default, and the state is held per one of them.
const SLOTS: u64 = 4;

const CATALOG: &str = r#"schema = 2

[settings]
default_model = "hybrid"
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
key = "plain"
file = "plain.gguf"
alias = "plain"
purpose = "test"
context = 131072
quant = "Q4"
kv = "f16"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = ["-ngl", "99"]
"#;

/// The model's own dimensions: 64 layers of 4 key/value heads of 256 values under 16 query heads.
fn model(prefix: &str, hybrid: bool) -> Gguf {
    let mut document = Gguf::new()
        .string("general.architecture", prefix)
        .number(&format!("{prefix}.context_length"), 262_144)
        .number(&format!("{prefix}.block_count"), 64)
        .number(&format!("{prefix}.embedding_length"), 5_120)
        .number(&format!("{prefix}.attention.head_count"), 16)
        .number(&format!("{prefix}.attention.head_count_kv"), 4)
        .number(&format!("{prefix}.attention.key_length"), 256)
        .number(&format!("{prefix}.attention.value_length"), 256);
    if hybrid {
        document = document
            .number(&format!("{prefix}.full_attention_interval"), 4)
            .number(&format!("{prefix}.ssm.conv_kernel"), 4)
            .number(&format!("{prefix}.ssm.state_size"), 128)
            .number(&format!("{prefix}.ssm.group_count"), 16)
            .number(&format!("{prefix}.ssm.inner_size"), 6_144);
    }
    document.tail(vec![7u8; usize::try_from(4 * MIB).expect("a few MiB")])
}

struct Case {
    _dir: TempDir,
    source: PreviewSource,
}

impl Case {
    fn new() -> Self {
        let dir = TempDir::new("desktop-preview-hybrid");
        let text = CATALOG
            .replace("@MODELS@", &toml_path(&dir.join("models")))
            .replace(
                "@PROGRAM@",
                &toml_path(&dir.join("bin").join("llama-server")),
            );
        dir.write("models/hybrid.gguf", model("qwen35", true).bytes());
        dir.write("models/plain.gguf", model("qwen35", false).bytes());
        let catalog: PathBuf = dir.write("catalog.toml", text.as_bytes());
        let machine = MachineMemory {
            gpu_total_mib: Some(24_000),
            gpu_free_mib: Some(24_000),
            gpu_held_by_model_mib: Some(0),
            ram_total_mib: Some(96_000),
            ram_free_mib: Some(90_000),
        };
        Self {
            _dir: dir,
            source: PreviewSource::new(&catalog, machine),
        }
    }

    fn preview(&self, model: &str) -> ProfilePreview {
        profile_preview(&self.source, model, &[]).expect("the row previews")
    }
}

#[test]
fn the_card_of_a_hybrid_model_counts_the_layers_that_hold_a_cache() {
    let case = Case::new();
    let preview = case.preview("hybrid");

    // 131_072 tokens x 64 KiB = 8,192 MiB of cache, and the 48 recurrent layers' state for each
    // of the launch's four streams: 4 x 149 MiB, once per slot and not once per token.
    let bytes = TOKENS * 65_536 + SLOTS * STATE_BYTES;
    assert_eq!(preview.estimate.weights_mib, Some(4), "the file on disk");
    assert_eq!(preview.estimate.kv_mib, Some(bytes / MIB), "8,790 MiB");
    assert_eq!(
        preview.estimate.total_mib,
        Some(4 + 2_048 + bytes / MIB),
        "weights, the allowance and the cache"
    );
    assert!(
        preview.estimate.kv_mib.unwrap_or(0) < 16_384,
        "the 128k context of this model is not the 32 GiB the card showed for it"
    );
}

#[test]
fn a_model_that_states_no_interval_is_sized_over_every_layer_as_it_was() {
    let case = Case::new();
    let plain = case.preview("plain");

    // The same 64 layers with nothing in the file that says which of them attend: 256 KiB a
    // token, as the estimate has always read a file that states only its heads.
    assert_eq!(plain.estimate.kv_mib, Some(32_768));
    assert_eq!(plain.estimate.total_mib, Some(4 + 2_048 + 32_768));
}

#[test]
fn the_two_rows_differ_by_the_keys_the_file_states_and_nothing_else() {
    let case = Case::new();
    let hybrid = case.preview("hybrid");
    let plain = case.preview("plain");

    // Same file, same weights, same context, the same four streams. The card gains the state of
    // the recurrent layers on top of the quarter of the cache the interval leaves it.
    assert_eq!(
        plain.estimate.kv_mib,
        Some((TOKENS * 4 * 65_536) / MIB),
        "every layer caching, at the full context"
    );
    assert_eq!(
        hybrid.estimate.kv_mib,
        Some((TOKENS * 65_536 + SLOTS * STATE_BYTES) / MIB)
    );
    assert_eq!(
        hybrid.verdict,
        Verdict::Fits { free_mib: 24_000 },
        "12 GiB of weights and 8 GiB of cache on a 24 GiB card"
    );
    assert_eq!(
        plain.verdict,
        Verdict::NoFit {
            shortfall_mib: 10_820
        },
        "the row the card refused for a cache four times the model's"
    );
}
