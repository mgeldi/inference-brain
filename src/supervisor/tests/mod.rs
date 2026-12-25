//! The supervisor's unit tests: the lifecycle, status views, caches and launch checks against
//! fake backends. The submodules hold the groups that grew their own files; this module keeps the
//! fixtures they share.

use super::*;
use crate::config::{BackendRuntime, RecoveryPolicy, parse_config};
use crate::control_error::ControlError;
use crate::model_history::{Counter, HistoryError};
use crate::prompt_cache::CacheState;

/// Stable test catalog fallback, independent of production model selection.
const FALLBACK_MODEL_KEY: &str = "vision-test";
const FALLBACK_MODEL_FILE: &str = "vision/model.gguf";
use super::recovery::{RecoveryAction, RecoveryCause, RecoveryRecord};
use crate::backend_kind::capabilities::TelemetryStrategy;
use crate::performance::{PerformanceObservationStart, PerformanceSessionIdentity};
use crate::platform::host::{GpuError, ProcessHost};
use crate::platform::process::{Signal, Termination};
use crate::process_lifecycle::SystemProcessHost;
use crate::protocol::status::{StartupState, TransitionPhase};
use crate::testkit::backend::{config_with_fake_server, ready_script, write_fake_server};
use crate::testkit::{
    PATIENCE, TempDir, read_request_line_and_body, target_dir, wait_for, wait_for_describing,
    wait_for_file_contains, wait_until,
};
use std::fs;
use std::io::Write;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::mpsc;
use std::time::Instant;

mod archived;
mod artifact_figures;
mod backend_scope;
mod basalt_public_context;
mod cache;
mod cache_events;
mod characterization;
mod crash_bundles;
mod crash_sweep;
mod credential_order;
mod credentials;
mod data_profile_role;
mod decoration_goldens;
mod draft_layers_event;
mod effective_slots;
mod engine_family;
mod escaped_workers;
pub(super) mod fake_host;
mod gpu_in_use;
mod gpu_resume;
mod hibernation;
mod history_error;
mod host_performance;
mod injected_host;
mod kept_secrets;
mod kv_shape_reads;
mod managed;
mod model_rows;
mod models_revision_walk;
mod override_scope;
mod performance_hold;
mod plan_profile;
mod port_lingering;
mod port_probe;
mod pre_start_hook;
mod preflight;
mod preflight_event;
mod prepared_credentials;
mod projector_rows;
mod reader_template;
mod recovery_view;
mod restart_decoration;
mod running_gate;
mod running_vision;
mod shutdown;
mod sidecar_plan;
mod slots;
mod snapshot_refusal;
mod start_refusal;
mod start_refused;
mod total_parameters;
mod vision_rows;
mod writeback;

#[test]
fn models_json_contains_default_and_model_keys() {
    let supervisor = Supervisor::new(test_config(), None);
    let json = supervisor.models_json();

    assert!(json.contains("\"default_model\":\"inference-brain\""));
    assert!(json.contains("\"key\":\"moe-test\""));
    assert!(json.contains("\"display_name\":\"Synthetic MoE model\""));
}

#[test]
fn models_json_marks_missing_local_model_files() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let missing_model = config.model("dense-test").unwrap();
    let missing_path = config.settings.model_dir.join(&missing_model.file);
    fs::remove_file(&missing_path).unwrap();
    let supervisor = Supervisor::new(config, None);

    let json = supervisor.models_json();
    let value = serde_json::from_str::<serde_json::Value>(&json).unwrap();
    let model = value
        .get("models")
        .and_then(serde_json::Value::as_array)
        .unwrap()
        .iter()
        .find(|model| model.get("key").and_then(serde_json::Value::as_str) == Some("dense-test"))
        .unwrap();

    assert_eq!(
        model
            .get("availability")
            .and_then(serde_json::Value::as_str),
        Some("missing")
    );
    assert_eq!(
        model.get("available").and_then(serde_json::Value::as_bool),
        Some(false)
    );
    assert_eq!(model["artifact_available"], false);
    assert_eq!(model["backend_executable"], true);
    assert_eq!(
        model.get("local_path").and_then(serde_json::Value::as_str),
        Some(missing_path.to_str().unwrap())
    );
}

#[test]
fn models_json_reports_what_the_weights_take_on_disk() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let sized = config.model("dense-test").unwrap();
    let sized_path = config.settings.model_dir.join(&sized.file);
    fs::write(&sized_path, vec![0_u8; 4096]).unwrap();
    let missing = config.model("moe-test").unwrap();
    fs::remove_file(config.settings.model_dir.join(&missing.file)).unwrap();
    let supervisor = Supervisor::new(config, None);

    let value = serde_json::from_str::<serde_json::Value>(&supervisor.models_json()).unwrap();
    let find = |key: &str| {
        value["models"]
            .as_array()
            .unwrap()
            .iter()
            .find(|model| model["key"] == key)
            .unwrap()
            .clone()
    };
    assert_eq!(find("dense-test")["artifact_bytes"], 4096);
    // A model that is not on disk has no size to report.
    assert!(find("moe-test")["artifact_bytes"].is_null());
}

#[test]
fn models_json_flags_the_launches_that_offload_weights() {
    let temp = TempDir::new("supervisor");
    let mut config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let launch = |args: &[&str]| args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>();
    let keys = ["dense-test", "quantized-test"];
    for (key, args) in [
        (keys[0], launch(&["-ngl", "99", "-fit", "off"])),
        (keys[1], launch(&["-ngl", "99", "--cpu-moe"])),
    ] {
        let model = config.models.iter_mut().find(|model| model.key == key);
        model.expect("the fixture catalog has the model").args = args;
    }
    let supervisor = Supervisor::new(config, None);

    let value = serde_json::from_str::<serde_json::Value>(&supervisor.models_json()).unwrap();
    let flag = |key: &str| {
        value["models"]
            .as_array()
            .unwrap()
            .iter()
            .find(|model| model["key"] == key)
            .unwrap()["offloads_weights"]
            .clone()
    };
    assert_eq!(flag(keys[0]), false);
    assert_eq!(flag(keys[1]), true);
}

#[test]
fn models_json_sizes_every_local_artifact() {
    // The size of the row's artifact is published for **every** engine whose artifact is
    // local, not only for the two whose weights stand on the card. What the size *means* is the
    // engine's fit rule (`backend_kind::fit_rules`): the directory artifact of vLLM and FreeToken
    // is weighed because their rules place a launch from the bytes on disk, and a remote
    // `model_ref` — no artifact of the row's own — stays `null`. The read is the memo's
    // (`supervisor::kv_shapes`), one per version of the artifact.
    let temp = TempDir::new("supervisor");
    let mut config = test_config_with_fake_vllm(&temp);
    let vllm = config
        .models
        .iter_mut()
        .find(|model| model.key == "qwen3.6-35b-a3b-vllm")
        .unwrap();
    vllm.model_ref = None;
    let vllm_dir = config.settings.model_dir.join(&vllm.file);
    fs::create_dir_all(&vllm_dir).unwrap();
    fs::write(vllm_dir.join("weights.safetensors"), vec![0_u8; 2048]).unwrap();
    let llama = config.model("dense-test").unwrap();
    fs::write(
        config.settings.model_dir.join(&llama.file),
        vec![0_u8; 4096],
    )
    .unwrap();
    let supervisor = Supervisor::new(config, None);

    let value = serde_json::from_str::<serde_json::Value>(&supervisor.models_json()).unwrap();
    let find = |key: &str| {
        value["models"]
            .as_array()
            .unwrap()
            .iter()
            .find(|model| model["key"] == key)
            .unwrap()
            .clone()
    };
    let vllm = find("qwen3.6-35b-a3b-vllm");
    assert_eq!(vllm["artifact_available"], true, "{vllm}");
    assert_eq!(
        vllm["artifact_bytes"], 2048,
        "the local directory artifact is weighed, as the Share rule places its launch from it"
    );
    assert!(
        vllm["vram_estimate_mib"].is_null(),
        "and the row still states no resident estimate: vLLM places its weights by its share"
    );
    assert_eq!(find("dense-test")["artifact_bytes"], 4096);
}

#[test]
fn models_json_exposes_routing_metadata_without_overriding_availability() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let routed_model = config.model("moe-test").unwrap();
    let missing_path = config.settings.model_dir.join(&routed_model.file);
    fs::remove_file(&missing_path).unwrap();
    let supervisor = Supervisor::new(config, None);

    let value = serde_json::from_str::<serde_json::Value>(&supervisor.models_json()).unwrap();
    let model = value
        .get("models")
        .and_then(serde_json::Value::as_array)
        .unwrap()
        .iter()
        .find(|model| model.get("key").and_then(serde_json::Value::as_str) == Some("moe-test"))
        .unwrap();

    assert_eq!(model["traits"], serde_json::json!(["high-throughput"]));
    assert_eq!(
        model["capabilities"],
        serde_json::json!(["scouting", "coding"])
    );
    assert_eq!(model["routing_status"], "qualified");
    assert_eq!(model["preferred_roles"], serde_json::json!(["scout"]));
    assert_eq!(model["task_horizons"], serde_json::json!(["short"]));
    assert_eq!(model["architecture"], "moe");
    assert_eq!(model["active_parameters_b"], 3);
    assert_eq!(model["speed_tier"], "fast");
    assert_eq!(model["availability"], "missing");
    assert_eq!(model["available"], false);
    assert_eq!(
        model["local_path"],
        missing_path.to_string_lossy().to_string()
    );
}

#[test]
fn models_json_marks_remote_vllm_model_refs_available() {
    let temp = TempDir::new("supervisor");
    let config = test_config_with_fake_vllm(&temp);
    let supervisor = Supervisor::new(config, None);

    let json = supervisor.models_json();
    let value = serde_json::from_str::<serde_json::Value>(&json).unwrap();
    let model = value
        .get("models")
        .and_then(serde_json::Value::as_array)
        .unwrap()
        .iter()
        .find(|model| {
            model.get("key").and_then(serde_json::Value::as_str) == Some("qwen3.6-35b-a3b-vllm")
        })
        .unwrap();

    assert_eq!(
        model
            .get("availability")
            .and_then(serde_json::Value::as_str),
        Some("remote")
    );
    assert_eq!(
        model.get("available").and_then(serde_json::Value::as_bool),
        Some(true)
    );
    assert!(
        model
            .get("local_path")
            .is_some_and(serde_json::Value::is_null)
    );
    assert!(
        model["artifact_bytes"].is_null(),
        "a reference the backend fetches has no artifact of the row's own: no size, and no          weight figure for the Share rule to place (T-09G3)"
    );
}

