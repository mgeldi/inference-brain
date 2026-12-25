//! `catalog`: the TOML edits behind the setup screens. Identity fields stay canonical, unsafe
//! keys never reach the file, and a portable export carries neither machine paths nor secrets.

use super::catalog::{
    document, edit_model, empty_catalog, portable_export, remove_model, save_preset, save_settings,
    set_default, upsert_model, upsert_runtime, validate_sensitive_env,
};
use super::types::{ModelDraft, RuntimeOwnership, RuntimeRegistration};
use serde_json::json;
use std::path::{Path, PathBuf};

fn runtime(id: &str) -> RuntimeRegistration {
    RuntimeRegistration {
        id: id.into(),
        backend: "llama-cpp".into(),
        label: "llama.cpp".into(),
        version: "b1".into(),
        program: PathBuf::from("/opt/ib/runtimes/llama-cpp/b1/llama-server"),
        runtime_dir: Some(PathBuf::from("/opt/ib/runtimes/llama-cpp/b1")),
        ownership: RuntimeOwnership::Managed,
        source: None,
        integrity: None,
        previous: Vec::new(),
    }
}

fn draft(key: &str) -> ModelDraft {
    ModelDraft {
        key: key.into(),
        display_name: format!("Model {key}"),
        backend: "llama-cpp".into(),
        runtime_id: "llama-cpp".into(),
        artifact: PathBuf::from(format!("/home/someone/models/{key}.gguf")),
        model_ref: None,
        context: 8192,
        fields: json!({}),
    }
}

/// An empty catalog with the `llama-cpp` runtime registered.
fn base() -> String {
    upsert_runtime(
        &empty_catalog(Path::new("/home/someone/models")),
        &runtime("llama-cpp"),
    )
    .unwrap()
}

fn parse(text: &str) -> toml::Value {
    toml::Value::Table(text.parse::<toml::Table>().unwrap())
}

fn model_keys(text: &str) -> Vec<String> {
    parse(text)
        .get("models")
        .and_then(toml::Value::as_array)
        .map(|rows| {
            rows.iter()
                .map(|row| row["key"].as_str().unwrap().to_owned())
                .collect()
        })
        .unwrap_or_default()
}

fn setting(text: &str, name: &str) -> Option<String> {
    parse(text)["settings"]
        .get(name)?
        .as_str()
        .map(str::to_owned)
}

// ---- a catalog written by hand ------------------------------------------------------------

/// Comments, the order of the keys and the spacing are the person's: an edit changes its own values.
#[test]
fn an_edit_keeps_the_comments_and_the_order_of_a_catalog_written_by_hand() {
    let text = "# my models\nschema = 2\n\n[settings]\nmodel_dir = \"/m\" # the big disk\ndefault_model = \"b\"\n\n\
        [presets.balanced]\nargs = []\n\n# the good one\n[[models]]\nkey = \"b\"\nfile = \"/m/b.gguf\"\ncontext = 4096 # enough\n\n\
        # the small one\n[[models]]\nkey = \"a\"\nfile = \"/m/a.gguf\"\ncontext = 8192\n";

    let edited = edit_model(text, "b", &json!({"context": 16384})).unwrap();
    assert_eq!(edited, text.replace("4096", "16384"));
    let default = set_default(text, "a").unwrap();
    assert_eq!(
        default,
        text.replace("default_model = \"b\"", "default_model = \"a\"")
    );

    let added = upsert_model(text, &draft("c")).unwrap();
    let (before, rest) = added.split_at(added.find("[presets").unwrap());
    assert!(before.contains("fallback_model = \"c\""), "{added}");
    assert!(
        rest.starts_with(&text[text.find("[presets").unwrap()..]),
        "{added}"
    );
    assert_eq!(model_keys(&added), ["b", "a", "c"]);

    let removed = remove_model(&added, "b").unwrap();
    assert!(!removed.contains("the good one"), "{removed}");
    assert!(removed.contains("# the small one\n[[models]]"), "{removed}");
    assert_eq!(model_keys(&removed), ["a", "c"]);

    let windows = text.replace('\n', "\r\n");
    let edited = edit_model(&windows, "b", &json!({"context": 16384})).unwrap();
    assert_eq!(edited, windows.replace("4096", "16384"));
}

