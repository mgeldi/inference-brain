//! Deterministic synthetic `/dashboard` payloads from `scripts/generate-tui-fixtures.py`.
//! No fixture is a measured benchmark or an anonymised live capture. The artificial
//! clock is 2030-01-01 12:00 UTC; history is 720 invented five-second samples.
//! The states cover llama.cpp slots, a finished request, native scheduler rates,
//! loading with optional progress, GPU leases, crashes and old-daemon compatibility.

use super::data::{inference_activity, model_rows};
use super::*;
use crate::protocol::models::Availability;
use serde_json::{Value, json};

const RUNNING: &str = include_str!("../../tests/fixtures/tui/running.json");
const RUNNING_READY: &str = include_str!("../../tests/fixtures/tui/running-ready.json");
const RUNNING_NINFER: &str = include_str!("../../tests/fixtures/tui/running-ninfer.json");
const RUNNING_GATEWAY_ONLY: &str =
    include_str!("../../tests/fixtures/tui/running-gateway-only.json");
const LOADING: &str = include_str!("../../tests/fixtures/tui/loading.json");
const LOADING_NOPROGRESS: &str = include_str!("../../tests/fixtures/tui/loading-noprogress.json");
const LOADING_NOPEAK: &str = include_str!("../../tests/fixtures/tui/loading-nopeak.json");
const LENT: &str = include_str!("../../tests/fixtures/tui/lent.json");
const CRASHED: &str = include_str!("../../tests/fixtures/tui/crashed.json");
const IDLE: &str = include_str!("../../tests/fixtures/tui/idle.json");
const OLD_DAEMON: &str = include_str!("../../tests/fixtures/tui/old-daemon.json");
const HISTORY: &str = include_str!("../../tests/fixtures/tui/telemetry-history.json");

const DASHBOARDS: [(&str, &str); 11] = [
    ("running", RUNNING),
    ("running-ready", RUNNING_READY),
    ("running-ninfer", RUNNING_NINFER),
    ("running-gateway-only", RUNNING_GATEWAY_ONLY),
    ("loading", LOADING),
    ("loading-noprogress", LOADING_NOPROGRESS),
    ("loading-nopeak", LOADING_NOPEAK),
    ("lent", LENT),
    ("crashed", CRASHED),
    ("idle", IDLE),
    ("old-daemon", OLD_DAEMON),
];

/// The fixtures with a model up and its telemetry observed, and the slots each has.
const RUNNINGS: [(&str, &str, usize); 4] = [
    ("running", RUNNING, 1),
    ("running-ready", RUNNING_READY, 1),
    ("running-ninfer", RUNNING_NINFER, 0),
    ("old-daemon", OLD_DAEMON, 1),
];

/// The three that come from a daemon with the backend tasks' fields.
const CURRENT_RUNNINGS: [(&str, &str); 3] = [
    ("running", RUNNING),
    ("running-ready", RUNNING_READY),
    ("running-ninfer", RUNNING_NINFER),
];

fn value(body: &str) -> Value {
    serde_json::from_str(body).expect("a fixture is valid JSON")
}

fn ingested(body: &str) -> AppState {
    let mut state = AppState::loading();
    state.ingest(DashboardData::from_dashboard(body));
    state
}

/// Why a part of the dashboard did not decode, if it did not.
fn failure<T>(part: &Fetch<T>) -> Option<&str> {
    match part {
        Fetch::Failed(message) | Fetch::Unreadable(message) => Some(message),
        Fetch::NotFetched | Fetch::Loaded(_) => None,
    }
}

fn identity() -> PrimaryIdentity {
    PrimaryIdentity {
        model: "example-27b-awq".into(),
        pid: 4242,
    }
}

#[test]
fn a_dashboard_that_is_not_json_is_rejected_in_the_words_of_the_parser() {
    let error = validate_dashboard_telemetry("plain text").unwrap_err();

    assert!(matches!(error, DashboardRejection::NotJson(_)), "{error:?}");
    assert_eq!(error.to_string(), "expected value at line 1 column 1");
}