#[test]
fn models_json_requires_local_artifact_for_vllm_without_model_ref() {
    let temp = TempDir::new("supervisor");
    let mut config = test_config_with_fake_vllm(&temp);
    let model = config
        .models
        .iter_mut()
        .find(|model| model.key == "qwen3.6-35b-a3b-vllm")
        .unwrap();
    model.model_ref = None;
    let expected_path = config.settings.model_dir.join(&model.file);
    let supervisor = Supervisor::new(config, None);

    let value = serde_json::from_str::<serde_json::Value>(&supervisor.models_json()).unwrap();
    let model = value["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|model| model["key"] == "qwen3.6-35b-a3b-vllm")
        .unwrap();

    assert_eq!(model["availability"], "missing");
    assert_eq!(model["artifact_available"], false);
    assert_eq!(
        model["local_path"],
        expected_path.to_string_lossy().to_string()
    );
    assert_eq!(model["backend_executable"], true);
}

#[test]
fn models_json_requires_ninfer_artifact_even_with_model_ref() {
    let temp = TempDir::new("supervisor");
    let mut config = test_config_with_fake_ninfer(&temp);
    let model = config
        .models
        .iter_mut()
        .find(|model| model.key == "ninfer-test")
        .unwrap();
    model.model_ref = Some("org/not-a-remote-ninfer-model".to_string());
    let expected_path = config.settings.model_dir.join(&model.file);
    fs::remove_file(&expected_path).unwrap();
    let supervisor = Supervisor::new(config, None);

    let value = serde_json::from_str::<serde_json::Value>(&supervisor.models_json()).unwrap();
    let model = value["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|model| model["key"] == "ninfer-test")
        .unwrap();

    assert_eq!(model["availability"], "missing");
    assert_eq!(model["artifact_available"], false);
    assert_eq!(model["backend_executable"], true);
    assert_eq!(
        model["local_path"],
        expected_path.to_string_lossy().to_string()
    );
}

#[test]
fn models_json_accepts_a_directory_or_gguf_for_freetoken() {
    let temp = TempDir::new("supervisor");
    let mut config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let program = config.backends["llama-cpp"].program.clone();
    config.backends.insert(
        "freetoken".to_string(),
        BackendRuntime::declared(BackendKind::FreeToken, program),
    );
    let model = config
        .models
        .iter_mut()
        .find(|model| model.key == "dense-test")
        .unwrap();
    model.backend_kind = BackendKind::FreeToken;
    model.backend_runtime = "freetoken".to_string();
    let artifact = config.settings.model_dir.join(&model.file);
    fs::remove_file(&artifact).unwrap();
    fs::create_dir(&artifact).unwrap();

    let directory_value = serde_json::from_str::<serde_json::Value>(
        &Supervisor::new(config.clone(), None).models_json(),
    )
    .unwrap();
    let directory_model = directory_value["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["key"] == "dense-test")
        .unwrap();
    assert_eq!(directory_model["availability"], "available");
    assert_eq!(directory_model["artifact_available"], true);

    fs::remove_dir(&artifact).unwrap();
    fs::write(&artifact, b"GGUF").unwrap();
    let file_value =
        serde_json::from_str::<serde_json::Value>(&Supervisor::new(config, None).models_json())
            .unwrap();
    let file_model = file_value["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["key"] == "dense-test")
        .unwrap();
    assert_eq!(file_model["availability"], "available");
    assert_eq!(file_model["artifact_available"], true);
}

#[test]
fn models_json_marks_present_artifact_with_missing_runtime_as_backend_missing() {
    let temp = TempDir::new("supervisor");
    let mut config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let missing_program = temp.join("missing/llama-server");
    config.backends.get_mut("llama-cpp").unwrap().program = missing_program.clone();
    let supervisor = Supervisor::new(config, None);

    let value = serde_json::from_str::<serde_json::Value>(&supervisor.models_json()).unwrap();
    let model = value["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|model| model["key"] == "dense-test")
        .unwrap();

    assert_eq!(model["availability"], "backend-missing");
    assert_eq!(model["available"], false);
    assert_eq!(model["artifact_available"], true);
    assert_eq!(model["backend_executable"], false);
    assert_eq!(
        model["backend_program"],
        missing_program.to_string_lossy().to_string()
    );
}

#[test]
fn models_json_requires_runtime_for_remote_vllm_refs() {
    let temp = TempDir::new("supervisor");
    let mut config = test_config_with_fake_vllm(&temp);
    let missing_program = temp.join("missing/vllm");
    config.backends.get_mut("vllm").unwrap().program = missing_program.clone();
    let supervisor = Supervisor::new(config, None);

    let value = serde_json::from_str::<serde_json::Value>(&supervisor.models_json()).unwrap();
    let model = value["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|model| model["key"] == "qwen3.6-35b-a3b-vllm")
        .unwrap();

    assert_eq!(model["availability"], "backend-missing");
    assert_eq!(model["available"], false);
    assert_eq!(model["artifact_available"], true);
    assert_eq!(model["backend_executable"], false);
    assert_eq!(
        model["backend_program"],
        missing_program.to_string_lossy().to_string()
    );
}

#[test]
fn status_json_escapes_string_values() {
    let mut supervisor = Supervisor::new(test_config(), None);

    let json = supervisor.status_json();

    assert!(json.contains("\"fallback_model\":\"inference-brain\""));
    assert!(json.contains("\"last_event\":\"initialized\""));
}

#[test]
fn runtime_json_reports_effective_launch_args_and_slots_params() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor = Supervisor::new(config, None);
    let port = unused_loopback_port();

    supervisor
        .switch(
            LaunchRequest {
                model: "moe-test".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(port)),
                extra_args: vec!["--temp".to_string(), "0.55".to_string()],
            },
            EventKind::Switched,
        )
        .unwrap();
    let runtime = supervisor.runtime_json(
            r#"[{"id":0,"n_ctx":200192,"params":{"temperature":0.55,"top_p":0.92},"next_token":[{"n_decoded":7}]}]"#,
            None,
        );
    let value = serde_json::from_str::<serde_json::Value>(&runtime).unwrap();

    assert_eq!(value["primary"]["model"], "moe-test");
    assert_eq!(value["primary"]["port"], port);
    assert_eq!(value["primary"]["launch_params"]["temperature"], "0.55");
    assert_eq!(value["primary"]["launch_params"]["reasoning"], "on");
    assert_eq!(value["slots"][0]["params"]["temperature"], 0.55);
}

#[test]
fn runtime_observation_rejects_a_restarted_same_model_and_port() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    supervisor.start_fallback().unwrap();
    let first = supervisor.begin_runtime_observation().unwrap();

    supervisor.restart().unwrap();
    let second = supervisor.begin_runtime_observation().unwrap();

    assert_eq!(first.identity.model, second.identity.model);
    assert_eq!(first.port, second.port);
    assert_eq!(first.backend, second.backend);
    assert_ne!(
        first.identity.lifecycle_generation,
        second.identity.lifecycle_generation
    );
    let runtime =
        supervisor.complete_runtime_observation(&first, r#"[{"id":0,"is_processing":true}]"#, None);
    let value = serde_json::from_str::<serde_json::Value>(&runtime).unwrap();
    assert_eq!(value["slots"], serde_json::json!([]));
    assert_eq!(value["slots_error"], "primary changed while polling slots");
    supervisor.shutdown();
}

#[test]
fn set_mode_restarts_current_qwen_model_with_mode_args() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor = Supervisor::new(config, None);

    supervisor.start_fallback().unwrap();
    wait_for_file_contains(&temp.join("fake.log"), "--port 0");

    supervisor
        .set_mode(crate::testkit::mode_launch_from_body(r#"{"mode":"coding"}"#).unwrap())
        .unwrap();
    wait_for_file_contains(&temp.join("fake.log"), "--presence-penalty 0.0");

    let runtime = supervisor.runtime_json("[]", None);
    let value = serde_json::from_str::<serde_json::Value>(&runtime).unwrap();

    assert_eq!(value["primary"]["model"], FALLBACK_MODEL_KEY);
    assert_eq!(value["primary"]["preset"], "balanced");
    assert_eq!(value["primary"]["mode"], "coding");
    assert_eq!(value["primary"]["port"], 0);
    assert_eq!(value["primary"]["launch_params"]["temperature"], "0.6");
    assert_eq!(value["primary"]["launch_params"]["presence_penalty"], "0.0");
    assert_eq!(value["primary"]["launch_params"]["reasoning"], "on");
}

#[test]
fn qwen38_mode_keeps_effort_and_history_policy_independent_across_restarts() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mmproj = config
        .model("cached-vision-test")
        .and_then(|model| model.mmproj_path(&config.settings.model_dir))
        .expect("Qwen3.8 projector path");
    fs::create_dir_all(mmproj.parent().unwrap()).unwrap();
    fs::write(mmproj, "").unwrap();
    let mut supervisor = Supervisor::new(config, None);
    let port = unused_loopback_port();

    supervisor
        .switch(
            LaunchRequest {
                model: "cached-vision-test".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(port)),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap();
    wait_for_file_contains(&temp.join("fake.log"), &format!("--port {port}"));

    supervisor
        .set_mode(
            crate::testkit::mode_launch_from_body(r#"{"mode":"deep","preserve_thinking":false}"#)
                .unwrap(),
        )
        .unwrap();
    let deep =
        serde_json::from_str::<serde_json::Value>(&supervisor.runtime_json("[]", None)).unwrap();
    assert_eq!(deep["primary"]["mode"], "deep");
    assert_eq!(deep["primary"]["launch_params"]["reasoning"], "on");
    assert_eq!(deep["primary"]["launch_params"]["temperature"], "1.0");
    assert_eq!(
        deep["primary"]["launch_params"]["chat_template_kwargs"],
        r#"{"preserve_thinking":false,"reasoning_effort":"xhigh"}"#
    );

    supervisor
        .set_mode(crate::testkit::mode_launch_from_body(r#"{"mode":"coding"}"#).unwrap())
        .unwrap();
    let coding =
        serde_json::from_str::<serde_json::Value>(&supervisor.runtime_json("[]", None)).unwrap();
    let args = coding["primary"]["args"].as_array().unwrap();

    assert_eq!(coding["primary"]["mode"], "coding");
    assert_eq!(coding["primary"]["launch_params"]["temperature"], "0.6");
    assert_eq!(
        coding["primary"]["launch_params"]["chat_template_kwargs"],
        r#"{"preserve_thinking":false,"reasoning_effort":"low"}"#
    );
    assert!(args.iter().any(|arg| arg == "--no-reasoning-preserve"));
    assert!(!args.iter().any(|arg| arg == "--reasoning-preserve"));
    assert!(
        args.windows(2)
            .any(|pair| pair[0] == "--spec-type" && pair[1] == "none")
    );
    assert!(!args.iter().any(|arg| arg == "draft-mtp,ngram-mod"));
}

#[test]
fn set_mode_uses_custom_qwen40b_thinking_defaults() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor = Supervisor::new(config, None);
    let port = unused_loopback_port();

    supervisor
        .switch(
            LaunchRequest {
                model: "dense-reasoning-test".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(port)),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap();
    wait_for_file_contains(&temp.join("fake.log"), "--temp 0.7");

    supervisor
        .set_mode(crate::testkit::mode_launch_from_body(r#"{"mode":"thinking"}"#).unwrap())
        .unwrap();
    wait_for_file_contains(&temp.join("fake.log"), "--temp 1.0");

    let runtime = supervisor.runtime_json("[]", None);
    let value = serde_json::from_str::<serde_json::Value>(&runtime).unwrap();

    assert_eq!(value["primary"]["model"], "dense-reasoning-test");
    assert_eq!(value["primary"]["mode"], "thinking");
    assert_eq!(value["primary"]["launch_params"]["temperature"], "1.0");
    assert_eq!(value["primary"]["launch_params"]["presence_penalty"], "0.0");
    assert_eq!(
        value["primary"]["launch_params"]["chat_template_kwargs"],
        "{\"preserve_thinking\":false}"
    );
}

#[test]
fn set_mode_rejects_unsupported_model_without_stopping_current_process() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor = Supervisor::new(config, None);
    let port = unused_loopback_port();

    supervisor
        .switch(
            LaunchRequest {
                model: "other-architecture-test".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(port)),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap();
    wait_for_file_contains(&temp.join("fake.log"), &format!("--port {port}"));
    let before_pid = supervisor.current_pids().0;

    let error = supervisor
        .set_mode(crate::testkit::mode_launch_from_body(r#"{"mode":"coding"}"#).unwrap())
        .unwrap_err();

    assert!(
        error
            .to_string()
            .contains("runtime modes need a llama.cpp row with a `runtime_mode_profile`")
    );
    assert_eq!(supervisor.current_pids().0, before_pid);
    let status = supervisor.status_json();
    assert!(status.contains(r#""state":"running""#));
    assert!(status.contains(r#""model":"other-architecture-test""#));
}

#[test]
fn missing_freetoken_gguf_is_rejected_before_stopping_current_process() {
    let temp = TempDir::new("supervisor");
    let mut config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let program = config.backends["llama-cpp"].program.clone();
    config.backends.insert(
        "freetoken".to_string(),
        BackendRuntime::declared(BackendKind::FreeToken, program),
    );
    let target = config
        .models
        .iter_mut()
        .find(|model| model.key == "dense-test")
        .unwrap();
    target.backend_kind = BackendKind::FreeToken;
    target.backend_runtime = "freetoken".to_string();
    target.args.clear();
    target.served_model_id = Some("inference-brain".to_string());
    let target_key = target.key.clone();
    let artifact = config.settings.model_dir.join(&target.file);
    fs::remove_file(&artifact).unwrap();
    let mut supervisor = Supervisor::new(config, None);
    supervisor.start_fallback().unwrap();
    let before_pid = supervisor.current_pids().0;
    let before_model = supervisor.primary.model.clone();

    let error = supervisor
        .start_requested(
            LaunchRequest {
                model: target_key,
                preset: "balanced".to_string(),
                port: Some(Port::from(unused_loopback_port())),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap_err();

    assert!(
        error.to_string().contains("requires a model file"),
        "{error}"
    );
    assert_eq!(supervisor.current_pids().0, before_pid);
    assert_eq!(supervisor.primary.model, before_model);
    assert!(supervisor.primary.child.is_some());
    supervisor.shutdown();
}

#[test]
fn incomplete_or_malformed_strata_launch_is_rejected_before_stopping_current_process() {
    let temp = TempDir::new("supervisor");
    let mut config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let target = "dense-test";
    let runtime_root = temp.join("strata-runtime");
    crate::backends::strata::install_test_runtime(&mut config, target, &runtime_root);
    let shard = config
        .settings
        .model_dir
        .join("strata-fixture/model-00002-of-00002.gguf");
    let mut supervisor = Supervisor::new(config, None);
    supervisor.start_fallback().unwrap();
    let before_pid = supervisor.current_pids().0;
    let before_model = supervisor.primary.model.clone();
    let request = LaunchRequest {
        model: target.into(),
        preset: "balanced".into(),
        port: Some(Port::from(unused_loopback_port())),
        extra_args: Vec::new(),
    };
    // An incomplete `mtp` folder is not here: it leaves the draft layer off the line and never
    // refuses the start (`backends::strata_mtp`).
    for path in [
        shard,
        runtime_root.join("pack/dense.bin"),
        runtime_root.join("engine/strata-vision"),
    ] {
        let hidden = path.with_extension("hidden");
        crate::platform::fs::replace(&path, &hidden).unwrap();
        let error = supervisor
            .start_requested(request.clone(), EventKind::Switched)
            .unwrap_err();
        assert!(
            error.to_string().contains("missing")
                || error.to_string().contains("requires a model file"),
            "{error}"
        );
        assert_eq!(supervisor.current_pids().0, before_pid);
        assert_eq!(supervisor.primary.model, before_model);
        assert!(supervisor.primary.child.is_some());
        crate::platform::fs::replace(&hidden, &path).unwrap();
    }
    let mut malformed = request;
    malformed.extra_args = vec!["--max-context".into(), "32".into()];
    assert!(
        supervisor
            .start_requested(malformed, EventKind::Switched)
            .unwrap_err()
            .to_string()
            .contains("reserved Strata")
    );
    assert_eq!(supervisor.current_pids().0, before_pid);
    assert_eq!(supervisor.primary.model, before_model);
    supervisor.shutdown();
}

#[cfg(unix)]
#[test]
fn freetoken_group_termination_kills_parent_and_term_ignoring_worker() {
    let mut process = Command::new("/bin/sh");
    process
        .arg("-c")
        .arg("trap '' TERM; (trap '' TERM; exec sleep 60) & echo $!; while :; do sleep 1; done")
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    configure_process_group(&mut process, BackendKind::FreeToken);
    let mut parent = process.spawn().unwrap();
    let parent_pid = parent.id();
    let mut worker_pid_line = String::new();
    BufReader::new(parent.stdout.take().unwrap())
        .read_line(&mut worker_pid_line)
        .unwrap();
    let worker_pid = worker_pid_line.trim().parse::<u32>().unwrap();
    assert!(Path::new(&format!("/proc/{parent_pid}")).exists());
    assert!(Path::new(&format!("/proc/{worker_pid}")).exists());

    assert!(matches!(
        SystemProcessHost.terminate(
            parent,
            Teardown {
                scope: Scope::Group,
                output: Output::Silent
            }
        ),
        Termination::Exited(_)
    ));

    wait_until("the FreeToken worker to exit", PATIENCE, || {
        !Path::new(&format!("/proc/{worker_pid}")).exists()
    });
    assert!(!Path::new(&format!("/proc/{parent_pid}")).exists());
    assert!(
        !Path::new(&format!("/proc/{worker_pid}")).exists(),
        "worker {worker_pid} survived its FreeToken process group"
    );
}

#[cfg(unix)]
#[test]
fn unexpected_freetoken_parent_exit_kills_the_remaining_worker_group() {
    let (child, group_id, worker_pid) = exiting_parent_with_term_ignoring_worker();
    let mut supervisor = Supervisor::new(test_config(), None);
    supervisor.primary.child = Some(child);
    supervisor.primary.backend = Some(BackendKind::FreeToken);
    supervisor.primary.model = Some("freetoken-crash-test".to_string());
    supervisor.primary.started_at = Some(Instant::now());

    wait_until("the exited FreeToken parent to be reaped", PATIENCE, || {
        supervisor.reap_exited_model("test").exited
    });

    assert!(supervisor.primary.child.is_none());
    assert_group_worker_stopped(group_id, worker_pid);
}

#[cfg(unix)]
#[test]
fn unexpected_freetoken_approval_exit_kills_the_remaining_worker_group() {
    let (child, group_id, worker_pid) = exiting_parent_with_term_ignoring_worker();
    let mut supervisor = Supervisor::new(test_config(), None);
    supervisor.approval.child = Some(child);
    supervisor.approval.backend = Some(BackendKind::FreeToken);
    supervisor.approval.model = Some("freetoken-approval-crash-test".to_string());
    supervisor.approval.started_at = Some(Instant::now());

    wait_until(
        "the exited FreeToken approval sidecar to be reaped",
        PATIENCE,
        || supervisor.reap_exited_approval("test"),
    );

    assert!(supervisor.approval.child.is_none());
    assert_group_worker_stopped(group_id, worker_pid);
}

#[cfg(unix)]
fn exiting_parent_with_term_ignoring_worker() -> (Child, u32, u32) {
    let mut process = Command::new("/bin/sh");
    process
        .arg("-c")
        .arg("(trap '' TERM HUP; exec sleep 60) & echo $!; exit 42")
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    configure_process_group(&mut process, BackendKind::FreeToken);
    let mut parent = process.spawn().unwrap();
    let group_id = parent.id();
    let mut worker_pid_line = String::new();
    BufReader::new(parent.stdout.take().unwrap())
        .read_line(&mut worker_pid_line)
        .unwrap();
    let worker_pid = worker_pid_line.trim().parse::<u32>().unwrap();
    assert!(Path::new(&format!("/proc/{worker_pid}")).exists());
    (parent, group_id, worker_pid)
}

#[cfg(unix)]
fn assert_group_worker_stopped(group_id: u32, worker_pid: u32) {
    // The kill cleans up the group only when the wait fails.
    let stopped = std::panic::catch_unwind(|| {
        wait_until("the FreeToken worker to exit", PATIENCE, || {
            !Path::new(&format!("/proc/{worker_pid}")).exists()
        })
    });
    if stopped.is_err() {
        let _ = signal_pid(Pid::from(group_id), Scope::Group, Signal::Kill);
        panic!("worker {worker_pid} survived its exited FreeToken parent");
    }
}

#[test]
fn startup_progress_records_readiness_timing_markers() {
    let mut progress = StartupProgress::new();

    assert!(
        progress
            .observe_line_at(
                "main: starting the main loop...",
                std::time::Duration::from_millis(1250),
            )
            .unwrap()
            .contains("main_loop")
    );
    assert!(
        progress
            .observe_line_at(
                "srv  update_slots: all slots are idle",
                std::time::Duration::from_millis(2450),
            )
            .unwrap()
            .contains("ready")
    );

    let snapshot = progress.snapshot();

    assert_eq!(snapshot.state, StartupState::Ready);
    assert_eq!(snapshot.main_loop_ms, Some(1250));
    assert_eq!(snapshot.slots_idle_ms, Some(2450));
    assert_eq!(snapshot.ready_ms, Some(2450));
}

#[test]
fn startup_progress_records_modern_llama_server_readiness_marker() {
    let mut progress = StartupProgress::new();

    let event = progress.observe_line_at(
        "0.03.671 I srv  llama_server: listening on http://127.0.0.1:8081",
        std::time::Duration::from_millis(3671),
    );

    assert_eq!(
        event,
        Some("startup_marker=ready elapsed_ms=3671".to_string())
    );
    let snapshot = progress.snapshot();
    assert_eq!(snapshot.state, StartupState::Ready);
    assert_eq!(snapshot.ready_ms, Some(3671));
    assert_eq!(
        snapshot.last_marker.as_deref(),
        Some("srv  llama_server: listening on")
    );
}

#[test]
fn status_json_reports_startup_timing() {
    let mut supervisor = Supervisor::new(test_config(), None);
    let progress = std::sync::Arc::new(std::sync::Mutex::new(StartupProgress::new()));
    {
        let mut progress = progress.lock_recover();
        progress.observe_line_at(
            "main: starting the main loop...",
            std::time::Duration::from_millis(100),
        );
        progress.observe_line_at(
            "srv  update_slots: all slots are idle",
            std::time::Duration::from_millis(250),
        );
    }
    supervisor.primary.startup = Some(progress);

    let json = supervisor.status_json();

    assert!(json.contains("\"startup\":{\"state\":\"ready\""));
    assert!(json.contains("\"main_loop_ms\":100"));
    assert!(json.contains("\"slots_idle_ms\":250"));
    assert!(json.contains("\"ready_ms\":250"));
}

#[test]
fn supervisor_logs_json_exposes_captured_child_lines() {
    let config = test_config();
    let supervisor = Supervisor::new(config, None);

    supervisor.record_model_stderr_line_for_test("server line");

    let json = supervisor.logs_json();
    assert!(json.contains("\"role\":\"model\""));
    assert!(json.contains("\"stream\":\"stderr\""));
    assert!(json.contains("\"text\":\"server line\""));
}

#[test]
fn vllm_startup_progress_records_health_readiness() {
    let mut progress = StartupProgress::new();

    let event = progress.observe_backend_ready_at(
        crate::backend_kind::BackendKind::Vllm,
        std::time::Duration::from_millis(375),
    );

    assert_eq!(
        event,
        Some("startup_marker=ready elapsed_ms=375".to_string())
    );
    let snapshot = progress.snapshot();
    assert_eq!(snapshot.state, StartupState::Ready);
    assert_eq!(snapshot.ready_ms, Some(375));
    assert_eq!(snapshot.last_marker.as_deref(), Some("vllm /health ready"));
}

#[test]
fn ninfer_startup_progress_records_health_readiness() {
    let mut progress = StartupProgress::new();

    let event = progress.observe_backend_ready_at(BackendKind::NInfer, Duration::from_millis(420));

    assert_eq!(
        event.as_deref(),
        Some("startup_marker=ready elapsed_ms=420")
    );
    assert_eq!(
        progress.snapshot().last_marker.as_deref(),
        Some("ninfer /health ready")
    );
}

#[test]
fn freetoken_health_requires_exact_serving_json() {
    let readiness = BackendKind::FreeToken.spec().readiness.http().unwrap();
    for response in [
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n{\"status\":\"loading\",\"maintenance\":\"serving\"}",
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n{\"status\":\"ok\"}",
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n{\"status\":\"ok\",\"maintenance\":\"loading\"}",
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n{not-json}",
        "HTTP/1.1 503 Service Unavailable\r\nContent-Type: application/json\r\n\r\n{\"status\":\"ok\",\"maintenance\":\"serving\"}",
        "HTTP/1.1 2000 Weird\r\nContent-Type: application/json\r\n\r\n{\"status\":\"ok\",\"maintenance\":\"serving\"}",
    ] {
        assert!(
            validate_http_readiness_response(readiness, response).is_err(),
            "unexpected ready response: {response}"
        );
    }

    validate_http_readiness_response(
            readiness,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n{\"status\":\"ok\",\"maintenance\":\"serving\"}",
        )
        .unwrap();
}

#[test]
fn freetoken_ignores_llama_log_readiness_until_health_passes() {
    let mut progress = StartupProgress::new_for_backend(BackendKind::FreeToken);

    assert_eq!(
        progress.observe_line_at(
            "srv  update_slots: all slots are idle",
            Duration::from_millis(100),
        ),
        None
    );
    assert_eq!(
        progress.observe_line_at(
            "srv  llama_server: listening on http://127.0.0.1:18081",
            Duration::from_millis(200),
        ),
        None
    );
    assert_eq!(progress.snapshot().state, StartupState::Starting);

    progress.observe_backend_ready_at(BackendKind::FreeToken, Duration::from_secs(31));
    assert_eq!(progress.snapshot().state, StartupState::Ready);
    assert_eq!(progress.snapshot().ready_ms, Some(31_000));
}

#[test]
fn long_freetoken_readiness_watcher_cancels_without_waiting_for_timeout() {
    let readiness = BackendKind::FreeToken.spec().readiness.http().unwrap();
    assert!(readiness.timeout > Duration::from_secs(30));
    let progress = Arc::new(Mutex::new(StartupProgress::new_for_backend(
        BackendKind::FreeToken,
    )));
    let watcher = spawn_http_readiness_watcher(
        HttpTarget {
            port: Port::from(0),
            readiness,
        },
        LaunchReporter {
            model: "freetoken-test".to_string(),
            progress,
            events: Arc::new(Mutex::new(EventLog::new(4))),
            terminal_output: false,
        },
        None,
    );
    let started = Instant::now();
    watcher.cancel();
    watcher.join();
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[test]
fn freetoken_poll_engine_can_become_ready_after_the_old_thirty_second_limit() {
    let readiness = BackendKind::FreeToken.spec().readiness.http().unwrap();
    let elapsed = std::cell::Cell::new(Duration::ZERO);
    let attempts = std::cell::Cell::new(0_u32);
    let cancelled = AtomicBool::new(false);

    let ready = run_http_readiness_poll(
        readiness,
        &cancelled,
        || {
            attempts.set(attempts.get() + 1);
            attempts.get() == 126
        },
        |interval| {
            elapsed.set(elapsed.get() + interval);
            false
        },
        || elapsed.get(),
    );

    assert!(ready);
    assert_eq!(attempts.get(), 126);
    assert!(elapsed.get() > Duration::from_secs(30));
    assert!(elapsed.get() < readiness.timeout);
}

#[test]
fn supervisor_marks_vllm_ready_from_health_endpoint() {
    let temp = TempDir::new("supervisor");
    let config = test_config_with_fake_vllm(&temp);
    let port = unused_loopback_port();
    let mut supervisor = Supervisor::new(config, None);

    supervisor
        .switch(
            LaunchRequest {
                model: "qwen3.6-35b-a3b-vllm".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(port)),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap();
    let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
    let health = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = String::new();
        BufReader::new(stream.try_clone().unwrap())
            .read_line(&mut request)
            .unwrap();
        assert_eq!(request.trim_end(), "GET /health HTTP/1.1");
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nOK").unwrap();
    });

    let status = wait_for_status(&mut supervisor, "\"startup\":{\"state\":\"ready\"");
    assert!(status.contains("\"backend\":\"vllm-nightly-gptq-4bit-k8v4\""));
    health.join().unwrap();
}

#[test]
fn supervisor_marks_ninfer_ready_from_health_endpoint() {
    let temp = TempDir::new("supervisor");
    let config = test_config_with_fake_ninfer(&temp);
    let port = unused_loopback_port();
    let mut supervisor = Supervisor::new(config, None);

    supervisor
        .switch(
            LaunchRequest {
                model: "ninfer-test".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(port)),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap();
    let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
    let health = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = String::new();
        BufReader::new(stream.try_clone().unwrap())
            .read_line(&mut request)
            .unwrap();
        assert_eq!(request.trim_end(), "GET /health HTTP/1.1");
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nOK").unwrap();
    });

    let status = wait_for_status(&mut supervisor, "\"startup\":{\"state\":\"ready\"");
    assert!(status.contains("\"backend\":\"NInfer test\""));
    health.join().unwrap();
}

#[test]
fn primary_telemetry_ninfer_uses_automatic_empty_request_log() {
    let temp = TempDir::new("supervisor");
    let log_dir = temp.join("state");
    let telemetry_dir = log_dir.join("telemetry");
    let request_log = telemetry_dir.join("ninfer-current.jsonl");
    fs::create_dir_all(&telemetry_dir).unwrap();
    fs::write(&request_log, "stale session\n").unwrap();
    let config = test_config_with_fake_ninfer(&temp);
    let port = unused_loopback_port();
    let mut supervisor =
        Supervisor::with_terminal_output_and_log_dir(config, None, false, Some(log_dir));

    supervisor
        .switch(
            LaunchRequest {
                model: "ninfer-test".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(port)),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap();

    assert!(telemetry_dir.is_dir());
    assert_eq!(fs::read(&request_log).unwrap(), b"");
    let launch = supervisor.primary.launch.as_ref().unwrap();
    assert_eq!(
        count_launch_option(&launch.args, "--request-log-jsonl"),
        1,
        "{}",
        supervisor.events_json()
    );
    assert!(
        launch
            .args
            .windows(2)
            .any(|pair| pair[0] == "--request-log-jsonl" && Path::new(&pair[1]) == request_log)
    );
    let session = supervisor.performance.session().unwrap();
    assert_eq!(session.source(), "ninfer-request-log");
    assert_eq!(session.ninfer_log_path(), Some(request_log.as_path()));
    assert_eq!(
        session.identity().pid,
        Pid::from(supervisor.primary.child.as_ref().unwrap().id())
    );
}

fn ninfer_launch_args(extra_args: Vec<String>, with_log_dir: bool) -> Vec<String> {
    let temp = TempDir::new("supervisor");
    let config = test_config_with_fake_ninfer(&temp);
    let log_dir = with_log_dir.then(|| temp.join("state"));
    let mut supervisor = Supervisor::with_terminal_output_and_log_dir(config, None, false, log_dir);
    supervisor
        .switch(
            LaunchRequest {
                model: "ninfer-test".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(unused_loopback_port())),
                extra_args,
            },
            EventKind::Switched,
        )
        .unwrap();
    supervisor.primary.launch.as_ref().unwrap().args.clone()
}

#[test]
fn primary_telemetry_ninfer_asks_for_throughput_records_twice_a_second() {
    let args = ninfer_launch_args(Vec::new(), true);
    assert_eq!(count_launch_option(&args, "--log-stats-interval-ms"), 1);
    assert!(
        args.windows(2)
            .any(|pair| pair[0] == "--log-stats-interval-ms" && pair[1] == "500"),
        "{args:?}"
    );
}

#[test]
fn primary_telemetry_ninfer_keeps_a_stats_interval_the_launch_sets() {
    for set in [
        vec!["--log-stats-interval-ms".to_string(), "2000".to_string()],
        vec!["--log-stats-interval-ms=2000".to_string()],
    ] {
        let args = ninfer_launch_args(set, true);
        assert_eq!(
            count_launch_option(&args, "--log-stats-interval-ms"),
            1,
            "{args:?}"
        );
        assert!(args.iter().any(|arg| arg.contains("2000")), "{args:?}");
        assert!(!args.iter().any(|arg| arg == "500"), "{args:?}");
    }
}

#[test]
fn primary_telemetry_ninfer_without_a_request_log_adds_no_stats_interval() {
    let args = ninfer_launch_args(Vec::new(), false);
    assert_eq!(count_launch_option(&args, "--request-log-jsonl"), 0);
    assert_eq!(count_launch_option(&args, "--log-stats-interval-ms"), 0);
}

#[cfg(unix)]
#[test]
fn primary_telemetry_ninfer_drops_the_stats_interval_with_the_request_log() {
    let temp = TempDir::new("supervisor");
    let log_dir = temp.join("state");
    let config = test_config_with_fake_ninfer(&temp);
    let request = |extra_args: Vec<String>| LaunchRequest {
        model: "ninfer-test".to_string(),
        preset: "balanced".to_string(),
        port: Some(Port::from(unused_loopback_port())),
        extra_args,
    };
    let supervisor = Supervisor::with_terminal_output_and_log_dir(
        config.clone(),
        None,
        false,
        Some(log_dir.clone()),
    );
    for (extra_args, kept) in [
        (Vec::new(), 0),
        // The launch's own interval is not ours to take away.
        (vec!["--log-stats-interval-ms=2000".to_string()], 1),
    ] {
        let built = build_command(&config, &request(extra_args)).unwrap();
        let mut plan = crate::launch::plan::LaunchPlan::from_built(
            &config,
            &crate::backends::builds::EngineBuilds::static_only(),
            built,
            crate::launch::plan::LaunchRole::Primary,
        );
        let mut performance = supervisor.prepare_primary_performance(&mut plan);
        assert_eq!(
            count_launch_option(&plan.command().args, "--request-log-jsonl"),
            1
        );
        // The telemetry directory is replaced between preparing the log and the spawn.
        let telemetry_dir = log_dir.join("telemetry");
        crate::platform::fs::replace(&telemetry_dir, &log_dir.join("moved-aside")).unwrap();
        fs::create_dir_all(&telemetry_dir).unwrap();

        performance.ready_for_spawn(&mut plan);

        let args = &plan.command().args;
        assert_eq!(count_launch_option(args, "--request-log-jsonl"), 0);
        assert_eq!(
            count_launch_option(args, "--log-stats-interval-ms"),
            kept,
            "{args:?}"
        );
        fs::remove_dir_all(&telemetry_dir).unwrap();
        fs::remove_dir_all(log_dir.join("moved-aside")).unwrap();
    }
}

#[test]
fn primary_telemetry_missing_log_dir_is_non_fatal_and_diagnostic() {
    let temp = TempDir::new("supervisor");
    let config = test_config_with_fake_ninfer(&temp);
    let port = unused_loopback_port();
    let mut supervisor = Supervisor::new(config, None);

    supervisor
        .switch(
            LaunchRequest {
                model: "ninfer-test".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(port)),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap();

    assert!(supervisor.primary.child.is_some());
    assert_eq!(
        count_launch_option(
            &supervisor.primary.launch.as_ref().unwrap().args,
            "--request-log-jsonl"
        ),
        0
    );
    let session = supervisor.performance.session().unwrap();
    assert_eq!(session.source(), "ninfer-request-log");
    assert_eq!(
        session.unavailable_error().unwrap().code(),
        "telemetry_log_dir_unavailable"
    );
    let stats: serde_json::Value = serde_json::from_str(&supervisor.stats_json()).unwrap();
    let row = stats["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["model"] == "ninfer-test")
        .unwrap();
    assert_eq!(row["status"], "unavailable");
    assert!(row["history"].is_null());
    assert_eq!(row["error"]["code"], "telemetry_log_dir_unavailable");
    let models: serde_json::Value = serde_json::from_str(&supervisor.models_json()).unwrap();
    let row = models["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["key"] == "ninfer-test")
        .unwrap();
    assert_eq!(row["performance_history"]["status"], "unavailable");
    assert!(row["performance_history"]["history"].is_null());
    assert_eq!(
        row["performance_history"]["error"]["code"],
        "telemetry_log_dir_unavailable"
    );
    let events = supervisor.events_json();
    assert!(events.contains("\"kind\":\"model_telemetry_unavailable\""));
    assert!(events.contains("telemetry_log_dir_unavailable"));
}

#[cfg(unix)]
#[test]
fn primary_telemetry_refuses_ninfer_log_symlink_without_blocking_start() {
    use std::os::unix::fs::symlink;

    let temp = TempDir::new("supervisor");
    let log_dir = temp.join("state");
    let telemetry_dir = log_dir.join("telemetry");
    let request_log = telemetry_dir.join("ninfer-current.jsonl");
    let victim = temp.join("victim.jsonl");
    fs::create_dir_all(&telemetry_dir).unwrap();
    fs::write(&victim, "must survive\n").unwrap();
    symlink(&victim, &request_log).unwrap();
    let config = test_config_with_fake_ninfer(&temp);
    let port = unused_loopback_port();
    let mut supervisor =
        Supervisor::with_terminal_output_and_log_dir(config, None, false, Some(log_dir));

    supervisor
        .switch(
            LaunchRequest {
                model: "ninfer-test".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(port)),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap();

    assert!(supervisor.primary.child.is_some());
    assert_eq!(fs::read_to_string(&victim).unwrap(), "must survive\n");
    assert_eq!(
        count_launch_option(
            &supervisor.primary.launch.as_ref().unwrap().args,
            "--request-log-jsonl"
        ),
        0
    );
    assert_eq!(
        supervisor
            .performance
            .session()
            .unwrap()
            .unavailable_error()
            .unwrap()
            .code(),
        "telemetry_setup_failed"
    );
}

#[test]
fn primary_telemetry_refuses_exact_ninfer_artifact_collision_before_truncation() {
    let temp = TempDir::new("supervisor");
    let log_dir = temp.join("state");
    let artifact = log_dir.join("telemetry/ninfer-current.jsonl");
    fs::create_dir_all(artifact.parent().unwrap()).unwrap();
    fs::write(&artifact, b"ninfer artifact must survive").unwrap();
    let mut config = test_config_with_fake_ninfer(&temp);
    config.settings.model_dir = log_dir.clone();
    config
        .models
        .iter_mut()
        .find(|model| model.key == "ninfer-test")
        .unwrap()
        .file = "telemetry/ninfer-current.jsonl".to_string();
    let port = unused_loopback_port();
    let mut supervisor =
        Supervisor::with_terminal_output_and_log_dir(config, None, false, Some(log_dir));

    supervisor
        .switch(
            LaunchRequest {
                model: "ninfer-test".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(port)),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap();

    assert!(supervisor.primary.child.is_some());
    assert_eq!(
        fs::read(&artifact).unwrap(),
        b"ninfer artifact must survive"
    );
    assert_eq!(
        count_launch_option(
            &supervisor.primary.launch.as_ref().unwrap().args,
            "--request-log-jsonl"
        ),
        0
    );
    assert_eq!(
        supervisor
            .performance
            .session()
            .unwrap()
            .unavailable_error()
            .unwrap()
            .code(),
        "telemetry_setup_failed"
    );
    let events = supervisor.events_json();
    assert!(events.contains("\"kind\":\"model_telemetry_unavailable\""));
    assert!(events.contains("telemetry_setup_failed"));
}

#[test]
fn primary_telemetry_failed_spawn_leaves_no_session_and_consumes_generation() {
    let temp = TempDir::new("supervisor");
    let log_dir = temp.join("state");
    let request_log = log_dir.join("telemetry/ninfer-current.jsonl");
    let config = test_config_with_fake_ninfer(&temp);
    let port = unused_loopback_port();
    let mut supervisor =
        Supervisor::with_terminal_output_and_log_dir(config, None, false, Some(log_dir));
    supervisor
        .switch(
            LaunchRequest {
                model: "ninfer-test".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(port)),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap();

    let old_identity = supervisor.performance.session().unwrap().identity().clone();
    let Some(mut collector) = supervisor
        .performance
        .session()
        .unwrap()
        .observation_request()
        .into_ninfer_collector()
    else {
        panic!("expected NInfer observation request");
    };
    collector.poll().unwrap();
    let valid_command = supervisor.primary.launch.clone().unwrap();
    let failed_generation = supervisor.next_primary_process_generation;
    let mut failing_command = valid_command.clone();
    failing_command.program = temp.join("unspawnable-ninfer-serve");
    write_fake_server(
        &failing_command.program,
        "#!/missing-inference-test-interpreter\n",
    );
    fs::write(&request_log, b"prepared before failed spawn").unwrap();

    let error = supervisor
        .start_built_command(
            failing_command,
            "balanced".to_string(),
            None,
            EventKind::Switched,
        )
        .unwrap_err();

    assert!(error.to_string().contains("spawn"), "{error}");
    assert_eq!(fs::read(&request_log).unwrap(), b"");
    assert!(supervisor.primary.child.is_none());
    assert!(supervisor.primary.launch.is_none());
    assert!(supervisor.performance.session().is_none());
    assert_eq!(
        supervisor.next_primary_process_generation,
        failed_generation.checked_next().unwrap()
    );

    supervisor
        .start_built_command(
            valid_command,
            "balanced".to_string(),
            None,
            EventKind::Recovered,
        )
        .unwrap();
    let current_session = supervisor.performance.session_mut().unwrap();
    assert!(
        current_session.identity().lifecycle_generation > failed_generation,
        "the failed spawn generation must never be reused"
    );
    assert!(!current_session.apply_polled_ninfer_collector(&old_identity, collector));
}

#[test]
fn primary_telemetry_context_restore_replaces_managed_ninfer_arg_once() {
    let temp = TempDir::new("supervisor");
    let log_dir = temp.join("state");
    let request_log = log_dir.join("telemetry/ninfer-current.jsonl");
    let config = test_config_with_fake_ninfer(&temp);
    let port = unused_loopback_port();
    let mut supervisor =
        Supervisor::with_terminal_output_and_log_dir(config, None, false, Some(log_dir));
    supervisor
        .switch(
            LaunchRequest {
                model: "ninfer-test".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(port)),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap();
    let first_generation = supervisor
        .performance
        .session()
        .unwrap()
        .identity()
        .lifecycle_generation;
    let mut lease = supervisor.acquire_context_probe_lease().unwrap();
    let restored_command = &mut lease.restore_state.as_mut().unwrap().built;
    restored_command
        .args
        .push("--request-log-jsonl=/tmp/stale-inline.jsonl".to_string());
    restored_command
        .args
        .push("--request-log-jsonl".to_string());
    restored_command
        .args
        .push("/tmp/stale-split.jsonl".to_string());

    supervisor.stop_primary_for_probe(&lease).unwrap();
    fs::write(&request_log, "stale between probe and restore\n").unwrap();
    supervisor.restore_primary_after_probe(&lease).unwrap();

    let launch = supervisor.primary.launch.as_ref().unwrap();
    assert_eq!(
        count_launch_option(&launch.args, "--request-log-jsonl"),
        1,
        "launch args: {:?}; events: {}",
        launch.args,
        supervisor.events_json()
    );
    assert!(
        launch
            .args
            .windows(2)
            .any(|pair| { pair[0] == "--request-log-jsonl" && Path::new(&pair[1]) == request_log })
    );
    assert_eq!(fs::read(&request_log).unwrap(), b"");
    assert!(
        supervisor
            .performance
            .session()
            .unwrap()
            .identity()
            .lifecycle_generation
            > first_generation
    );
}

#[test]
fn primary_telemetry_switch_and_stop_reset_process_session() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor =
        Supervisor::with_terminal_output_and_log_dir(config, None, false, Some(temp.join("state")));
    supervisor.start_fallback().unwrap();
    let first = supervisor.performance.session().unwrap().identity().clone();

    supervisor
        .switch(
            LaunchRequest {
                model: "dense-test".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(0)),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap();
    let second = supervisor.performance.session().unwrap().identity();
    assert!(second.lifecycle_generation > first.lifecycle_generation);
    assert_eq!(second.model, "dense-test");

    supervisor.stop_child().unwrap();
    assert!(supervisor.performance.session().is_none());
}

#[test]
fn primary_telemetry_unexpected_exit_clears_process_session() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, "#!/usr/bin/env bash\nexit 42\n");
    let mut supervisor =
        Supervisor::with_terminal_output_and_log_dir(config, None, false, Some(temp.join("state")));
    supervisor.start_fallback().unwrap();
    assert!(supervisor.performance.session().is_some());

    wait_until("the model to exit", PATIENCE, || {
        supervisor.reap_exited_model("test").exited
    });
    assert!(supervisor.performance.session().is_none());
}

#[test]
fn primary_telemetry_unsupported_backend_binds_unavailable_session() {
    let temp = TempDir::new("supervisor");
    let config = test_config_with_fake_vllm(&temp);
    let mut supervisor =
        Supervisor::with_terminal_output_and_log_dir(config, None, false, Some(temp.join("state")));

    supervisor
        .switch(
            LaunchRequest {
                model: "qwen3.6-35b-a3b-vllm".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(0)),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap();

    let session = supervisor.performance.session().unwrap();
    assert_eq!(session.source(), "unsupported");
    assert_eq!(
        session.unavailable_error().unwrap().code(),
        "telemetry_unsupported_backend"
    );
    assert_eq!(
        count_launch_option(
            &supervisor.primary.launch.as_ref().unwrap().args,
            "--metrics"
        ),
        0
    );
}

#[test]
fn stopping_strata_fetches_the_final_request_before_retiring_electricity() {
    use std::io::Read;
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor =
        Supervisor::with_terminal_output_and_log_dir(config, None, false, Some(temp.join("state")));
    supervisor
        .switch(
            LaunchRequest {
                model: supervisor.config.settings.default_model.clone(),
                preset: "balanced".into(),
                port: Some(Port::from(0)),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap();
    let identity = supervisor.performance.session().unwrap().identity().clone();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop = done.clone();
    let server = std::thread::spawn(move || {
        let body = r#"{"live":{"state":"idle"},"totals":{"output_tokens":42,"prompt_tokens":10,"reused":0,"prompt_ms":100,"decode_ms":1000},"requests":[{"time":1000,"duration_s":1.1,"prompt_tokens":10,"output_tokens":42}]}"#;
        while !stop.load(std::sync::atomic::Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    stream
                        .set_read_timeout(Some(Duration::from_millis(100)))
                        .unwrap();
                    let mut request = [0; 4096];
                    let _ = stream.read(&mut request);
                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(2))
                }
                Err(_) => break,
            }
        }
    });
    supervisor.primary.backend = Some(BackendKind::Strata);
    supervisor.primary.backend_port = Some(Port::from(port));
    supervisor.performance.install_launch(
        PreparedPerformanceSession::polled(TelemetryStrategy::StrataMetrics)
            .unwrap()
            .bind(PerformanceSessionIdentity {
                port: Port::from(port),
                ..identity
            }),
        None,
    );
    let outputs = Arc::new(Mutex::new(Vec::new()));
    let captured = outputs.clone();
    supervisor
        .performance
        .set_electricity_checkpoint(Arc::new(move |_, _, snapshot| {
            captured
                .lock_recover()
                .push(snapshot.totals.generated_tokens.unwrap_or(0));
            Ok(())
        }));
    supervisor.stop_child().unwrap();
    done.store(true, std::sync::atomic::Ordering::Relaxed);
    server.join().unwrap();
    assert!(
        outputs.lock_recover().contains(&42),
        "retirement must receive the final backend outputs"
    );
}

#[test]
fn model_history_survives_daemon_restart_without_readding_previous_session() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let model = config
        .model(&config.settings.default_model)
        .unwrap()
        .key
        .clone();
    let log_dir = temp.join("state");
    let mut supervisor = Supervisor::with_terminal_output_and_log_dir(
        config.clone(),
        None,
        false,
        Some(log_dir.clone()),
    );
    supervisor.start_fallback().unwrap();
    let PerformanceObservationStart::Observe(request) = supervisor.begin_performance_observation()
    else {
        panic!("running telemetry observation");
    };
    supervisor.complete_performance_observation(request.observe(|_, _| Ok(
            "llamacpp:prompt_tokens_total 1000\nllamacpp:prompt_seconds_total 2\nllamacpp:tokens_predicted_total 240\nllamacpp:tokens_predicted_seconds_total 3\n".to_string()
        )));
    let models: serde_json::Value = serde_json::from_str(&supervisor.models_json()).unwrap();
    let row = models["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["key"] == model)
        .unwrap();
    assert_eq!(row["performance_history"]["history"]["decode_tps"], 80.0);
    let first_profile = row["performance_history"]["profile"]["id"].clone();
    supervisor.shutdown();
    supervisor
        .performance
        .model_history()
        .flush(true, crate::clock::unix_ms())
        .unwrap();
    drop(supervisor);

    let mut restored =
        Supervisor::with_terminal_output_and_log_dir(config, None, false, Some(log_dir));
    let models: serde_json::Value = serde_json::from_str(&restored.models_json()).unwrap();
    let row = models["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["key"] == model)
        .unwrap();
    assert_eq!(row["performance_history"]["profile"]["id"], first_profile);
    assert_eq!(row["performance_history"]["history"]["decode_tokens"], 240);
    restored.start_fallback().unwrap();
    let PerformanceObservationStart::Observe(request) = restored.begin_performance_observation()
    else {
        panic!("restarted telemetry observation");
    };
    restored.complete_performance_observation(request.observe(|_, _| Ok(
            "llamacpp:prompt_tokens_total 600\nllamacpp:prompt_seconds_total 3\nllamacpp:tokens_predicted_total 60\nllamacpp:tokens_predicted_seconds_total 2\n".to_string()
        )));
    let value: serde_json::Value = serde_json::from_str(&restored.stats_json()).unwrap();
    let row = value["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["model"] == model)
        .unwrap();
    assert_eq!(row["history"]["decode_tokens"], 300);
    assert_eq!(row["history"]["decode_tps"], 60.0);
    assert_eq!(row["history"]["prompt_tps"], 320.0);
    assert_eq!(row["history"]["sessions"], 2);
    let mut changed_config = restored.config.clone();
    changed_config
        .models
        .iter_mut()
        .find(|entry| entry.key == model)
        .unwrap()
        .backend_kind = BackendKind::Vllm;
    restored.replace_config(changed_config).unwrap();
    let value: serde_json::Value = serde_json::from_str(&restored.stats_json()).unwrap();
    let row = value["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["model"] == model)
        .unwrap();
    assert_eq!(
        row["status"], "measured",
        "the active launch still uses llama.cpp after config reload"
    );
    assert_eq!(row["history"]["decode_tps"], 60.0);
    restored
        .performance
        .set_history_error(HistoryError::CounterOverflow(Counter::Sessions).into());
    let value: serde_json::Value = serde_json::from_str(&restored.stats_json()).unwrap();
    let row = value["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["model"] == model)
        .unwrap();
    assert_eq!(row["status"], "unavailable");
    assert!(
        row["history"].is_null(),
        "unavailable rows must not advertise usable rates"
    );
    assert!(
        !value["profiles"].as_array().unwrap().is_empty(),
        "retained evidence remains available"
    );
    restored.shutdown();
}

#[test]
fn telemetry_response_stopped_is_normalized_and_never_stale() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor = Supervisor::new(config, None);

    let crate::performance::PerformanceObservationStart::Ready(snapshot) =
        supervisor.begin_performance_observation()
    else {
        panic!("stopped supervisor must not issue backend I/O");
    };

    assert!(!snapshot.available);
    assert!(!snapshot.stale);
    assert_eq!(snapshot.source, "stopped");
    assert_eq!(snapshot.model, None);
    assert_eq!(snapshot.pid, None);
    assert_eq!(
        snapshot.error.as_ref().map(|error| error.code()),
        Some("model_not_running")
    );
}

#[test]
fn telemetry_response_unsupported_preserves_running_identity_and_uptime() {
    let temp = TempDir::new("supervisor");
    let config = test_config_with_fake_vllm(&temp);
    let mut supervisor =
        Supervisor::with_terminal_output_and_log_dir(config, None, false, Some(temp.join("state")));
    supervisor
        .switch(
            LaunchRequest {
                model: "qwen3.6-35b-a3b-vllm".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(0)),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap();

    let crate::performance::PerformanceObservationStart::Observe(request) =
        supervisor.begin_performance_observation()
    else {
        panic!("running unsupported backend must retain its process session");
    };
    let observation = request.observe(|_, _| panic!("unsupported telemetry must not use HTTP"));
    let snapshot = supervisor.complete_performance_observation(observation);

    assert!(!snapshot.available);
    assert!(!snapshot.stale);
    assert_eq!(snapshot.source, "unsupported");
    assert_eq!(snapshot.model.as_deref(), Some("qwen3.6-35b-a3b-vllm"));
    assert_eq!(snapshot.pid, supervisor.current_pids().0);
    assert!(snapshot.lifecycle_generation.is_some());
    assert!(snapshot.uptime_ms.is_some());
    assert_eq!(
        snapshot.error.as_ref().map(|error| error.code()),
        Some("telemetry_unsupported_backend")
    );
}

#[test]
fn telemetry_response_rejects_observation_from_replaced_primary_lifecycle() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor =
        Supervisor::with_terminal_output_and_log_dir(config, None, false, Some(temp.join("state")));
    supervisor.start_fallback().unwrap();
    let crate::performance::PerformanceObservationStart::Observe(old_request) =
        supervisor.begin_performance_observation()
    else {
        panic!("running llama primary must issue an observation");
    };
    let old_observation =
        old_request.observe(|_, _| Ok("llamacpp:tokens_predicted_total 99\n".to_string()));

    supervisor
        .switch(
            LaunchRequest {
                model: "dense-test".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(0)),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap();
    let snapshot = supervisor.complete_performance_observation(old_observation);

    assert!(!snapshot.available);
    assert!(!snapshot.stale);
    assert_eq!(snapshot.model.as_deref(), Some("dense-test"));
    assert_eq!(snapshot.pid, supervisor.current_pids().0);
    assert_eq!(snapshot.totals.generated_tokens, None);
}

#[test]
fn telemetry_response_begin_reaps_dead_primary_before_observation() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, "#!/usr/bin/env bash\nexit 42\n");
    let mut supervisor =
        Supervisor::with_terminal_output_and_log_dir(config, None, false, Some(temp.join("state")));
    supervisor.start_fallback().unwrap();

    // The fake primary exits at once, but under load it may still be alive when the first
    // observation begins (that observation then reads its metrics, rightly). The wait ends at the
    // observation that finds it dead; one that never reaps it times out, so a missing reap fails.
    let snapshot = wait_for(
        "the dead primary to be reaped",
        PATIENCE,
        || match supervisor.begin_performance_observation() {
            crate::performance::PerformanceObservationStart::Ready(snapshot)
                if snapshot.source == "stopped" =>
            {
                Some(snapshot)
            }
            _ => None,
        },
    );
    assert!(!snapshot.available);
    assert_eq!(snapshot.source, "stopped");
    assert!(supervisor.performance.session().is_none());
    assert!(supervisor.primary.child.is_none());
}

#[test]
fn switching_on_a_reused_port_retires_the_old_readiness_watcher() {
    let temp = TempDir::new("supervisor");
    let lifecycle_log = temp.join("ninfer-lifecycle.log");
    let script = format!(
        "#!/usr/bin/env bash\ntrap 'echo term >> {}; sleep 0.2; exit 0' TERM\necho started >> {}\nwhile true; do sleep 0.05; done\n",
        lifecycle_log.display(),
        lifecycle_log.display()
    );
    let config = test_config_with_fake_ninfer_body(&temp, &script);
    let port = unused_loopback_port();
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    supervisor
        .lock_recover()
        .switch(
            LaunchRequest {
                model: "ninfer-test".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(port)),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap();
    wait_for_file_contains(&lifecycle_log, "started");
    let old_progress = Arc::clone(supervisor.lock_recover().primary.startup.as_ref().unwrap());
    let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
    let (request_seen_tx, request_seen_rx) = mpsc::channel();
    let (respond_tx, respond_rx) = mpsc::channel();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = String::new();
        BufReader::new(stream.try_clone().unwrap())
            .read_line(&mut request)
            .unwrap();
        assert_eq!(request.trim_end(), "GET /health HTTP/1.1");
        request_seen_tx.send(()).unwrap();
        respond_rx.recv().unwrap();
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nOK").unwrap();
    });
    request_seen_rx
        .recv_timeout(Duration::from_secs(2))
        .unwrap();

    let switch_supervisor = Arc::clone(&supervisor);
    let switch = std::thread::spawn(move || {
        switch_supervisor.lock_recover().switch(
            LaunchRequest {
                model: "ninfer-test".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(port)),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
    });
    // Release the delayed response only after this launch is retired.
    // SIGTERM comes later, after bounded GPU samples; waiting for the
    // shell's trap ties this readiness test to unrelated device latency.
    wait_until("the old launch to be cancelled", PATIENCE, || {
        old_progress.lock_recover().snapshot().state == StartupState::Cancelled
    });
    assert_eq!(
        old_progress.lock_recover().snapshot().state,
        StartupState::Cancelled
    );
    respond_tx.send(()).unwrap();
    server.join().unwrap();
    switch.join().unwrap().unwrap();

    let old_snapshot = old_progress.lock_recover().snapshot();
    assert_eq!(old_snapshot.ready_ms, None);
    assert_eq!(old_snapshot.last_marker, None);
    assert!(
        !supervisor
            .lock_recover()
            .events_json()
            .contains("\"kind\":\"startup_marker\"")
    );
}

#[test]
fn ninfer_runtime_modes_are_rejected_without_restarting() {
    let temp = TempDir::new("supervisor");
    let config = test_config_with_fake_ninfer(&temp);
    let port = unused_loopback_port();
    let mut supervisor = Supervisor::new(config, None);
    supervisor
        .switch(
            LaunchRequest {
                model: "ninfer-test".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(port)),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap();
    let pid = supervisor.current_pids().0;

    let error = supervisor
        .set_mode(crate::runtime_modes::preset_mode_launch("fast").unwrap())
        .unwrap_err();

    assert!(
        error
            .to_string()
            .contains("backend `ninfer` does not support restart-backed runtime modes"),
        "{error}"
    );
    assert_eq!(supervisor.current_pids().0, pid);
}

#[test]
fn context_probe_lease_blocks_mutations_and_prevents_stale_restore() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor = Supervisor::new(config, None);
    supervisor.start_fallback().unwrap();
    let captured_model = supervisor.current_model_key().unwrap();
    let captured_pid = supervisor.current_pids().0;
    let lease = supervisor.acquire_context_probe_lease().unwrap();
    let alternate = LaunchRequest {
        model: "dense-test".to_string(),
        preset: "balanced".to_string(),
        port: Some(Port::from(18_411)),
        extra_args: Vec::new(),
    };

    for error in [
        supervisor.switch(alternate.clone(), EventKind::Switched),
        supervisor.stop_to_fallback(),
        supervisor.select_fallback(),
        supervisor.restart(),
        supervisor
            .set_mode(crate::runtime_modes::preset_mode_launch("fast").unwrap())
            .map_err(ControlError::from),
    ] {
        let error = error.unwrap_err();
        assert!(
            error
                .to_string()
                .contains("primary lifecycle is reserved by an active context probe"),
            "{error}"
        );
        assert_eq!(
            supervisor.current_model_key().as_deref(),
            Some(captured_model.as_str())
        );
        assert_eq!(supervisor.current_pids().0, captured_pid);
    }

    supervisor.stop_primary_for_probe(&lease).unwrap();
    assert_eq!(supervisor.current_pids().0, None);
    supervisor.restore_primary_after_probe(&lease).unwrap();
    assert_eq!(
        supervisor.current_model_key().as_deref(),
        Some(captured_model.as_str())
    );

    supervisor.switch(alternate, EventKind::Switched).unwrap();
    let user_model = supervisor.current_model_key();
    let user_pid = supervisor.current_pids().0;
    let error = supervisor.restore_primary_after_probe(&lease).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("stale or inactive context probe lifecycle lease"),
        "{error}"
    );
    assert_eq!(supervisor.current_model_key(), user_model);
    assert_eq!(supervisor.current_pids().0, user_pid);
}

#[test]
fn context_probe_restore_replays_runtime_mode_label_and_effective_args() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor = Supervisor::new(config, None);
    supervisor.start_fallback().unwrap();
    supervisor
        .set_mode(crate::runtime_modes::preset_mode_launch("coding").unwrap())
        .unwrap();
    let before = serde_json::from_str::<serde_json::Value>(&supervisor.runtime_json("[]", None))
        .unwrap()["primary"]
        .clone();
    let lease = supervisor.acquire_context_probe_lease().unwrap();

    supervisor.stop_primary_for_probe(&lease).unwrap();
    supervisor.restore_primary_after_probe(&lease).unwrap();

    let after = serde_json::from_str::<serde_json::Value>(&supervisor.runtime_json("[]", None))
        .unwrap()["primary"]
        .clone();
    assert_eq!(after["mode"], before["mode"]);
    assert_eq!(after["program"], before["program"]);
    assert_eq!(after["args"], before["args"]);
    assert_eq!(after["launch_params"], before["launch_params"]);
}

#[test]
fn context_probe_restore_replays_explicit_launch_overrides() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor = Supervisor::new(config, None);
    supervisor
        .switch(
            LaunchRequest {
                model: "dense-test".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(0)),
                extra_args: vec![
                    "-c".to_string(),
                    "49152".to_string(),
                    "--temp".to_string(),
                    "0.42".to_string(),
                ],
            },
            EventKind::Switched,
        )
        .unwrap();
    let before = serde_json::from_str::<serde_json::Value>(&supervisor.runtime_json("[]", None))
        .unwrap()["primary"]
        .clone();
    let lease = supervisor.acquire_context_probe_lease().unwrap();

    supervisor.stop_primary_for_probe(&lease).unwrap();
    supervisor.restore_primary_after_probe(&lease).unwrap();

    let after = serde_json::from_str::<serde_json::Value>(&supervisor.runtime_json("[]", None))
        .unwrap()["primary"]
        .clone();
    assert_eq!(after["program"], before["program"]);
    assert_eq!(after["args"], before["args"]);
    assert_eq!(after["launch_params"], before["launch_params"]);
}

#[test]
fn active_context_probe_lease_rejects_config_replacement() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor = Supervisor::new(config, None);
    supervisor.start_fallback().unwrap();
    let before = supervisor.config_snapshot();
    let mut replacement = before.clone();
    replacement.settings.default_model = "dense-test".to_string();
    let lease = supervisor.acquire_context_probe_lease().unwrap();

    let error = supervisor.replace_config(replacement).unwrap_err();

    assert!(
        error
            .to_string()
            .contains("primary lifecycle is reserved by an active context probe"),
        "{error}"
    );
    assert_eq!(
        supervisor.config_snapshot().settings.default_model,
        before.settings.default_model
    );
    supervisor
        .lease
        .release_context_probe_lease(&lease)
        .unwrap();
}

#[test]
fn supervisor_marks_ready_from_child_output() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor = Supervisor::new(config, None);

    supervisor.start_fallback().unwrap();

    let status = wait_for_status(&mut supervisor, "\"startup\":{\"state\":\"ready\"");

    assert!(status.contains("\"main_loop_ms\":"));
    assert!(status.contains("\"slots_idle_ms\":"));
    assert!(status.contains("\"ready_ms\":"));
}

#[test]
fn supervisor_logs_capture_model_stderr_from_child_watcher() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(
        &temp,
        "#!/usr/bin/env bash\necho 'watcher raw stderr line' >&2\nsleep 60\n",
    );
    let mut supervisor = Supervisor::new(config, None);

    supervisor.start_fallback().unwrap();

    let logs = wait_for_logs(&supervisor, "watcher raw stderr line");

    assert!(logs.contains("\"role\":\"model\""));
    assert!(logs.contains("\"stream\":\"stderr\""));
    assert!(logs.contains(&format!("\"model\":\"{FALLBACK_MODEL_KEY}\"")));
    assert!(logs.contains("\"pid\":"));
    assert!(logs.contains("\"text\":\"watcher raw stderr line\""));
}

#[test]
fn supervisor_log_watcher_filters_routine_endpoint_poll_lines() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(
        &temp,
        "#!/usr/bin/env bash\necho 'srv  request: GET /slots HTTP/1.1 200 OK' >&2\necho 'srv  request: GET /metrics HTTP/1.1 200 OK' >&2\necho 'srv  request: GET /slots HTTP/1.1 500 error' >&2\necho 'srv  update_slots: all slots are idle' >&2\nsleep 60\n",
    );
    let mut supervisor = Supervisor::new(config, None);

    supervisor.start_fallback().unwrap();

    let logs = wait_for_logs(&supervisor, "500 error");

    assert!(!logs.contains("GET /slots HTTP/1.1 200 OK"));
    assert!(!logs.contains("GET /metrics HTTP/1.1 200 OK"));
    assert!(logs.contains("GET /slots HTTP/1.1 500 error"));
    assert!(!logs.contains("update_slots: all slots are idle"));
}

#[test]
fn supervisor_events_json_records_model_start() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor = Supervisor::new(config, None);

    supervisor.start_fallback().unwrap();

    let json = supervisor.events_json();
    assert!(json.contains("\"kind\":\"model_started\""));
    assert!(json.contains(&format!("\"model\":\"{FALLBACK_MODEL_KEY}\"")));
}

#[test]
fn an_occupied_replacement_port_preserves_the_running_process() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    supervisor.start_fallback().unwrap();
    let original_pid = supervisor.current_pids().0;
    let occupied = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = occupied.local_addr().unwrap().port();
    let result = supervisor.switch_outcome(
        LaunchRequest {
            model: "dense-test".to_string(),
            preset: "balanced".to_string(),
            port: Some(Port::from(port)),
            extra_args: Vec::new(),
        },
        EventKind::Switched,
    );
    let final_pid = supervisor.current_pids().0;
    let event = supervisor.last_event.kind;
    supervisor.shutdown();
    assert!(
        matches!(result, Err(ControlError::LifecycleConflict(_))),
        "a conflicting port must fail before stopping or fallback: {result:?}"
    );
    assert_eq!(final_pid, original_pid);
    assert_ne!(event, EventKind::SwitchFailedFallback);
}

#[test]
fn occupied_port_is_rejected_before_model_process_spawns() {
    let temp = TempDir::new("supervisor");
    let mut config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    config.settings.default_port = Port::from(port);
    let mut supervisor = Supervisor::new(config, None);

    let error = supervisor.start_fallback().unwrap_err();

    assert!(error.to_string().contains("refusing to start"), "{error}");
    assert!(
        error.to_string().contains(&format!("127.0.0.1:{port}")),
        "{error}"
    );
    assert!(!temp.join("fake.log").exists());
    assert!(
        !supervisor
            .events_json()
            .contains("\"kind\":\"model_started\"")
    );
    // The refusal is in the event log too, which is what the window shows.
    assert!(
        supervisor
            .events_json()
            .contains("\"kind\":\"model_start_refused\""),
        "{}",
        supervisor.events_json()
    );
}

#[test]
fn status_json_reports_clean_last_event_name() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor = Supervisor::new(config, None);

    supervisor.start_fallback().unwrap();

    let status = supervisor.status_json();

    assert!(status.contains("\"last_event\":\"fallback_started\""));
    assert!(!status.contains("SystemTime"));
}

#[test]
fn log_readiness_respects_the_configured_model_timeout() {
    let temp = TempDir::new("supervisor");
    let mut config = config_with_fake_server(&temp, "#!/bin/sh\nexec sleep 60\n");
    config.settings.readiness_timeout_ms = Some(20);
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    supervisor.start_fallback().unwrap();
    wait_until("the model readiness to fail", PATIENCE, || {
        supervisor
            .primary
            .startup
            .as_ref()
            .unwrap()
            .lock_recover()
            .snapshot()
            .state
            == StartupState::Failed
    });
    assert_eq!(
        supervisor.transition_handle().lock_recover().phase,
        TransitionPhase::Failed
    );
}

#[test]
fn log_readiness_deadline_does_not_latch_a_late_ready_model() {
    let temp = TempDir::new("supervisor");
    let mut config = config_with_fake_server(
        &temp,
        "#!/bin/sh\nsleep 0.15\necho 'srv  update_slots: all slots are idle' >&2\nexec sleep 60\n",
    );
    config.settings.readiness_timeout_ms = Some(20);
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    supervisor.start_fallback().unwrap();

    // The intermediate "failed" state exists only between the 20 ms deadline
    // and the 150 ms marker; the readiness_timeout event below proves the
    // deadline fired without racing that window.
    let status = wait_for_status(&mut supervisor, "\"startup\":{\"state\":\"ready\"");

    assert!(supervisor.startup_is_ready());
    assert!(status.contains("\"deadline_exceeded\":true"), "{status}");
    assert_eq!(
        supervisor.transition_handle().lock_recover().phase,
        TransitionPhase::Ready
    );
    assert!(supervisor.events_json().contains("readiness_timeout"));
}

#[test]
fn readiness_timeout_is_visible_with_the_last_probe_error() {
    let mut readiness = BackendKind::Vllm.spec().readiness.http().unwrap();
    readiness.timeout = Duration::from_millis(20);
    let progress = Arc::new(Mutex::new(StartupProgress::new_for_backend(
        BackendKind::Vllm,
    )));
    let watcher = spawn_http_readiness_watcher(
        HttpTarget {
            port: Port::from(0),
            readiness,
        },
        LaunchReporter {
            model: "timeout-test".to_string(),
            progress: Arc::clone(&progress),
            events: Arc::new(Mutex::new(EventLog::new(8))),
            terminal_output: false,
        },
        None,
    );
    // The watcher keeps probing after the deadline; only cancellation ends it.
    wait_until("the readiness watcher to fail", PATIENCE, || {
        progress.lock_recover().snapshot().state == StartupState::Failed
    });
    watcher.cancel();
    watcher.join();
    let progress = progress.lock_recover();
    assert_eq!(progress.snapshot().state, StartupState::Failed);
    assert!(
        progress
            .snapshot()
            .last_marker
            .unwrap()
            .contains("timed out")
    );
}

#[cfg(target_os = "linux")]
#[test]
fn backend_survives_the_request_thread_that_started_it() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, "#!/bin/sh\nexec sleep 60\n");
    let mut supervisor = std::thread::spawn(move || {
        let mut supervisor = Supervisor::with_terminal_output(config, None, false);
        supervisor.start_fallback().unwrap();
        supervisor
    })
    .join()
    .unwrap();
    // negative assertion: bounded observation window
    std::thread::sleep(Duration::from_millis(100));
    assert!(
        process_is_alive(supervisor.current_pids().0.unwrap().get()),
        "backend must remain alive when a short-lived request/probe thread exits"
    );
    supervisor.shutdown();
}

#[cfg(target_os = "linux")]
#[test]
fn daemon_death_child_fixture() {
    let Some(path) = std::env::var_os("INFERENCE_BRAIN_TEST_CHILD_PID_FILE") else {
        return;
    };
    let mut command = Command::new("/bin/sleep");
    command
        .arg("60")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    configure_process_group(&mut command, BackendKind::LlamaCpp);
    let child = spawn_backend(command, None).unwrap();
    fs::write(path, child.id().to_string()).unwrap();
    // Model daemon SIGKILL/abrupt exit: do not run Supervisor::drop.
    std::process::exit(0);
}

#[cfg(target_os = "linux")]
#[test]
fn backend_dies_when_its_daemon_exits_without_cleanup() {
    let temp = TempDir::new("supervisor");
    let pid_file = temp.join("child-pid");
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "supervisor::tests::daemon_death_child_fixture",
            "--nocapture",
        ])
        .env("INFERENCE_BRAIN_TEST_CHILD_PID_FILE", &pid_file)
        .status()
        .unwrap();
    assert!(status.success());
    let pid = fs::read_to_string(&pid_file)
        .unwrap()
        .parse::<u32>()
        .unwrap();
    let exited = std::panic::catch_unwind(|| {
        wait_until("the backend to exit with its daemon", PATIENCE, || {
            !process_is_alive(pid)
        })
    });
    if exited.is_err() {
        // Clean up the child owned by the disposable fixture even in the red phase.
        // best effort: the child may have exited since the probe
        let _ = signal_pid(Pid::from(pid), Scope::Process, Signal::Kill);
        panic!("backend remained alive after its owning daemon exited");
    }
}

#[cfg(target_os = "linux")]
fn process_is_alive(pid: u32) -> bool {
    fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .and_then(|stat| {
            stat.rsplit_once(") ")
                .map(|(_, tail)| !tail.starts_with('Z'))
        })
        .unwrap_or(false)
}

#[test]
fn unavailable_gpu_probe_keeps_the_pending_release_wait_and_warning() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    supervisor
        .lease
        .record_pending_release(Some((Mib::from(1_000), Mib::from(10_000))));
    let started = Instant::now();
    supervisor.await_gpu_release_with(|| {
        Err(GpuError::Failed(
            "transient GPU probe unavailable".to_string(),
        ))
    });
    assert!(
        started.elapsed() >= supervisor.lease.blind_wait(),
        "a failed release probe must not bypass the protection after an observed allocation"
    );
    assert!(
        supervisor
            .events_json()
            .contains("gpu_memory_release_unknown")
    );
    assert!(supervisor.lease.pending_release().is_none());
}

/// A stop whose holding the board does not report (WDDM lists the process with no
/// memory) waits for the card's free memory to be still, not the blind wait, and writes no
/// `gpu_memory_release_unknown` warning for that platform fact.
#[test]
fn an_unattributed_holding_waits_for_the_card_to_settle_without_a_warning() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    supervisor.lease.record_pending_release(None);
    supervisor
        .lease
        .set_blind_wait_for_test(Duration::from_secs(30));
    let started = Instant::now();
    supervisor.await_gpu_release_with(|| Ok(Mib::from(20_000)));
    assert!(
        started.elapsed() < supervisor.lease.blind_wait(),
        "a card that is still settles before the blind wait"
    );
    let events = supervisor.events_json();
    assert!(!events.contains("gpu_memory_release_unknown"), "{events}");
    assert!(events.contains("device memory settled after"), "{events}");
    assert!(supervisor.lease.pending_release().is_none());
}

/// With the stopped model's measured share the same wait ends once that much is back, before the
/// quiet time of a card nobody knows more about.
#[test]
fn a_measured_holding_that_is_back_ends_the_wait_before_the_quiet_time() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    supervisor.lease.record_pending_release(None);
    supervisor.lease.expect_release(Some(Mib::from(18_000)));
    let mut readings = 0;
    supervisor.await_gpu_release_with(|| {
        readings += 1;
        Ok(Mib::from(20_000))
    });
    assert!(
        readings <= 3,
        "{readings} readings: the quiet time was waited for"
    );
    assert!(supervisor.lease.take_release_enough().is_none());
}

#[test]
fn unexpected_exit_preserves_the_gpu_release_gate() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, "#!/bin/sh\nexit 42\n");
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    supervisor
        .fake()
        .on_release_sample(|_| Some((Mib::from(1_000), Mib::from(10_000))));
    supervisor.start_fallback().unwrap();
    wait_until("the fake backend to exit", PATIENCE, || {
        supervisor.reap_exited_model("release-test").exited
    });
    assert_eq!(
        supervisor.lease.pending_release(),
        Some(Some((Mib::from(1_000), Mib::from(10_000)))),
        "crash recovery must preserve the sampled release gate"
    );
}

#[test]
fn crash_recovery_treats_a_zero_mib_sample_as_nothing_held() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, "#!/bin/sh\nexit 42\n");
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    // The sample is taken after the child exited, so a readable GPU
    // ordinarily reports the dead process as holding nothing.
    supervisor
        .fake()
        .on_release_sample(|_| Some((Mib::from(1_000), Mib::from(0))));
    supervisor.start_fallback().unwrap();
    wait_until("the fake backend to exit", PATIENCE, || {
        supervisor.reap_exited_model("release-test").exited
    });
    assert_eq!(
        supervisor.lease.pending_release(),
        Some(Some((Mib::from(1_000), Mib::from(0)))),
        "a valid 0 MiB sample is not an unreadable GPU"
    );
    let started = Instant::now();
    supervisor.await_gpu_release_with(|| -> Result<Mib, GpuError> {
        panic!("nothing held needs no release probe")
    });
    assert!(started.elapsed() < supervisor.lease.blind_wait());
    assert!(
        !supervisor
            .events_json()
            .contains("gpu_memory_release_unknown")
    );
}

#[test]
fn external_shutdown_signal_rejects_primary_and_approval_launches() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    supervisor.set_shutdown_signal(Arc::new(AtomicBool::new(true)));
    let result = supervisor.select_fallback_outcome();
    let primary_rejected = matches!(result, Err(ControlError::ShuttingDown));
    let approval_rejected = supervisor
        .start_approval_sidecar(EventKind::Switched)
        .is_err();
    let pids = supervisor.current_pids();
    supervisor.shutdown();
    assert!(
        primary_rejected,
        "external shutdown must return its typed error: {result:?}"
    );
    assert!(
        approval_rejected,
        "approval must also reject an external shutdown"
    );
    assert_eq!(pids, (None, None));
}

#[test]
fn shutdown_during_gpu_release_prevents_the_pending_spawn() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    let signal = Arc::new(AtomicBool::new(false));
    supervisor.set_shutdown_signal(Arc::clone(&signal));
    supervisor.lease.record_pending_release(None);
    supervisor
        .lease
        .set_blind_wait_for_test(Duration::from_millis(200));
    let transition = supervisor.transition_handle();
    let shutdown = std::thread::spawn(move || {
        wait_until(
            "the pending launch to reach the release gate",
            PATIENCE,
            || transition.lock_recover().phase == TransitionPhase::ReleasingGpu,
        );
        signal.store(true, Ordering::Release);
    });
    let result = supervisor.select_fallback_outcome();
    shutdown.join().unwrap();
    let pid = supervisor.current_pids().0;
    supervisor.shutdown();
    assert!(
        matches!(result, Err(ControlError::ShuttingDown)),
        "accepted shutdown must cancel a launch after the release wait: {result:?}"
    );
    assert_eq!(pid, None);
    assert!(!temp.join("fake.log").exists());
}

#[test]
fn post_stop_port_conflict_falls_back_instead_of_leaving_nothing_running() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    let port = unused_loopback_port();
    supervisor
        .switch(
            LaunchRequest {
                model: FALLBACK_MODEL_KEY.to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(port)),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap();
    // The running model owns this port, so the pre-check is skipped and the
    // conflict surfaces only after it has been stopped. The fake server never
    // binds; this listener stands in for a holder that has not let go yet.
    let _holder = TcpListener::bind(("127.0.0.1", port)).unwrap();

    let outcome = supervisor
        .switch_outcome(
            LaunchRequest {
                model: "dense-test".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(port)),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap_or_else(|error| {
            panic!("a failure after the old model is gone must select the fallback: {error}")
        });

    assert_eq!(outcome.requested_model, "dense-test");
    assert_eq!(outcome.active_model, FALLBACK_MODEL_KEY);
    assert!(
        outcome
            .fallback_cause
            .as_deref()
            .is_some_and(|cause| cause.contains(&format!("127.0.0.1:{port}"))),
        "{outcome:?}"
    );
    assert!(supervisor.current_pids().0.is_some());
    assert!(matches!(
        supervisor.recovery.record(),
        Some(RecoveryRecord {
            cause: RecoveryCause::StartFailure,
            ..
        })
    ));
}

#[test]
fn restore_deadline_overrun_leaves_the_running_model_ready() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    supervisor.start_fallback().unwrap();
    wait_for_status(&mut supervisor, "\"startup\":{\"state\":\"ready\"");
    let pid = supervisor.current_pids().0;
    let progress = Arc::clone(supervisor.primary.startup.as_ref().unwrap());
    assert!(progress.lock_recover().begin_cache_restore());

    let result = supervisor.switch_outcome(
        LaunchRequest {
            model: "dense-test".to_string(),
            preset: "balanced".to_string(),
            port: Some(Port::from(0)),
            extra_args: Vec::new(),
        },
        EventKind::Switched,
    );
    assert!(matches!(result, Err(ControlError::Io(_))), "{result:?}");
    progress
        .lock_recover()
        .finish_cache_restore(crate::prompt_cache::PromptCacheOutcome {
            state: CacheState::Skipped,
            bytes: 0,
            duration_ms: 0,
            detail: Some("test completed restore".to_string()),
        });

    // The model never stopped serving, so nothing about it may read as torn down.
    assert_eq!(supervisor.current_pids().0, pid);
    assert!(
        supervisor.startup_is_ready(),
        "a failed stop must not leave the still-serving model permanently cancelled"
    );
    assert_eq!(
        progress.lock_recover().snapshot().state,
        StartupState::Ready
    );
    assert!(supervisor.primary.readiness.is_some());
}

#[test]
fn failure_before_spawn_does_not_attempt_fallback() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    supervisor.start_fallback().unwrap();
    let progress = Arc::clone(supervisor.primary.startup.as_ref().unwrap());
    assert!(progress.lock_recover().begin_cache_restore());
    let pid = supervisor.current_pids().0;
    let result = supervisor.switch_outcome(
        LaunchRequest {
            model: "dense-test".to_string(),
            preset: "balanced".to_string(),
            port: Some(Port::from(0)),
            extra_args: Vec::new(),
        },
        EventKind::Switched,
    );
    progress
        .lock_recover()
        .finish_cache_restore(crate::prompt_cache::PromptCacheOutcome {
            state: CacheState::Skipped,
            bytes: 0,
            duration_ms: 0,
            detail: Some("test completed restore".to_string()),
        });
    assert!(
        matches!(result, Err(ControlError::Io(_))),
        "a stop/cache deadline error is not a launch failure: {result:?}"
    );
    assert_eq!(supervisor.current_pids().0, pid);
    assert_ne!(supervisor.last_event.kind, EventKind::SwitchFailedFallback);
}

#[test]
fn valid_failed_spawn_reports_requested_and_fallback_models() {
    let temp = TempDir::new("supervisor");
    let mut config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let program = temp.join("unspawnable-backend");
    write_fake_server(&program, "#!/no-such-interpreter-for-inference-test\n");
    let requested = "dense-test";
    set_model_backend_program(&mut config, requested, program);
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    let outcome = supervisor
        .switch_outcome(
            LaunchRequest {
                model: requested.to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(0)),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap();
    assert_eq!(outcome.requested_model, requested);
    assert_eq!(outcome.active_model, FALLBACK_MODEL_KEY);
    assert!(outcome.fallback_cause.as_deref().unwrap().contains("spawn"));
}

#[test]
fn invalid_switch_requests_preserve_the_running_process() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    supervisor.start_fallback().unwrap();
    let original_pid = supervisor.current_pids().0;
    for (model, preset) in [
        ("unknown-model", "balanced"),
        ("dense-test", "unknown-preset"),
    ] {
        let result = supervisor.switch(
            LaunchRequest {
                model: model.to_string(),
                preset: preset.to_string(),
                port: Some(Port::from(0)),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        );
        assert!(
            result.is_err(),
            "invalid request must fail instead of activating fallback"
        );
        assert_eq!(supervisor.current_pids().0, original_pid);
    }
    let missing_program_model = "quantized-test";
    set_model_backend_program(
        &mut supervisor.config,
        missing_program_model,
        temp.join("missing-backend"),
    );
    let error = supervisor
        .switch_outcome(
            LaunchRequest {
                model: missing_program_model.to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(0)),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap_err();
    assert!(matches!(error, ControlError::RequestValidation(_)));
    assert_eq!(supervisor.current_pids().0, original_pid);
    let missing = supervisor.config.model("dense-test").unwrap().file.clone();
    fs::remove_file(supervisor.config.settings.model_dir.join(missing)).unwrap();
    let result = supervisor.switch(
        LaunchRequest {
            model: "dense-test".to_string(),
            preset: "balanced".to_string(),
            port: Some(Port::from(0)),
            extra_args: Vec::new(),
        },
        EventKind::Switched,
    );
    assert!(result.is_err());
    assert_eq!(supervisor.current_pids().0, original_pid);
}

#[test]
fn failed_switch_records_start_failure_recovery() {
    let temp = TempDir::new("supervisor");
    let mut config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let failed_model = "dense-test";
    let unspawnable = temp.join("unspawnable-llama-server");
    write_fake_server(&unspawnable, "#!/missing-inference-test-interpreter\n");
    set_model_backend_program(&mut config, failed_model, unspawnable);
    let mut supervisor = Supervisor::new(config, None);

    let selected = supervisor
        .switch_selected_model(
            LaunchRequest {
                model: failed_model.to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(unused_loopback_port())),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap();

    assert_eq!(selected, None);
    let status = serde_json::from_str::<serde_json::Value>(&supervisor.status_json()).unwrap();
    assert_eq!(status["model"], FALLBACK_MODEL_KEY);
    assert_eq!(status["recovery"]["failed_model"], failed_model);
    assert_eq!(status["recovery"]["cause"], "start_failure");
    assert_eq!(status["recovery"]["fallback_model"], FALLBACK_MODEL_KEY);
}

#[test]
fn successful_explicit_switch_clears_recovery() {
    let temp = TempDir::new("supervisor");
    let mut config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let failed_model = "dense-test";
    let unspawnable = temp.join("unspawnable-llama-server");
    write_fake_server(&unspawnable, "#!/missing-inference-test-interpreter\n");
    set_model_backend_program(&mut config, failed_model, unspawnable);
    let mut supervisor = Supervisor::new(config, None);
    supervisor
        .switch_selected_model(
            LaunchRequest {
                model: failed_model.to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(unused_loopback_port())),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap();

    let selected = supervisor
        .switch_selected_model(
            LaunchRequest {
                model: "quantized-test".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(unused_loopback_port())),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap();

    assert_eq!(selected.as_deref(), Some("quantized-test"));
    let status = serde_json::from_str::<serde_json::Value>(&supervisor.status_json()).unwrap();
    assert!(status["recovery"].is_null());
}

#[test]
fn explicit_fallback_selection_clears_recovery() {
    let temp = TempDir::new("supervisor");
    let mut config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let failed_model = "dense-test";
    let unspawnable = temp.join("unspawnable-llama-server");
    write_fake_server(&unspawnable, "#!/missing-inference-test-interpreter\n");
    set_model_backend_program(&mut config, failed_model, unspawnable);
    let mut supervisor = Supervisor::new(config, None);
    supervisor
        .switch_selected_model(
            LaunchRequest {
                model: failed_model.to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(unused_loopback_port())),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap();
    assert!(supervisor.recovery.record().is_some());

    supervisor.select_fallback().unwrap();

    let status = serde_json::from_str::<serde_json::Value>(&supervisor.status_json()).unwrap();
    assert!(status["recovery"].is_null());
}

#[test]
fn failed_fallback_does_not_report_active_recovery() {
    let temp = TempDir::new("supervisor");
    let mut config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    // The fallback may run on any llama.cpp fork; break them all.
    for backend in config.backends.values_mut() {
        if backend.kind == BackendKind::LlamaCpp {
            backend.program = temp.join("missing-llama-server");
        }
    }
    let mut supervisor = Supervisor::new(config, None);

    let result = supervisor.switch(
        LaunchRequest {
            model: "dense-test".to_string(),
            preset: "balanced".to_string(),
            port: Some(Port::from(unused_loopback_port())),
            extra_args: Vec::new(),
        },
        EventKind::Switched,
    );

    assert!(result.is_err());
    let status = serde_json::from_str::<serde_json::Value>(&supervisor.status_json()).unwrap();
    assert!(status["recovery"].is_null());
}

#[test]
fn invalid_fallback_restart_preserves_the_active_recovery() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor = Supervisor::new(config, None);
    supervisor.start_fallback().unwrap();
    supervisor.recovery.set_record(RecoveryRecord {
        failed_model: "dense-test".to_string(),
        cause: RecoveryCause::UnexpectedExit,
        action: RecoveryAction::Fallback,
        fallback_model: Some("moe-test".to_string()),
    });
    for backend in supervisor.config.backends.values_mut() {
        if backend.kind == BackendKind::LlamaCpp {
            backend.program = temp.join("missing-llama-server");
        }
    }

    let pid = supervisor.current_pids().0;
    assert!(supervisor.restart_outcome().is_err());
    assert_eq!(supervisor.current_pids().0, pid);

    let status = serde_json::from_str::<serde_json::Value>(&supervisor.status_json()).unwrap();
    assert_eq!(status["recovery"]["cause"], "unexpected_exit");
}

#[test]
fn exit_watchdog_records_child_exit_without_api_poll() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(
        &temp,
        "#!/usr/bin/env bash\necho 'model died' >&2\nexit 42\n",
    );
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));

    supervisor.lock_recover().start_fallback().unwrap();
    let _watchdog = spawn_exit_watchdog(Arc::clone(&supervisor), Duration::from_millis(10));

    let events = wait_for(
        "the watchdog to record the unexpected exit",
        PATIENCE,
        || {
            let events = supervisor.lock_recover().events_json();
            events
                .contains("\"kind\":\"model_exited_unexpected\"")
                .then_some(events)
        },
    );
    assert!(events.contains("pid="));
}

#[test]
fn exit_watchdog_keeps_ticking_after_a_job_poisoned_the_supervisor() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(
        &temp,
        "#!/usr/bin/env bash\necho 'model died' >&2\nexit 42\n",
    );
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));

    supervisor.lock_recover().start_fallback().unwrap();
    // A job that panics inside record_event poisons the event log as well.
    let events = Arc::clone(&supervisor.lock_recover().events);
    crate::testkit::poison(&events);
    crate::testkit::poison(&supervisor);
    assert!(supervisor.is_poisoned());
    assert!(supervisor.lock_recover().events.is_poisoned());
    let _watchdog = spawn_exit_watchdog(Arc::clone(&supervisor), Duration::from_millis(10));

    wait_until(
        "the watchdog to keep ticking after the poisoned mutexes",
        PATIENCE,
        || {
            supervisor
                .lock_recover()
                .events_json()
                .contains("\"kind\":\"model_exited_unexpected\"")
        },
    );
}

#[test]
fn exit_watchdog_writes_crash_bundle_for_unexpected_model_exit() {
    let temp = TempDir::new("supervisor");
    let log_dir = temp.join("logs");
    let config = config_with_fake_server(
        &temp,
        "#!/usr/bin/env bash\necho 'model died with cuda oom' >&2\nsleep 0.05\nexit 42\n",
    );
    let supervisor = Arc::new(Mutex::new(Supervisor::with_terminal_output_and_log_dir(
        config,
        None,
        false,
        Some(log_dir.clone()),
    )));

    supervisor.lock_recover().start_fallback().unwrap();
    let _watchdog = spawn_exit_watchdog(Arc::clone(&supervisor), Duration::from_millis(10));

    let crash_dir = wait_for_crash_bundle(&log_dir, "model died with cuda oom");
    let metadata = fs::read_to_string(crash_dir.join("metadata.json")).unwrap();
    assert!(metadata.contains("\"kind\":\"model_exited_unexpected\""));
    assert!(metadata.contains("\"status\":\"exit status: 42\""));
    assert!(metadata.contains("\"source\":\"watchdog\""));
    assert!(metadata.contains(&format!("\"model\":\"{FALLBACK_MODEL_KEY}\"")));

    let raw_logs = fs::read_to_string(crash_dir.join("raw-logs.json")).unwrap();
    assert!(raw_logs.contains("model died with cuda oom"));
    let events = fs::read_to_string(crash_dir.join("events.json")).unwrap();
    assert!(events.contains("\"kind\":\"model_exited_unexpected\""));
}

#[test]
fn exit_watchdog_restarts_fallback_after_unexpected_model_exit() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("fake.log");
    let first_crash_marker = temp.join("first-crash-seen");
    let script = format!(
        "#!/usr/bin/env bash\n\
             echo fake \"$@\" >> {}\n\
             if [ ! -f {} ]; then\n\
               touch {}\n\
               echo 'model died' >&2\n\
               exit 42\n\
             fi\n\
             echo 'main: starting the main loop...' >&2\n\
             echo 'srv  update_slots: all slots are idle' >&2\n\
             sleep 60\n",
        log.display(),
        first_crash_marker.display(),
        first_crash_marker.display()
    );
    let mut config = config_with_fake_server(&temp, &script);
    config.settings.recovery_on_unexpected_exit = RecoveryPolicy::Fallback;
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));

    supervisor.lock_recover().start_fallback().unwrap();
    let _watchdog = spawn_exit_watchdog(Arc::clone(&supervisor), Duration::from_millis(10));

    let (last_event, events) = wait_for("the watchdog to restart the fallback", PATIENCE, || {
        let restart_count = fs::read_to_string(&log)
            .map(|log| log.matches("fake ").count())
            .unwrap_or(0);
        let (child_running, last_event, events) = {
            let s = supervisor.lock_recover();
            (
                s.primary.child.is_some(),
                s.last_event.clone(),
                s.events_json(),
            )
        };
        (restart_count >= 2 && child_running).then_some((last_event, events))
    });
    assert_eq!(
        last_event,
        LastEvent::of(EventKind::FallbackStartedAfterUnexpectedExit)
    );
    assert!(events.contains("\"kind\":\"model_exited_unexpected\""));
    assert!(events.contains("\"kind\":\"fallback_started_after_unexpected_exit\""));
}

