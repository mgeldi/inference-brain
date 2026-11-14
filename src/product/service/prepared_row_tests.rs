//! A Strata row is registered only with its pack: every way of adding a model passes
//! `register_model`, which refuses one without it in words and with a code the window reads.

use super::refuse_unprepared;
use crate::product::ProductError;
use crate::product::types::ModelDraft;
use serde_json::json;
use std::path::PathBuf;

fn draft(backend: &str, fields: serde_json::Value) -> ModelDraft {
    ModelDraft {
        key: "q2-0-2".into(),
        display_name: "Q2_0".into(),
        backend: backend.into(),
        runtime_id: backend.into(),
        artifact: PathBuf::from("Qwen3.8-Flash-Next-GSQ-RCO-Q2_0-00001-of-00002.gguf"),
        model_ref: None,
        context: 32_768,
        fields,
    }
}

#[test]
fn an_own_gguf_for_strata_is_refused_with_the_way_that_works() {
    // The wizard's own file, the Models screen, a Hugging Face download and an adopt all send a
    // draft without arguments.
    for fields in [json!({}), json!({ "args": ["--kv", "int8"] })] {
        let refused = refuse_unprepared(&draft("strata", fields)).expect_err("no pack");
        assert!(matches!(
            refused,
            ProductError::ModelNeedsPreparing { flag: "--pack", .. }
        ));
        assert!(
            refused
                .to_string()
                .starts_with("Strata starts only models prepared for it")
        );
        let body = refused.job_result().expect("a code");
        assert_eq!(body["error_code"], "model_needs_preparing");
    }
}

#[test]
fn the_pair_setup_s_row_and_other_engines_pass() {
    let packed = json!({ "args": ["--pack", "/m/x.prepared/pack", "--expert-cache", "auto"] });
    assert!(refuse_unprepared(&draft("strata", packed)).is_ok());
    for backend in [
        "llama-cpp",
        "polystrata",
        "edge0",
        "vllm",
        "freetoken",
        "ninfer",
        "someone-else",
    ] {
        assert!(
            refuse_unprepared(&draft(backend, json!({}))).is_ok(),
            "{backend}"
        );
    }
}
