//! The stages `parse_config` is made of: the migration of the legacy runtime settings, the
//! runtime a model row runs on, and the preset table.
use super::*;

/// Legacy settings with only the named ones present: `llama`, `vllm`, `ninfer`.
fn legacy(present: &[&str]) -> LegacyBackendSettings {
    let path = |name: &str, value: &str| present.contains(&name).then(|| PathBuf::from(value));
    LegacyBackendSettings {
        llama_cpp_dir: path("llama", "/opt/llama"),
        vllm_bin: path("vllm", "/opt/vllm"),
        ninfer_bin: path("ninfer", "/opt/ninfer"),
    }
}

fn migrated(settings: &LegacyBackendSettings) -> BTreeMap<String, BackendRuntime> {
    let mut backends = BTreeMap::new();
    settings.migrate_into(&mut backends);
    backends
}

#[test]
fn each_legacy_setting_becomes_the_declared_runtime_of_its_backend() {
    let backends = migrated(&legacy(&["llama", "vllm", "ninfer"]));
    let llama = &backends["llama-cpp"];
    assert_eq!(llama.kind, BackendKind::LlamaCpp);
    assert_eq!(
        llama.program,
        PathBuf::from("/opt/llama/build/bin/llama-server")
    );
    assert_eq!(llama.program_origin, BackendProgramOrigin::Declared);
    assert_eq!(backends["vllm"].program, PathBuf::from("/opt/vllm"));
    assert_eq!(
        backends["vllm"].program_origin,
        BackendProgramOrigin::Declared
    );
    assert_eq!(backends["ninfer"].program, PathBuf::from("/opt/ninfer"));
    assert_eq!(backends.len(), 3);
}

#[test]
fn a_legacy_llama_directory_alone_brings_implicit_commands_for_the_other_two() {
    let backends = migrated(&legacy(&["llama"]));
    for (id, program) in [("vllm", "vllm"), ("ninfer", "ninfer-serve")] {
        assert_eq!(backends[id].program, PathBuf::from(program), "{id}");
        assert_eq!(
            backends[id].program_origin,
            BackendProgramOrigin::LegacyImplicitCommand,
            "{id}"
        );
    }
    assert!(!migrated(&legacy(&["vllm"])).contains_key("ninfer"));
    assert!(migrated(&legacy(&[])).is_empty());
}

#[test]
fn a_runtime_the_catalog_declares_wins_over_the_legacy_setting_for_its_id() {
    let mut backends = BTreeMap::new();
    backends.insert(
        "vllm".to_string(),
        BackendRuntime::declared(BackendKind::Vllm, PathBuf::from("/declared/vllm")),
    );
    legacy(&["llama", "vllm"]).migrate_into(&mut backends);
    assert_eq!(backends["vllm"].program, PathBuf::from("/declared/vllm"));
    assert!(backends.contains_key("llama-cpp"));
}

#[test]
fn the_balanced_preset_always_exists_and_keeps_a_declared_one() {
    let none = build_presets(BTreeMap::new());
    assert_eq!(none.keys().collect::<Vec<_>>(), ["balanced"]);
    assert!(none["balanced"].is_empty());
    let declared = BTreeMap::from([(
        "balanced".to_string(),
        RawPreset {
            args: vec!["--x".into()],
        },
    )]);
    assert_eq!(build_presets(declared)["balanced"], ["--x"]);
}

fn raw_model(runtime: Option<&str>, legacy_dir: Option<&str>) -> RawModel {
    let mut model = toml::from_str::<RawModel>(
        r#"
key = "m"
file = "m.gguf"
alias = "m"
purpose = "test"
context = 1000
quant = "q"
kv = "f16"
backend = "llama.cpp"
hint = ""
args = []
"#,
    )
    .unwrap();
    model.backend_runtime = runtime.map(str::to_owned);
    model.llama_cpp_dir = legacy_dir.map(PathBuf::from);
    model
}

#[test]
fn a_model_runs_on_the_runtime_it_names_else_the_backends_default() {
    let mut backends = BTreeMap::new();
    let named = model_runtime_id(
        &raw_model(Some("worker"), None),
        BackendKind::LlamaCpp,
        &mut backends,
    );
    assert_eq!(named.unwrap(), "worker");
    let default = model_runtime_id(&raw_model(None, None), BackendKind::Vllm, &mut backends);
    assert_eq!(default.unwrap(), BackendKind::Vllm.default_runtime_id());
    assert!(backends.is_empty(), "neither registers a runtime");
}