#[test]
fn unexpected_model_exit_records_recovery_after_fallback_starts() {
    let temp = TempDir::new("supervisor");
    let script = format!(
        "#!/usr/bin/env bash\n\
             echo fake \"$@\" >> {}\n\
             if [[ \"$*\" == *dense.gguf* ]]; then\n\
               echo 'selected model died' >&2\n\
               exit 42\n\
             fi\n\
             echo 'main: starting the main loop...' >&2\n\
             echo 'srv  update_slots: all slots are idle' >&2\n\
             sleep 60\n",
        temp.join("fake.log").display()
    );
    let mut config = config_with_fake_server(&temp, &script);
    config.settings.recovery_on_unexpected_exit = RecoveryPolicy::Fallback;
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let failed_model = "dense-test";

    supervisor
        .lock_recover()
        .switch_selected_model(
            LaunchRequest {
                model: failed_model.to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(unused_loopback_port())),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap();
    let _watchdog = spawn_exit_watchdog(Arc::clone(&supervisor), Duration::from_millis(10));

    let (status, polled_again) = wait_for(
        "the fallback to expose the unexpected-exit recovery",
        PATIENCE,
        || {
            let mut locked = supervisor.lock_recover();
            let status = serde_json::from_str::<serde_json::Value>(&locked.status_json()).unwrap();
            if status["model"] != FALLBACK_MODEL_KEY || status["state"] != "running" {
                return None;
            }
            let polled_again =
                serde_json::from_str::<serde_json::Value>(&locked.status_json()).unwrap();
            Some((status, polled_again))
        },
    );
    assert_eq!(status["recovery"]["failed_model"], failed_model);
    assert_eq!(status["recovery"]["cause"], "unexpected_exit");
    assert_eq!(status["recovery"]["fallback_model"], FALLBACK_MODEL_KEY);
    assert_eq!(polled_again["recovery"], status["recovery"]);
}

#[test]
fn stop_to_fallback_starts_default_after_switch() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor = Supervisor::new(config, None);

    supervisor
        .switch(
            LaunchRequest {
                model: "dense-test".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(unused_loopback_port())),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap();
    wait_for_file_contains(&temp.join("fake.log"), "dense.gguf");
    supervisor.recovery.set_record(RecoveryRecord {
        failed_model: "dense-test".to_string(),
        cause: RecoveryCause::UnexpectedExit,
        action: RecoveryAction::Fallback,
        fallback_model: Some("moe-test".to_string()),
    });
    supervisor.stop_to_fallback().unwrap();
    let status = supervisor.status_json();

    assert!(status.contains(&format!("\"model\":\"{FALLBACK_MODEL_KEY}\"")));
    assert!(status.contains("\"last_event\":\"fallback_started_after_stop\""));
    assert!(status.contains("\"recovery\":null"));
    wait_for_file_contains(&temp.join("fake.log"), FALLBACK_MODEL_FILE);
    let log = fs::read_to_string(temp.join("fake.log")).unwrap();
    assert!(log.contains("dense.gguf"));
    assert!(log.contains(FALLBACK_MODEL_FILE));
}

#[test]
fn reap_exited_model_clears_last_model_file_on_unexpected_exit() {
    let temp = TempDir::new("supervisor");
    let last_model_file = temp.join("last-model");
    fs::write(&last_model_file, "dense-test\n").unwrap();

    let mut config = config_with_fake_server(&temp, "#!/usr/bin/env bash\nexit 42\n");
    config.settings.recovery_on_unexpected_exit = RecoveryPolicy::Fallback;
    let supervisor = Arc::new(Mutex::new(Supervisor::new(
        config,
        Some(last_model_file.clone()),
    )));

    supervisor.lock_recover().start_fallback().unwrap();
    let _watchdog = spawn_exit_watchdog(Arc::clone(&supervisor), Duration::from_millis(10));

    wait_until("the watchdog to reap the exited model", PATIENCE, || {
        let s = supervisor.lock_recover();
        s.last_event.kind == EventKind::ModelExitedUnexpected || s.primary.child.is_none()
    });
    assert!(
        !last_model_file.exists(),
        "last-model-file should be cleared after crash"
    );
}

#[test]
fn stop_to_fallback_clears_last_model_file() {
    let temp = TempDir::new("supervisor");
    let last_model_file = temp.join("last-model");
    fs::write(&last_model_file, "dense-test\n").unwrap();

    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor = Supervisor::new(config, Some(last_model_file.clone()));

    supervisor
        .switch(
            LaunchRequest {
                model: "dense-test".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(unused_loopback_port())),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap();
    wait_for_file_contains(&temp.join("fake.log"), "dense.gguf");

    supervisor.stop_to_fallback().unwrap();

    assert!(
        !last_model_file.exists(),
        "last-model-file should be cleared on stop"
    );
}

#[test]
fn sigkilled_child_that_outlives_the_reap_bound_completes_the_stop() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    supervisor.start_fallback().unwrap();
    // Stand-in for a child that is dead after SIGKILL but whose exit the
    // kernel has not handed back within the reap bound: kill it for real
    // and report it as owned by the reaper.
    supervisor.fake().on_terminate(|mut child, _| {
        child.kill().unwrap();
        child.wait().unwrap();
        Termination::Reaping {
            reason: "test: not reaped within the bound".to_string(),
        }
    });

    let outcome = supervisor
        .switch_outcome(
            LaunchRequest {
                model: "dense-test".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(0)),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap_or_else(|error| panic!("a child inference killed is stopped: {error}"));

    assert_eq!(outcome.active_model, "dense-test");
    assert!(outcome.fallback_cause.is_none());
    assert_ne!(
        supervisor.transition_handle().lock_recover().phase,
        TransitionPhase::Failed
    );
    assert!(
        !supervisor.reap_exited_model("test").exited,
        "the stopped child must not resurface as an unexpected exit"
    );
    let events = supervisor.events_json();
    assert!(!events.contains("model_exited_unexpected"), "{events}");
    assert!(events.contains("status=unreaped"), "{events}");
}

#[test]
fn supervisor_drop_requests_graceful_child_shutdown() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("fake.log");
    let script = format!(
        "#!/usr/bin/env bash\ntrap 'echo term >> {}; exit 0' TERM\necho started >> {}\necho 'main: starting the main loop...' >&2\necho 'srv  update_slots: all slots are idle' >&2\nwhile true; do sleep 1; done\n",
        log.display(),
        log.display()
    );
    let config = config_with_fake_server(&temp, &script);

    {
        let mut supervisor = Supervisor::new(config, None);
        supervisor.start_fallback().unwrap();
        wait_for_file_contains(&log, "started");
    }

    wait_for_file_contains(&log, "term");
}

#[test]
fn requested_shutdown_is_terminal_for_a_queued_switch() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("fake.log");
    let script = format!(
        "#!/usr/bin/env bash\ntrap 'exit 0' TERM\necho started $$ \"$@\" >> {}\necho 'main: starting the main loop...' >&2\necho 'srv  update_slots: all slots are idle' >&2\nwhile true; do sleep 0.05; done\n",
        log.display()
    );
    let config = config_with_fake_server(&temp, &script);
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    supervisor
        .lock_recover()
        .start_approval_sidecar(EventKind::Switched)
        .unwrap();
    supervisor.lock_recover().start_fallback().unwrap();
    wait_for_file_contains(&log, "started");

    let mut shutdown_guard = supervisor.lock_recover();
    let (queued_tx, queued_rx) = std::sync::mpsc::channel();
    let queued_supervisor = Arc::clone(&supervisor);
    let queued_switch = std::thread::spawn(move || {
        queued_tx.send(()).unwrap();
        queued_supervisor.lock_recover().switch(
            LaunchRequest {
                model: "dense-test".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(0)),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
    });
    queued_rx.recv().unwrap();
    let launches_before_shutdown = fs::read_to_string(&log)
        .unwrap()
        .lines()
        .filter(|line| line.starts_with("started "))
        .count();

    shutdown_guard.request_shutdown();
    drop(shutdown_guard);

    let error = queued_switch.join().unwrap().unwrap_err();
    assert!(matches!(error, ControlError::ShuttingDown), "{error:?}");
    assert_eq!(error.to_string(), DAEMON_SHUTTING_DOWN_ERROR);
    assert_eq!(
        fs::read_to_string(&log)
            .unwrap()
            .lines()
            .filter(|line| line.starts_with("started "))
            .count(),
        launches_before_shutdown,
        "a switch queued behind shutdown must not launch a new child"
    );

    let mut supervisor = supervisor.lock_recover();
    supervisor.shutdown();
    assert_eq!(supervisor.current_pids(), (None, None));
    let late = supervisor
        .start_approval_sidecar(EventKind::Switched)
        .unwrap_err();
    assert!(matches!(late, SupervisorError::ShuttingDown), "{late:?}");
    assert_eq!(late.to_string(), DAEMON_SHUTTING_DOWN_ERROR);
}

fn test_config() -> Config {
    parse_config(include_str!(
        "../../../tests/fixtures/supervisor-catalog.toml"
    ))
    .unwrap()
}

fn set_model_backend_program(config: &mut Config, model_key: &str, program: PathBuf) {
    let runtime_id = format!("test-{model_key}");
    let model = config
        .models
        .iter_mut()
        .find(|model| model.key == model_key)
        .unwrap();
    config.backends.insert(
        runtime_id.clone(),
        BackendRuntime::declared(model.backend_kind(), program),
    );
    model.backend_runtime = runtime_id;
}

/// The fallback model's launch, with the prompt cache pointed at a directory
/// that cannot be created (its parent is a file). Returns the fake server's
/// argument log.
fn launch_with_unusable_cache_directory(
    temp: &TempDir,
    operator_args: &[String],
) -> (Supervisor, String) {
    let blocker = temp.join("blocker");
    fs::write(&blocker, b"not a directory").unwrap();
    let mut config = config_with_fake_server(temp, &ready_script(&temp.join("fake.log")));
    config.settings.prompt_cache = true;
    config.settings.prompt_cache_dir = blocker.join("inference-cache");
    let model = config
        .models
        .iter_mut()
        .find(|model| model.key == FALLBACK_MODEL_KEY)
        .unwrap();
    model.args.extend(operator_args.iter().cloned());
    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    supervisor.start_fallback().unwrap();
    wait_for_file_contains(&temp.join("fake.log"), "--port 0");
    let log = fs::read_to_string(temp.join("fake.log")).unwrap();
    assert!(
        supervisor
            .events_json()
            .contains("\"kind\":\"prompt_cache_unavailable\""),
        "the preparation failure is recorded"
    );
    (supervisor, log)
}

#[test]
fn unusable_cache_directory_strips_only_the_slot_save_path_inference_injected() {
    let temp = TempDir::new("supervisor");
    let (mut supervisor, log) = launch_with_unusable_cache_directory(&temp, &[]);
    assert!(
        !log.contains("--slot-save-path"),
        "Inference Brain's own flag is dropped so the server can start cold: {log}"
    );
    supervisor.shutdown();
}

#[test]
fn unusable_cache_directory_keeps_an_operator_slot_save_path() {
    let temp = TempDir::new("supervisor");
    let operator_dir = temp.join("blocker").join("operator-cache");
    let (mut supervisor, log) = launch_with_unusable_cache_directory(
        &temp,
        &[
            "--slot-save-path".to_string(),
            operator_dir.display().to_string(),
        ],
    );
    assert!(
        log.contains(&format!("--slot-save-path {}", operator_dir.display())),
        "the operator's flag reaches the server, which reports it itself: {log}"
    );
    supervisor.shutdown();
}

#[test]
fn switching_saves_the_outgoing_slot_state() {
    let temp = TempDir::new("supervisor");
    let port = unused_loopback_port();
    let second_port = unused_loopback_port();

    let mut config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    config.settings.default_port = Port::from(port);
    config.settings.prompt_cache = true;
    config.settings.prompt_cache_dir = temp.join("slot-cache");
    config.settings.prompt_cache_timeout_ms = 2_000;

    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    supervisor.start_fallback().unwrap();
    let saved_model = supervisor.current_model_key().unwrap();
    // the fake server never binds the port, so the test can answer for it
    wait_until("the fake model to be ready", PATIENCE, || {
        supervisor.startup_is_ready()
    });

    let cache_dir = supervisor.config.settings.prompt_cache_dir.clone();
    let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
    let backend = std::thread::spawn(move || {
        // stop_child() takes a final /metrics sample before it saves, so serve
        // until the save arrives rather than assuming the first request is it
        for _ in 0..8 {
            let (mut stream, _) = listener.accept().unwrap();
            let (request, request_body) =
                read_request_line_and_body(&mut BufReader::new(stream.try_clone().unwrap()));
            let is_save = request.starts_with("POST /slots/0?action=save");
            let body = if is_save {
                let body: serde_json::Value = serde_json::from_slice(&request_body).unwrap();
                fs::write(
                    cache_dir.join(body["filename"].as_str().unwrap()),
                    [0; 4242],
                )
                .unwrap();
                r#"{"id_slot":0,"n_written":4242}"#
            } else {
                "{}"
            };
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}",
                body.len(),
                body
            )
            .unwrap();
            if is_save {
                return request;
            }
        }
        String::new()
    });

    supervisor
        .switch(
            LaunchRequest {
                model: "dense-test".to_string(),
                preset: "balanced".to_string(),
                port: Some(Port::from(second_port)),
                extra_args: Vec::new(),
            },
            EventKind::Switched,
        )
        .unwrap();

    let request = backend.join().unwrap();
    assert!(
        request.starts_with("POST /slots/0?action=save"),
        "unexpected request: {request}"
    );

    let events = supervisor.events_json();
    assert!(events.contains("prompt_cache_saved"), "{events}");
    assert!(events.contains("bytes=4242"), "{events}");
    assert!(
        temp.path()
            .join("slot-cache")
            .join(format!("{saved_model}.state.json"))
            .is_file()
    );
}

