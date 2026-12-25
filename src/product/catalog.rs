//! Edits of the catalog as text, for the product services. Most functions take the catalog's TOML
//! and return the changed TOML (or a `CatalogDocument` to show); none touches a file. `service`
//! reads the text, applies one of these, has the validator check the candidate when it holds a
//! model, and writes it.
//!
//! The edits are the ones a front end offers: add or replace a runtime or a model
//! (`upsert_runtime`, `upsert_model`, `edit_model`, `remove_model`), choose the default model (the
//! first model registered becomes the default and the fallback), and save a preset or the settings.
//! A model row is built from a `ModelDraft`: its free fields, the canonical identity fields over
//! them, defaults for the rest.
//!
//! Two functions guard what leaves the machine. `validate_sensitive_env` refuses a model
//! environment entry that looks like a secret unless its value is a `@credential:` reference.
//! `portable_export` makes a copy without this machine in it: directories reduced or dropped,
//! programs placed under `runtimes/<id>/`, secrets in arguments redacted.

use super::catalog_error::CatalogError;
use super::catalog_merge;
use super::model_references;
use super::types::{CatalogDocument, ModelDraft, ModelSummary, RuntimeRegistration};
use super::vision::RowView;
use crate::backend_kind::BackendKind;
use crate::config::LEGACY_MODEL_RUNTIME_PREFIX;
use crate::ident::{self, IdentKind, MAX_KEY_BYTES};
use serde_json::Value as JsonValue;
use std::path::{Path, PathBuf};

/// The default model of a catalog that holds no model yet: the first setup still has to come. It
/// names no model, so the daemon does not load such a catalog, and no window shows it as a name.
pub(crate) const SETUP_REQUIRED: &str = "__setup_required__";

pub(super) fn empty_catalog(model_dir: &Path) -> String {
    let mut root = toml::map::Map::new();
    // The current schema: a starter catalog the product writes must take the typed
    // profile edits the desktop applies; a file without the key is the v1 form, and its knobs
    // are refused there until `ib migrate` converts the file.
    root.insert("schema".into(), toml::Value::Integer(2));
    let mut settings = toml::map::Map::new();
    put(&mut settings, "default_model", SETUP_REQUIRED);
    put(&mut settings, "default_preset", "balanced");
    put(&mut settings, "default_port", 8081_u64);
    put(
        &mut settings,
        "model_dir",
        model_dir.to_string_lossy().as_ref(),
    );
    put(&mut settings, "prompt_cache", false);
    root.insert("settings".into(), toml::Value::Table(settings));
    let mut presets = toml::map::Map::new();
    let mut balanced = toml::map::Map::new();
    balanced.insert("args".into(), toml::Value::Array(Vec::new()));
    presets.insert("balanced".into(), toml::Value::Table(balanced));
    root.insert("presets".into(), toml::Value::Table(presets));
    // A table prints as a document; a `Value::Table` prints as one inline `{ .. }` value.
    root.to_string()
}

/// The document of a catalog that is not shown: the file is not there, or does not parse.
pub(super) fn empty_document() -> CatalogDocument {
    CatalogDocument {
        toml: String::new(),
        settings: JsonValue::Object(serde_json::Map::new()),
        models: Vec::new(),
        configured: false,
    }
}

pub(super) fn document(text: &str) -> Result<CatalogDocument, CatalogError> {
    let root = if text.trim().is_empty() {
        toml::Value::Table(toml::map::Map::new())
    } else {
        parse_root(text)?
    };
    let settings = root
        .get("settings")
        .map(to_json)
        .transpose()?
        .unwrap_or_else(|| JsonValue::Object(serde_json::Map::new()));
    let model_dir = root
        .get("settings")
        .and_then(|settings| settings.get("model_dir"))
        .and_then(toml::Value::as_str)
        .map(PathBuf::from)
        .unwrap_or_default();
    let models = root
        .get("models")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .map(|row| model_summary(row, &model_dir))
        .collect::<Vec<_>>();
    // Archived cards alone are no catalog a daemon can load: none of them can be the default.
    let configured = root
        .get("models")
        .and_then(toml::Value::as_array)
        .is_some_and(|rows| rows.iter().any(model_references::is_live));
    Ok(CatalogDocument {
        toml: text.to_owned(),
        settings,
        configured,
        models,
    })
}