#[test]
fn every_fixture_ingests_and_passes_validate_dashboard_telemetry() {
    for (name, body) in DASHBOARDS {
        validate_dashboard_telemetry(body).unwrap_or_else(|error| panic!("{name}: {error}"));
        let data = DashboardData::from_dashboard(body);
        for (component, failure) in [
            ("status", failure(&data.status)),
            ("models", failure(&data.models)),
            ("events", failure(&data.events)),
            ("runtime", failure(&data.runtime)),
            ("telemetry", failure(&data.telemetry)),
            ("gpu", failure(&data.gpu)),
            ("context_probe", failure(&data.context_probe)),
            ("transition", failure(&data.transition)),
        ] {
            assert_eq!(failure, None, "{name}: {component} did not decode");
        }
        let state = ingested(body);
        assert_ne!(
            state.performance.error.as_ref().map(|error| &error.code),
            Some(&PerformanceErrorCode::Resync),
            "{name}: identity guard rejected the telemetry"
        );
        assert!(
            !model_rows(&state.data.models).is_empty(),
            "{name}: no models"
        );
    }
}

#[test]
fn running_fixtures_agree_on_the_primary_across_status_runtime_and_telemetry() {
    for (name, body, slots) in RUNNINGS {
        let state = ingested(body);
        assert_eq!(
            status_primary_identity(&state.data.status),
            Some(identity()),
            "{name}: status"
        );
        assert_eq!(
            runtime_primary_identity(&state.data.runtime),
            Some(identity()),
            "{name}: runtime"
        );
        assert!(
            state.performance.available && state.performance.error.is_none(),
            "{name}: {:?}",
            state.performance
        );
        assert_eq!(state.performance.model.as_deref(), Some("example-27b-awq"));
        assert_eq!(state.performance.pid, Some(4242));
        assert_eq!(
            state.performance.lifecycle_generation,
            state.data.generation
        );
        assert!(state.data.generation.is_some(), "{name}: no generation");
        assert_eq!(state.slot_overview.slot_count, slots, "{name}: slots kept");
    }
}

#[test]
fn llama_running_has_a_request_in_flight_and_no_live_rate() {
    let fixture = value(RUNNING);
    assert_eq!(fixture["telemetry"]["source"], "llama-cpp-metrics");
    assert_eq!(fixture["runtime"]["slots_error"], Value::Null);
    let running = ingested(RUNNING);
    assert_eq!(running.slot_overview.phase, InferencePhase::Decode);
    assert_eq!(running.slot_overview.task, Some(42));
    assert_eq!(running.slot_overview.input_tokens, Some(8_192));
    assert_eq!(running.slot_overview.input_cached_tokens, Some(6_144));
    assert_eq!(running.slot_overview.generated_tokens, Some(64));
    assert_eq!(running.slot_overview.remaining_tokens, Some(8_128));
    assert_eq!(running.slot_overview.context_max, Some(262_144));
    let current = &running.performance.current;
    assert_eq!(current.processing_requests, Some(1));
    assert_eq!(current.queued_requests, Some(0));
    assert_eq!(
        current.phase.as_deref(),
        Some("processing"),
        "llama.cpp cannot tell prefill from decode"
    );
    assert_eq!(current.decode_tps, None, "llama.cpp keeps no live rate");
    assert_eq!(current.prompt_tps, None);
    assert_eq!(running.performance.totals.draft_backend, None);
}

#[test]
fn ready_is_the_same_daemon_a_moment_later_with_the_request_done() {
    let ready = ingested(RUNNING_READY);
    assert_eq!(ready.slot_overview.phase, InferencePhase::Idle);
    assert_eq!(ready.performance.current.processing_requests, Some(0));
    assert_eq!(ready.performance.current.phase.as_deref(), Some("idle"));
    assert_eq!(ready.performance.current.decode_tps, None);
    let (running, ready) = (value(RUNNING), value(RUNNING_READY));
    assert_eq!(
        ready["sampled_at_ms"].as_u64().unwrap() - running["sampled_at_ms"].as_u64().unwrap(),
        1_200
    );
    // The ring is the running one with the request that just ended in front of it.
    let (before, after) = (
        running["telemetry"]["recent_requests"].as_array().unwrap(),
        ready["telemetry"]["recent_requests"].as_array().unwrap(),
    );
    assert_eq!(after.len(), 32);
    assert_eq!(after[1..], before[..31]);
    // The generated completed request has an 8k prompt, 75% cached, and 65 output tokens.
    assert_eq!(
        after[0],
        json!({
            "ended_ms": 1_893_499_200_200u64, "prompt_tokens": 8_192, "cached_tokens": 6_144,
            "output_tokens": 65, "ttft_ms": 1_000, "decode_tps": 128.0, "duration_ms": 2_100,
            "approximate": true
        })
    );
    // Same models at the same moment, so the list has the same revision.
    assert_eq!(running["models"], ready["models"]);
    assert_eq!(running["models_revision"], ready["models_revision"]);
    assert_eq!(running["events"], ready["events"]);
    assert_eq!(
        running["telemetry"]["window_1h"],
        ready["telemetry"]["window_1h"]
    );
}