#[test]
fn a_switch_without_a_prompt_cache_never_reaches_the_model() {
    let temp = TempDir::new("supervisor");
    let port = unused_loopback_port();

    let mut config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    config.settings.default_port = Port::from(port);
    config.settings.prompt_cache = false;
    config.settings.prompt_cache_dir = temp.join("slot-cache");

    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    supervisor.start_fallback().unwrap();
    supervisor.stop_to_fallback().unwrap();

    assert!(!supervisor.events_json().contains("prompt_cache"));
    assert!(!temp.join("slot-cache").exists());
}

fn test_config_with_fake_vllm(temp: &TempDir) -> Config {
    let mut config = config_with_fake_server(temp, &ready_script(&temp.join("fake.log")));
    let fake_vllm = temp.join("fake-vllm/bin/vllm");
    config.backends.get_mut("vllm").unwrap().program = fake_vllm.clone();
    fs::create_dir_all(fake_vllm.parent().unwrap()).unwrap();
    config.models.push(crate::config::ModelConfig {
        key: "qwen3.6-35b-a3b-vllm".to_string(),
        display_name: "Qwen 3.6 35B-A3B · GPTQ-4bit · vLLM".to_string(),
        file: "Qwen3.6-35B-A3B-GPTQ-4bit".to_string(),
        model_ref: Some("btbtyler09/Qwen3.6-35B-A3B-GPTQ-4bit".to_string()),
        mmproj: None,
        alias: "inference-brain,qwen3.6-35b-a3b-vllm".to_string(),
        served_model_id: None,
        purpose: "test".to_string(),
        context: 153600,
        quant: "GPTQ-4bit".to_string(),
        kv: "K=q8_0,V=q4_0".to_string(),
        backend: "vllm-nightly-gptq-4bit-k8v4".to_string(),
        hint: "test vllm model".to_string(),
        traits: Vec::new(),
        capabilities: Vec::new(),
        routing_status: "manual".to_string(),
        preferred_roles: Vec::new(),
        task_horizons: Vec::new(),
        architecture: String::new(),
        active_parameters_b: None,
        speed_tier: "unknown".to_string(),
        env: Vec::new(),
        prompt_cache: None,
        readiness_timeout_ms: None,
        runtime_mode_profile: None,
        args: vec!["--language-model-only".to_string()],
        backend_runtime: "vllm".to_string(),
        backend_kind: BackendKind::Vllm,
        profile: None,
        source: None,
        archive: None,
    });
    write_fake_server(
        &fake_vllm,
        &format!(
            "#!/usr/bin/env bash\necho fake-vllm \"$@\" >> {}\nsleep 60\n",
            temp.join("fake-vllm.log").display()
        ),
    );
    config
}