// ---- reading ----------------------------------------------------------------------------

#[test]
fn the_empty_catalog_is_an_unconfigured_document_that_asks_for_setup() {
    let starter = empty_catalog(Path::new("/home/someone/models"));
    let parsed = document(&starter).unwrap();

    assert!(!parsed.configured);
    assert!(parsed.models.is_empty());
    assert_eq!(parsed.settings["default_model"], "__setup_required__");
    assert_eq!(parsed.settings["default_preset"], "balanced");
    assert_eq!(parsed.settings["model_dir"], "/home/someone/models");
    assert_eq!(
        parse(&starter)
            .get("schema")
            .and_then(toml::Value::as_integer),
        Some(2),
        "a new starter catalog is schema 2: the product's typed profile edits need it, and the
         loader reads `schema = 2` (T-09N)"
    );
}

#[test]
fn blank_text_is_an_empty_catalog_and_malformed_toml_is_an_error() {
    let blank = document("  \n").unwrap();
    assert!(!blank.configured);
    assert_eq!(blank.settings, json!({}));

    let error = document("[settings\n").unwrap_err().to_string();
    assert!(error.starts_with("catalog TOML:"), "{error}");
}

#[test]
fn catalog_accepts_the_example_catalog() {
    let catalogs = [
        ("starter", include_str!("../../inference-brain.models.toml")),
        (
            "freetoken",
            include_str!("../../examples/freetoken.models.toml"),
        ),
        ("ninfer", include_str!("../../examples/ninfer.models.toml")),
        ("strata", include_str!("../../examples/strata.models.toml")),
        ("vllm", include_str!("../../examples/vllm.models.toml")),
        ("edge0", include_str!("../../examples/edge0.models.toml")),
        ("basalt", include_str!("../../examples/basalt.models.toml")),
    ];
    for (name, text) in catalogs {
        let parsed = document(text).unwrap_or_else(|error| panic!("{name}: {error}"));

        assert!(parsed.configured, "{name}");
        assert_eq!(parsed.models.len(), model_keys(text).len(), "{name}");
        for model in &parsed.models {
            assert!(
                !model.key.is_empty() && !model.artifact.is_empty(),
                "{name}: {model:?}"
            );
            assert_ne!(model.backend, "unknown", "{name}: {model:?}");
            assert!(model.context > 0, "{name}: {model:?}");
        }
        assert_eq!(
            parsed.toml, text,
            "the document keeps the text it was built from"
        );
    }
}

#[test]
fn a_model_is_available_when_its_artifact_exists_or_it_names_a_hub_reference() {
    let tmp = crate::testkit::TempDir::new("product-catalog-available");
    tmp.write("present.gguf", b"weights");
    let mut text = upsert_model(&base(), &draft("present")).unwrap();
    text = save_settings(
        &text,
        &json!({"model_dir": tmp.path().display().to_string()}),
    )
    .unwrap();
    text = edit_model(&text, "present", &json!({"file": "present.gguf"})).unwrap();
    let mut missing = draft("missing");
    missing.artifact = PathBuf::from("missing.gguf");
    text = upsert_model(&text, &missing).unwrap();
    let mut hub = draft("hub");
    hub.model_ref = Some("org/model".into());
    text = upsert_model(&text, &hub).unwrap();
    let mut local_ref = draft("local-ref");
    local_ref.model_ref = Some("/not/a/hub/reference".into());
    local_ref.artifact = PathBuf::from("nope");
    text = upsert_model(&text, &local_ref).unwrap();

    let parsed = document(&text).unwrap();

    let available = |key: &str| {
        parsed
            .models
            .iter()
            .find(|m| m.key == key)
            .unwrap()
            .available
    };
    assert!(available("present"));
    assert!(!available("missing"));
    assert!(available("hub"));
    assert!(
        !available("local-ref"),
        "an absolute model_ref is a path, not a hub name"
    );
}

