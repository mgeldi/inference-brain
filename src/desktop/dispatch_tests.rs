//! What the window may ask the product service for: the doors that are shut, each with its reason,
//! and the ones that stay open.

use super::dispatch::{allow, writes_catalog, writes_user_catalog};
use super::error::DesktopError;
use crate::inference_gateway::TOKEN_CREDENTIAL;
use crate::product::{
    ControlAction, HibernationEdit, InstallPlan, InstallSource, ModelDraft, ProbeCommand,
    ProbeDepth, ProductAction, ProductPlatform, ProfileEditRequest, RuntimeOwnership,
    RuntimeRegistration, TariffApplies, TariffEdit,
};
use serde_json::json;

fn control(command: ControlAction) -> ProductAction {
    ProductAction::Control { command }
}

fn refused(action: &ProductAction) -> (&'static str, &'static str) {
    match allow(action) {
        Err(DesktopError::Refused { action, reason }) => (action, reason),
        other => panic!("{action:?} should be refused, got {other:?}"),
    }
}

#[test]
fn the_second_owner_path_is_refused() {
    let (name, reason) = refused(&control(ControlAction::StartSupervisor));
    assert_eq!(name, "start_supervisor");
    assert!(reason.contains("shell owns the daemon"), "{reason}");
}

#[test]
fn the_attach_belongs_to_the_core() {
    for allow_lifecycle in [true, false] {
        let (name, _) = refused(&control(ControlAction::AttachSupervisor {
            allow_lifecycle,
        }));
        assert_eq!(name, "attach_supervisor");
    }
}

#[test]
fn the_raw_request_proxy_is_refused() {
    let proxy = control(ControlAction::Request {
        method: "POST".into(),
        path: "/shutdown".into(),
        body: json!({}),
    });
    assert_eq!(refused(&proxy).0, "request");
}

fn request(method: &str, path: &str) -> ProductAction {
    control(ControlAction::Request {
        method: method.into(),
        path: path.into(),
        body: json!({}),
    })
}

#[test]
fn the_context_probe_has_three_typed_actions_and_they_are_open() {
    let commands = [
        ProbeCommand::Estimate {
            model: "alpha".into(),
            preset: "balanced".into(),
        },
        ProbeCommand::Start {
            model: "alpha".into(),
            preset: "balanced".into(),
            depth: ProbeDepth::Quick,
        },
        ProbeCommand::Cancel,
    ];
    for command in commands {
        assert!(
            allow(&control(ControlAction::ContextProbe(command))).is_ok(),
            "the probe's typed door is open"
        );
    }
}

#[test]
fn every_raw_request_is_refused_again_the_three_probe_paths_included() {
    // The three paths the window used to be allowed as raw requests, and every near miss of them:
    // none passes now, because the probe has typed actions and the raw proxy has no exception.
    let raw = [
        ("POST", "/context-probe/estimate"),
        ("POST", "/context-probe/start"),
        ("POST", "/context-probe/cancel"),
        ("POST", "/shutdown"),
        ("GET", "/context-probe/estimate"),
        ("post", "/context-probe/start"),
        ("DELETE", "/context-probe/cancel"),
        ("POST", "/context-probe"),
        ("POST", "/context-probe/apply"),
        ("POST", "/context-probe/start/"),
        ("POST", "/context-probe/start?model=x"),
        ("POST", "/context-probe/%73tart"),
        ("POST", "/context-probe/../shutdown"),
        ("POST", "/Context-Probe/start"),
        ("POST", " /context-probe/start"),
        ("POST", "/context-probe/estimate/../../switch"),
    ];
    for (method, path) in raw {
        assert_eq!(
            refused(&request(method, path)).0,
            "request",
            "{method} {path} must stay shut"
        );
    }
}

