//! What the setup screens write is what the daemon reads: a catalog built with the editor's
//! functions loads through `Config::load`, the loader `ib daemon` and `ib doctor` use.

use super::catalog::{
    edit_model, empty_catalog, remove_model, save_preset, save_settings, set_default, upsert_model,
    upsert_runtime,
};
use super::types::{ModelDraft, RuntimeOwnership, RuntimeRegistration};
use crate::config::Config;
use crate::testkit::TempDir;
use crate::units::Port;
use serde_json::json;
use std::path::{Path, PathBuf};

fn runtime(tmp: &TempDir) -> RuntimeRegistration {
    RuntimeRegistration {
        id: "llama-cpp".into(),
        backend: "llama-cpp".into(),
        label: "llama.cpp".into(),
        version: "b1".into(),
        program: tmp.join("runtimes/llama-cpp/b1/llama-server"),
        runtime_dir: Some(tmp.join("runtimes/llama-cpp/b1")),
        ownership: RuntimeOwnership::Managed,
        source: None,
        integrity: None,
        previous: Vec::new(),
    }
}

fn draft(tmp: &TempDir, key: &str, fields: serde_json::Value) -> ModelDraft {
    ModelDraft {
        key: key.into(),
        display_name: format!("Model {key}"),
        backend: "llama-cpp".into(),
        runtime_id: "llama-cpp".into(),
        artifact: tmp.join(format!("models/{key}.gguf")),
        model_ref: None,
        context: 8192,
        fields,
    }
}

fn load(tmp: &TempDir, text: &str) -> Config {
    let catalog: PathBuf = tmp.write("inference-brain.models.toml", text);
    Config::load(Path::new(&catalog)).unwrap_or_else(|error| panic!("{error}\n{text}"))
}

#[test]
fn a_catalog_written_by_the_editor_loads_through_config_load() {
    let tmp = TempDir::new("product-editor-load");
    let mut text = empty_catalog(&tmp.join("models"));
    text = upsert_runtime(&text, &runtime(&tmp)).unwrap();
    let launch = json!({"args": ["--ctx-size", "8192", "-ngl", "99"], "kv": "q8_0"});
    text = upsert_model(&text, &draft(&tmp, "alpha", launch)).unwrap();
    text = upsert_model(&text, &draft(&tmp, "beta", json!({}))).unwrap();

    let config = load(&tmp, &text);

    let keys: Vec<_> = config
        .models
        .iter()
        .map(|model| model.key.as_str())
        .collect();
    assert_eq!(keys, ["alpha", "beta"]);
    let alpha = config.model("alpha").unwrap();
    assert_eq!(alpha.args, ["--ctx-size", "8192", "-ngl", "99"]);
    assert_eq!(alpha.kv, "q8_0");
    assert_eq!(alpha.context, 8192);
    assert_eq!(alpha.backend_runtime, "llama-cpp");
    assert_eq!(
        config.backends["llama-cpp"].program,
        tmp.join("runtimes/llama-cpp/b1/llama-server")
    );
    // The first model became the default and the fallback.
    assert_eq!(config.settings.default_model, "alpha");
    assert_eq!(config.settings.fallback_model.as_deref(), Some("alpha"));
}

#[test]
fn a_catalog_after_every_kind_of_edit_still_loads() {
    let tmp = TempDir::new("product-editor-edits");
    let mut text = empty_catalog(&tmp.join("models"));
    text = upsert_runtime(&text, &runtime(&tmp)).unwrap();
    for key in ["alpha", "beta", "gamma"] {
        text = upsert_model(&text, &draft(&tmp, key, json!({}))).unwrap();
    }
    text = edit_model(
        &text,
        "beta",
        &json!({"args": ["--flash-attn"], "purpose": "chat"}),
    )
    .unwrap();
    text = save_preset(&text, "deep", &["--ctx-size".into(), "32768".into()]).unwrap();
    text = save_settings(
        &text,
        &json!({"default_port": 18081, "default_preset": "deep"}),
    )
    .unwrap();
    text = set_default(&text, "beta").unwrap();
    text = remove_model(&text, "gamma").unwrap();

    let config = load(&tmp, &text);

    let keys: Vec<_> = config
        .models
        .iter()
        .map(|model| model.key.as_str())
        .collect();
    assert_eq!(keys, ["alpha", "beta"]);
    assert_eq!(config.model("beta").unwrap().args, ["--flash-attn"]);
    assert_eq!(config.model("beta").unwrap().purpose, "chat");
    assert_eq!(config.presets["deep"], ["--ctx-size", "32768"]);
    assert_eq!(config.settings.default_model, "beta");
    assert_eq!(config.settings.default_port, Port::from(18081));
    assert_eq!(config.settings.default_preset, "deep");
}