pub(super) fn upsert_runtime(
    text: &str,
    runtime: &RuntimeRegistration,
) -> Result<String, CatalogError> {
    ident::validate(IdentKind::Key("runtime ID"), &runtime.id, MAX_KEY_BYTES)?;
    let mut root = parse_root(text)?;
    let backends = table_mut(&mut root, "backends")?;
    let mut backend = toml::map::Map::new();
    backend.insert("kind".into(), toml::Value::String(runtime.backend.clone()));
    backend.insert(
        "program".into(),
        toml::Value::String(runtime.program.to_string_lossy().into_owned()),
    );
    if let Some(directory) = &runtime.runtime_dir {
        backend.insert(
            "runtime_dir".into(),
            toml::Value::String(directory.to_string_lossy().into_owned()),
        );
    }
    backends.insert(runtime.id.clone(), toml::Value::Table(backend));
    written(text, &root)
}

pub(super) fn upsert_model(text: &str, draft: &ModelDraft) -> Result<String, CatalogError> {
    ident::validate(IdentKind::Key("model key"), &draft.key, MAX_KEY_BYTES)?;
    ident::validate(
        IdentKind::Key("runtime ID"),
        &draft.runtime_id,
        MAX_KEY_BYTES,
    )?;
    if draft.context == 0 {
        return Err(CatalogError::ZeroContext);
    }
    let mut root = parse_root(text)?;
    let row = model_row(draft)?;
    let models = array_mut(&mut root, "models")?;
    if let Some(index) = models
        .iter()
        .position(|row| row.get("key").and_then(toml::Value::as_str) == Some(&draft.key))
    {
        models[index] = toml::Value::Table(row);
    } else {
        models.push(toml::Value::Table(row));
    }
    let settings = table_mut(&mut root, "settings")?;
    default_to_model(settings, &draft.key);
    written(text, &root)
}

/// The catalog row for `draft`: its free-form fields, the canonical ones over them, and the
/// defaults for what neither set.
fn model_row(draft: &ModelDraft) -> Result<toml::map::Map<String, toml::Value>, CatalogError> {
    let mut fields = json_to_table(&draft.fields)?;
    let canonical = [
        ("key", JsonValue::String(draft.key.clone())),
        (
            "display_name",
            JsonValue::String(draft.display_name.clone()),
        ),
        (
            "file",
            JsonValue::String(draft.artifact.to_string_lossy().into_owned()),
        ),
        ("context", JsonValue::Number(draft.context.into())),
        ("backend", JsonValue::String(draft.backend.clone())),
        ("backend_kind", JsonValue::String(draft.backend.clone())),
        (
            "backend_runtime",
            JsonValue::String(draft.runtime_id.clone()),
        ),
    ];
    for (name, value) in canonical {
        fields.insert(name.into(), json_to_toml(&value)?);
    }
    for (name, value) in [
        ("alias", JsonValue::String(draft.key.clone())),
        ("purpose", JsonValue::String("local-inference".into())),
        ("quant", JsonValue::String("unspecified".into())),
        ("kv", JsonValue::String("backend-default".into())),
        ("hint", JsonValue::String(String::new())),
        ("args", JsonValue::Array(Vec::new())),
    ] {
        fields.entry(name).or_insert(json_to_toml(&value)?);
    }
    if let Some(model_ref) = &draft.model_ref {
        fields.insert("model_ref".into(), toml::Value::String(model_ref.clone()));
    } else {
        fields.remove("model_ref");
    }
    Ok(fields)
}

