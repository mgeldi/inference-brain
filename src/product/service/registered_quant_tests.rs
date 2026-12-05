//! A model row registered from a file says what the file says it is: the quantisation in its GGUF
//! header (`general.file_type`), not `unspecified`. A quant the caller states stands, and a file
//! that states nothing the table knows leaves the catalog's default alone.
//!
//! The documents are synthetic GGUFs (`testkit::Gguf`) with the type the real header writes:
//! `general.file_type` as an unsigned 32-bit integer, `17` for Q5_K_M.

use super::*;
use crate::product::registered_quant::with_file_quant;
use crate::product::{ModelDraft, ProductPaths, RuntimeOwnership};
use crate::testkit::gguf::UINT32;
use crate::testkit::{Gguf, TempDir};
use serde_json::json;

struct AcceptAll;

impl CatalogValidator for AcceptAll {
    fn validate(&self, _candidate: &Path) -> Result<(), Cause> {
        Ok(())
    }
}

/// A GGUF whose header states `file_type`, as a real converter writes it.
fn gguf_of(file_type: i64) -> Vec<u8> {
    Gguf::new()
        .string("general.architecture", "qwen3")
        .integer("general.file_type", UINT32, file_type)
        .bytes()
}

fn draft(artifact: PathBuf, fields: serde_json::Value) -> ModelDraft {
    ModelDraft {
        key: "m".into(),
        display_name: "m".into(),
        backend: "llama-cpp".into(),
        runtime_id: "llama-cpp".into(),
        artifact,
        model_ref: None,
        context: 4096,
        fields,
    }
}

fn quant_of(draft: &ModelDraft) -> Option<String> {
    draft
        .fields
        .get("quant")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
}

#[test]
fn the_quant_of_a_file_is_the_name_its_file_type_states() {
    let temp = TempDir::new("registered-quant");
    for (file_type, name) in [
        (17, "Q5_K_M"),
        (15, "Q4_K_M"),
        (7, "Q8_0"),
        (1, "F16"),
        (32, "BF16"),
        (30, "IQ4_XS"),
        (18, "Q6_K"),
    ] {
        let file = temp.write("model.gguf", gguf_of(file_type));

        let registered = with_file_quant(draft(file, json!({})));

        assert_eq!(quant_of(&registered).as_deref(), Some(name), "{file_type}");
    }
}

#[test]
fn a_quant_the_caller_states_stands() {
    let temp = TempDir::new("registered-quant");
    let file = temp.write("model.gguf", gguf_of(17));

    let registered = with_file_quant(draft(file, json!({"quant": "Q8_0", "hint": "kept"})));

    assert_eq!(quant_of(&registered).as_deref(), Some("Q8_0"));
    assert_eq!(
        registered.fields["hint"], "kept",
        "other fields are not touched"
    );
}

#[test]
fn unspecified_is_no_statement_and_a_null_field_set_is_an_empty_one() {
    let temp = TempDir::new("registered-quant");
    let file = temp.write("model.gguf", gguf_of(17));

    let unspecified = with_file_quant(draft(file.clone(), json!({"quant": "Unspecified"})));
    let nothing = with_file_quant(draft(file, serde_json::Value::Null));

    assert_eq!(quant_of(&unspecified).as_deref(), Some("Q5_K_M"));
    assert_eq!(quant_of(&nothing).as_deref(), Some("Q5_K_M"));
}

#[test]
fn a_file_that_names_no_known_quant_leaves_the_draft_alone() {
    let temp = TempDir::new("registered-quant");
    let cases = [
        (
            "a type of a later llama.cpp",
            temp.write("later.gguf", gguf_of(999)),
        ),
        ("a retired type", temp.write("retired.gguf", gguf_of(5))),
        (
            "no file type at all",
            temp.write(
                "bare.gguf",
                Gguf::new().string("general.architecture", "qwen3").bytes(),
            ),
        ),
        ("not a GGUF", temp.write("junk.gguf", "this is not a model")),
        ("not named like one", temp.write("model.bin", gguf_of(17))),
        ("not there", temp.join("absent.gguf")),
    ];
    for (name, file) in cases {
        let registered = with_file_quant(draft(file, json!({})));

        assert_eq!(quant_of(&registered), None, "{name}");
    }
}

#[test]
fn registering_a_file_writes_its_quant_into_the_catalog_row() {
    let temp = TempDir::new("registered-quant");
    let service = ProductService::open_with_validator(
        ProductPaths::from_root(temp.join("app")),
        "unused-control-binary".into(),
        Arc::new(AcceptAll),
    )
    .unwrap();
    let job = |name: &str| service.inner.jobs.create(name, temp.join("job.log"));
    let program = temp.write("llama-server", "#!/bin/sh\n");
    service
        .run_action(
            ProductAction::AdoptRuntime {
                registration: RuntimeRegistration {
                    id: "llama-cpp".into(),
                    backend: "llama-cpp".into(),
                    label: "llama.cpp".into(),
                    version: "b11574".into(),
                    program,
                    runtime_dir: None,
                    ownership: RuntimeOwnership::Adopted,
                    source: None,
                    integrity: None,
                    previous: Vec::new(),
                },
            },
            &job("adopt"),
        )
        .unwrap();
    let file = temp.write("Qwen3-4B-Instruct-2507-Q5_K_M.gguf", gguf_of(17));

    service
        .run_action(
            ProductAction::RegisterModel {
                draft: draft(file, json!({})),
            },
            &job("register"),
        )
        .unwrap();

    let catalog = service.catalog_text().unwrap();
    assert!(catalog.contains("quant = \"Q5_K_M\""), "{catalog}");
    assert!(!catalog.contains("unspecified"), "{catalog}");
}

#[test]
fn a_renamed_qwen4_derivative_keeps_its_identity_and_its_own_sampling() {
    use crate::product::registered_reasoning::with_file_defaults;

    let temp = TempDir::new("renamed-gguf");
    let header = Gguf::new()
        .string("general.architecture", "qwen4exp")
        .string("tokenizer.ggml.pre", "qwen4")
        .string(
            "tokenizer.chat_template",
            "{% if enable_thinking %}<think>{% endif %}",
        )
        .number("qwen4exp.embedding_length", 2048)
        .number("qwen4exp.block_count", 41)
        .number("qwen4exp.nextn_predict_layers", 1)
        .number("qwen4exp.expert_count", 256);
    let path = temp.write("custom-name.gguf", header.bytes());
    let mut renamed = draft(path.clone(), json!({"args": ["--threads", "4"]}));
    renamed.model_ref = Some("example-org/Custom-Finetune".to_owned());
    let added = with_file_defaults(renamed.clone()).unwrap();
    assert_eq!(added.model_ref, renamed.model_ref);
    assert_eq!(added.fields["capabilities"], json!(["reasoning"]));
    assert_eq!(
        added.fields["args"],
        json!(["--threads", "4", "--min-p", "0"])
    );
    for fields in [
        json!({"args": ["--min-p=0.1"]}),
        json!({"profile": {"sampling": {"min_p": "0.1"}}}),
        json!({"profile": {"sampling": {"preset": "qwen-coding"}}}),
    ] {
        let added = with_file_defaults(draft(path.clone(), fields.clone())).unwrap();
        assert_eq!(added.fields.get("args"), fields.get("args"));
    }
    let custom = header.entry("general.sampling.min_p", 6, 0.1_f32.to_le_bytes().to_vec());
    let path = temp.write("publisher-default.gguf", custom.bytes());
    assert!(
        with_file_defaults(draft(path, json!({})))
            .unwrap()
            .fields
            .get("args")
            .is_none()
    );
}