fn test_config_with_fake_ninfer(temp: &TempDir) -> Config {
    test_config_with_fake_ninfer_body(
        temp,
        &format!(
            "#!/usr/bin/env bash\necho fake-ninfer \"$@\" >> {}\nsleep 60\n",
            temp.join("fake-ninfer.log").display()
        ),
    )
}

fn test_config_with_fake_ninfer_body(temp: &TempDir, script: &str) -> Config {
    let mut config = config_with_fake_server(temp, &ready_script(&temp.join("fake.log")));
    let fake_ninfer = temp.join("fake-ninfer/bin/ninfer-serve");
    fs::create_dir_all(fake_ninfer.parent().unwrap()).unwrap();
    write_fake_server(&fake_ninfer, script);
    config.backends.insert(
        "ninfer".to_string(),
        BackendRuntime::declared(BackendKind::NInfer, fake_ninfer),
    );
    let artifact = config.settings.model_dir.join("qwen.ninfer");
    fs::write(&artifact, "test artifact").unwrap();
    config.models.push(crate::config::ModelConfig {
        key: "ninfer-test".to_string(),
        display_name: "Qwen 3.8 27B NInfer".to_string(),
        file: "qwen.ninfer".to_string(),
        model_ref: None,
        mmproj: None,
        alias: "ninfer-test".to_string(),
        served_model_id: None,
        purpose: "test".to_string(),
        context: 200_000,
        quant: "NVFP4".to_string(),
        kv: "FP8".to_string(),
        backend: "NInfer test".to_string(),
        hint: "test".to_string(),
        traits: Vec::new(),
        capabilities: Vec::new(),
        routing_status: "manual".to_string(),
        preferred_roles: Vec::new(),
        task_horizons: Vec::new(),
        architecture: "dense".to_string(),
        active_parameters_b: Some(27),
        speed_tier: "fast".to_string(),
        env: Vec::new(),
        prompt_cache: None,
        readiness_timeout_ms: None,
        runtime_mode_profile: None,
        args: Vec::new(),
        backend_runtime: "ninfer".to_string(),
        backend_kind: BackendKind::NInfer,
        profile: None,
        source: None,
        archive: None,
    });
    config
}