#[test]
fn ninfer_running_has_no_slots_and_the_schedulers_live_rate() {
    let fixture = value(RUNNING_NINFER);
    assert_eq!(fixture["telemetry"]["source"], "ninfer-request-log");
    assert_eq!(fixture["runtime"]["slots"], json!([]));
    assert_eq!(fixture["runtime"]["slots_error"], Value::Null);
    assert!(fixture["runtime"]["primary"]["mode"].is_null(), "no modes");
    let startup = &fixture["status"]["startup"];
    assert_eq!(startup["state"], "ready");
    assert_eq!(startup["last_marker"], "ninfer /health ready");
    assert!(startup["main_loop_ms"].is_null() && startup["prompt_cache"].is_null());

    let state = ingested(RUNNING_NINFER);
    assert_eq!(state.slot_overview.slot_count, 0);
    let current = &state.performance.current;
    assert_eq!(current.phase.as_deref(), Some("decode"));
    assert_eq!(current.processing_requests, Some(1));
    assert_eq!(current.queued_requests, Some(0));
    assert_eq!(current.decode_tps, Some(128.0));
    assert_eq!(current.prompt_tps, None, "nothing is prefilling");
    let activity = inference_activity(&state.slot_overview, &state.performance);
    assert_eq!(activity.phase, InferencePhase::Decode);
    assert_eq!(activity.decode_tps, Some(128.0));

    // A request is in the counters once it is done: no tokens of the one in flight, and the
    // first token of each belongs to its prefill.
    let totals = &state.performance.totals;
    assert_eq!(totals.draft_backend.as_deref(), Some("dflash2"));
    let generated = totals.generated_tokens.unwrap();
    let newest = value(HISTORY)["samples"][719]["generated"]
        .as_u64()
        .unwrap();
    assert!(
        (1..1_250).contains(&(newest - generated)),
        "{newest} {generated}"
    );
    let work = fixture["telemetry"]["totals"]["decode_work_tokens"]
        .as_u64()
        .unwrap();
    assert!(work < generated);

    let rows = model_rows(&state.data.models);
    let kinds = |key: &str| {
        let models = fixture["models"]["models"].as_array().unwrap();
        models.iter().find(|model| model["key"] == key).unwrap()["backend_kind"].clone()
    };
    assert_eq!(rows.len(), 8);
    assert_eq!(kinds("example-27b-awq"), "ninfer");
    assert_eq!(kinds("example-27b-mtp"), "ninfer");
    assert_eq!(kinds("example-flash-262k"), "llama-cpp");
}

