//! Every step of the Memory slider of a Strata row is judged (`preview_fit`). Found natively on
//! the installed app: the Simple view of a Strata row (Swift 1.5, an own Q2_0 file) judged the saved
//! memory and said "cannot say yet" for every other step, because the preview's resident estimate
//! says nothing for a launch whose experts live in system memory. The preview now carries the
//! daemon's fit of the staged launch: here a synthetic mixture-of-experts file, at every step the
//! slider offers.

use super::preview::KnobEdit;
use super::preview_strata_tests::Case;
use crate::protocol::models::FitVerdict;
use crate::testkit::gguf::Gguf;

const F16: u32 = 1;
const LAYERS: u64 = 8;

const ROWS: &str = r#"
[[models]]
key = "own"
file = "own.gguf"
alias = "own"
purpose = "test"
context = 32768
quant = "Q2_0"
kv = "int8"
backend = "strata"
backend_kind = "strata"
backend_runtime = "strata"
served_model_id = "synthetic-own"
hint = "test"
args = ["--pack", @PACK@, "--expert-cache", "auto", "--prefill", "auto", "--kv", "int8", "--vram-reserve-mib", "2717"]

[[models]]
key = "unweighed"
file = "strata-fixture/model-00001-of-00002.gguf"
alias = "unweighed"
purpose = "test"
context = 32768
quant = "Q2_0"
kv = "int8"
backend = "strata"
backend_kind = "strata"
backend_runtime = "strata"
served_model_id = "synthetic-unweighed"
hint = "test"
args = ["--pack", @PACK@, "--expert-cache", "auto", "--kv", "int8", "--vram-reserve-mib", "2717"]
"#;

/// A mixture-of-experts file: one MiB of embeddings, half a MiB of attention and one MiB of
/// routed experts in each of eight layers, with the cache dimensions the estimate reads.
fn moe() -> Vec<u8> {
    let mut document = Gguf::new()
        .string("general.architecture", "fixture")
        .number("fixture.context_length", 262_144)
        .number("fixture.block_count", LAYERS)
        .number("fixture.embedding_length", 512)
        .number("fixture.attention.head_count", 8)
        .number("fixture.attention.head_count_kv", 4)
        .number("fixture.attention.key_length", 128)
        .number("fixture.attention.value_length", 128)
        .tensor("token_embd.weight", &[512, 1_024], F16, 0);
    for layer in 0..LAYERS {
        document = document
            .tensor(&format!("blk.{layer}.attn_q.weight"), &[512, 512], F16, 0)
            .tensor(
                &format!("blk.{layer}.ffn_gate_exps.weight"),
                &[128, 512, 8],
                F16,
                0,
            );
    }
    document.tail(vec![0u8; 13 * 1_048_576]).bytes()
}

fn memory(tokens: u32) -> KnobEdit {
    KnobEdit {
        field: "context_per_slot".to_owned(),
        value: tokens.to_string(),
    }
}

#[test]
fn every_memory_step_of_a_strata_row_is_judged_by_the_rule_of_the_saved_row() {
    let case = Case::with_rows(ROWS);
    let models = case
        .catalog
        .parent()
        .expect("the case folder")
        .join("models");
    std::fs::write(models.join("own.gguf"), moe()).expect("the model file");
    let saved = case.try_preview("own", &[]).expect("the row previews");
    let fit = saved.fit.expect("the saved launch is placed");
    assert_ne!(fit.verdict, FitVerdict::Unknown);
    let mut cache = Vec::new();
    for tokens in [
        4096, 8192, 16_384, 32_768, 65_536, 131_072, 204_800, 262_144,
    ] {
        let preview = case
            .try_preview("own", &[memory(tokens)])
            .unwrap_or_else(|error| panic!("{tokens}: {error}"));
        let fit = preview
            .fit
            .unwrap_or_else(|| panic!("{tokens}: the staged launch is placed"));
        assert_ne!(fit.verdict, FitVerdict::Unknown, "{tokens}");
        let split = fit.split.expect("the parts");
        cache.push(split.kv_mib.unwrap_or(0));
    }
    // The memory moves the cache the rule places, so each step is its own judgement.
    assert!(cache.windows(2).all(|pair| pair[0] <= pair[1]), "{cache:?}");
    assert!(cache.first() < cache.last(), "{cache:?}");
}

#[test]
fn a_file_that_cannot_be_weighed_stays_unknown_and_carries_no_fit() {
    let case = Case::with_rows(ROWS);
    let preview = case
        .try_preview("unweighed", &[memory(65_536)])
        .expect("the row previews");
    assert_eq!(preview.fit, None);
    let wire = serde_json::to_value(&preview).expect("json");
    assert!(wire.get("fit").is_none(), "absent, not null");
}