/// The first model registered becomes the default and the fallback; later ones leave them.
fn default_to_model(settings: &mut toml::map::Map<String, toml::Value>, key: &str) {
    let current_default = settings
        .get("default_model")
        .and_then(toml::Value::as_str)
        .unwrap_or_default();
    if current_default.is_empty() || current_default == SETUP_REQUIRED {
        settings.insert("default_model".into(), toml::Value::String(key.to_owned()));
    }
    if settings.get("fallback_model").is_none() {
        settings.insert("fallback_model".into(), toml::Value::String(key.to_owned()));
    }
}

pub(super) fn edit_model(
    text: &str,
    key: &str,
    updates: &JsonValue,
) -> Result<String, CatalogError> {
    let mut root = parse_root(text)?;
    let models = array_mut(&mut root, "models")?;
    let row = models
        .iter_mut()
        .find(|row| row.get("key").and_then(toml::Value::as_str) == Some(key))
        .ok_or_else(|| model_not_registered(key))?;
    refuse_managed_args(row, updates)?;
    let row = row
        .as_table_mut()
        .ok_or_else(|| CatalogError::ModelNotTable {
            key: key.to_owned(),
        })?;
    let updates = json_to_table(updates)?;
    for (name, value) in updates {
        if name != "key" && name != "backend_kind" && name != "backend_runtime" {
            row.insert(name, value);
        }
    }
    written(text, &root)
}

/// The row `key` of the catalog `text`, as a table.
pub(super) fn row_table(
    text: &str,
    key: &str,
) -> Result<toml::map::Map<String, toml::Value>, CatalogError> {
    let root = parse_root(text)?;
    root.get("models")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .find(|row| row.get("key").and_then(toml::Value::as_str) == Some(key))
        .and_then(toml::Value::as_table)
        .cloned()
        .ok_or_else(|| model_not_registered(key))
}

/// What the images switch reads of the row `key` of the catalog `text`.
pub(super) fn row_view(text: &str, key: &str) -> Result<RowView, CatalogError> {
    let root = parse_root(text)?;
    let row = root
        .get("models")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .find(|row| row.get("key").and_then(toml::Value::as_str) == Some(key))
        .ok_or_else(|| model_not_registered(key))?;
    let model_dir = root
        .get("settings")
        .and_then(|settings| settings.get("model_dir"))
        .and_then(toml::Value::as_str)
        .map(PathBuf::from)
        .unwrap_or_default();
    Ok(RowView::of(row, &model_dir))
}

/// Refuses new raw arguments (`args` of `updates`) that state an option Inference Brain sets
/// itself, by the one rule of `backends::managed`; an option the row already states is kept.
fn refuse_managed_args(row: &toml::Value, updates: &JsonValue) -> Result<(), CatalogError> {
    let strings = |values: Option<Vec<String>>| values.unwrap_or_default();
    let Some(args) = updates.get("args").and_then(JsonValue::as_array) else {
        return Ok(());
    };
    let args = strings(
        args.iter()
            .map(|arg| arg.as_str().map(str::to_owned))
            .collect(),
    );
    let kept = strings(row.get("args").and_then(toml::Value::as_array).map(|list| {
        list.iter()
            .filter_map(toml::Value::as_str)
            .map(str::to_owned)
            .collect()
    }));
    let Some(kind) = kind_of(row) else {
        return Ok(());
    };
    match crate::backends::managed::managed_option(kind.spec(), &args, &kept) {
        Some(refusal) => Err(CatalogError::ManagedArgument(crate::product::Cause::new(
            refusal,
        ))),
        None => Ok(()),
    }
}

/// The kind of a row: its `backend_kind`, or what its legacy `backend` label stands for.
pub(super) fn kind_of(row: &toml::Value) -> Option<BackendKind> {
    let word = |name: &str| row.get(name).and_then(toml::Value::as_str);
    match word("backend_kind") {
        Some(kind) => kind.parse::<BackendKind>().ok(),
        None => Some(BackendKind::from_legacy_label(
            word("backend").unwrap_or_default(),
        )),
    }
}