/// The date a row's file arrived on this PC: the file's modified time in Unix milliseconds, for a
/// file that is there; nothing for a file that is not, and nothing for a hub row whose file is not
/// here (the model list sorts by this and puts the rows without a date last).
#[test]
fn a_row_carries_the_modified_time_of_its_file_and_a_row_without_one_carries_none() {
    let tmp = crate::testkit::TempDir::new("product-catalog-dates");
    let arrived = tmp.write("here.gguf", b"weights");
    let day = 1_735_000_000_u64;
    let file = std::fs::File::options()
        .write(true)
        .open(&arrived)
        .expect("open the test file");
    file.set_modified(std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(day))
        .expect("set the test file's modified time");
    drop(file);

    let mut text = upsert_model(&base(), &draft("here")).unwrap();
    text = save_settings(
        &text,
        &json!({"model_dir": tmp.path().display().to_string()}),
    )
    .unwrap();
    text = edit_model(&text, "here", &json!({"file": "here.gguf"})).unwrap();
    let mut gone = draft("gone");
    gone.artifact = PathBuf::from("gone.gguf");
    text = upsert_model(&text, &gone).unwrap();
    let mut hub = draft("hub");
    hub.model_ref = Some("org/model".into());
    hub.artifact = PathBuf::from("absent.gguf");
    text = upsert_model(&text, &hub).unwrap();

    let parsed = document(&text).unwrap();
    let date = |key: &str| {
        parsed
            .models
            .iter()
            .find(|model| model.key == key)
            .unwrap()
            .artifact_modified_ms
    };
    assert_eq!(date("here"), Some(day * 1_000));
    assert_eq!(date("gone"), None);
    assert_eq!(date("hub"), None);
}

// ---- keys and identity ------------------------------------------------------------------

#[test]
fn catalog_rejects_unsafe_keys() {
    let long = "k".repeat(97);
    for key in [
        "",
        "../escape",
        "a/b",
        "a b",
        "a\nb",
        "k=v",
        "naïve",
        "a\\b",
        long.as_str(),
    ] {
        let error = upsert_model(&base(), &draft(key)).unwrap_err().to_string();
        assert!(
            error.starts_with("model key must use only ASCII"),
            "{key:?}: {error}"
        );

        let mut bad_runtime = draft("fine");
        bad_runtime.runtime_id = key.into();
        let error = upsert_model(&base(), &bad_runtime).unwrap_err().to_string();
        assert!(
            error.starts_with("runtime ID must use only ASCII"),
            "{key:?}: {error}"
        );

        let error = upsert_runtime(&base(), &runtime(key))
            .unwrap_err()
            .to_string();
        assert!(
            error.starts_with("runtime ID must use only ASCII"),
            "{key:?}: {error}"
        );

        let error = save_preset(&base(), key, &[]).unwrap_err().to_string();
        assert!(
            error.starts_with("preset name must use only ASCII"),
            "{key:?}: {error}"
        );
    }
    for key in ["a", "Model_1.5-q4", &"k".repeat(96)] {
        upsert_model(&base(), &draft(key)).unwrap_or_else(|error| panic!("{key}: {error}"));
    }
}

#[test]
fn a_model_needs_a_context_length() {
    let mut zero = draft("zero");
    zero.context = 0;

    let error = upsert_model(&base(), &zero).unwrap_err().to_string();

    assert_eq!(error, "context length must be greater than zero");
}

