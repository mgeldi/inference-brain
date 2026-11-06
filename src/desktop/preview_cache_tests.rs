//! The profile preview's cache and projector figures that come from the files beside the catalog:
//! the dimensions of the model file (layers, key/value heads, head sizes) the KV cache is sized
//! from, a cache type the engine's table does not name, a TurboQuant cache, the projector a raw
//! argument names, and the one read of the model file a preview makes.
//!
//! The catalog is three rows over two GGUF artifacts written with `testkit::gguf`: `dense.gguf`
//! states a grouped-query model (32 layers of 8 key/value heads of 128 values under 32 query
//! heads: 128 KiB of f16 cache a token), `bare.gguf` states a context length and nothing else.

use super::preview::{
    KnobEdit, MachineMemory, PreviewSource, ProfilePreview, Verdict, profile_preview,
};
use crate::launcher::plan::file_facts;
use crate::testkit::gguf::Gguf;
use crate::testkit::{TempDir, toml_path};
use std::path::PathBuf;

const MIB: usize = 1_048_576;

const CATALOG: &str = r#"schema = 2

[settings]
default_model = "dense"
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
key = "dense"
file = "dense.gguf"
alias = "dense"
purpose = "test"
context = 8192
quant = "Q4"
kv = "f16"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = ["-ngl", "99"]

[[models]]
key = "bare"
file = "bare.gguf"
alias = "bare"
purpose = "test"
context = 8192
quant = "Q4"
kv = "f16"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = ["-ngl", "99"]

# a projector named by a raw argument, relative: the engine resolves it against its own working
# directory, which the preview does not know
[[models]]
key = "vision-raw"
file = "bare.gguf"
alias = "vision-raw"
purpose = "test"
context = 8192
quant = "Q4"
kv = "f16"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = ["-ngl", "99", "--mmproj", "vision/mmproj.gguf"]
"#;

struct Case {
    _dir: TempDir,
    source: PreviewSource,
}

impl Case {
    fn new() -> Self {
        let dir = TempDir::new("desktop-preview-cache");
        let text = CATALOG
            .replace("@MODELS@", &toml_path(&dir.join("models")))
            .replace(
                "@PROGRAM@",
                &toml_path(&dir.join("bin").join("llama-server")),
            );
        let tail = || vec![7u8; 2 * MIB];
        dir.write(
            "models/dense.gguf",
            Gguf::new()
                .string("general.architecture", "llama")
                .number("llama.context_length", 131_072)
                .number("llama.block_count", 32)
                .number("llama.embedding_length", 4_096)
                .number("llama.attention.head_count", 32)
                .number("llama.attention.head_count_kv", 8)
                .number("llama.attention.key_length", 128)
                .number("llama.attention.value_length", 128)
                .tail(tail())
                .bytes(),
        );
        dir.write(
            "models/bare.gguf",
            Gguf::new()
                .number("llama.context_length", 32_768)
                .tail(tail())
                .bytes(),
        );
        // The projector sits under the model directory: a relative path would find it there, and
        // the engine, which resolves against its own directory, would not.
        dir.write(
            "models/vision/mmproj.gguf",
            Gguf::new().tail(vec![7u8; 4 * MIB]).bytes(),
        );
        let catalog: PathBuf = dir.write("catalog.toml", text.as_bytes());
        let machine = MachineMemory {
            gpu_total_mib: Some(24_000),
            gpu_free_mib: Some(24_000),
            gpu_held_by_model_mib: Some(0),
            ram_total_mib: Some(60_000),
            ram_free_mib: Some(50_000),
        };
        Self {
            _dir: dir,
            source: PreviewSource::new(&catalog, machine),
        }
    }

    fn preview(&self, model: &str, edits: &[KnobEdit]) -> ProfilePreview {
        profile_preview(&self.source, model, edits).expect("the row previews")
    }
}