/// The catalog without the row `key` and without every reference to it (`model_references`).
pub(super) fn remove_model(text: &str, key: &str) -> Result<String, CatalogError> {
    let mut root = parse_root(text)?;
    let models = array_mut(&mut root, "models")?;
    let before = models.len();
    models.retain(|row| row.get("key").and_then(toml::Value::as_str) != Some(key));
    if models.len() == before {
        return Err(model_not_registered(key));
    }
    let names = model_references::Names::of(text, key);
    let table = root.as_table_mut().ok_or(CatalogError::RootNotTable)?;
    model_references::forget(table, &names);
    written(text, &root)
}

pub(super) fn set_default(text: &str, key: &str) -> Result<String, CatalogError> {
    let mut root = parse_root(text)?;
    let found = root
        .get("models")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .any(|row| row.get("key").and_then(toml::Value::as_str) == Some(key));
    if !found {
        return Err(model_not_registered(key));
    }
    let settings = table_mut(&mut root, "settings")?;
    settings.insert("default_model".into(), toml::Value::String(key.into()));
    written(text, &root)
}

pub(super) fn save_preset(text: &str, name: &str, args: &[String]) -> Result<String, CatalogError> {
    ident::validate(IdentKind::Key("preset name"), name, MAX_KEY_BYTES)?;
    let mut root = parse_root(text)?;
    let presets = table_mut(&mut root, "presets")?;
    let mut preset = toml::map::Map::new();
    preset.insert(
        "args".into(),
        toml::Value::Array(args.iter().cloned().map(toml::Value::String).collect()),
    );
    presets.insert(name.into(), toml::Value::Table(preset));
    written(text, &root)
}

pub(super) fn save_settings(text: &str, settings: &JsonValue) -> Result<String, CatalogError> {
    let mut root = parse_root(text)?;
    let existing = table_mut(&mut root, "settings")?;
    let supplied = settings
        .as_object()
        .ok_or(CatalogError::SettingsNotObject)?;
    for (name, value) in supplied {
        if value.is_null() {
            existing.remove(name);
        } else {
            existing.insert(name.clone(), json_to_toml(value)?);
        }
    }
    written(text, &root)
}

pub(super) fn validate_sensitive_env(text: &str) -> Result<(), CatalogError> {
    let root = parse_root(text)?;
    let Some(models) = root.get("models").and_then(toml::Value::as_array) else {
        return Ok(());
    };
    for model in models {
        let key = model
            .get("key")
            .and_then(toml::Value::as_str)
            .unwrap_or("model");
        for entry in model
            .get("env")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(toml::Value::as_str)
        {
            let Some((name, value)) = entry.split_once('=') else {
                continue;
            };
            let sensitive = [
                "token",
                "secret",
                "password",
                "api_key",
                "apikey",
                "authorization",
            ]
            .iter()
            .any(|word| name.to_ascii_lowercase().contains(word));
            if sensitive && !value.is_empty() && !value.starts_with("@credential:") {
                return Err(CatalogError::SensitiveEnv {
                    key: key.to_owned(),
                });
            }
        }
    }
    Ok(())
}

pub(super) fn portable_export(text: &str) -> Result<String, CatalogError> {
    let mut root = parse_root(text)?;
    if let Some(settings) = root.get_mut("settings").and_then(toml::Value::as_table_mut) {
        portable_settings(settings);
    }
    if let Some(backends) = root.get_mut("backends").and_then(toml::Value::as_table_mut) {
        for (id, backend) in backends.iter_mut() {
            portable_backend(id, backend);
        }
    }
    if let Some(models) = root.get_mut("models").and_then(toml::Value::as_array_mut) {
        for model in models {
            portable_model(model);
        }
    }
    if let Some(presets) = root.get_mut("presets").and_then(toml::Value::as_table_mut) {
        for (_, preset) in presets.iter_mut() {
            if let Some(args) = preset.get_mut("args").and_then(toml::Value::as_array_mut) {
                redact_sensitive_args(args);
            }
        }
    }
    serialize(&root)
}