#[test]
fn catalog_rejects_duplicate_keys_by_replacing_the_existing_row() {
    let mut text = upsert_model(&base(), &draft("alpha")).unwrap();
    text = upsert_model(&text, &draft("beta")).unwrap();
    let mut changed = draft("alpha");
    changed.context = 16384;

    text = upsert_model(&text, &changed).unwrap();

    assert_eq!(
        model_keys(&text),
        ["alpha", "beta"],
        "no second `alpha` row"
    );
    let parsed = document(&text).unwrap();
    assert_eq!(parsed.models[0].context, 16384);
}

#[test]
fn caller_supplied_fields_cannot_override_the_canonical_identity() {
    let mut hostile = draft("alpha");
    hostile.fields = json!({
        "key": "other",
        "file": "/etc/passwd",
        "backend_runtime": "other-runtime",
        "backend_kind": "vllm",
        "context": 1,
        "purpose": "custom",
        "ignored_null": null,
    });

    let text = upsert_model(&base(), &hostile).unwrap();

    let row = &parse(&text)["models"][0];
    assert_eq!(row["key"].as_str(), Some("alpha"));
    assert_eq!(
        row["file"].as_str(),
        Some("/home/someone/models/alpha.gguf")
    );
    assert_eq!(row["backend_runtime"].as_str(), Some("llama-cpp"));
    assert_eq!(row["backend_kind"].as_str(), Some("llama-cpp"));
    assert_eq!(row["context"].as_integer(), Some(8192));
    assert_eq!(
        row["purpose"].as_str(),
        Some("custom"),
        "other fields are kept"
    );
    assert!(
        row.get("ignored_null").is_none(),
        "null has no TOML form and is dropped"
    );
}

#[test]
fn the_first_model_becomes_the_default_and_the_fallback_without_replacing_a_choice() {
    let first = upsert_model(&base(), &draft("alpha")).unwrap();
    assert_eq!(setting(&first, "default_model").as_deref(), Some("alpha"));
    assert_eq!(setting(&first, "fallback_model").as_deref(), Some("alpha"));

    let second = upsert_model(&first, &draft("beta")).unwrap();
    assert_eq!(setting(&second, "default_model").as_deref(), Some("alpha"));
    assert_eq!(setting(&second, "fallback_model").as_deref(), Some("alpha"));
}

#[test]
fn edit_model_cannot_change_identity_fields() {
    let text = upsert_model(&base(), &draft("alpha")).unwrap();

    let edited = edit_model(
        &text,
        "alpha",
        &json!({"key": "renamed", "backend_kind": "vllm", "backend_runtime": "x", "hint": "new"}),
    )
    .unwrap();

    let row = &parse(&edited)["models"][0];
    assert_eq!(row["key"].as_str(), Some("alpha"));
    assert_eq!(row["backend_kind"].as_str(), Some("llama-cpp"));
    assert_eq!(row["backend_runtime"].as_str(), Some("llama-cpp"));
    assert_eq!(row["hint"].as_str(), Some("new"));
    assert_eq!(
        edit_model(&text, "ghost", &json!({}))
            .unwrap_err()
            .to_string(),
        "model `ghost` is not registered"
    );
}

/// Raw arguments that state where the engine listens or the memory were saved and then
/// dropped at the start while the page said they win. They are refused when entered; an option the
/// row already states is kept, so a catalog written by hand can still be edited.
#[test]
fn edit_model_refuses_new_raw_arguments_that_inference_brain_sets_itself() {
    let text = upsert_model(&base(), &draft("alpha")).unwrap();
    for args in [
        json!(["--threads", "6", "--port", "9999"]),
        json!(["-c", "4096"]),
    ] {
        let refusal = edit_model(&text, "alpha", &json!({ "args": args }))
            .unwrap_err()
            .to_string();
        assert!(refusal.contains("is refused"), "{refusal}");
    }
    let threads = edit_model(&text, "alpha", &json!({"args": ["--threads", "6"]})).unwrap();
    let hand = edit_model(&threads, "alpha", &json!({"args": ["--port", "9000"]}));
    assert!(hand.is_err(), "a new managed option is refused");
    // The host option is the gateway's public host, how the port reaches the home network.
    let lan = edit_model(&threads, "alpha", &json!({"args": ["--host", "0.0.0.0"]}));
    assert!(lan.is_ok(), "the host option is saved: {lan:?}");
    let row = &parse(&threads)["models"][0];
    assert_eq!(row["args"].as_array().map(Vec::len), Some(2));
}