#[test]
fn a_model_with_its_own_llama_directory_registers_a_runtime_of_its_own() {
    let mut backends = BTreeMap::new();
    let id = model_runtime_id(
        &raw_model(None, Some("/opt/model-llama")),
        BackendKind::LlamaCpp,
        &mut backends,
    )
    .unwrap();
    assert_eq!(id, "legacy-model-llama-cpp-m");
    assert_eq!(
        backends[&id].program,
        PathBuf::from("/opt/model-llama/build/bin/llama-server")
    );
}

#[test]
fn a_runtime_and_a_legacy_directory_together_or_a_legacy_directory_off_llama_are_refused() {
    let mut backends = BTreeMap::new();
    let both = model_runtime_id(
        &raw_model(Some("r"), Some("/d")),
        BackendKind::LlamaCpp,
        &mut backends,
    );
    assert!(matches!(
        both,
        Err(ConfigError::RuntimeAndLegacyDirectory { .. })
    ));
    let wrong = model_runtime_id(
        &raw_model(None, Some("/d")),
        BackendKind::Vllm,
        &mut backends,
    );
    assert!(matches!(
        wrong,
        Err(ConfigError::LegacyDirectoryBackend { .. })
    ));
    backends.insert(
        "legacy-model-llama-cpp-m".into(),
        BackendRuntime::declared(BackendKind::LlamaCpp, PathBuf::from("/x")),
    );
    let clash = model_runtime_id(
        &raw_model(None, Some("/d")),
        BackendKind::LlamaCpp,
        &mut backends,
    );
    assert!(matches!(
        clash,
        Err(ConfigError::LegacyDirectoryConflict { .. })
    ));
}

/// A catalog with one fault per stage, each switchable: a settings readiness timeout of zero
/// (raw rows), a pre-start hook with an empty name (settings), a model with an unknown routing
/// status (models), a duplicate hook name (validation) and an unknown default preset
/// (validation, last).
fn faulty_catalog(faults: &[&str]) -> String {
    let has = |fault: &str| faults.contains(&fault);
    let readiness = if has("readiness") {
        "readiness_timeout_ms = 0\n"
    } else {
        ""
    };
    let preset = if has("preset") { "missing" } else { "balanced" };
    let hooks = if has("hook-name") {
        "[[settings.pre_start_hooks]]\nname = \"\"\nurl = \"http://127.0.0.1:9/x\"\n"
    } else if has("hook-duplicate") {
        "[[settings.pre_start_hooks]]\nname = \"a\"\nurl = \"http://127.0.0.1:9/x\"\n\n\
         [[settings.pre_start_hooks]]\nname = \"a\"\nurl = \"http://127.0.0.1:9/y\"\n"
    } else {
        ""
    };
    let status = if has("routing") { "bogus" } else { "manual" };
    format!(
        r#"
[settings]
default_model = "m"
default_preset = "{preset}"
default_port = 8081
model_dir = "/tmp/models"
{readiness}
{hooks}
[backends.llama-cpp]
kind = "llama-cpp"
program = "/opt/llama-server"

[[models]]
key = "m"
file = "m.gguf"
alias = "m"
purpose = "test"
context = 1000
quant = "q"
kv = "f16"
backend = "llama.cpp"
hint = ""
routing_status = "{status}"
args = []
"#
    )
}

#[test]
fn the_stages_report_in_order_raw_settings_models_then_validation() {
    let first = |faults: &[&str]| parse_config(&faulty_catalog(faults)).unwrap_err();
    // The settings' readiness timeout is read before anything is built.
    let error = first(&["readiness", "hook-name", "routing", "preset"]);
    assert!(
        matches!(error, ConfigError::SettingsReadinessTimeout),
        "{error:?}"
    );
    // A hook is built with the settings, before any model row is read.
    let error = first(&["hook-name", "routing", "preset"]);
    assert!(matches!(error, ConfigError::Hook(_)), "{error:?}");
    // A model row is read before the catalog as a whole is validated.
    let error = first(&["routing", "hook-duplicate", "preset"]);
    assert!(
        matches!(error, ConfigError::RoutingStatus { .. }),
        "{error:?}"
    );
    // Validation checks the hooks before the preset names.
    let error = first(&["hook-duplicate", "preset"]);
    assert!(
        matches!(error, ConfigError::DuplicateHookName { .. }),
        "{error:?}"
    );
    let error = first(&["preset"]);
    assert!(
        matches!(error, ConfigError::UnknownPreset { .. }),
        "{error:?}"
    );
    assert!(parse_config(&faulty_catalog(&[])).is_ok());
}