/// Settings without the directories of this machine: the weights directory by its name only.
fn portable_settings(settings: &mut toml::map::Map<String, toml::Value>) {
    let model_dir = settings
        .get("model_dir")
        .and_then(toml::Value::as_str)
        .map(Path::new)
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "models".into());
    settings.insert("model_dir".into(), toml::Value::String(model_dir));
    for key in [
        "prompt_cache_dir",
        "prompt_cache_stage_dir",
        "log_dir",
        "state_dir",
    ] {
        settings.remove(key);
    }
}

/// A runtime whose program is where the installer puts it (`runtimes/<id>/<file>`).
fn portable_backend(id: &str, backend: &mut toml::Value) {
    let Some(fields) = backend.as_table_mut() else {
        return;
    };
    if let Some(program) = fields.get("program").and_then(toml::Value::as_str) {
        let file = Path::new(program)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "backend".into());
        fields.insert(
            "program".into(),
            toml::Value::String(format!("runtimes/{id}/{file}")),
        );
    }
    fields.remove("runtime_dir");
}

/// A model by the name of its file, without its reference, its environment or any secret in its
/// arguments.
fn portable_model(model: &mut toml::Value) {
    let Some(fields) = model.as_table_mut() else {
        return;
    };
    if let Some(file) = fields.get("file").and_then(toml::Value::as_str) {
        let basename = Path::new(file)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "model-artifact".into());
        fields.insert("file".into(), toml::Value::String(basename));
    }
    fields.remove("model_ref");
    fields.remove("env");
    if let Some(args) = fields.get_mut("args").and_then(toml::Value::as_array_mut) {
        redact_sensitive_args(args);
    }
}

fn redact_sensitive_args(args: &mut Vec<toml::Value>) {
    let mut cleaned = Vec::with_capacity(args.len());
    let mut hide_next = false;
    for argument in args.drain(..) {
        let Some(text) = argument.as_str() else {
            cleaned.push(argument);
            continue;
        };
        if hide_next {
            hide_next = false;
            continue;
        }
        if names_a_secret(text) {
            // A bare flag (`--api-key`) takes the argument after it. An argument that is whole by
            // itself (`--api-key=…`, a header `Authorization: …`) takes nothing: dropping the
            // next element too would pair it with the wrong one and leave a value orphaned.
            hide_next = takes_the_next_argument(text);
            continue;
        }
        cleaned.push(toml::Value::String(text.to_owned()));
    }
    *args = cleaned;
}

/// Whether the argument `text` is a bare name, with no `=`, no `:` and no space: the kind of
/// argument whose value is the argument after it.
fn takes_the_next_argument(text: &str) -> bool {
    !text.contains(|c: char| c == '=' || c == ':' || c.is_whitespace())
}

/// The words that make a name — of a backend argument, of an environment entry — name a secret.
/// The portable catalog redacts on this list. The diagnostic package keeps a wider list of its own
/// (`service::scrub`), so strengthening it never changes what the portable export writes.
const SECRET_WORDS: [&str; 10] = [
    "token",
    "secret",
    "password",
    "passwd",
    "api-key",
    "apikey",
    "api_key",
    "credential",
    "authorization",
    "bearer",
];

/// Whether `name` names a secret: any of [`SECRET_WORDS`], in any case, anywhere in it.
fn names_a_secret(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    SECRET_WORDS.iter().any(|needle| lower.contains(needle))
}

/// The modified time of `path` in Unix milliseconds: **one** `metadata` call, and `None` when the
/// file is not there, is a tree that cannot be read, or carries no time. This is the date the
/// weights arrived on this PC, which the model list sorts by; a row with no date is sorted last by
/// the front end.
fn artifact_modified_ms(name: &str, path: &Path) -> Option<u64> {
    if name.trim().is_empty() {
        return None;
    }
    std::fs::metadata(path)
        .ok()
        .and_then(|found| found.modified().ok())
        .and_then(|modified| modified.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|since| crate::clock::saturating_ms(since.as_millis()))
}