// ---- default, removal, settings ---------------------------------------------------------

#[test]
fn removing_the_default_model_promotes_the_next_one_and_drops_a_dangling_fallback() {
    let mut text = upsert_model(&base(), &draft("alpha")).unwrap();
    text = upsert_model(&text, &draft("beta")).unwrap();

    let after_beta = remove_model(&text, "beta").unwrap();
    assert_eq!(
        setting(&after_beta, "default_model").as_deref(),
        Some("alpha")
    );

    let after_alpha = remove_model(&text, "alpha").unwrap();
    assert_eq!(model_keys(&after_alpha), ["beta"]);
    assert_eq!(
        setting(&after_alpha, "default_model").as_deref(),
        Some("beta")
    );
    assert_eq!(setting(&after_alpha, "fallback_model"), None);

    let empty = remove_model(&after_alpha, "beta").unwrap();
    assert_eq!(
        setting(&empty, "default_model").as_deref(),
        Some("__setup_required__")
    );
    assert_eq!(
        remove_model(&empty, "beta").unwrap_err().to_string(),
        "model `beta` is not registered"
    );
}

#[test]
fn only_a_registered_model_can_be_the_default() {
    let mut text = upsert_model(&base(), &draft("alpha")).unwrap();
    text = upsert_model(&text, &draft("beta")).unwrap();

    let chosen = set_default(&text, "beta").unwrap();

    assert_eq!(setting(&chosen, "default_model").as_deref(), Some("beta"));
    assert_eq!(
        set_default(&text, "ghost").unwrap_err().to_string(),
        "model `ghost` is not registered"
    );
}

#[test]
fn saving_settings_merges_values_and_a_null_removes_one() {
    let text = save_settings(
        &base(),
        &json!({"default_port": 9000, "prompt_cache": true}),
    )
    .unwrap();
    let parsed = parse(&text);
    assert_eq!(parsed["settings"]["default_port"].as_integer(), Some(9000));
    assert_eq!(parsed["settings"]["prompt_cache"].as_bool(), Some(true));
    assert_eq!(
        parsed["settings"]["default_preset"].as_str(),
        Some("balanced")
    );

    let removed = save_settings(&text, &json!({"prompt_cache": null})).unwrap();
    assert!(parse(&removed)["settings"].get("prompt_cache").is_none());

    let error = save_settings(&text, &json!(["not", "an", "object"]))
        .unwrap_err()
        .to_string();
    assert_eq!(error, "settings must be a JSON object");
}

#[test]
fn a_runtime_registration_writes_a_backend_table_with_its_program_and_directory() {
    let parsed = parse(&base());

    let backend = &parsed["backends"]["llama-cpp"];
    assert_eq!(backend["kind"].as_str(), Some("llama-cpp"));
    assert_eq!(
        backend["program"].as_str(),
        Some("/opt/ib/runtimes/llama-cpp/b1/llama-server")
    );
    assert_eq!(
        backend["runtime_dir"].as_str(),
        Some("/opt/ib/runtimes/llama-cpp/b1")
    );

    let mut adopted = runtime("llama-cpp");
    adopted.runtime_dir = None;
    let again = parse(&upsert_runtime(&base(), &adopted).unwrap());
    assert!(
        again["backends"]["llama-cpp"].get("runtime_dir").is_none(),
        "the table is replaced"
    );
}

// ---- secrets ----------------------------------------------------------------------------