#[test]
fn a_probe_action_is_the_json_the_window_writes() {
    // `api/contextProbe.ts` writes these three documents; the parity test of the Tauri API pins
    // the same literals on the other side.
    let read = |command: serde_json::Value| -> Result<ProductAction, serde_json::Error> {
        serde_json::from_value(json!({"action": "control", "command": command}))
    };
    let estimate = read(json!({
        "action": "context_probe", "op": "estimate", "model": "alpha", "preset": "balanced"
    }))
    .expect("an estimate");
    let start = read(json!({
        "action": "context_probe", "op": "start", "model": "alpha", "preset": "balanced", "depth": "deep"
    }))
    .expect("a start");
    let cancel = read(json!({"action": "context_probe", "op": "cancel"})).expect("a cancel");
    let probe = |action: ProductAction| match action {
        ProductAction::Control {
            command: ControlAction::ContextProbe(command),
        } => command,
        other => panic!("not a probe action: {other:?}"),
    };
    assert!(matches!(probe(estimate), ProbeCommand::Estimate { .. }));
    assert!(matches!(
        probe(start),
        ProbeCommand::Start {
            depth: ProbeDepth::Deep,
            ..
        }
    ));
    assert_eq!(probe(cancel), ProbeCommand::Cancel);
    // A probe request with no preset is no request: the preset is passed on, never defaulted here.
    assert!(
        read(json!({"action": "context_probe", "op": "estimate", "model": "alpha"})).is_err(),
        "a probe action names its preset"
    );
    // The raw route is not an action of the probe: a route in the body is no field of any of them.
    assert!(
        read(json!({"action": "context_probe", "op": "shutdown"})).is_err(),
        "the three operations are all there is"
    );
}

#[test]
fn the_gateway_token_has_one_door_and_it_is_not_the_credential_store() {
    for name in [
        TOKEN_CREDENTIAL,
        "Gateway-Token",
        " gateway-token ",
        "GATEWAY-TOKEN",
    ] {
        let store = ProductAction::StoreCredential {
            name: name.into(),
            value: "a value the window knows".into(),
        };
        assert_eq!(refused(&store).0, "store_credential", "{name:?}");
        let remove = ProductAction::RemoveCredential { name: name.into() };
        assert_eq!(refused(&remove).0, "remove_credential", "{name:?}");
    }
}