#[test]
fn recent_requests_are_exact_on_ninfer_and_inferred_on_llama() {
    for (name, body) in CURRENT_RUNNINGS {
        let exact = name == "running-ninfer";
        let fixture = value(body);
        let requests = fixture["telemetry"]["recent_requests"].as_array().unwrap();
        assert_eq!(requests.len(), 32, "{name}: the ring is full");
        let ended = requests
            .iter()
            .map(|r| r["ended_ms"].as_u64().unwrap())
            .collect::<Vec<_>>();
        assert!(
            ended.windows(2).all(|pair| pair[0] > pair[1]),
            "{name}: newest first"
        );
        for request in requests {
            let mut keys = request
                .as_object()
                .unwrap()
                .keys()
                .cloned()
                .collect::<Vec<_>>();
            keys.sort();
            // The keys of one record: an engine that times the reading of a prompt for the request
            // (`prompt_ms`) says so; one whose requests the plane inferred from its slots does not,
            // and a reader falls back to `ttft_ms` for that request and marks the speed approximate.
            let mut expected = vec![
                "approximate",
                "cached_tokens",
                "decode_tps",
                "duration_ms",
                "ended_ms",
                "output_tokens",
                "prompt_tokens",
                "ttft_ms",
            ];
            if exact {
                expected.push("prompt_ms");
            }
            expected.sort();
            assert_eq!(keys, expected, "{name}: {request}");
            assert_eq!(request["approximate"], !exact, "{name}: {request}");
            let (prompt, cached) = (
                request["prompt_tokens"].as_u64().unwrap(),
                request["cached_tokens"].as_u64().unwrap(),
            );
            assert!(cached <= prompt, "{name}: {request}");
            let out = request["output_tokens"].as_u64().unwrap();
            let ttft = request["ttft_ms"].as_f64();
            let rate = request["decode_tps"].as_f64();
            // The request lasted at least until its first token and then its output at the stated speed.
            let floor = ttft.unwrap_or(0.0) + rate.map_or(0.0, |rate| out as f64 / rate * 1000.0);
            let duration = request["duration_ms"].as_f64().unwrap();
            assert!(
                duration >= floor,
                "{name}: {duration} < {floor} in {request}"
            );
            if out == 0 {
                assert!(ttft.is_none() && rate.is_none(), "{name}: {request}");
            }
            if exact && out > 0 {
                assert!(
                    ttft.is_some(),
                    "{name}: an exact record has its first token: {request}"
                );
            }
        }
        // A request nobody got a token from is in each ring, and llama.cpp's also has some it saw
        // only once they were decoding.
        assert!(requests.iter().any(|r| r["output_tokens"] == 0), "{name}");
        let unseen = requests
            .iter()
            .filter(|r| r["output_tokens"] != 0 && r["ttft_ms"].is_null())
            .count();
        assert_eq!(unseen > 0, !exact, "{name}");
    }
}

#[test]
fn loading_fixtures_differ_in_startup_progress() {
    let (full, none, nopeak) = (
        value(LOADING),
        value(LOADING_NOPROGRESS),
        value(LOADING_NOPEAK),
    );
    for fixture in [&full, &none, &nopeak] {
        assert_eq!(fixture["status"]["state"], "running");
        assert_eq!(fixture["status"]["startup"]["state"], "starting");
        assert_eq!(fixture["transition"]["phase"], "loading");
        assert_eq!(fixture["telemetry"]["available"], false);
    }
    // Every key of `progress` is optional: the recorded peak needs a measured model, the read rate two
    // samples of the process's I/O.
    assert_eq!(
        full["status"]["startup"]["progress"],
        json!({
            "vram_mib": 8_192,
            "expected_mib": 16_384,
            "read_bytes": 4_294_967_296u64,
            "read_bytes_per_s": 1_073_741_824u64,
        })
    );
    assert_eq!(
        nopeak["status"]["startup"]["progress"],
        json!({"vram_mib": 4_096, "read_bytes": 2_147_483_648u64})
    );
    assert!(
        none["status"]["startup"]
            .as_object()
            .is_some_and(|startup| !startup.contains_key("progress"))
    );
    assert!(!status_model_ready(&ingested(LOADING).data.status));
    // `expected_mib` is the model's recorded peak; the never-measured model has none to give.
    let peak = |fixture: &Value| {
        fixture["models"]["models"][0]["performance_history"]["peak_vram_mib"].clone()
    };
    assert_eq!(
        peak(&full),
        full["status"]["startup"]["progress"]["expected_mib"]
    );
    assert!(peak(&nopeak).is_null());
    assert_eq!(nopeak["models"]["models"][0]["key"], "example-27b-awq");
    assert_eq!(
        nopeak["models"]["models"][0]["performance_history"]["status"],
        "unmeasured"
    );
    // The card shows what the progress says.
    assert_eq!(nopeak["gpu"]["model_memory_mib"], 4_096);
    assert!(none["gpu"]["model_memory_mib"].is_null());
}

