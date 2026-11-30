use crate::cli::health::{OperatorHealthSnapshot, fallback_model_ready, operator_health_report};
use crate::config;
use crate::testkit::TempDir;
use crate::testkit::backend::{config_with_fake_server, ready_script};
use crate::units::Port;
use std::fs;

#[test]
fn operator_health_report_summarizes_runtime_readiness_and_recent_errors() {
    let report = operator_health_report(&OperatorHealthSnapshot {
        socket_available: true,
        config_reloadable: true,
        fallback_ready: true,
        fallback_model: "inference-brain".to_string(),
        status_json: Some(
            r#"{"state":"running","model":"qwen","preset":"balanced","port":8081,"pid":42,"approval":{"state":"running","model":"approval","port":8091,"pid":77},"fallback_model":"inference-brain","last_event":"fallback_started_after_unexpected_exit","startup":{"state":"ready"}}"#
                .to_string(),
        ),
        gpu_json: Some(
            r#"{"available":true,"memory_used_mib":29664,"memory_free_mib":2446,"model_memory_mib":25530,"approval_memory_mib":1006}"#
                .to_string(),
        ),
        events_json: Some(
            r#"{"events":[{"kind":"model_exited_unexpected","level":"error","message":"unexpected model exit"}]}"#
                .to_string(),
        ),
    });

    assert!(report.contains("daemon: ok"));
    assert!(report.contains("model: running qwen preset=balanced port=8081 pid=42 startup=ready"));
    assert!(report.contains("approval: running approval port=8091 pid=77"));
    assert!(report.contains("gpu: ok used=29664MiB free=2446MiB model=25530MiB approval=1006MiB"));
    assert!(report.contains("fallback: inference-brain ready"));
    assert!(report.contains("config_reload: ok"));
    assert!(report.contains("last_event: fallback_started_after_unexpected_exit"));
    assert!(report.contains("recent_errors: model_exited_unexpected"));
    assert!(report.contains("warnings: none"), "{report}");
}

#[test]
fn operator_health_report_flags_a_missed_deadline_and_a_degraded_worker() {
    let report = operator_health_report(&OperatorHealthSnapshot {
        socket_available: true,
        config_reloadable: true,
        fallback_ready: true,
        fallback_model: "inference-brain".to_string(),
        status_json: Some(
            r#"{"state":"running","model":"qwen","preset":"balanced","port":8081,"pid":42,"startup":{"state":"main_loop","deadline_exceeded":true},"degraded":{"lifecycle_worker_panics":3,"last_panic":"holder panicked"}}"#
                .to_string(),
        ),
        gpu_json: None,
        events_json: None,
    });

    assert!(
        report.contains(
            "warnings: readiness deadline exceeded (still loading); DEGRADED: lifecycle worker panicked 3×"
        ),
        "{report}"
    );
}

#[test]
fn operator_health_report_uses_configured_fallback_when_daemon_is_unavailable() {
    let report = operator_health_report(&OperatorHealthSnapshot {
        socket_available: false,
        config_reloadable: true,
        fallback_ready: true,
        fallback_model: "inference-brain".to_string(),
        status_json: None,
        gpu_json: None,
        events_json: None,
    });

    assert!(report.contains("daemon: unavailable"));
    assert!(report.contains("fallback: inference-brain ready"));
}

#[test]
fn fallback_readiness_requires_an_executable_backend_runtime() {
    let temp = TempDir::new("daemon");
    let mut config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    // The fallback may run on any llama.cpp fork; break them all.
    for backend in config.backends.values_mut() {
        if backend.kind == crate::backend_kind::BackendKind::LlamaCpp {
            backend.program = temp.join("missing/llama-server");
        }
    }

    assert!(!fallback_model_ready(&config));
}

#[test]
fn fallback_readiness_requires_local_ninfer_artifact_even_with_model_ref() {
    let temp = TempDir::new("daemon");
    let mut config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    config.settings.default_port = Port::from(8081);
    let fake_program = config.backends["llama-cpp"].program.clone();
    config.backends.get_mut("ninfer").unwrap().program = fake_program;
    let default_key = config.default_model().unwrap().key.clone();
    let model = config
        .models
        .iter_mut()
        .find(|model| model.key == default_key)
        .unwrap();
    model.backend_kind = crate::backend_kind::BackendKind::NInfer;
    model.backend_runtime = "ninfer".to_string();
    model.model_ref = Some("org/not-a-remote-ninfer-model".to_string());
    let artifact = config.settings.model_dir.join(&model.file);

    assert!(fallback_model_ready(&config));
    fs::remove_file(artifact).unwrap();
    assert!(!fallback_model_ready(&config));
}

#[test]
fn fallback_readiness_accepts_freetoken_directories_and_gguf_files() {
    let temp = TempDir::new("daemon");
    let mut config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    config.settings.default_port = Port::from(8081);
    let fake_program = config.backends["llama-cpp"].program.clone();
    config.backends.insert(
        "freetoken".to_string(),
        config::BackendRuntime::declared(crate::backend_kind::BackendKind::FreeToken, fake_program),
    );
    let default_key = config.default_model().unwrap().key.clone();
    let model = config
        .models
        .iter_mut()
        .find(|model| model.key == default_key)
        .unwrap();
    model.backend_kind = crate::backend_kind::BackendKind::FreeToken;
    model.backend_runtime = "freetoken".to_string();
    let artifact = config.settings.model_dir.join(&model.file);
    fs::remove_file(&artifact).unwrap();
    fs::create_dir(&artifact).unwrap();

    assert!(fallback_model_ready(&config));
    fs::remove_dir(&artifact).unwrap();
    fs::write(&artifact, b"GGUF fixture").unwrap();
    assert!(fallback_model_ready(&config));
    fs::remove_file(&artifact).unwrap();
    assert!(!fallback_model_ready(&config));
}