#[test]
fn another_credential_and_the_everyday_actions_stay_open() {
    let open = [
        ProductAction::Refresh,
        ProductAction::StoreCredential {
            name: "huggingface".into(),
            value: "a value".into(),
        },
        ProductAction::RemoveCredential {
            name: "huggingface".into(),
        },
        ProductAction::SaveSettings {
            settings: json!({}),
        },
        ProductAction::SetDefaultModel { key: "m".into() },
        // The model page's images switch.
        ProductAction::SetVision {
            key: "m".into(),
            on: true,
            file: None,
        },
        // EN5: the Engines screen moves every model of one build onto another.
        ProductAction::MoveModels {
            from: "a".into(),
            to: "b".into(),
        },
        // The typed profile edit: the model-detail Apply door.
        ProductAction::ApplyProfileEdits(ProfileEditRequest {
            key: "m".into(),
            edits: Vec::new(),
            catalog_revision: None,
        }),
        ProductAction::RemoveModel {
            key: "m".into(),
            delete_artifact: false,
        },
        ProductAction::SetRole {
            name: "coder".into(),
            model: "m".into(),
            mode: Some("thinking".into()),
        },
        ProductAction::ClearRole {
            name: "coder".into(),
        },
        ProductAction::SetAutostart { enabled: true },
        // The Hugging Face search reads the hub; the download writes one verified weights file
        // into the product's models folder and registers nothing.
        ProductAction::SearchModels {
            query: "gguf".into(),
        },
        ProductAction::DownloadModel {
            repo: "owner/repo".into(),
            file: "model.gguf".into(),
            expected_sha256: "0".repeat(64),
            add: None,
            parts: Vec::new(),
        },
        // The window asks for the diagnostic package; the dialog names the folder.
        ProductAction::ExportDiagnostics {
            destination: "diag.zip".into(),
            include_request_history: false,
            include_logs: false,
        },
        control(ControlAction::Unload),
        control(ControlAction::SetModelLoading { paused: true }),
        control(ControlAction::Restart),
        control(ControlAction::Fallback),
        control(ControlAction::Shutdown),
        // The shell restarts the daemon it owns; the hibernation policy has its own typed door.
        control(ControlAction::RestartDaemon),
        control(ControlAction::SetHibernation(HibernationEdit {
            enabled: Some(true),
            idle_minutes: Some(15),
            ..HibernationEdit::default()
        })),
        // The electricity price has its own typed door too: the daemon's tariff route.
        control(ControlAction::SetTariff(TariffEdit {
            per_kwh: 0.32,
            currency: "EUR".into(),
            applies: TariffApplies::FromNow,
            if_absent: false,
        })),
        control(ControlAction::ClearTariff),
        control(ControlAction::StartModel {
            model: "m".into(),
            preset: "balanced".into(),
            port: None,
            override_preflight: false,
        }),
        // "Start anyway" is the same door with the memory preflight's override lifted.
        control(ControlAction::StartModel {
            model: "m".into(),
            preset: "balanced".into(),
            port: None,
            override_preflight: true,
        }),
        control(ControlAction::Mode {
            mode: "fast".into(),
            preserve_thinking: false,
        }),
        control(ControlAction::ManualMode { params: json!({}) }),
    ];
    for action in &open {
        assert!(
            allow(action).is_ok(),
            "{action:?} is part of the vocabulary"
        );
    }
    // a draft is data the window composes: it is not a door
    let draft = ModelDraft {
        key: "m".into(),
        display_name: "M".into(),
        backend: "llama-cpp".into(),
        runtime_id: "r".into(),
        artifact: "m.gguf".into(),
        model_ref: None,
        context: 4096,
        fields: json!({}),
    };
    assert!(allow(&ProductAction::RegisterModel { draft }).is_ok());
}

fn draft() -> ModelDraft {
    ModelDraft {
        key: "m".into(),
        display_name: "M".into(),
        backend: "llama-cpp".into(),
        runtime_id: "r".into(),
        artifact: "m.gguf".into(),
        model_ref: None,
        context: 4096,
        fields: json!({}),
    }
}

fn registration() -> RuntimeRegistration {
    RuntimeRegistration {
        id: "r".into(),
        backend: "llama-cpp".into(),
        label: "R".into(),
        version: "1".into(),
        program: "r".into(),
        runtime_dir: None,
        ownership: RuntimeOwnership::Adopted,
        source: None,
        integrity: None,
        previous: Vec::new(),
    }
}

fn plan() -> InstallPlan {
    InstallPlan {
        id: "r".into(),
        backend: "vllm".into(),
        label: "R".into(),
        version: "1".into(),
        platform: ProductPlatform::Linux,
        architecture: "x86_64".into(),
        source: InstallSource::PythonEnvironment {
            python: "python3".into(),
            packages: vec!["vllm==1".into()],
            executable: "bin/vllm".into(),
            lock: crate::product::recipes::python_lock::test_reference(),
        },
        validation_args: Vec::new(),
        known_download_bytes: None,
        requirements: Vec::new(),
        build: None,
        variant: None,
    }
}

