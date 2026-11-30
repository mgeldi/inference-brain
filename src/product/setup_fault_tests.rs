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

/// F1 (the colleague's upgrade): a Strata row an older build added for a gpt-oss GGUF said
/// "Strata needs the model prepared", and only the press of "Finish setup" told the real reason.
/// The card is judged by the add's own rule: Strata cannot run it, with the architecture it found.
#[test]
fn an_old_strata_row_of_a_file_strata_cannot_run_says_so_and_not_needs_preparing() {
    let temp = crate::testkit::TempDir::new("strata-old-row");
    let gguf = |architecture: &str| {
        crate::testkit::gguf::Gguf::new()
            .string("general.architecture", architecture)
            .bytes()
    };
    temp.write("gpt-oss-20b-MXFP4.gguf", gguf("gpt-oss"));
    temp.write("Qwen3.8-Flash-Next-GSQ-RCO-Q2_0.gguf", gguf("qwen4exp"));
    let mut row = draft("strata", json!({}));
    row.artifact = temp.join("gpt-oss-20b-MXFP4.gguf");
    let refused = fault(&row).expect_err("Strata does not run gpt-oss");
    let body = refused.job_result().expect("a code");
    assert_eq!(body["error_code"], "strata_cannot_run");
    assert_eq!(body["reason"], "architecture");
    assert_eq!(body["architecture"], "gpt-oss");
    // A Qwen3.8 Flash Next file is the pack path: it still only needs preparing.
    row.artifact = temp.join("Qwen3.8-Flash-Next-GSQ-RCO-Q2_0.gguf");
    let refused = fault(&row).expect_err("no pack");
    assert_eq!(
        refused.job_result().expect("a code")["error_code"],
        "model_needs_preparing"
    );
    // A row that names its pack is not read at all.
    row.artifact = temp.join("gpt-oss-20b-MXFP4.gguf");
    row.fields = json!({ "args": ["--pack", "/m/own.prepared/pack"] });
    assert!(fault(&row).is_ok());
}

/// F2: a folder fault names the file the folder lacks, so the card can say it (Edge0 by its
/// declared members, a Hugging Face folder engine by `config.json` and its weights).
#[test]
fn a_folder_fault_names_the_missing_member() {
    let temp = crate::testkit::TempDir::new("folder-member");
    let folder = temp.join("Edge0");
    std::fs::create_dir_all(&folder).expect("a folder");
    std::fs::write(folder.join("model.json"), "{}").expect("model.json");
    let mut own = draft("edge0", json!({}));
    own.artifact = folder.clone();
    let body = fault(&own)
        .expect_err("incomplete")
        .job_result()
        .expect("a code");
    assert_eq!(body["error_code"], "member_missing");
    let member = body["member"].as_str().expect("a member");
    assert!(!member.is_empty() && member != "model.json", "{member}");
    // vLLM reads only Hugging Face model folders: the same folder lacks its `config.json`.
    let mut hf = draft("vllm", json!({}));
    hf.artifact = folder;
    let body = fault(&hf).expect_err("vllm").job_result().expect("a code");
    assert_eq!(body["member"], "config.json");
}

#[test]
fn freetokens_gguf_registry_accepts_new_families_and_refuses_an_unregistered_header() {
    let temp = crate::testkit::TempDir::new("freetoken-gguf");
    for architecture in ["gemma4", "deepseek41", "flint", "ricursive", "unregistered"] {
        let header = crate::testkit::gguf::Gguf::new()
            .string("general.architecture", architecture)
            .bytes();
        let mut row = draft("freetoken", json!({}));
        row.artifact = temp.write(format!("{architecture}.gguf"), header);
        if architecture == "unregistered" {
            let error = fault(&row).expect_err("the pinned reader has no loader");
            assert_eq!(error.job_result().unwrap()["architecture"], architecture);
        } else {
            assert!(fault(&row).is_ok(), "{architecture}");
        }
    }
}