#[test]
fn lent_names_its_holder_and_has_no_model() {
    let fixture = value(LENT);
    assert_eq!(fixture["status"]["state"], "stopped");
    assert!(fixture["status"]["model"].is_null());
    let holders = fixture["status"]["lease"]["holders"].as_array().unwrap();
    assert_eq!(holders.len(), 1);
    assert_eq!(holders[0]["holder"], "render-job");
    for key in ["id", "holder", "pid", "reason", "since_ms"] {
        assert!(holders[0].get(key).is_some(), "holder lacks {key}");
    }
    assert!(status_primary_identity(&ingested(LENT).data.status).is_none());
}

#[test]
fn crashed_stayed_stopped_after_an_unexpected_exit() {
    let fixture = value(CRASHED);
    assert_eq!(fixture["status"]["state"], "stopped");
    assert_eq!(fixture["status"]["recovery"]["action"], "stayed_stopped");
    assert_eq!(fixture["status"]["recovery"]["cause"], "unexpected_exit");
    assert_eq!(
        fixture["status"]["recovery"]["failed_model"],
        "example-27b-awq"
    );
    let events = fixture["events"]["events"].as_array().unwrap();
    let exit = events
        .iter()
        .find(|event| event["kind"] == "model_exited_unexpected")
        .expect("the exit is in the event list");
    assert_eq!(exit["severity"], "error");
    assert!(
        exit["message"].as_str().unwrap().contains("status="),
        "the exit status is in the message"
    );
    assert!(fixture["status"]["last_crash_log_dir"].is_string());
}

#[test]
fn idle_lists_five_models_on_disk_and_three_that_are_not() {
    let fixture = value(IDLE);
    assert_eq!(fixture["status"]["state"], "stopped");
    assert!(fixture["status"]["startup"].is_null());
    let rows = model_rows(&ingested(IDLE).data.models);
    assert_eq!(rows.len(), 8);
    assert_eq!(rows.iter().filter(|row| row.available).count(), 5);
    assert_eq!(rows.iter().filter(|row| !row.available).count(), 3);
    for row in rows.iter().filter(|row| !row.available) {
        assert_eq!(row.availability, Availability::Missing, "{}", row.key);
    }
}

#[test]
fn idle_has_a_model_whose_backend_reports_no_speeds() {
    let fixture = value(IDLE);
    let models = fixture["models"]["models"].as_array().unwrap();
    let row = models
        .iter()
        .find(|model| model["key"] == "example-27b-vllm")
        .unwrap();
    assert_eq!(row["backend_kind"], "vllm");
    assert_eq!(row["availability"], "remote");
    assert_eq!(row["available"], true);
    assert!(row["local_path"].is_null());
    let history = &row["performance_history"];
    assert_eq!(history["status"], "unavailable");
    assert_eq!(history["error"]["code"], "telemetry_unsupported_backend");
    assert!(history["history"].is_null());
    assert_eq!(
        history["peak_vram_mib"], 24_576,
        "the card is still measured"
    );
    let parsed = model_rows(&ingested(IDLE).data.models);
    let parsed = parsed
        .iter()
        .find(|model| model.key == "example-27b-vllm")
        .unwrap();
    assert_eq!(parsed.performance_history.status, "unavailable");
    assert_eq!(
        parsed
            .performance_history
            .error
            .as_ref()
            .map(|error| &error.code[..]),
        Some("telemetry_unsupported_backend")
    );
}

#[test]
fn every_fixture_carries_the_same_catalog_names() {
    for (name, body) in DASHBOARDS {
        let keys = model_rows(&ingested(body).data.models)
            .into_iter()
            .map(|row| row.key)
            .collect::<Vec<_>>();
        for wanted in [
            "example-27b-awq",
            "example-27b-mtp",
            "example-flash-262k",
            "example-35b-a3b",
        ] {
            assert!(keys.iter().any(|key| key == wanted), "{name}: {wanted}");
        }
    }
    for body in [RUNNING, RUNNING_NINFER] {
        let rows = model_rows(&ingested(body).data.models);
        let row = |key: &str| rows.iter().find(|row| row.key == key).unwrap();
        assert_eq!(
            row("example-27b-awq").display_name,
            "Example 27B AWQ · 262k"
        );
        assert_eq!(
            row("example-27b-mtp").display_name,
            "Example 27B MTP5 · 200k"
        );
    }
}