fn model_summary(row: &toml::Value, model_dir: &Path) -> ModelSummary {
    let string = |name: &str| {
        row.get(name)
            .and_then(toml::Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let fields = to_json(row).unwrap_or(JsonValue::Null);
    let artifact = string("file");
    let model_ref = row
        .get("model_ref")
        .and_then(toml::Value::as_str)
        .map(str::to_owned);
    let path = Path::new(&artifact);
    let resolved = if path.is_absolute() {
        path.to_path_buf()
    } else {
        model_dir.join(path)
    };
    let available = model_ref
        .as_deref()
        .is_some_and(|reference| !reference.starts_with('/') && !reference.starts_with("."))
        || resolved.is_file()
        || resolved.is_dir();
    let backend = row
        .get("backend_kind")
        .or_else(|| row.get("backend"))
        .and_then(toml::Value::as_str)
        .unwrap_or("unknown")
        .to_owned();
    let (file_fault, setup) = faults_of(row, &fields, &resolved, model_ref.is_some());
    let files = if model_ref.is_none() {
        crate::product::catalog_files::archive_files(&resolved, model_dir, &fields)
    } else {
        Vec::new()
    };
    ModelSummary {
        key: string("key"),
        display_name: row
            .get("display_name")
            .and_then(toml::Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| string("key")),
        runtime_id: runtime_id_of(row, &string("key")),
        backend,
        artifact_modified_ms: artifact_modified_ms(&artifact, &resolved),
        artifact,
        model_ref,
        context: row
            .get("context")
            .and_then(toml::Value::as_integer)
            .and_then(|value| u32::try_from(value).ok())
            .unwrap_or_default(),
        available,
        file_fault,
        fault_detail: setup,
        vision: super::vision::offer(row, model_dir),
        files,
        fields,
    }
}

/// The code of what keeps the row from starting (`file_fault`), and the setup fault's body beside
/// it. A remote row names no file of this PC; every other one is judged (memoised per version): a
/// file that is no whole model first, then the add's own rules (`setup_body`).
fn faults_of(
    row: &toml::Value,
    fields: &JsonValue,
    resolved: &Path,
    remote: bool,
) -> (Option<String>, Option<JsonValue>) {
    let unsound = (!remote)
        .then(|| crate::product::file_fault::artifact_fault(resolved))
        .flatten()
        .map(|(_, fault)| fault.code().to_owned());
    if unsound.is_some() {
        return (unsound, None);
    }
    let setup = setup_body(row, fields, resolved);
    let code = (setup.as_ref())
        .and_then(|body| body.get("error_code"))
        .and_then(JsonValue::as_str)
        .map(str::to_owned);
    (code, setup)
}

/// What keeps the row's engine from starting it as it is set up (`product::setup_fault`), as the
/// refusal's body (its `error_code` and the rest), for a row whose model is on this PC; `None` when
/// it can start.
fn setup_body(row: &toml::Value, fields: &JsonValue, resolved: &Path) -> Option<JsonValue> {
    let backend =
        (row.get("backend_kind").or_else(|| row.get("backend"))).and_then(toml::Value::as_str)?;
    let key = row
        .get("key")
        .and_then(toml::Value::as_str)
        .unwrap_or_default();
    (resolved.exists())
        .then(|| crate::product::setup_fault::setup_fault(backend, fields, resolved, key))
        .flatten()
        .and_then(|fault| fault.job_result())
}

/// The runtime a row runs on, as the loader assigns it (`config::model_runtime_id`): the one it
/// names (`backend_runtime`), else the one a row with a legacy `llama_cpp_dir` registers for itself,
/// else the one every catalog has for its kind, which carries the kind's name
/// (`BackendKind::default_runtime_id`). The kind is the row's `backend_kind`, or what its legacy
/// `backend` label stands for. A row of a kind this build does not know has none.
fn runtime_id_of(row: &toml::Value, key: &str) -> String {
    let word = |name: &str| row.get(name).and_then(toml::Value::as_str);
    if let Some(id) = word("backend_runtime") {
        return id.to_owned();
    }
    if row.get("llama_cpp_dir").is_some() {
        return format!("{LEGACY_MODEL_RUNTIME_PREFIX}{key}");
    }
    kind_of(row)
        .map(|kind| kind.default_runtime_id().to_owned())
        .unwrap_or_default()
}

/// The catalog as a TOML document. `str::parse::<toml::Value>` reads a single value, not a
/// document, so a catalog that starts with a `[table]` header must go through `toml::Table`.
fn parse_root(text: &str) -> Result<toml::Value, CatalogError> {
    text.parse::<toml::Table>()
        .map(toml::Value::Table)
        .map_err(CatalogError::Parse)
}

fn table_mut<'a>(
    root: &'a mut toml::Value,
    key: &str,
) -> Result<&'a mut toml::map::Map<String, toml::Value>, CatalogError> {
    let root = root.as_table_mut().ok_or(CatalogError::RootNotTable)?;
    let value = root
        .entry(key)
        .or_insert_with(|| toml::Value::Table(toml::map::Map::new()));
    value.as_table_mut().ok_or_else(|| CatalogError::NotTable {
        key: key.to_owned(),
    })
}