#[test]
fn the_actions_that_rewrite_the_catalog_are_the_ones_that_end_in_a_catalog_save() {
    let writes = [
        ProductAction::SaveCatalog {
            toml: String::new(),
        },
        ProductAction::SaveSettings {
            settings: json!({}),
        },
        ProductAction::SavePreset {
            name: "balanced".into(),
            args: Vec::new(),
        },
        ProductAction::RegisterModel { draft: draft() },
        ProductAction::EditModel {
            key: "m".into(),
            fields: json!({}),
        },
        ProductAction::ApplyProfileEdits(ProfileEditRequest {
            key: "m".into(),
            edits: Vec::new(),
            catalog_revision: None,
        }),
        ProductAction::SetDefaultModel { key: "m".into() },
        ProductAction::SetVision {
            key: "m".into(),
            on: false,
            file: None,
        },
        ProductAction::MoveModels {
            from: "a".into(),
            to: "b".into(),
        },
        ProductAction::RemoveModel {
            key: "m".into(),
            delete_artifact: false,
        },
        ProductAction::AdoptRuntime {
            registration: registration(),
        },
        ProductAction::InstallRuntime {
            plan: plan(),
            runtime: None,
        },
        ProductAction::RollbackRuntime { id: "r".into() },
        ProductAction::RemoveRuntime {
            id: "r".into(),
            delete_files: false,
        },
    ];
    for action in &writes {
        assert!(writes_catalog(action), "{action:?} rewrites the catalog");
    }
    let reads = [
        ProductAction::Refresh,
        ProductAction::FindInstallPlan {
            backend: "vllm".into(),
            variant: None,
        },
        ProductAction::SampleInference {
            model: "m".into(),
            prompt: "hi".into(),
        },
        ProductAction::Preflight {
            model: None,
            strict: false,
        },
        ProductAction::StoreCredential {
            name: "huggingface".into(),
            value: "a value".into(),
        },
        ProductAction::RemoveCredential {
            name: "huggingface".into(),
        },
        ProductAction::SetAutostart { enabled: true },
        ProductAction::ExportCatalog {
            destination: "out.toml".into(),
        },
        // A search reads the hub, a download writes one weights file into the models folder: the
        // catalog row for that file is a RegisterModel, which is in the list above.
        ProductAction::SearchModels {
            query: "gguf".into(),
        },
        ProductAction::DownloadModel {
            repo: "owner/repo".into(),
            file: "model.gguf".into(),
            expected_sha256: "0".repeat(64),
            add: None,
            parts: Vec::new(),
        },
        // The diagnostic package writes one archive where the person asked for it, and reads
        // everything else: the catalog file is not its to touch.
        ProductAction::ExportDiagnostics {
            destination: "diag.zip".into(),
            include_request_history: true,
            include_logs: true,
        },
        // A role is written to the user catalog, which has its own door (`writes_user_catalog`):
        // it rewrites no catalog file.
        ProductAction::SetRole {
            name: "coder".into(),
            model: "m".into(),
            mode: None,
        },
        ProductAction::ClearRole {
            name: "coder".into(),
        },
        control(ControlAction::Restart),
        control(ControlAction::Shutdown),
    ];
    for action in &reads {
        assert!(
            !writes_catalog(action),
            "{action:?} leaves the catalog alone"
        );
    }
}

#[test]
fn the_two_role_actions_write_the_user_catalog_and_nothing_else_does() {
    let roles = [
        ProductAction::SetRole {
            name: "coder".into(),
            model: "m".into(),
            mode: None,
        },
        ProductAction::ClearRole {
            name: "coder".into(),
        },
    ];
    for action in &roles {
        assert!(writes_user_catalog(action), "{action:?} writes a role");
        assert!(!writes_catalog(action), "{action:?} rewrites no catalog");
    }
    let others = [
        ProductAction::Refresh,
        ProductAction::SaveSettings {
            settings: json!({}),
        },
        ProductAction::RemoveRuntime {
            id: "r".into(),
            delete_files: false,
        },
        ProductAction::ExportCatalog {
            destination: "out.toml".into(),
        },
        ProductAction::SearchModels {
            query: "gguf".into(),
        },
        ProductAction::DownloadModel {
            repo: "owner/repo".into(),
            file: "model.gguf".into(),
            expected_sha256: "0".repeat(64),
            add: None,
            parts: Vec::new(),
        },
        ProductAction::ExportDiagnostics {
            destination: "diag.zip".into(),
            include_request_history: false,
            include_logs: false,
        },
        control(ControlAction::Restart),
    ];
    for action in &others {
        assert!(!writes_user_catalog(action), "{action:?} writes no role");
    }
}