/// A loopback port that nothing listens on and no parallel test will be handed.
fn unused_loopback_port() -> u16 {
    crate::test_ports::reserve_port()
}

fn count_launch_option(args: &[String], option: &str) -> usize {
    args.iter()
        .filter(|arg| crate::launch::argv::matches_option(arg, option))
        .count()
}

fn wait_for_status(supervisor: &mut Supervisor, needle: &str) -> String {
    wait_for(&format!("{needle} in status"), PATIENCE, || {
        let status = supervisor.status_json();
        status.contains(needle).then_some(status)
    })
}

fn wait_for_logs(supervisor: &Supervisor, needle: &str) -> String {
    wait_for(&format!("{needle} in logs"), PATIENCE, || {
        let logs = supervisor.raw_logs_snapshot().json();
        logs.contains(needle).then_some(logs)
    })
}

/// Waits for a crash bundle whose `raw-logs.json` holds `needle` and whose three files
/// (`metadata.json`, `raw-logs.json`, `events.json`) all exist and parse. A bundle is published
/// by renaming a finished hidden staging directory, so a visible one is already whole; the
/// checks stay as a second line. The staging directory is skipped: it is not the bundle, and
/// it is gone by the time the caller reads from the path.
fn wait_for_crash_bundle(log_dir: &Path, needle: &str) -> PathBuf {
    let crashes = log_dir.join("crashes");
    wait_for(
        &format!(
            "a complete crash bundle containing {needle} under {}",
            crashes.display()
        ),
        PATIENCE,
        || {
            fs::read_dir(&crashes)
                .ok()?
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| {
                    !path
                        .file_name()
                        .is_some_and(|name| name.to_string_lossy().starts_with('.'))
                })
                .find(|path| crash_bundle_is_complete(path, needle))
        },
    )
}

