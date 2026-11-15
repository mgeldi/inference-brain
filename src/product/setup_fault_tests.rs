//! A Strata row without its pack and an Edge0 folder without its files are faults where they are
//! added (`register_model` refuses them) and on every card of the catalog summary.

use super::setup_fault::setup_fault;
use crate::product::ProductError;
use crate::product::types::ModelDraft;
use serde_json::json;
use std::path::PathBuf;

fn fault(draft: &ModelDraft) -> Result<(), ProductError> {
    setup_fault(&draft.backend, &draft.fields, &draft.artifact, &draft.key).map_or(Ok(()), Err)
}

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
        let refused = fault(&draft("strata", fields)).expect_err("no pack");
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
    assert!(fault(&draft("strata", packed)).is_ok());
    for backend in [
        "llama-cpp",
        "polystrata",
        "edge0",
        "vllm",
        "freetoken",
        "ninfer",
        "someone-else",
    ] {
        assert!(fault(&draft(backend, json!({}))).is_ok(), "{backend}");
    }
}

#[test]
fn a_folder_that_is_no_released_edge0_folder_is_refused_where_it_is_chosen() {
    // The colleague's `T:\Strata-data\models\Edge0`: a folder of other files.
    let temp = crate::testkit::TempDir::new("edge0-own-folder");
    let folder = temp.join("Edge0");
    std::fs::create_dir_all(&folder).expect("a folder");
    std::fs::write(folder.join("notes.txt"), "x").expect("a file");
    let mut own = draft("edge0", json!({}));
    own.artifact = folder;
    let refused = fault(&own).expect_err("no model.json");
    assert!(matches!(refused, ProductError::ModelMemberMissing { .. }));
    assert!(refused.to_string().contains("model.json"), "{refused}");
    assert_eq!(
        refused.job_result().expect("a code")["error_code"],
        "member_missing"
    );
    // A GGUF engine's file is not judged here.
    assert!(fault(&draft("llama-cpp", json!({}))).is_ok());
}