fn cache(types: &[(&str, &str)]) -> Vec<KnobEdit> {
    types
        .iter()
        .map(|(field, word)| KnobEdit::new(format!("kv.{field}"), *word))
        .collect()
}

#[test]
fn the_cache_is_sized_from_the_dimensions_of_the_model_file() {
    let case = Case::new();
    let dense = case.preview("dense", &[]);
    let bare = case.preview("bare", &[]);

    // 8192 tokens x 32 layers x 8 heads x (128 + 128) values x 2 bytes = 1024 MiB, where the
    // calibration of a file that states no dimensions is 16 KiB a token: 128 MiB.
    assert_eq!(dense.estimate.kv_mib, Some(1_024));
    assert_eq!(bare.estimate.kv_mib, Some(128));
    assert_eq!(
        dense.estimate.total_mib,
        Some(2 + 2_048 + 1_024),
        "weights, allowance and the cache of this model"
    );
}

#[test]
fn a_quantised_cache_scales_the_models_own_cache() {
    let case = Case::new();
    let q8 = case.preview("dense", &cache(&[("k", "q8_0"), ("v", "q8_0")]));
    let mixed = case.preview("dense", &cache(&[("k", "q8_0"), ("v", "q4_0")]));

    assert_eq!(q8.estimate.kv_mib, Some(544), "0.53125 of 1024");
    assert_eq!(mixed.estimate.kv_mib, Some(416), "(34 + 18) / 64 of 1024");
}

#[test]
fn a_cache_type_the_engine_does_not_name_is_an_unknown_cache_and_an_unknown_verdict() {
    let case = Case::new();
    for word in ["Q8_0", "made-up", "auto"] {
        let preview = case.preview("dense", &cache(&[("k", word)]));
        assert_eq!(
            preview.estimate.kv_mib, None,
            "{word}: not f16, and not q8_0"
        );
        assert_eq!(preview.estimate.total_mib, None, "{word}");
        assert_eq!(preview.verdict, Verdict::Unknown, "{word}");
        assert_eq!(
            preview.estimate.weights_mib,
            Some(2),
            "{word}: the parts that were read stay read"
        );
    }
}

#[test]
fn a_turbo_cache_is_sized_over_the_ratio_and_heads_of_the_model_file_or_not_at_all() {
    let case = Case::new();
    let turbo = cache(&[("k", "turbo3"), ("v", "turbo3")]);

    // Ratio 4 (32 query heads over 8): no raised key side. 32768 values a token at 50/128 bytes
    // on each side, over 8192 tokens.
    assert_eq!(case.preview("dense", &turbo).estimate.kv_mib, Some(200));
    // A file that states no dimensions has no ratio and no head to pad.
    let bare = case.preview("bare", &turbo);
    assert_eq!(bare.estimate.kv_mib, None);
    assert_eq!(bare.estimate.total_mib, None);
}

#[test]
fn a_relative_projector_is_unknown_because_the_engine_resolves_it_elsewhere() {
    let case = Case::new();
    let preview = case.preview("vision-raw", &[]);

    // `models/vision/mmproj.gguf` exists, but `--mmproj vision/mmproj.gguf` is the engine's to
    // resolve against its own working directory: the preview does not weigh the wrong file.
    assert_eq!(preview.estimate.projector_mib, None);
    assert_eq!(preview.estimate.total_mib, None);
    assert_eq!(preview.verdict, Verdict::Unknown);
}

#[test]
fn the_model_file_is_read_once_for_the_findings_and_the_figures() {
    let case = Case::new();
    // A launch that states a cache type is read for R-02, and wants the file's facts besides.
    file_facts::reads();
    case.preview("dense", &cache(&[("k", "q8_0")]));
    let reads = file_facts::reads();
    assert_eq!(reads.len(), 1, "{reads:?}");
    assert!(reads[0].0.ends_with("dense.gguf"), "{reads:?}");

    // A launch no rule can fire on is read for its facts alone, once.
    case.preview("dense", &[]);
    assert_eq!(file_facts::reads().len(), 1);
}