#[test]
fn sensitive_environment_values_must_be_credential_references() {
    let with_env = |entry: &str| {
        let mut text = upsert_model(&base(), &draft("alpha")).unwrap();
        text = edit_model(&text, "alpha", &json!({"env": [entry]})).unwrap();
        text
    };
    for entry in [
        "HF_TOKEN=hf_secret",
        "api_key=abc",
        "MY_PASSWORD=x",
        "Authorization=Bearer x",
    ] {
        let error = validate_sensitive_env(&with_env(entry))
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("model `alpha` stores a sensitive environment value"),
            "{error}"
        );
    }
    for entry in [
        "HF_TOKEN=@credential:hf",
        "HF_TOKEN=",
        "CUDA_VISIBLE_DEVICES=0",
        "NO_EQUALS",
    ] {
        validate_sensitive_env(&with_env(entry)).unwrap_or_else(|error| panic!("{entry}: {error}"));
    }
    validate_sensitive_env(&base()).unwrap();
}

#[test]
fn a_portable_export_has_no_machine_paths_environment_values_or_secret_arguments() {
    let mut registered = draft("alpha");
    registered.model_ref = Some("org/private-name".into());
    let mut text = upsert_model(&base(), &registered).unwrap();
    text = save_settings(
        &text,
        &json!({
            "prompt_cache_dir": "/home/someone/cache",
            "log_dir": "/home/someone/logs",
            "state_dir": "/home/someone/state",
        }),
    )
    .unwrap();
    text = edit_model(
        &text,
        "alpha",
        &json!({"env": ["HF_TOKEN=@credential:hf"], "args": ["--api-key", "sk-live", "-ngl", "99", "--token=abc"]}),
    )
    .unwrap();
    text = save_preset(
        &text,
        "secret",
        &["--password".into(), "hunter2".into(), "-ngl".into()],
    )
    .unwrap();

    let exported = portable_export(&text).unwrap();

    let value = parse(&exported);
    assert_eq!(value["settings"]["model_dir"].as_str(), Some("models"));
    for removed in ["prompt_cache_dir", "log_dir", "state_dir"] {
        assert!(value["settings"].get(removed).is_none(), "{removed}");
    }
    assert_eq!(
        value["backends"]["llama-cpp"]["program"].as_str(),
        Some("runtimes/llama-cpp/llama-server")
    );
    assert!(value["backends"]["llama-cpp"].get("runtime_dir").is_none());
    let row = &value["models"][0];
    assert_eq!(row["file"].as_str(), Some("alpha.gguf"));
    assert!(row.get("env").is_none() && row.get("model_ref").is_none());
    let args: Vec<_> = row["args"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(toml::Value::as_str)
        .collect();
    assert_eq!(args, ["-ngl", "99"]);
    let preset: Vec<_> = value["presets"]["secret"]["args"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(toml::Value::as_str)
        .collect();
    assert_eq!(preset, ["-ngl"]);
    for leaked in [
        "/home/someone",
        "sk-live",
        "hunter2",
        "org/private-name",
        "HF_TOKEN",
    ] {
        assert!(
            !exported.contains(leaked),
            "the export still contains {leaked}"
        );
    }
}

#[test]
fn a_header_that_names_a_secret_does_not_take_the_argument_after_it_with_it() {
    let text = save_preset(
        &base(),
        "headers",
        &[
            "--header".into(),
            "Authorization: Bearer abc".into(),
            "--model-url".into(),
            "-H".into(),
            "X-Api-Key: def".into(),
            "-u".into(),
            "user:pw".into(),
            "--api-key".into(),
            "ghi".into(),
            "-ngl".into(),
        ],
    )
    .unwrap();

    let exported = parse(&portable_export(&text).unwrap());

    let args: Vec<_> = exported["presets"]["headers"]["args"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(toml::Value::as_str)
        .collect();
    // The two headers are dropped whole, the flag with its value is dropped as a pair, and what
    // stood after a header is kept: it was never that header's value.
    assert_eq!(
        args,
        ["--header", "--model-url", "-H", "-u", "user:pw", "-ngl"]
    );
}