fn array_mut<'a>(
    root: &'a mut toml::Value,
    key: &str,
) -> Result<&'a mut Vec<toml::Value>, CatalogError> {
    let root = root.as_table_mut().ok_or(CatalogError::RootNotTable)?;
    let value = root
        .entry(key)
        .or_insert_with(|| toml::Value::Array(Vec::new()));
    value.as_array_mut().ok_or_else(|| CatalogError::NotArray {
        key: key.to_owned(),
    })
}

/// The changed catalog in the words of `text`: its comments and its order stay.
fn written(text: &str, root: &toml::Value) -> Result<String, CatalogError> {
    catalog_merge::merge(text, root).map_or_else(|| serialize(root), Ok)
}

fn serialize(root: &toml::Value) -> Result<String, CatalogError> {
    toml::to_string_pretty(root).map_err(CatalogError::Serialize)
}

fn model_not_registered(key: &str) -> CatalogError {
    CatalogError::ModelNotRegistered {
        key: key.to_owned(),
    }
}

fn put<T: serde::Serialize>(table: &mut toml::map::Map<String, toml::Value>, name: &str, value: T) {
    if let Ok(value) = toml::Value::try_from(value) {
        table.insert(name.into(), value);
    }
}

fn json_to_table(value: &JsonValue) -> Result<toml::map::Map<String, toml::Value>, CatalogError> {
    let object = value.as_object().ok_or(CatalogError::FieldsNotObject)?;
    object
        .iter()
        .filter(|(_, value)| !value.is_null())
        .map(|(name, value)| Ok((name.clone(), json_to_toml(value)?)))
        .collect()
}

fn json_to_toml(value: &JsonValue) -> Result<toml::Value, CatalogError> {
    Ok(match value {
        JsonValue::Null => return Err(CatalogError::NullValue),
        JsonValue::Bool(value) => toml::Value::Boolean(*value),
        JsonValue::Number(value) => value
            .as_i64()
            .map(toml::Value::Integer)
            .or_else(|| value.as_f64().map(toml::Value::Float))
            .ok_or(CatalogError::UnsupportedNumber)?,
        JsonValue::String(value) => toml::Value::String(value.clone()),
        JsonValue::Array(values) => toml::Value::Array(
            values
                .iter()
                .map(json_to_toml)
                .collect::<Result<Vec<_>, _>>()?,
        ),
        JsonValue::Object(values) => toml::Value::Table(
            values
                .iter()
                .map(|(key, value)| Ok((key.clone(), json_to_toml(value)?)))
                .collect::<Result<_, CatalogError>>()?,
        ),
    })
}

fn to_json(value: &toml::Value) -> Result<JsonValue, CatalogError> {
    serde_json::to_value(value).map_err(CatalogError::Json)
}