const NEWER_GPU_KEYS: [&str; 5] = [
    "graphics_clock_mhz",
    "memory_clock_mhz",
    "throttle",
    "energy_mj",
    "processes",
];

#[test]
fn running_carries_every_field_the_backend_tasks_added() {
    for (name, body) in CURRENT_RUNNINGS {
        let running = value(body);
        for key in NEWER_GPU_KEYS {
            assert!(running["gpu"].get(key).is_some(), "{name}: gpu.{key}");
        }
        let processes = running["gpu"]["processes"].as_array().unwrap();
        let names = processes
            .iter()
            .map(|process| process["name"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(
            names,
            ["model-server", "compositor", "browser-gpu", "shell"]
        );
        assert_eq!(processes[0]["pid"], 4242);
        assert_eq!(processes[0]["is_model"], true);
        assert!(
            processes[1..]
                .iter()
                .all(|process| process["is_model"] == false)
        );
        assert_eq!(running["gpu"]["model_pid"], 4242);
        assert_eq!(
            running["gpu"]["model_memory_mib"], processes[0]["used_mib"],
            "{name}: the model's row is the model's memory"
        );
        assert!(running["models_revision"].is_u64(), "{name}");
        let telemetry = &running["telemetry"];
        assert!(telemetry["energy_since_load_j"].is_number(), "{name}");
        // What went through the machine while requests ran is part of what it used in all.
        let part = |active: &str, whole: &str| {
            let (active, whole) = (telemetry[active].as_f64(), telemetry[whole].as_f64());
            (active.expect("a measured part"), whole.expect("a whole"))
        };
        for (active, whole) in [
            ("active_energy_since_load_j", "energy_since_load_j"),
            ("cpu_active_energy_since_load_j", "cpu_energy_since_load_j"),
        ] {
            let (active, whole) = part(active, whole);
            assert!(
                (0.0..=whole).contains(&active),
                "{name}: {active} of {whole} J"
            );
        }
        let uptime_s = telemetry["uptime_ms"].as_f64().unwrap() / 1000.0;
        let busy_s = telemetry["active_seconds_since_load"].as_f64().unwrap();
        assert!(
            (0.0..=uptime_s).contains(&busy_s),
            "{name}: {busy_s} of {uptime_s} s"
        );
        // The invented CPU counter is exactly 20 W integrated over the artificial uptime.
        let cpu_j = telemetry["cpu_energy_since_load_j"].as_f64().unwrap();
        let uptime_s = telemetry["uptime_ms"].as_f64().unwrap() / 1000.0;
        assert!(
            (19.0..21.0).contains(&(cpu_j / uptime_s)),
            "{name}: {cpu_j} J"
        );
        assert_eq!(running["host"]["cpu_source"], "hwmon", "{name}");
        assert!(running["host"]["cpu_power_w"].is_number(), "{name}");
        let window = telemetry["window_1h"].as_object().unwrap();
        for key in [
            "seconds",
            "prefill_pct",
            "decode_pct",
            "idle_pct",
            "energy_j",
            "generated",
        ] {
            assert!(window.contains_key(key), "{name}: window_1h.{key}");
        }
        let models = running["models"]["models"].as_array().unwrap();
        for model in models {
            assert!(
                model["performance_history"].get("peak_vram_mib").is_some(),
                "{name}: {} lacks peak_vram_mib",
                model["key"]
            );
        }
        let peak = |key: &str| {
            models.iter().find(|model| model["key"] == key).unwrap()["performance_history"]
                ["peak_vram_mib"]
                .as_u64()
        };
        assert_eq!(peak("example-27b-awq"), Some(16_384));
        assert_eq!(peak("example-27b-vllm"), Some(24_576));
        assert_eq!(peak("example-27b-nvfp4-mtp"), None, "nothing recorded");
    }
    let running = value(RUNNING);
    assert_eq!(running["gpu"]["throttle"], json!(["power_cap"]));
    assert_eq!(running["gpu"]["power_draw_w"], 180.0);
    assert_eq!(running["gpu"]["power_limit_w"], 200.0);
}

#[test]
fn old_daemon_has_none_of_them() {
    let old = value(OLD_DAEMON);
    assert!(old.get("models_revision").is_none());
    for key in NEWER_GPU_KEYS {
        assert!(old["gpu"].get(key).is_none(), "gpu.{key}");
    }
    for key in [
        "recent_requests",
        "window_1h",
        "energy_since_load_j",
        "cpu_energy_since_load_j",
    ] {
        assert!(old["telemetry"].get(key).is_none(), "telemetry.{key}");
    }
    assert!(old.get("host").is_none());
    assert!(old["status"]["startup"].get("progress").is_none());
    for model in old["models"]["models"].as_array().unwrap() {
        assert!(
            model["performance_history"].get("peak_vram_mib").is_none(),
            "{} has peak_vram_mib",
            model["key"]
        );
        assert!(
            model.get("runtime_mode_profile").is_none(),
            "{} has runtime_mode_profile",
            model["key"]
        );
    }
    // Everything else is the running payload, so the rest of the screen still fills.
    let running = value(RUNNING);
    for component in ["status", "runtime", "events", "context_probe"] {
        assert!(!old[component].is_null(), "{component}");
    }
    assert_eq!(old["telemetry"]["totals"], running["telemetry"]["totals"]);
    assert_eq!(old["telemetry"]["source"], "llama-cpp-metrics");
    assert_eq!(old["runtime"]["slots"], running["runtime"]["slots"]);
}

/// T-094: every fixture of a daemon that publishes the key says where the loaded model's request
/// figures come from or why they are not read, never neither; the idle fixtures have the idle
/// document and the old daemon none.
#[test]
fn every_fixture_declares_a_source_or_a_reason_for_its_model() {
    for (name, body) in DASHBOARDS {
        let state = ingested(body);
        let status = state.data.status.loaded().expect("the status decodes");
        let published = &status.request_telemetry;
        let loaded = status.model.is_some();
        match (loaded, name) {
            (_, "old-daemon") => assert_eq!(published.model, None, "{name}: no key"),
            (false, _) => assert!(
                published.model.is_none() && published.source.is_none() && published.gap.is_none(),
                "{name}: idle"
            ),
            (true, _) => assert_ne!(
                published.source.is_some(),
                published.gap.is_some(),
                "{name}: a source or a reason, exactly one"
            ),
        }
        if loaded && name != "old-daemon" {
            assert_eq!(published.model, status.model, "{name}");
        }
    }
}

/// The in-flight count and the window counts of a fixture agree with each other: a request in
/// flight was started, and a start in the minute is a start in the ten minutes and the hour.
#[test]
fn the_gateway_counts_of_every_fixture_add_up() {
    for (name, body) in DASHBOARDS {
        let state = ingested(body);
        let counts = state
            .data
            .status
            .loaded()
            .unwrap()
            .request_telemetry
            .gateway;
        assert_eq!(
            counts.in_flight,
            counts.started - counts.finished - counts.failed,
            "{name}"
        );
        assert!(
            counts.started_1m <= counts.started_10m
                && counts.started_10m <= counts.started_1h
                && counts.started_1h <= counts.started,
            "{name}: {counts:?}"
        );
        assert!(counts.usage_answers <= counts.finished, "{name}");
    }
}

#[test]
fn the_gateway_only_fixture_is_a_busy_model_whose_engine_reports_nothing() {
    let state = ingested(RUNNING_GATEWAY_ONLY);
    let status = state.data.status.loaded().unwrap();
    let published = &status.request_telemetry;
    assert_eq!(published.source, None);
    assert_eq!(
        published.gap.as_ref().map(|gap| gap.code.as_str()),
        Some("not_read")
    );
    assert_eq!(published.gateway.in_flight, 2);
    // The engine's own telemetry document is unavailable, and says why.
    assert!(!state.performance.available);
    assert_eq!(
        value(RUNNING_GATEWAY_ONLY)["telemetry"]["error"]["code"],
        "telemetry_unsupported_backend"
    );
}

#[test]
fn only_the_old_daemon_lacks_a_models_revision() {
    // A newer payload names its list's revision so a poll can say `models_rev=N`.
    for (name, body) in DASHBOARDS {
        let has = value(body).get("models_revision").is_some();
        assert_eq!(has, name != "old-daemon", "{name}");
    }
}

#[test]
fn telemetry_history_is_an_hour_of_five_second_samples() {
    let history = value(HISTORY);
    assert_eq!(history["interval_ms"], 5000);
    assert_eq!(history["generation"], value(RUNNING)["generation"]);
    let samples = history["samples"].as_array().unwrap();
    assert_eq!(samples.len(), 720);
    let times = samples
        .iter()
        .map(|sample| sample["t_ms"].as_u64().unwrap())
        .collect::<Vec<_>>();
    assert!(times.windows(2).all(|pair| pair[1] - pair[0] == 5000));
    let keys = |sample: &Value| {
        let mut keys = sample
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        keys.sort();
        keys
    };
    let expected = [
        "decode_s",
        "decode_tps",
        "energy_mj",
        "generated",
        "gpu_util",
        "power_w",
        "prompt_s",
        "prompt_tps",
        "t_ms",
    ];
    assert!(samples.iter().all(|sample| keys(sample) == expected));
    // Served to a tenth; unknown is null, never a zero.
    for sample in samples {
        for key in [
            "prompt_tps",
            "decode_tps",
            "prompt_s",
            "decode_s",
            "power_w",
        ] {
            if let Some(number) = sample[key].as_f64() {
                assert!(
                    (number * 10.0 - (number * 10.0).round()).abs() < 1e-6,
                    "{key} = {number}"
                );
            }
        }
    }
    assert!(
        samples.iter().any(|sample| sample["power_w"].is_null()),
        "a sample the board did not answer for stays unknown"
    );
    // Running totals only grow.
    for key in ["prompt_s", "decode_s", "generated", "energy_mj"] {
        let series = samples
            .iter()
            .filter_map(|sample| sample[key].as_f64())
            .collect::<Vec<_>>();
        assert!(series.windows(2).all(|pair| pair[1] >= pair[0]), "{key}");
    }
    // The newest sample is the running fixtures' moment, and llama.cpp's counters agree with it.
    let newest = samples.last().unwrap();
    for body in [RUNNING, RUNNING_NINFER] {
        assert_eq!(newest["t_ms"], value(body)["sampled_at_ms"]);
    }
    assert_eq!(
        newest["generated"],
        value(RUNNING)["telemetry"]["totals"]["generated_tokens"]
    );
    assert_eq!(newest["power_w"], value(RUNNING)["gpu"]["power_draw_w"]);
}

#[test]
fn window_and_history_tell_the_same_hour() {
    let history = value(HISTORY);
    let samples = history["samples"].as_array().unwrap();
    let (oldest, newest) = (&samples[0], &samples[719]);
    let window = &value(RUNNING)["telemetry"]["window_1h"];
    let seconds =
        (newest["t_ms"].as_u64().unwrap() - oldest["t_ms"].as_u64().unwrap()) as f64 / 1000.0;
    assert_eq!(window["seconds"], json!(seconds));
    let share = |key: &str| {
        (newest[key].as_f64().unwrap() - oldest[key].as_f64().unwrap()) * 100.0 / seconds
    };
    for (field, key) in [("prefill_pct", "prompt_s"), ("decode_pct", "decode_s")] {
        let stated = window[field].as_f64().unwrap();
        assert!(
            (stated - share(key)).abs() < 0.2,
            "{field}: {stated} vs {}",
            share(key)
        );
    }
    let idle = window["idle_pct"].as_f64().unwrap();
    let busy = window["prefill_pct"].as_f64().unwrap() + window["decode_pct"].as_f64().unwrap();
    assert!((idle + busy - 100.0).abs() < 0.01);
    assert_eq!(
        window["generated"].as_u64().unwrap(),
        newest["generated"].as_u64().unwrap() - oldest["generated"].as_u64().unwrap()
    );
}

#[test]
fn fixtures_name_no_real_model_path_or_person() {
    for (name, body) in DASHBOARDS.into_iter().chain([("history", HISTORY)]) {
        let lower = body.to_ascii_lowercase();
        for forbidden in ["/home/", "qwen", "ornith"] {
            assert!(!lower.contains(forbidden), "{name} mentions {forbidden}");
        }
    }
}