fn crash_bundle_is_complete(bundle: &Path, needle: &str) -> bool {
    let parses = |name: &str| {
        fs::read_to_string(bundle.join(name))
            .ok()
            .filter(|text| serde_json::from_str::<serde_json::Value>(text).is_ok())
    };
    parses("metadata.json").is_some()
        && parses("events.json").is_some()
        && parses("raw-logs.json").is_some_and(|logs| logs.contains(needle))
}

#[test]
fn a_crash_bundle_is_complete_only_when_all_three_files_exist_and_parse() {
    let temp = TempDir::new("crash-bundle");
    let bundle = temp.path();
    assert!(
        !crash_bundle_is_complete(bundle, "oom"),
        "an empty directory"
    );

    // the states a bundle written file by file would show a reader
    temp.write("metadata.json", "{\"kind\":\"model_exited_unexpected\"}");
    assert!(!crash_bundle_is_complete(bundle, "oom"), "metadata only");
    temp.write("raw-logs.json", "{\"lines\":[\"cuda oom\"]}");
    assert!(
        !crash_bundle_is_complete(bundle, "oom"),
        "no events.json yet"
    );
    temp.write("events.json", "");
    assert!(
        !crash_bundle_is_complete(bundle, "oom"),
        "events.json truncated, not written"
    );
    temp.write("events.json", "{\"events\":");
    assert!(
        !crash_bundle_is_complete(bundle, "oom"),
        "events.json half written"
    );

    temp.write("events.json", "{\"events\":[]}");
    assert!(crash_bundle_is_complete(bundle, "oom"));
    assert!(
        !crash_bundle_is_complete(bundle, "segfault"),
        "the needle is in raw-logs.json"
    );
}

#[test]
fn stay_stopped_policy_leaves_a_crashed_model_off_and_keeps_last_model() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("fake.log");
    let script = format!(
        "#!/usr/bin/env bash\necho fake >> {}\nexit 42\n",
        log.display()
    );
    let config = config_with_fake_server(&temp, &script);
    assert_eq!(
        config.settings.recovery_on_unexpected_exit,
        RecoveryPolicy::StayStopped
    );
    let last = temp.join("last-model");
    fs::write(&last, format!("{FALLBACK_MODEL_KEY}\n")).unwrap();
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, Some(last.clone()))));
    supervisor.lock_recover().start_fallback().unwrap();
    let _watchdog = spawn_exit_watchdog(Arc::clone(&supervisor), Duration::from_millis(10));
    // negative assertion: bounded observation window
    std::thread::sleep(Duration::from_millis(600));
    let s = supervisor.lock_recover();
    assert!(s.primary.child.is_none());
    assert_eq!(
        fs::read_to_string(&log).unwrap().matches("fake").count(),
        1,
        "a stay-stopped model must not be relaunched"
    );
    let status = s.status_value();
    assert_eq!(status["recovery"]["action"], "stayed_stopped");
    assert_eq!(status["recovery"]["cause"], "unexpected_exit");
    assert_eq!(status["recovery"]["failed_model"], FALLBACK_MODEL_KEY);
    assert!(status["model"].is_null());
    assert!(
        last.exists(),
        "an external kill must not forget the last model"
    );
}

#[test]
fn recovery_policy_parses_both_values_and_rejects_others() {
    let base = include_str!("../../../tests/fixtures/supervisor-catalog.toml");
    let with = |value: &str| {
        base.replacen(
            "[settings]\n",
            &format!("[settings]\nrecovery_on_unexpected_exit = \"{value}\"\n"),
            1,
        )
    };
    assert_eq!(
        parse_config(&with("fallback"))
            .unwrap()
            .settings
            .recovery_on_unexpected_exit,
        RecoveryPolicy::Fallback
    );
    assert_eq!(
        parse_config(&with("stay_stopped"))
            .unwrap()
            .settings
            .recovery_on_unexpected_exit,
        RecoveryPolicy::StayStopped
    );
    assert!(parse_config(&with("restart")).is_err());
}

#[test]
fn approval_sidecar_is_not_maintained_without_a_primary_model() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("fake.log");
    let script = format!(
        "#!/usr/bin/env bash\necho fake \"$@\" >> {}\nsleep 60\n",
        log.display()
    );
    let mut config = config_with_fake_server(&temp, &script);
    config.settings.approval_model = Some(FALLBACK_MODEL_KEY.to_string());
    let mut supervisor = Supervisor::new(config, None);
    supervisor.maintain_approval_sidecar("test");
    assert!(supervisor.approval.child.is_none());
    assert!(!log.exists());
}

#[test]
fn unload_stops_the_model_without_booting_a_fallback() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("fake.log");
    let script = format!(
        "#!/usr/bin/env bash\necho fake >> {}\necho 'main: starting the main loop...' >&2\nsleep 60\n",
        log.display()
    );
    let config = config_with_fake_server(&temp, &script);
    let last = temp.join("last-model");
    fs::write(&last, format!("{FALLBACK_MODEL_KEY}\n")).unwrap();
    let mut supervisor = Supervisor::new(config, Some(last.clone()));
    supervisor.start_fallback().unwrap();
    wait_for_file_contains(&log, "fake");

    let outcome = supervisor.unload_outcome().unwrap();

    assert_eq!(outcome.unloaded_model.as_deref(), Some(FALLBACK_MODEL_KEY));
    assert!(supervisor.primary.child.is_none());
    let status = supervisor.status_value();
    assert_eq!(status["state"], "stopped");
    assert!(status["model"].is_null());
    assert_eq!(fs::read_to_string(&log).unwrap().matches("fake").count(), 1);
    assert!(
        last.exists(),
        "unload keeps the last model for the next start"
    );
    assert!(
        supervisor
            .unload_outcome()
            .unwrap()
            .unloaded_model
            .is_none(),
        "unload is idempotent"
    );
}

#[test]
fn start_outcome_leaves_a_running_model_alone() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("fake.log");
    let script = format!(
        "#!/usr/bin/env bash\necho fake >> {}\necho 'main: starting the main loop...' >&2\nsleep 60\n",
        log.display()
    );
    let config = config_with_fake_server(&temp, &script);
    let mut supervisor = Supervisor::new(config, None);
    let request = fallback_request(&supervisor.config);
    let first = supervisor
        .start_outcome(request.clone(), EventKind::Started)
        .unwrap();
    wait_for_file_contains(&log, "fake");
    let again = supervisor
        .start_outcome(request, EventKind::Started)
        .unwrap();
    assert_eq!(first.active_model, again.active_model);
    assert_eq!(fs::read_to_string(&log).unwrap().matches("fake").count(), 1);
}

fn leased_supervisor(temp: &TempDir, log: &Path) -> Supervisor {
    let script = format!(
        "#!/usr/bin/env bash\necho fake >> {}\necho 'main: starting the main loop...' >&2\nsleep 60\n",
        log.display()
    );
    let config = config_with_fake_server(temp, &script);
    let supervisor = Supervisor::new(config, None);
    supervisor
        .fake()
        .on_release_sample(|_| Some((Mib::from(2_000), Mib::from(20_000))));
    // The 20 000 MiB the model held are back as soon as it is stopped.
    supervisor.fake().on_free_mib(|| Ok(Mib::from(40_000)));
    supervisor
}

fn launches(log: &Path) -> usize {
    fs::read_to_string(log)
        .map(|log| log.matches("fake").count())
        .unwrap_or(0)
}

fn wait_for_launches(log: &Path, count: usize) {
    wait_until(&format!("{count} launches"), PATIENCE, || {
        launches(log) >= count
    });
}

#[test]
fn lease_unloads_and_resumes_once_the_card_settles() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("fake.log");
    let mut supervisor = leased_supervisor(&temp, &log);
    supervisor.start_fallback().unwrap();
    wait_for_launches(&log, 1);

    let grant = supervisor
        .acquire_gpu_lease("render", Pid::from(std::process::id()), None)
        .unwrap();

    assert_eq!(grant.freed_mib, Mib::from(20_000));
    assert!(supervisor.primary.child.is_none());
    let status = supervisor.status_value();
    assert_eq!(status["lease"]["holders"][0]["holder"], "render");
    let refused = supervisor
        .switch(fallback_request(&supervisor.config), EventKind::Switched)
        .unwrap_err();
    assert!(
        refused.to_string().contains("GPU is lent to render"),
        "{refused}"
    );

    assert!(supervisor.release_gpu_lease(&grant.lease_id));
    supervisor.fake().on_free_mib(|| Ok(Mib::from(40_000)));
    let t0 = Instant::now();
    supervisor.maintain_gpu_lease_at("test", t0);
    assert!(
        supervisor.primary.child.is_none(),
        "must wait for a stable window"
    );
    assert_eq!(
        supervisor.status_value()["lease"]["resume"]["need_mib"],
        21_024
    );
    supervisor.maintain_gpu_lease_at("test", t0 + Duration::from_secs(11));
    assert!(supervisor.primary.child.is_some(), "resumed");
    wait_for_launches(&log, 2);
    assert!(supervisor.status_value()["lease"]["resume"].is_null());
    assert!(supervisor.events_json().contains("lease_resumed"));
}

#[test]
fn a_gone_holder_ends_its_lease_and_the_model_comes_back() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("fake.log");
    let mut supervisor = leased_supervisor(&temp, &log);
    supervisor.start_fallback().unwrap();
    wait_for_launches(&log, 1);
    supervisor
        .acquire_gpu_lease("render", Pid::from(424_242), None)
        .unwrap();
    supervisor.fake().on_holder_alive(|_, _| false);
    supervisor.fake().on_free_mib(|| Ok(Mib::from(40_000)));

    let t0 = Instant::now();
    supervisor.maintain_gpu_lease_at("test", t0);
    assert!(
        supervisor.status_value()["lease"]["holders"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    supervisor.maintain_gpu_lease_at("test", t0 + Duration::from_secs(11));
    assert!(supervisor.primary.child.is_some());
    assert!(supervisor.events_json().contains("lease_holder_gone"));
}

#[test]
fn revoke_resumes_at_once_and_a_lease_without_a_model_resumes_nothing() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("fake.log");
    let mut supervisor = leased_supervisor(&temp, &log);

    let grant = supervisor
        .acquire_gpu_lease("idle-card", Pid::from(std::process::id()), None)
        .unwrap();
    assert_eq!(grant.freed_mib, Mib::from(0));
    supervisor.release_gpu_lease(&grant.lease_id);
    supervisor.fake().on_free_mib(|| Ok(Mib::from(40_000)));
    let t0 = Instant::now();
    supervisor.maintain_gpu_lease_at("test", t0);
    supervisor.maintain_gpu_lease_at("test", t0 + Duration::from_secs(60));
    assert!(supervisor.primary.child.is_none());
    assert_eq!(launches(&log), 0);

    supervisor.start_fallback().unwrap();
    wait_for_launches(&log, 1);
    supervisor
        .acquire_gpu_lease("render", Pid::from(std::process::id()), None)
        .unwrap();
    supervisor.revoke_gpu_leases().unwrap();
    assert!(supervisor.primary.child.is_some());
    wait_for_launches(&log, 2);
}

#[test]
fn resume_gives_up_after_the_deadline_and_stays_idle() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("fake.log");
    let mut supervisor = leased_supervisor(&temp, &log);
    supervisor.start_fallback().unwrap();
    wait_for_launches(&log, 1);
    let grant = supervisor
        .acquire_gpu_lease("render", Pid::from(std::process::id()), None)
        .unwrap();
    supervisor.release_gpu_lease(&grant.lease_id);
    supervisor.fake().on_free_mib(|| Ok(Mib::from(10)));
    let t0 = Instant::now();
    supervisor.maintain_gpu_lease_at("test", t0);
    supervisor.maintain_gpu_lease_at(
        "test",
        t0 + crate::gpu_lease::RESUME_DEADLINE + Duration::from_secs(1),
    );
    assert!(supervisor.primary.child.is_none());
    assert!(supervisor.events_json().contains("lease_resume_gave_up"));
    assert!(supervisor.status_value()["lease"]["resume"].is_null());
}

#[test]
fn starting_a_model_by_hand_cancels_a_pending_resume() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("fake.log");
    let mut supervisor = leased_supervisor(&temp, &log);
    supervisor.start_fallback().unwrap();
    wait_for_launches(&log, 1);
    let grant = supervisor
        .acquire_gpu_lease("render", Pid::from(std::process::id()), None)
        .unwrap();
    supervisor.release_gpu_lease(&grant.lease_id);
    supervisor.start_fallback().unwrap();
    wait_for_launches(&log, 2);
    assert!(supervisor.status_value()["lease"]["resume"].is_null());
    supervisor.fake().on_free_mib(|| Ok(Mib::from(40_000)));
    let t0 = Instant::now();
    supervisor.maintain_gpu_lease_at("test", t0);
    supervisor.maintain_gpu_lease_at("test", t0 + Duration::from_secs(11));
    // negative assertion: bounded observation window
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(launches(&log), 2, "a cancelled resume must not relaunch");
}

#[test]
fn a_new_lease_keeps_a_pending_reload() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("fake.log");
    let mut supervisor = leased_supervisor(&temp, &log);
    supervisor.start_fallback().unwrap();
    wait_for_launches(&log, 1);
    let first = supervisor
        .acquire_gpu_lease("job-1", Pid::from(std::process::id()), None)
        .unwrap();
    supervisor.release_gpu_lease(&first.lease_id);
    // the next job borrows the card before it settled
    let second = supervisor
        .acquire_gpu_lease("job-2", Pid::from(std::process::id()), None)
        .unwrap();
    assert!(supervisor.status_value()["lease"]["resume"].is_null());
    supervisor.release_gpu_lease(&second.lease_id);
    assert_eq!(
        supervisor.status_value()["lease"]["resume"]["need_mib"],
        21_024,
        "the model from before job 1 must still come back"
    );
    supervisor.fake().on_free_mib(|| Ok(Mib::from(40_000)));
    let t0 = Instant::now();
    supervisor.maintain_gpu_lease_at("test", t0);
    supervisor.maintain_gpu_lease_at("test", t0 + Duration::from_secs(11));
    assert!(supervisor.primary.child.is_some());
    wait_for_launches(&log, 2);
}

#[test]
fn unload_cancels_a_pending_reload() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("fake.log");
    let mut supervisor = leased_supervisor(&temp, &log);
    supervisor.start_fallback().unwrap();
    wait_for_launches(&log, 1);
    let grant = supervisor
        .acquire_gpu_lease("job", Pid::from(std::process::id()), None)
        .unwrap();
    supervisor.release_gpu_lease(&grant.lease_id);
    assert!(!supervisor.status_value()["lease"]["resume"].is_null());

    supervisor.unload_outcome().unwrap();

    assert!(supervisor.status_value()["lease"]["resume"].is_null());
    supervisor.fake().on_free_mib(|| Ok(Mib::from(40_000)));
    let t0 = Instant::now();
    supervisor.maintain_gpu_lease_at("test", t0);
    supervisor.maintain_gpu_lease_at("test", t0 + Duration::from_secs(11));
    // negative assertion: bounded observation window
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(launches(&log), 1, "a cancelled reload must not launch");
    assert!(supervisor.events_json().contains("lease_resume_cancelled"));
}

/// The cached model list and statistics are rebuilt only when something they
/// read changed.
mod models_cache_tests {
    use super::*;

    /// One telemetry observation with tokens in it: the history gains a
    /// sample (revision and persistence `dirty` move).
    fn record_one_sample(supervisor: &mut Supervisor) {
        let PerformanceObservationStart::Observe(request) =
            supervisor.begin_performance_observation()
        else {
            panic!("running telemetry observation");
        };
        supervisor.complete_performance_observation(request.observe(|_, _| {
                Ok("llamacpp:prompt_tokens_total 10\nllamacpp:prompt_seconds_total 1\nllamacpp:tokens_predicted_total 5\nllamacpp:tokens_predicted_seconds_total 1\n".to_string())
            }));
    }

    fn default_model_key(config: &Config) -> String {
        config
            .model(&config.settings.default_model)
            .unwrap()
            .key
            .clone()
    }

    fn stats_of(supervisor: &Supervisor) -> serde_json::Value {
        serde_json::from_str(&supervisor.stats_json()).unwrap()
    }

    fn stats_row<'a>(stats: &'a serde_json::Value, key: &str) -> &'a serde_json::Value {
        stats["models"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["model"] == key)
            .unwrap()
    }

    fn without_stamp(mut stats: serde_json::Value) -> serde_json::Value {
        stats.as_object_mut().unwrap().remove("generated_at_ms");
        stats
    }

    fn row<'a>(value: &'a serde_json::Value, key: &str) -> &'a serde_json::Value {
        value["models"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["key"] == key)
            .unwrap()
    }

    #[test]
    fn models_json_is_rebuilt_only_when_its_inputs_change() {
        let temp = TempDir::new("supervisor");
        let supervisor = Supervisor::new(
            config_with_fake_server(&temp, &ready_script(&temp.join("fake.log"))),
            None,
        );
        let first = supervisor.models_json();
        let builds = supervisor.models_builds_for_test();
        for _ in 0..20 {
            assert_eq!(supervisor.models_json(), first);
        }
        assert_eq!(
            supervisor.models_builds_for_test(),
            builds,
            "same key must reuse the cache"
        );
        supervisor
            .performance
            .model_history()
            .bump_revision_for_test();
        let _ = supervisor.models_json();
        assert_eq!(supervisor.models_builds_for_test(), builds + 1);
    }

    #[test]
    fn models_revision_moves_only_on_content_change() {
        let temp = TempDir::new("supervisor");
        let supervisor = Supervisor::new(
            config_with_fake_server(&temp, &ready_script(&temp.join("fake.log"))),
            None,
        );
        let r0 = supervisor.models_revision();
        supervisor
            .performance
            .model_history()
            .bump_revision_for_test(); // rebuild, same content
        let _ = supervisor.models_json();
        assert_eq!(supervisor.models_revision(), r0);
        let missing = supervisor.config.model("dense-test").unwrap();
        fs::remove_file(supervisor.config.settings.model_dir.join(&missing.file)).unwrap();
        supervisor.expire_availability_for_test();
        let _ = supervisor.models_json();
        assert_eq!(supervisor.models_revision(), r0 + 1);
    }

    #[test]
    fn control_snapshot_carries_the_cached_list_and_its_revision() {
        let temp = TempDir::new("supervisor");
        let supervisor = Supervisor::new(
            config_with_fake_server(&temp, &ready_script(&temp.join("fake.log"))),
            None,
        );
        let snapshot = supervisor.control_snapshot();
        assert_eq!(snapshot.models_revision, supervisor.models_revision());
        assert_eq!(
            snapshot.models,
            serde_json::from_str(&supervisor.models_json()).unwrap()
        );
    }

    #[test]
    fn a_replaced_config_is_never_served_from_the_old_cache() {
        let temp = TempDir::new("supervisor");
        let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
        let mut supervisor = Supervisor::new(config.clone(), None);
        let before = supervisor.models_json();
        let r0 = supervisor.models_revision();
        let mut edited = config;
        edited.models[0].display_name = "Renamed entry".into();
        let key = edited.models[0].key.clone();
        supervisor.replace_config(edited).unwrap();
        let after: serde_json::Value = serde_json::from_str(&supervisor.models_json()).unwrap();
        assert_ne!(supervisor.models_json(), before);
        assert_eq!(row(&after, &key)["display_name"], "Renamed entry");
        assert_eq!(supervisor.models_revision(), r0 + 1);
    }

    #[test]
    fn a_history_flush_shows_in_the_cached_persistence_view() {
        let temp = TempDir::new("supervisor");
        // One availability window for the whole test, with the history in a state directory.
        let mut supervisor = Supervisor::with_host(
            config_with_fake_server(&temp, &ready_script(&temp.join("fake.log"))),
            None,
            false,
            Some(temp.join("state")),
            FakeHost::default().host(),
        );
        supervisor.start_fallback().unwrap();
        record_one_sample(&mut supervisor);
        let dirty: serde_json::Value = serde_json::from_str(&supervisor.models_json()).unwrap();
        assert_eq!(dirty["history_persistence"]["dirty"], true);
        let revision = supervisor.performance.model_history().revision();

        supervisor
            .performance
            .model_history()
            .flush(true, crate::clock::unix_ms())
            .unwrap();

        assert_eq!(
            supervisor.performance.model_history().revision(),
            revision,
            "a flush records no sample"
        );
        let saved: serde_json::Value = serde_json::from_str(&supervisor.models_json()).unwrap();
        assert_eq!(saved["history_persistence"]["dirty"], false);
        assert!(saved["history_persistence"]["last_saved_ms"].is_number());
        supervisor.shutdown();
    }

    #[test]
    fn a_history_error_reaches_the_cached_rows() {
        let temp = TempDir::new("supervisor");
        let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
        let key = config
            .model(&config.settings.default_model)
            .unwrap()
            .key
            .clone();
        let mut supervisor = Supervisor::new(config, None);
        supervisor.start_fallback().unwrap();
        let before: serde_json::Value = serde_json::from_str(&supervisor.models_json()).unwrap();
        assert_ne!(
            row(&before, &key)["performance_history"]["status"],
            "unavailable"
        );

        supervisor
            .performance
            .set_history_error(HistoryError::CounterOverflow(Counter::Sessions).into());

        let after: serde_json::Value = serde_json::from_str(&supervisor.models_json()).unwrap();
        assert_eq!(
            row(&after, &key)["performance_history"]["status"],
            "unavailable"
        );
        supervisor.shutdown();
    }

    #[test]
    fn starting_and_stopping_a_model_refreshes_the_cached_profile_source() {
        let temp = TempDir::new("supervisor");
        let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
        let key = config
            .model(&config.settings.default_model)
            .unwrap()
            .key
            .clone();
        let mut supervisor = Supervisor::new(config, None);
        let idle: serde_json::Value = serde_json::from_str(&supervisor.models_json()).unwrap();
        let idle_source = row(&idle, &key)["performance_history"]["profile"]["source"].clone();
        let r0 = supervisor.models_revision();
        supervisor.start_fallback().unwrap();
        let running: serde_json::Value = serde_json::from_str(&supervisor.models_json()).unwrap();
        assert_eq!(
            row(&running, &key)["performance_history"]["profile"]["source"],
            "active"
        );
        assert_ne!(idle_source, "active");
        assert!(supervisor.models_revision() > r0);
        supervisor.shutdown();
        let stopped: serde_json::Value = serde_json::from_str(&supervisor.models_json()).unwrap();
        assert_eq!(
            row(&stopped, &key)["performance_history"]["profile"]["source"],
            idle_source
        );
    }

    #[test]
    fn stats_json_is_rebuilt_only_when_its_inputs_change() {
        let temp = TempDir::new("supervisor");
        let supervisor = Supervisor::new(
            config_with_fake_server(&temp, &ready_script(&temp.join("fake.log"))),
            None,
        );
        let first = without_stamp(stats_of(&supervisor));
        let builds = supervisor.stats_builds_for_test();
        assert_eq!(builds, 1);
        for _ in 0..20 {
            assert_eq!(without_stamp(stats_of(&supervisor)), first);
        }
        assert_eq!(
            supervisor.stats_builds_for_test(),
            builds,
            "same key must reuse the cache"
        );
        supervisor
            .performance
            .model_history()
            .bump_revision_for_test();
        assert_eq!(without_stamp(stats_of(&supervisor)), first);
        assert_eq!(supervisor.stats_builds_for_test(), builds + 1);
    }

    #[test]
    fn cached_stats_are_stamped_fresh_on_every_read() {
        let temp = TempDir::new("supervisor");
        let supervisor = Supervisor::new(
            config_with_fake_server(&temp, &ready_script(&temp.join("fake.log"))),
            None,
        );
        let first = stats_of(&supervisor)["generated_at_ms"].as_u64().unwrap();
        std::thread::sleep(Duration::from_millis(5));
        let second = stats_of(&supervisor)["generated_at_ms"].as_u64().unwrap();
        assert!(second > first, "{second} should be after {first}");
        assert_eq!(supervisor.stats_builds_for_test(), 1);
    }

    #[test]
    fn control_snapshot_carries_the_cached_statistics() {
        let temp = TempDir::new("supervisor");
        let supervisor = Supervisor::new(
            config_with_fake_server(&temp, &ready_script(&temp.join("fake.log"))),
            None,
        );
        let snapshot = supervisor.control_snapshot();
        assert_eq!(
            without_stamp(crate::protocol::to_value(&snapshot.stats)),
            without_stamp(stats_of(&supervisor))
        );
        assert_eq!(supervisor.stats_builds_for_test(), 1);
    }

    #[test]
    fn a_replaced_config_is_never_served_from_the_old_stats() {
        let temp = TempDir::new("supervisor");
        let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
        let mut supervisor = Supervisor::new(config.clone(), None);
        let rows = stats_of(&supervisor)["models"].as_array().unwrap().len();
        let mut edited = config;
        let mut extra = edited.models[0].clone();
        extra.key = "extra-entry".into();
        edited.models.push(extra);
        supervisor.replace_config(edited).unwrap();
        let after = stats_of(&supervisor);
        assert_eq!(after["models"].as_array().unwrap().len(), rows + 1);
        assert_eq!(stats_row(&after, "extra-entry")["model"], "extra-entry");
    }

    #[test]
    fn stats_follow_a_changed_model_file_once_the_availability_window_ends() {
        let temp = TempDir::new("supervisor");
        let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
        let key = default_model_key(&config);
        let model = config.model(&key).unwrap();
        let artifact = config.settings.model_dir.join(&model.file);
        let supervisor = Supervisor::new(config, None);
        let profile_id =
            |stats: &serde_json::Value| stats_row(stats, &key)["profile"]["id"].clone();
        let before = profile_id(&stats_of(&supervisor));

        fs::write(&artifact, "a different set of weights").unwrap();
        assert_eq!(
            profile_id(&stats_of(&supervisor)),
            before,
            "inside the window the cached answer stands"
        );
        supervisor.expire_availability_for_test();

        assert_ne!(profile_id(&stats_of(&supervisor)), before);
    }

    #[test]
    fn a_history_flush_shows_in_the_cached_stats_persistence() {
        let temp = TempDir::new("supervisor");
        // One availability window for the whole test, with the history in a state directory.
        let mut supervisor = Supervisor::with_host(
            config_with_fake_server(&temp, &ready_script(&temp.join("fake.log"))),
            None,
            false,
            Some(temp.join("state")),
            FakeHost::default().host(),
        );
        supervisor.start_fallback().unwrap();
        record_one_sample(&mut supervisor);
        assert_eq!(stats_of(&supervisor)["persistence"]["dirty"], true);
        let revision = supervisor.performance.model_history().revision();

        supervisor
            .performance
            .model_history()
            .flush(true, crate::clock::unix_ms())
            .unwrap();

        assert_eq!(supervisor.performance.model_history().revision(), revision);
        let saved = stats_of(&supervisor);
        assert_eq!(saved["persistence"]["dirty"], false);
        assert!(saved["persistence"]["last_saved_ms"].is_number());
        supervisor.shutdown();
    }

    #[test]
    fn starting_and_stopping_a_model_refreshes_the_cached_stats_profile_source() {
        let temp = TempDir::new("supervisor");
        let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
        let key = default_model_key(&config);
        let mut supervisor = Supervisor::new(config, None);
        let idle = stats_row(&stats_of(&supervisor), &key)["profile"]["source"].clone();
        assert_ne!(idle, "active");

        supervisor.start_fallback().unwrap();
        assert_eq!(
            stats_row(&stats_of(&supervisor), &key)["profile"]["source"],
            "active"
        );

        supervisor.shutdown();
        assert_eq!(
            stats_row(&stats_of(&supervisor), &key)["profile"]["source"],
            idle
        );
    }

    #[test]
    fn a_history_error_reaches_the_cached_stats() {
        let temp = TempDir::new("supervisor");
        let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
        let key = default_model_key(&config);
        let mut supervisor = Supervisor::new(config, None);
        supervisor.start_fallback().unwrap();
        assert_ne!(
            stats_row(&stats_of(&supervisor), &key)["status"],
            "unavailable"
        );

        supervisor
            .performance
            .set_history_error(HistoryError::CounterOverflow(Counter::Sessions).into());

        assert_eq!(
            stats_row(&stats_of(&supervisor), &key)["status"],
            "unavailable"
        );
        supervisor.shutdown();
    }

    #[test]
    fn relaunching_the_same_model_with_other_args_shows_the_new_profile_at_once() {
        let temp = TempDir::new("supervisor");
        let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
        let key = default_model_key(&config);
        let mut supervisor = Supervisor::new(config, None);
        let launch = |context: &str| LaunchRequest {
            model: key.clone(),
            preset: "balanced".to_string(),
            port: Some(Port::from(0)),
            extra_args: vec!["--ctx-size".to_string(), context.to_string()],
        };
        let served = |supervisor: &Supervisor| {
            let models: serde_json::Value =
                serde_json::from_str(&supervisor.models_json()).unwrap();
            (
                row(&models, &key)["performance_history"]["profile"].clone(),
                stats_row(&stats_of(supervisor), &key)["profile"].clone(),
            )
        };

        supervisor
            .switch(launch("4096"), EventKind::Switched)
            .unwrap();
        let (models_first, stats_first) = served(&supervisor);
        // Nothing reads a snapshot between the two launches, and the model
        // history does not move when a session starts.
        supervisor
            .switch(launch("8192"), EventKind::Switched)
            .unwrap();
        let (models_second, stats_second) = served(&supervisor);

        assert_ne!(models_first["id"], models_second["id"]);
        assert_ne!(models_first["label"], models_second["label"]);
        assert_eq!(models_second["source"], "active");
        assert_ne!(stats_first["id"], stats_second["id"]);
        assert_eq!(stats_second["id"], models_second["id"]);
        supervisor.shutdown();
    }

    #[test]
    fn the_first_models_revision_of_each_process_is_seeded_from_the_clock() {
        let temp = TempDir::new("supervisor");
        let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
        let before = crate::clock::unix_ms();
        let first = Supervisor::new(config.clone(), None);
        let first_revision = first.models_revision();
        std::thread::sleep(Duration::from_millis(2));
        let second = Supervisor::new(config, None);
        let second_revision = second.models_revision();

        assert!(first_revision >= before, "{first_revision} < {before}");
        assert!(
            second_revision > first_revision,
            "a restarted daemon must not reuse a revision a client may hold"
        );
        // Seeding does not make the revision move without a content change.
        first.performance.model_history().bump_revision_for_test();
        assert_eq!(first.models_revision(), first_revision);
    }
}

/// The peak VRAM a model was seen holding is part of its `/models` row,
/// with or without a speed measurement.
mod peak_vram_view_tests {
    use super::*;

    fn row_of(supervisor: &Supervisor, key: &str) -> serde_json::Value {
        let models: serde_json::Value = serde_json::from_str(&supervisor.models_json()).unwrap();
        models["models"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["key"] == key)
            .unwrap()["performance_history"]
            .clone()
    }

    #[test]
    fn models_json_exposes_peak_vram_even_when_unmeasured() {
        let temp = TempDir::new("supervisor");
        let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
        let key = config
            .model(&config.settings.default_model)
            .unwrap()
            .key
            .clone();
        let mut supervisor = Supervisor::new(config, None);

        let idle = row_of(&supervisor, &key);
        assert_eq!(idle["status"], "unmeasured");
        assert!(idle["peak_vram_mib"].is_null(), "{idle}");
        assert!(idle.get("peak_vram_mib").is_some(), "null, not absent");

        supervisor.start_fallback().unwrap();
        supervisor
            .performance
            .model_history()
            .record_peak_vram(20_000);
        supervisor
            .performance
            .model_history()
            .record_peak_vram(27_900);
        supervisor
            .performance
            .model_history()
            .record_peak_vram(25_000);
        let running = row_of(&supervisor, &key);
        assert_eq!(running["peak_vram_mib"], 27_900);
        assert_eq!(running["status"], "unmeasured", "a peak is not a speed");
        assert!(running["history"].is_null());

        let stats: serde_json::Value = serde_json::from_str(&supervisor.stats_json()).unwrap();
        let profile = &stats["profiles"][0];
        assert_eq!(profile["peak_vram_mib"], 27_900);
        assert_eq!(profile["profile_id"], running["profile"]["id"]);

        let PerformanceObservationStart::Observe(request) =
            supervisor.begin_performance_observation()
        else {
            panic!("running telemetry observation");
        };
        supervisor.complete_performance_observation(request.observe(|_, _| {
                Ok("llamacpp:prompt_tokens_total 10\nllamacpp:prompt_seconds_total 1\nllamacpp:tokens_predicted_total 5\nllamacpp:tokens_predicted_seconds_total 1\n".to_string())
            }));
        let measured = row_of(&supervisor, &key);
        assert_eq!(measured["status"], "measured");
        assert_eq!(measured["peak_vram_mib"], 27_900);
        assert_eq!(measured["history"]["sessions"], 1);
        supervisor.shutdown();
    }
}
