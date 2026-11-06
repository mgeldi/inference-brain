//! The view model against every dashboard fixture: each state's phase, each backend's live
//! numbers, and an old daemon's payload that lacks the newer fields.

use super::derive;
use super::model::{self, HostView, LivePhase, Phase, ViewModel};
use crate::protocol::energy::RateBasis;
use crate::protocol::models::RuntimeModeProfile;
use crate::protocol::status::{StartupState, TransitionPhase};
use crate::telemetry::EventSeverity;
use crate::tui::{AppState, DashboardData, Fetch, ModelStatus, dashboard};
use serde_json::{Value, json};

const RUNNING: &str = include_str!("../../../tests/fixtures/tui/running.json");
const RUNNING_READY: &str = include_str!("../../../tests/fixtures/tui/running-ready.json");
const RUNNING_NINFER: &str = include_str!("../../../tests/fixtures/tui/running-ninfer.json");
const LOADING: &str = include_str!("../../../tests/fixtures/tui/loading.json");
const LOADING_NOPROGRESS: &str =
    include_str!("../../../tests/fixtures/tui/loading-noprogress.json");
const LOADING_NOPEAK: &str = include_str!("../../../tests/fixtures/tui/loading-nopeak.json");
const LENT: &str = include_str!("../../../tests/fixtures/tui/lent.json");
const CRASHED: &str = include_str!("../../../tests/fixtures/tui/crashed.json");
const IDLE: &str = include_str!("../../../tests/fixtures/tui/idle.json");
const OLD_DAEMON: &str = include_str!("../../../tests/fixtures/tui/old-daemon.json");

/// The moment every running fixture describes.
const NOW_MS: u64 = 1_893_499_200_000;

fn ingested(body: &str) -> AppState {
    let mut state = AppState::loading();
    state.ingest(DashboardData::from_dashboard(body));
    state
}

fn view(body: &str) -> ViewModel {
    ViewModel::build(&ingested(body), NOW_MS)
}

/// The fixture with `edit` applied to its JSON first.
fn tweaked(body: &str, edit: impl FnOnce(&mut Value)) -> ViewModel {
    let mut value: Value = serde_json::from_str(body).expect("a fixture is valid JSON");
    edit(&mut value);
    view(&value.to_string())
}

fn phase_name(phase: &Phase) -> &'static str {
    match phase {
        Phase::Connecting => "connecting",
        Phase::Running(_) => "running",
        Phase::Ready => "ready",
        Phase::Loading(_) => "loading",
        Phase::Lent(_) => "lent",
        Phase::Crashed(_) => "crashed",
        Phase::Idle => "idle",
        Phase::Disconnected(_) => "disconnected",
        Phase::Unreadable(_) => "unreadable",
    }
}

fn now_live(model: &ViewModel) -> &model::NowLive {
    match &model.phase {
        Phase::Running(now) => now,
        other => panic!("expected a running phase, got {other:?}"),
    }
}

fn close(actual: Option<f64>, expected: f64) {
    let actual = actual.expect("a value");
    assert!(
        (actual - expected).abs() < 0.01,
        "{actual} is not {expected}"
    );
}

#[test]
fn phase_for_each_fixture() {
    let table = [
        ("running", RUNNING, "running"),
        ("running-ninfer", RUNNING_NINFER, "running"),
        ("running-ready", RUNNING_READY, "ready"),
        ("loading", LOADING, "loading"),
        ("loading-nopeak", LOADING_NOPEAK, "loading"),
        ("loading-noprogress", LOADING_NOPROGRESS, "loading"),
        ("lent", LENT, "lent"),
        ("crashed", CRASHED, "crashed"),
        ("idle", IDLE, "idle"),
        ("old-daemon", OLD_DAEMON, "running"),
    ];
    for (name, body, expected) in table {
        assert_eq!(phase_name(&view(body).phase), expected, "{name}");
    }
}

#[test]
fn a_daemon_that_cannot_be_reached_is_disconnected() {
    let mut state = AppState::loading();
    state.ingest(DashboardData::from_dashboard("not json"));
    let model = ViewModel::build(&state, NOW_MS);
    assert_eq!(
        model.phase,
        Phase::Disconnected("invalid dashboard JSON".to_string())
    );
    assert_eq!(model.gpu, None);
    assert!(model.models.is_empty());
}

#[test]
fn before_the_first_snapshot_the_view_says_it_is_connecting() {
    let model = ViewModel::build(&AppState::loading(), NOW_MS);
    assert_eq!(model.phase, Phase::Connecting);
}

/// A holder as the daemon publishes one.
fn holder() -> Value {
    json!({"id": "l1", "holder": "job", "pid": 1, "reason": null, "since_ms": 5})
}

fn stayed_stopped() -> Value {
    json!({
        "failed_model": "example-27b-awq", "cause": "unexpected_exit",
        "action": "stayed_stopped", "fallback_model": null,
    })
}

#[test]
fn lent_wins_over_crashed_because_a_lease_leaves_the_recovery_record_standing() {
    let model = tweaked(CRASHED, |value| {
        value["status"]["lease"]["holders"] = json!([holder()]);
    });
    assert_eq!(phase_name(&model.phase), "lent");
    // Once the lease is gone the crash shows again.
    assert_eq!(phase_name(&view(CRASHED).phase), "crashed");
    let model = tweaked(LENT, |value| {
        value["status"]["recovery"] = stayed_stopped();
    });
    assert_eq!(phase_name(&model.phase), "lent");
}

#[test]
fn crashed_wins_over_loading() {
    let model = tweaked(LOADING, |value| {
        value["status"]["state"] = json!("crashed");
    });
    assert_eq!(phase_name(&model.phase), "crashed");
    let model = tweaked(LOADING, |value| {
        value["status"]["recovery"] = stayed_stopped();
    });
    assert_eq!(phase_name(&model.phase), "crashed");
}

#[test]
fn lent_wins_over_loading() {
    let model = tweaked(LOADING, |value| {
        value["status"]["lease"]["holders"] = json!([holder()]);
    });
    assert_eq!(phase_name(&model.phase), "lent");
}

#[test]
fn every_switch_phase_the_tray_calls_loading_is_loading_here() {
    // The phases the tray and the control plane call moving: `is_moving` is the one list.
    let moving: Vec<TransitionPhase> = TransitionPhase::KNOWN
        .iter()
        .copied()
        .filter(|phase| phase.is_moving())
        .collect();
    assert_eq!(moving.len(), 6);
    for phase in moving {
        let word = phase.as_str();
        let model = tweaked(RUNNING_READY, |value| {
            value["transition"]["phase"] = json!(word);
            value["transition"]["state"] = json!("running");
            value["transition"]["requested_model"] = json!("example-35b-a3b");
        });
        let Phase::Loading(loading) = &model.phase else {
            panic!("{phase}: {:?}", model.phase);
        };
        assert_eq!(loading.transition_phase, Some(phase));
        assert_eq!(
            loading.target.as_deref(),
            Some("example-35b-a3b"),
            "{phase}"
        );
    }
    // The phases that are not a switch in progress are not loading.
    for phase in ["ready", "idle", "failed"] {
        let model = tweaked(RUNNING_READY, |value| {
            value["transition"]["phase"] = json!(phase);
        });
        assert_eq!(phase_name(&model.phase), "ready", "{phase}");
    }
}

#[test]
fn a_switch_with_no_model_up_yet_is_loading_the_target() {
    // The old model is stopped and the new one is not spawned: `status.model` is null.
    for phase in ["stopping", "releasing_gpu", "spawning"] {
        let model = tweaked(IDLE, |value| {
            value["transition"]["phase"] = json!(phase);
            value["transition"]["state"] = json!("running");
            value["transition"]["requested_model"] = json!("example-27b-mtp");
        });
        let Phase::Loading(loading) = &model.phase else {
            panic!("{phase}: {:?}", model.phase);
        };
        assert_eq!(loading.target.as_deref(), Some("example-27b-mtp"));
        assert_eq!(
            loading.transition_phase.map(TransitionPhase::as_str),
            Some(phase)
        );
        assert_eq!(loading.state, None, "no process has been launched");
        assert_eq!(loading.elapsed_ms, None);
        assert_eq!(model.header.model, None);
    }
}

#[test]
fn a_loading_transition_phase_is_loading_even_when_the_model_reads_ready() {
    let model = tweaked(RUNNING_READY, |value| {
        value["transition"]["phase"] = json!("loading");
    });
    assert_eq!(phase_name(&model.phase), "loading");
}

#[test]
fn a_stopped_model_with_nothing_else_going_on_is_idle_even_if_telemetry_lingers() {
    let model = tweaked(RUNNING, |value| {
        value["status"]["state"] = json!("stopped");
        value["status"]["model"] = Value::Null;
    });
    assert_eq!(phase_name(&model.phase), "idle");
}

#[test]
fn gpu_other_holders_exclude_the_model_and_sum_the_rest() {
    let model = view(RUNNING);
    let gpu = model.gpu.expect("gpu");
    assert_eq!(gpu.model_mib, Some(16_384));
    assert_eq!(gpu.used_mib, Some(17_408));
    assert_eq!(gpu.total_mib, Some(32_768));
    assert_eq!(gpu.free_mib, Some(15_360));
    let others: Vec<(&str, u64)> = gpu
        .others
        .iter()
        .map(|holder| (holder.name.as_deref().expect("a name"), holder.mib))
        .collect();
    assert_eq!(
        others,
        [("compositor", 512), ("browser-gpu", 256), ("shell", 256)]
    );
    assert_eq!(gpu.others_rest_mib, 0);
    assert_eq!(model.other_holders_mib, 512 + 256 + 256);
}

#[test]
fn gpu_keeps_the_three_largest_others_and_sums_the_remainder() {
    let model = tweaked(RUNNING, |value| {
        value["gpu"]["processes"] = json!([
            {"pid": 1, "name": "small-a", "used_mib": 10, "is_model": false},
            {"pid": 2, "name": "model-server", "used_mib": 16_384, "is_model": true},
            {"pid": 3, "name": "big", "used_mib": 900, "is_model": false},
            {"pid": 4, "name": "small-b", "used_mib": 20, "is_model": false},
            {"pid": 5, "name": "mid", "used_mib": 400, "is_model": false},
            {"pid": 6, "name": "third", "used_mib": 300, "is_model": false},
            {"pid": 7, "name": "model-worker", "used_mib": 1000, "is_model": true},
        ]);
    });
    let gpu = model.gpu.expect("gpu");
    let names: Vec<&str> = gpu
        .others
        .iter()
        .filter_map(|holder| holder.name.as_deref())
        .collect();
    assert_eq!(names, ["big", "mid", "third"]);
    assert_eq!(gpu.others_rest_mib, 30);
    assert_eq!(model.other_holders_mib, 900 + 400 + 300 + 20 + 10);
}

#[test]
fn gpu_health_fields_come_through() {
    let gpu = view(RUNNING).gpu.expect("gpu");
    close(gpu.power_w, 180.0);
    close(gpu.power_limit_w, 200.0);
    close(gpu.temp_c, 50.0);
    close(gpu.util_pct, 80.0);
    assert_eq!(
        gpu.clocks,
        Some(model::Clocks {
            graphics_mhz: Some(1_500),
            memory_mhz: Some(8_000),
        })
    );
    assert_eq!(gpu.throttle, ["power_cap"]);
    assert_eq!(gpu.name.as_deref(), Some("Synthetic test GPU"));
    assert_eq!(gpu.energy_mj, Some(341_100_000));
}

#[test]
fn a_process_without_a_name_has_no_name() {
    let model = tweaked(RUNNING, |value| {
        value["gpu"]["processes"] = json!([
            {"pid": 1, "used_mib": 10, "is_model": false},
        ]);
    });
    let gpu = model.gpu.expect("gpu");
    assert_eq!(gpu.others.len(), 1);
    assert_eq!(gpu.others[0].name, None);
    assert_eq!(gpu.others[0].mib, 10);
}

#[test]
fn recent_rows_newest_first() {
    let model = view(RUNNING);
    assert_eq!(model.recent.len(), 32);
    assert_eq!(model.recent[0].ended_ms, 1_893_499_140_000);
    assert_eq!(model.recent[0].prompt_tokens, 2_048);
    assert_eq!(model.recent[0].cached_tokens, 1_536);
    assert_eq!(model.recent[0].output_tokens, 64);
    assert_eq!(model.recent[0].ttft_ms, Some(100));
    close(model.recent[0].decode_tps, 128.0);
    assert_eq!(model.recent[0].duration_ms, 700);
    assert!(model.recent[0].approximate);
    assert!(
        model
            .recent
            .windows(2)
            .all(|pair| pair[0].ended_ms >= pair[1].ended_ms)
    );
    // A request the backend could not time keeps its gaps.
    let untimed = model
        .recent
        .iter()
        .find(|row| row.output_tokens == 0)
        .expect("a request with no output");
    assert_eq!(untimed.ttft_ms, None);
    assert_eq!(untimed.decode_tps, None);
}

#[test]
fn recent_rows_are_sorted_even_when_the_daemon_serves_them_oldest_first() {
    let model = tweaked(RUNNING, |value| {
        let rows = value["telemetry"]["recent_requests"]
            .as_array_mut()
            .expect("recent requests");
        rows.reverse();
    });
    assert_eq!(model.recent[0].ended_ms, 1_893_499_140_000);
}

#[test]
fn exact_requests_from_ninfer_are_not_approximate() {
    let model = view(RUNNING_NINFER);
    assert!(!model.recent.is_empty());
    assert!(model.recent.iter().all(|row| !row.approximate));
}

#[test]
fn old_daemon_payload_has_no_new_metrics() {
    let model = view(OLD_DAEMON);
    let gpu = model.gpu.expect("an old daemon still reports the card");
    assert_eq!(gpu.clocks, None);
    assert_eq!(gpu.energy_mj, None);
    assert!(gpu.throttle.is_empty());
    assert!(gpu.others.is_empty());
    assert_eq!(gpu.model_mib, Some(16_384));
    assert!(model.recent.is_empty());
    assert_eq!(model.window_1h, None);
    assert_eq!(model.models_revision, None);
    assert_eq!(phase_name(&model.phase), "running");
    // Without the published profile the preview is the preset table, as for a model with none.
    assert_eq!(model.tuning.mode_profile, None);
    assert!(!model.tuning.modes.is_empty());
    // Without a process list the others are what the model does not account for.
    assert_eq!(model.other_holders_mib, 17_408 - 16_384);
    let session = model.session.expect("its counters still count");
    assert_eq!(session.energy_j, None);
    assert_eq!(session.cpu_energy_j, None);
    assert_eq!(model.host, HostView::default());
    assert_eq!(session.requests, None);
    assert_eq!(session.generated, Some(153_216));
}

#[test]
fn idle_models_list_only_available_plus_running() {
    let idle = view(IDLE);
    let keys: Vec<&str> = idle.models.iter().map(|row| row.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "example-27b-awq",
            "example-27b-mtp",
            "example-flash-262k",
            "example-35b-a3b",
            "example-27b-vllm",
        ]
    );
    assert_eq!(idle.all_models.len(), 8);
    assert!(idle.all_models.iter().any(|row| !row.available));
    assert!(idle.models.iter().all(|row| row.available && !row.running));

    // The loaded model heads the list, and stays in it even if the catalog calls it
    // unavailable; an unavailable model that is not loaded does not.
    let running = tweaked(RUNNING, |value| {
        for model in value["models"]["models"].as_array_mut().expect("models") {
            if model["key"] == "example-27b-awq" || model["key"] == "example-flash-262k" {
                model["available"] = json!(false);
                model["availability"] = json!("missing");
            }
        }
    });
    assert_eq!(running.models[0].key, "example-27b-awq");
    assert!(running.models[0].running);
    let keys: Vec<&str> = running.models.iter().map(|row| row.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "example-27b-awq",
            "example-27b-mtp",
            "example-35b-a3b",
            "example-27b-vllm",
        ]
    );
}

#[test]
fn picker_rows_sort_running_first_then_most_recently_used() {
    let model = view(RUNNING);
    assert_eq!(model.models[0].key, "example-27b-awq");
    assert!(model.models[0].running);
    assert_eq!(model.models[0].status, ModelStatus::Live);
    let used: Vec<Option<u64>> = model.models[1..]
        .iter()
        .map(|row| row.last_used_ms)
        .collect();
    let mut sorted = used.clone();
    sorted.sort_by(|left, right| right.cmp(left));
    assert_eq!(used, sorted, "the rest are most recently used first");
    // A model that was never used goes last.
    assert_eq!(model.models.last().expect("rows").last_used_ms, None);

    // With nothing running the order is by use alone.
    let idle = view(IDLE);
    assert_eq!(idle.models[0].key, "example-27b-awq");
    assert!(idle.models.iter().all(|row| !row.running));
}

#[test]
fn a_picker_row_carries_what_the_columns_show() {
    let model = view(IDLE);
    let row = &model.models[0];
    assert_eq!(row.name, "Example 27B AWQ · 262k");
    close(row.decode_tps, 128.0);
    close(row.prompt_tps, 2048.0);
    assert_eq!(row.context, Some(262_144));
    assert_eq!(row.peak_vram_mib, Some(16_384));
    assert!(row.vision);
    assert!(row.think);
    assert_eq!(row.last_used_ms, Some(1_893_499_200_000));
    assert_eq!(row.status, ModelStatus::Ready);

    let mtp = &model.models[1];
    assert!(!mtp.vision, "example-27b-mtp has no vision");
    assert!(mtp.think);
    let remote = &model.models[4];
    assert_eq!(remote.key, "example-27b-vllm");
    assert_eq!(remote.decode_tps, None, "no measurement, no number");
    assert_eq!(remote.peak_vram_mib, Some(24_576));
    let missing = model
        .all_models
        .iter()
        .find(|row| row.key == "example-27b-nvfp4-mtp")
        .expect("a model that is not on disk");
    assert!(!missing.available);
    assert_eq!(missing.peak_vram_mib, None);
    assert_eq!(missing.status, ModelStatus::Missing);
}

fn picker_electricity_history() -> Value {
    json!({
        "gpu": {"energy_j": 2_700_000.0, "output_tokens": 2_000_000,
                "requests": 20, "approximate_requests": 0},
        "system": {"energy_j": 3_600_000.0, "output_tokens": 2_000_000,
                   "requests": 20, "approximate_requests": 0},
        "reported_output_tokens": 2_000_000, "observed_requests": 20
    })
}

#[test]
fn picker_electricity_is_profile_scoped_and_independent_of_speed_history_status() {
    for status in ["unmeasured", "profile-changed", "unavailable"] {
        let model = tweaked(IDLE, |value| {
            let history = &mut value["models"]["models"][0]["performance_history"];
            history["status"] = json!(status);
            history["history"] = Value::Null;
            history["electricity"] = picker_electricity_history();
        });
        let row = model
            .all_models
            .iter()
            .find(|row| row.key == "example-27b-awq")
            .unwrap();
        let electricity = row
            .electricity
            .as_ref()
            .expect("valid same-profile electricity");
        assert_eq!(electricity.system.output_tokens, 2_000_000);
        assert_eq!(electricity.system.energy_j, 3_600_000.0);
        assert_eq!(row.decode_tps, None, "{status} speed stays unavailable");
    }
}

#[test]
fn picker_electricity_prefers_top_level_and_rejects_invalid_present_values() {
    let nested = tweaked(IDLE, |value| {
        // The fixture serves the top-level key, as the daemon does; compatibility is for a
        // daemon that serves none.
        let history = &mut value["models"]["models"][0]["performance_history"];
        history.as_object_mut().unwrap().remove("electricity");
        history["history"]["electricity"] = picker_electricity_history();
    });
    assert!(
        nested.models[0].electricity.is_some(),
        "absence-only compatibility"
    );
    for malformed in [json!(null), json!({}), json!("unknown")] {
        let model = tweaked(IDLE, |value| {
            let history = &mut value["models"]["models"][0]["performance_history"];
            history["history"]["electricity"] = picker_electricity_history();
            history["electricity"] = malformed;
        });
        assert_eq!(model.models[0].electricity, None);
    }
    let preferred = tweaked(IDLE, |value| {
        let history = &mut value["models"]["models"][0]["performance_history"];
        history["history"]["electricity"] = picker_electricity_history();
        history["electricity"] = picker_electricity_history();
        history["electricity"]["system"]["energy_j"] = json!(1_800_000.0);
    });
    assert_eq!(
        preferred.models[0]
            .electricity
            .as_ref()
            .unwrap()
            .system
            .energy_j,
        1_800_000.0
    );
}

#[test]
fn malformed_or_unscoped_model_electricity_never_uses_legacy_throughput_tokens() {
    assert!(
        view(IDLE)
            .all_models
            .iter()
            .all(|row| row.electricity.is_none())
    );
    for profile in [json!(null), json!({}), json!("invalid")] {
        let model = tweaked(IDLE, |value| {
            let history = &mut value["models"]["models"][0]["performance_history"];
            history["electricity"] = picker_electricity_history();
            history["profile"] = profile;
        });
        let row = model
            .all_models
            .iter()
            .find(|row| row.key == "example-27b-awq")
            .unwrap();
        assert_eq!(row.electricity, None);
    }
    let invalid = tweaked(IDLE, |value| {
        let history = &mut value["models"]["models"][0]["performance_history"];
        history["electricity"] = picker_electricity_history();
        history["electricity"]["system"]["energy_j"] = json!(-1.0);
    });
    assert_eq!(invalid.models[0].electricity, None);
}

#[test]
fn a_model_row_holds_the_daemons_priced_rate() {
    // The rate the control plane prices into the row, with its qualifiers, and nothing when
    // the row has no rate or the rate does not decode.
    let rate = json!({
        "basis": "cpu_and_gpu",
        "wh_per_million_output": 585.593,
        "cost_per_million_output": 0.18739,
        "currency": "EUR",
        "measured_pct": 62,
        "approximate": false,
        "requests": 32,
        "output_tokens": 1_000_000,
        "few": false
    });
    let model = tweaked(RUNNING, |value| {
        value["models"]["models"][0]["performance_history"]["electricity_rate"] = rate;
    });
    let row = model
        .models
        .iter()
        .find(|row| row.key == "example-27b-awq")
        .expect("the loaded model's row");
    let rate = row.rate.as_ref().expect("the row's published rate");
    assert_eq!(rate.basis, RateBasis::CpuAndGpu);
    close(rate.cost_per_million_output, 0.187_39);
    assert_eq!(rate.currency.as_deref(), Some("EUR"));
    assert_eq!(rate.measured_pct, Some(62));

    let none = view(RUNNING);
    assert!(
        none.models.iter().all(|row| row.rate.is_none()),
        "no fixture row carries a rate"
    );
    let broken = tweaked(RUNNING, |value| {
        value["models"]["models"][0]["performance_history"]["electricity_rate"] =
            json!({"basis": "a_board_and_a_half"});
    });
    assert_eq!(broken.models[0].rate, None);
}

#[test]
fn idle_last_model_is_the_most_recently_used_on_disk_model() {
    let model = view(IDLE);
    assert_eq!(
        model.last_model.as_ref().map(|row| row.key.as_str()),
        Some("example-27b-awq")
    );
    // The most recent use anywhere, but a model that is not on disk cannot be loaded.
    let model = tweaked(IDLE, |value| {
        for entry in value["models"]["models"].as_array_mut().expect("models") {
            if entry["key"] == "example-40b-iq4" {
                entry["performance_history"]["status"] = json!("measured");
                entry["performance_history"]["history"] = json!({
                    "prompt_tps": 1.0, "decode_tps": 1.0, "prompt_tokens": 1,
                    "decode_tokens": 1, "prompt_seconds": 1.0, "decode_seconds": 1.0,
                    "sessions": 1, "last_used_ms": 1_893_499_120_000_u64,
                });
            }
        }
    });
    assert_eq!(
        model.last_model.as_ref().map(|row| row.key.as_str()),
        Some("example-27b-awq")
    );
}

#[test]
fn idle_last_model_falls_back_to_the_first_available_one() {
    let model = tweaked(IDLE, |value| {
        for entry in value["models"]["models"].as_array_mut().expect("models") {
            entry["performance_history"] = json!({"status": "unmeasured"});
        }
    });
    assert_eq!(
        model.last_model.as_ref().map(|row| row.key.as_str()),
        Some("example-27b-awq")
    );
    let model = tweaked(IDLE, |value| {
        value["models"]["models"] = json!([]);
    });
    assert_eq!(model.last_model, None);
}

#[test]
fn a_models_payload_that_is_unchanged_builds_without_models() {
    let model = tweaked(RUNNING, |value| {
        value["models"] = json!({"unchanged": true});
    });
    assert!(model.models.is_empty());
    assert!(model.all_models.is_empty());
    assert_eq!(model.last_model, None);
    assert_eq!(phase_name(&model.phase), "running");
    // Nothing in the header depends on the list but the display name.
    assert_eq!(model.header.model.as_deref(), Some("example-27b-awq"));
    assert_eq!(model.models_revision, Some(1));
}

#[test]
fn models_revision_comes_from_the_payload() {
    assert_eq!(view(RUNNING).models_revision, Some(1));
    assert_eq!(view(IDLE).models_revision, Some(2));
}

/// The parts of a snapshot that are decoded, each once, when it arrives.
const DECODED: [&str; 8] = [
    "context_probe",
    "events",
    "gpu",
    "models",
    "runtime",
    "status",
    "telemetry",
    "transition",
];

#[test]
fn a_snapshot_is_decoded_once_where_it_arrives_and_build_decodes_nothing() {
    for (name, body) in [
        ("running", RUNNING),
        ("running-ninfer", RUNNING_NINFER),
        ("loading", LOADING),
        ("lent", LENT),
        ("crashed", CRASHED),
        ("idle", IDLE),
        ("old-daemon", OLD_DAEMON),
    ] {
        dashboard::reset_decoded();
        let state = ingested(body);
        let mut decoded = dashboard::decoded();
        decoded.sort_unstable();
        assert_eq!(decoded, DECODED, "{name}");

        dashboard::reset_decoded();
        let _ = ViewModel::build(&state, NOW_MS);
        assert!(dashboard::decoded().is_empty(), "{name}");
    }
    // A body that is not JSON decodes nothing.
    dashboard::reset_decoded();
    let _ = ingested("not json");
    assert!(dashboard::decoded().is_empty());
}

#[test]
fn header_names_the_running_model() {
    let header = view(RUNNING).header;
    assert_eq!(header.model.as_deref(), Some("example-27b-awq"));
    assert_eq!(header.display.as_deref(), Some("Example 27B AWQ · 262k"));
    assert_eq!(
        header.backend.as_deref(),
        Some("raw llama.cpp checkpoints draft-dflash2")
    );
    assert_eq!(header.context, Some(262_144));
    assert_eq!(header.mode.as_deref(), Some("deep"));
    assert_eq!(header.think, Some(true));
    assert_eq!(header.uptime_ms, Some(3_600_000));
    assert_eq!(header.port, Some(8081));
}

#[test]
fn header_says_nothing_it_does_not_know() {
    let header = view(RUNNING_NINFER).header;
    assert_eq!(header.mode, None);
    assert_eq!(header.think, None);
    assert_eq!(header.backend.as_deref(), Some("NInfer synthetic draft"));

    let idle = view(IDLE).header;
    assert_eq!(idle.model, None);
    assert_eq!(idle.display, None);
    assert_eq!(idle.uptime_ms, None);
    assert_eq!(idle.port, None);

    let off = tweaked(RUNNING, |value| {
        value["runtime"]["primary"]["launch_params"]["reasoning"] = json!("off");
    });
    assert_eq!(off.header.think, Some(false));
}

#[test]
fn now_live_reads_the_llama_slot() {
    let model = view(RUNNING);
    let now = now_live(&model);
    assert_eq!(now.phase, LivePhase::Decode);
    assert_eq!(now.slot, Some(0));
    assert_eq!(now.task, Some(42));
    assert_eq!(now.processing, Some(1));
    assert_eq!(now.queued, Some(0));
    assert_eq!(now.prompt_total, Some(8_192));
    assert_eq!(now.prompt_done, Some(8_192));
    assert_eq!(now.prompt_cached, Some(6_144));
    assert_eq!(now.prompt_evaluated, Some(2_048));
    close(now.cache_pct, 75.0);
    assert_eq!(now.output_generated, Some(64));
    assert_eq!(now.output_remaining, Some(8_128));
    assert_eq!(now.context_used, Some(8_192 + 64));
    assert_eq!(now.context_max, Some(262_144));
    close(now.draft_accept_pct, 50.0);
    close(now.avg_decode_tps, 128.0);
    close(now.avg_prompt_tps, 2048.0);
    // llama.cpp publishes no live rate; the first snapshot has no earlier slot to diff.
    assert_eq!(now.decode_tps, None);
    assert_eq!(now.prompt_tps, None);
}

/// The running fixture a moment later on the daemon's clock, with the slot `tokens` further on.
fn llama_snapshot_after(millis: u64, n_decoded: u64) -> DashboardData {
    let mut later: Value = serde_json::from_str(RUNNING).expect("fixture");
    later["sampled_at_ms"] = json!(NOW_MS + millis);
    later["runtime"]["slots"][0]["next_token"][0]["n_decoded"] = json!(n_decoded);
    later["runtime"]["slots"][0]["next_token"][0]["n_remain"] = json!(8_192 - n_decoded);
    DashboardData::from_dashboard(&later.to_string())
}

#[test]
fn now_live_speed_for_llama_comes_from_two_slot_samples() {
    let mut state = ingested(RUNNING);
    // A second later on the daemon's clock, 50 tokens further on: 50 tok/s.
    state.ingest(llama_snapshot_after(1_000, 114));
    let model = ViewModel::build(&state, NOW_MS);
    let now = now_live(&model);
    close(now.decode_tps, 50.0);
    assert_eq!(now.output_generated, Some(114));
}

#[test]
fn now_live_speed_ignores_a_snapshot_a_moment_after_the_last_one() {
    let mut state = ingested(RUNNING);
    state.ingest(llama_snapshot_after(1_000, 364));
    close(
        now_live(&ViewModel::build(&state, NOW_MS)).decode_tps,
        300.0,
    );
    // 100 ms on, 300 tokens further: 3,000 tok/s if it were taken at its word. The rate stays,
    // the counts are the new ones.
    state.ingest(llama_snapshot_after(1_100, 664));
    let model = ViewModel::build(&state, NOW_MS);
    let now = now_live(&model);
    close(now.decode_tps, 300.0);
    assert_eq!(now.output_generated, Some(664));
    // A snapshot too soon after the very first has nothing to keep: no rate, not a spike.
    let mut fresh = ingested(RUNNING);
    fresh.ingest(llama_snapshot_after(100, 364));
    let model = ViewModel::build(&fresh, NOW_MS);
    assert_eq!(now_live(&model).decode_tps, None);
}

#[test]
fn now_live_for_a_prefill_shows_how_far_the_prompt_is() {
    let model = tweaked(RUNNING, |value| {
        let slot = &mut value["runtime"]["slots"][0];
        slot["n_prompt_tokens"] = json!(100_000);
        slot["n_prompt_tokens_processed"] = json!(10_000);
        slot["n_prompt_tokens_cache"] = json!(20_000);
        slot["next_token"][0]["n_decoded"] = json!(0);
        slot["next_token"][0]["n_remain"] = json!(8_192);
    });
    let now = now_live(&model);
    assert_eq!(now.phase, LivePhase::Prefill);
    assert_eq!(now.prompt_total, Some(100_000));
    assert_eq!(now.prompt_done, Some(30_000));
    close(now.cache_pct, 20.0);
    assert_eq!(now.output_generated, Some(0));
    assert_eq!(now.context_used, Some(100_000));
}

#[test]
fn now_live_from_ninfer_has_the_scheduler_rate_and_no_slot_figures() {
    let model = view(RUNNING_NINFER);
    let now = now_live(&model);
    assert_eq!(now.phase, LivePhase::Decode);
    close(now.decode_tps, 128.0);
    assert_eq!(now.processing, Some(1));
    assert_eq!(now.queued, Some(0));
    assert_eq!(now.slot, None);
    assert_eq!(now.task, None);
    assert_eq!(now.prompt_total, None);
    assert_eq!(now.prompt_done, None);
    assert_eq!(now.cache_pct, None);
    assert_eq!(now.output_generated, None);
    assert_eq!(now.output_remaining, None);
    assert_eq!(now.context_used, None);
    assert_eq!(now.context_max, None);
    close(now.draft_accept_pct, 50.0);
}

#[test]
fn a_ready_model_is_ready_with_no_live_numbers() {
    let model = view(RUNNING_READY);
    assert_eq!(model.phase, Phase::Ready);
    assert_eq!(model.recent[0].ended_ms, 1_893_499_200_200);
    assert_eq!(model.recent[0].output_tokens, 65);
}

#[test]
fn loading_reports_the_startup_and_its_weight_progress() {
    let model = view(LOADING);
    let Phase::Loading(loading) = &model.phase else {
        panic!("{:?}", model.phase);
    };
    assert_eq!(loading.state, Some(StartupState::Starting));
    assert_eq!(loading.target.as_deref(), Some("example-27b-awq"));
    assert_eq!(loading.transition_phase, Some(TransitionPhase::Loading));
    assert_eq!(loading.elapsed_ms, Some(8_000));
    assert_eq!(loading.error, None);
    assert_eq!(
        loading.progress,
        Some(model::LoadProgress {
            vram_mib: Some(8_192),
            expected_mib: Some(16_384),
            read_bytes: Some(4_294_967_296),
            read_bytes_per_s: Some(1_073_741_824),
        })
    );
    // Loading has no telemetry yet, so there is no session and no speed history.
    assert_eq!(model.session, None);
    assert!(model.recent.is_empty());
}

#[test]
fn loading_without_a_recorded_peak_has_no_expected_size() {
    let model = view(LOADING_NOPEAK);
    let Phase::Loading(loading) = &model.phase else {
        panic!("{:?}", model.phase);
    };
    let progress = loading.progress.as_ref().expect("progress");
    assert_eq!(progress.vram_mib, Some(4_096));
    assert_eq!(progress.expected_mib, None);
    assert_eq!(progress.read_bytes, Some(2_147_483_648));
    assert_eq!(progress.read_bytes_per_s, None);
}

#[test]
fn loading_without_progress_has_only_the_steps_and_the_clock() {
    let model = view(LOADING_NOPROGRESS);
    let Phase::Loading(loading) = &model.phase else {
        panic!("{:?}", model.phase);
    };
    assert_eq!(loading.progress, None);
    assert_eq!(loading.elapsed_ms, Some(1_000));
}

#[test]
fn a_failed_startup_carries_its_error() {
    let model = tweaked(LOADING, |value| {
        value["status"]["startup"]["state"] = json!("failed");
        value["status"]["startup"]["last_error"] = json!("did not answer in 300 s");
    });
    let Phase::Loading(loading) = &model.phase else {
        panic!("{:?}", model.phase);
    };
    assert_eq!(loading.state, Some(StartupState::Failed));
    assert_eq!(loading.error.as_deref(), Some("did not answer in 300 s"));
}

#[test]
fn lent_carries_the_holder_since_when_and_the_free_vram() {
    let model = view(LENT);
    let Phase::Lent(lent) = &model.phase else {
        panic!("{:?}", model.phase);
    };
    assert_eq!(lent.holder.as_deref(), Some("render-job"));
    assert_eq!(lent.pid, Some(5000));
    assert_eq!(lent.reason.as_deref(), Some("synthetic render"));
    assert_eq!(lent.since_ms, Some(1_893_498_600_000));
    assert_eq!(lent.more_holders, 0);
    assert_eq!(lent.free_mib, Some(23_552));
    assert_eq!(
        lent.reload, None,
        "no reload is waiting while a client holds the GPU"
    );
    // The lease holder is not the model: it counts among the others.
    assert!(model.other_holders_mib >= 8_192);
}

#[test]
fn several_holders_show_the_oldest_and_count_the_rest() {
    let model = tweaked(LENT, |value| {
        value["status"]["lease"]["holders"]
            .as_array_mut()
            .expect("holders")
            .push(json!({"id": "l2", "holder": "second", "pid": 9, "reason": null, "since_ms": 7}));
    });
    let Phase::Lent(lent) = &model.phase else {
        panic!("{:?}", model.phase);
    };
    assert_eq!(lent.holder.as_deref(), Some("render-job"));
    assert_eq!(lent.more_holders, 1);
    assert_eq!(lent.reload, None);
}

/// The wait after the last lease ended, as the daemon publishes it: no holders, a resume
/// window, and the model still stopped.
fn waiting_for_the_card(value: &mut Value) {
    value["status"]["lease"] = json!({
        "holders": [],
        "resume": {
            "model": "example-27b-awq", "need_mib": 29_594, "free_mib": 11_820, "stable_ms": 4_000,
        },
    });
}

#[test]
fn the_wait_before_a_reload_is_lent_with_no_holder_and_the_reload_target() {
    for (name, body) in [("lent", LENT), ("idle", IDLE)] {
        let model = tweaked(body, waiting_for_the_card);
        let Phase::Lent(lent) = &model.phase else {
            panic!("{name}: {:?}", model.phase);
        };
        assert_eq!(lent.holder, None, "{name}");
        assert_eq!(lent.pid, None);
        assert_eq!(lent.since_ms, None);
        assert_eq!(lent.more_holders, 0);
        assert_eq!(
            lent.reload,
            Some(model::Reload {
                model: Some("example-27b-awq".to_string()),
                need_mib: Some(29_594),
                free_mib: Some(11_820),
            }),
            "{name}"
        );
        assert_eq!(
            lent.free_mib,
            model.gpu.as_ref().and_then(|gpu| gpu.free_mib)
        );
    }
    // The resume window outranks a stale recovery record too.
    let model = tweaked(CRASHED, waiting_for_the_card);
    assert_eq!(phase_name(&model.phase), "lent");
}

#[test]
fn a_resume_without_its_figures_still_reads_as_a_wait() {
    let model = tweaked(IDLE, |value| {
        value["status"]["lease"]["resume"] = json!({"model": "example-27b-awq"});
    });
    let Phase::Lent(lent) = &model.phase else {
        panic!("{:?}", model.phase);
    };
    let reload = lent.reload.as_ref().expect("a reload");
    assert_eq!(reload.model.as_deref(), Some("example-27b-awq"));
    assert_eq!(reload.need_mib, None);
    assert_eq!(reload.free_mib, None);
}

#[test]
fn crashed_carries_the_reason_the_exit_and_the_time() {
    let model = view(CRASHED);
    let Phase::Crashed(crash) = &model.phase else {
        panic!("{:?}", model.phase);
    };
    assert_eq!(crash.model.as_deref(), Some("example-27b-awq"));
    assert_eq!(crash.reason.as_deref(), Some("unexpected_exit"));
    assert_eq!(crash.exit.as_deref(), Some("signal: 9 (SIGKILL)"));
    assert_eq!(crash.at_ms, Some(1_893_499_140_000));
}

#[test]
fn a_crash_the_daemon_could_not_name_knows_no_model() {
    // `stay_stopped` writes `unknown` when no model was current: that is not a model name.
    let model = tweaked(CRASHED, |value| {
        value["status"]["recovery"]["failed_model"] = json!("unknown");
        value["events"]["events"] = json!([]);
    });
    let Phase::Crashed(crash) = &model.phase else {
        panic!("{:?}", model.phase);
    };
    assert_eq!(crash.model, None);
    assert_eq!(crash.reason.as_deref(), Some("unexpected_exit"));
    // An exit event that does name the model still does.
    let model = tweaked(CRASHED, |value| {
        value["status"]["recovery"]["failed_model"] = json!("unknown");
    });
    let Phase::Crashed(crash) = &model.phase else {
        panic!("{:?}", model.phase);
    };
    assert_eq!(crash.model.as_deref(), Some("example-27b-awq"));
}

#[test]
fn a_crash_without_an_exit_event_still_names_itself() {
    let model = tweaked(CRASHED, |value| {
        value["events"]["events"] = json!([]);
    });
    let Phase::Crashed(crash) = &model.phase else {
        panic!("{:?}", model.phase);
    };
    assert_eq!(crash.reason.as_deref(), Some("unexpected_exit"));
    assert_eq!(crash.exit, None);
    assert_eq!(crash.at_ms, None);

    // Told only that it crashed, the model is named by its exit event when there is one.
    let told_only_state = |value: &mut Value| {
        value["status"]["recovery"] = Value::Null;
        value["status"]["state"] = json!("crashed");
    };
    let model = tweaked(CRASHED, told_only_state);
    let Phase::Crashed(crash) = &model.phase else {
        panic!("{:?}", model.phase);
    };
    assert_eq!(crash.reason, None, "no recovery record names a cause");
    assert_eq!(crash.model.as_deref(), Some("example-27b-awq"));
    assert_eq!(crash.exit.as_deref(), Some("signal: 9 (SIGKILL)"));

    let model = tweaked(CRASHED, |value| {
        told_only_state(value);
        value["events"]["events"] = json!([]);
    });
    let Phase::Crashed(crash) = &model.phase else {
        panic!("{:?}", model.phase);
    };
    assert_eq!(crash.reason, None);
    assert_eq!(crash.model, None);
}

#[test]
fn session_counts_since_load_and_takes_energy_from_the_load_counter() {
    let session = view(RUNNING).session.expect("session");
    assert_eq!(session.generated, Some(153_216));
    assert_eq!(session.evaluated, Some(1_228_800));
    assert_eq!(session.cached, Some(3_686_400));
    close(session.cached_pct, 75.0);
    close(session.avg_decode_tps, 128.0);
    // Energy since the model loaded, not the last hour's.
    close(session.energy_j, 341_100.0);
    // The whole CPU package over the same time.
    close(session.cpu_energy_j, 72_000.0);
    assert_eq!(
        session.requests, None,
        "the fixture has no reported request counter"
    );

    assert_eq!(view(IDLE).session, None);
}

#[test]
fn the_session_view_holds_the_daemons_priced_figures() {
    // The cost and the rate are the daemon's, priced at its tariff: the client no longer
    // computes them from raw joules and a settings-file price.
    let session = view(RUNNING).session.expect("session");
    let cost = session
        .cost_since_load
        .expect("the fixture prices the session");
    close(Some(cost.total), 0.036_72);
    close(Some(cost.gpu), 0.030_32);
    close(cost.cpu, 0.006_4);
    assert_eq!(cost.currency, "EUR");
    assert_eq!(cost.basis, RateBasis::CpuAndGpu);
    let rate = session.rate.expect("the fixture prices the rate");
    assert_eq!(rate.basis, RateBasis::CpuAndGpu);
    close(Some(rate.wh_per_million_output), 585.593);
    close(rate.cost_per_million_output, 0.187_39);
    assert_eq!(rate.currency.as_deref(), Some("EUR"));
    assert_eq!(rate.measured_pct, None);
    assert!(!rate.approximate);
    assert!(!rate.few);
    assert_eq!(rate.output_tokens, 153_216);

    // A daemon that publishes no priced figures leaves both out.
    let old = view(OLD_DAEMON).session.expect("session");
    assert_eq!(old.cost_since_load, None);
    assert_eq!(old.rate, None);

    // A rate the client cannot decode is refused, not half-read.
    let broken = tweaked(RUNNING, |value| {
        value["telemetry"]["electricity_rate"]["basis"] = json!("a_board_and_a_half");
    });
    assert_eq!(broken.session.expect("session").rate, None);
}

#[test]
fn session_counts_finished_ninfer_requests_and_keeps_electricity_evidence() {
    let counted = tweaked(RUNNING_NINFER, |value| {
        value["telemetry"]["finished_requests"] = json!(47);
    });
    let session = counted.session.expect("session");
    assert_eq!(session.requests, Some(47));
    assert_eq!(session.generated, Some(153_152));
    let electricity = session.electricity.expect("matched electricity history");
    assert_eq!(electricity.observed_requests, 32);
    assert_eq!(electricity.system.output_tokens, 153_152);
    assert_eq!(electricity.system.energy_j, 323_000.0);
}

#[test]
fn session_prefers_finished_requests_over_the_legacy_total() {
    for finished in [0, 47] {
        let counted = tweaked(RUNNING_NINFER, |value| {
            value["telemetry"]["finished_requests"] = json!(finished);
            value["telemetry"]["totals"]["requests"] = json!(23);
        });
        assert_eq!(counted.session.expect("session").requests, Some(finished));
    }
}

#[test]
fn session_keeps_the_legacy_request_counter_when_finished_requests_is_absent() {
    for fixture in [RUNNING, RUNNING_NINFER] {
        let counted = tweaked(fixture, |value| {
            value["telemetry"]["totals"]["requests"] = json!(23);
        });
        assert_eq!(counted.session.expect("session").requests, Some(23));
    }
}

#[test]
fn session_does_not_infer_a_request_counter_from_recent_or_electricity_records() {
    let model = view(RUNNING_NINFER);
    assert!(!model.recent.is_empty());
    let session = model.session.expect("session");
    assert!(
        session
            .electricity
            .expect("electricity history")
            .observed_requests
            > 0
    );
    assert_eq!(session.requests, None);
}

#[test]
fn session_carries_the_energy_spent_while_requests_ran() {
    let session = view(RUNNING).session.expect("session");
    // Active energy is the integral of the generator's prefill and decode phases.
    close(session.active_energy_j, 287_100.0);
    close(session.cpu_active_energy_j, 35_900.0);

    // A daemon that does not time requests publishes neither.
    let none = tweaked(RUNNING, |value| {
        let telemetry = value["telemetry"].as_object_mut().unwrap();
        telemetry.remove("active_energy_since_load_j");
        telemetry.remove("cpu_active_energy_since_load_j");
        telemetry.remove("active_seconds_since_load");
    });
    let session = none.session.expect("session");
    assert_eq!(session.active_energy_j, None);
    assert_eq!(session.cpu_active_energy_j, None);

    // Without a package reading the board's figure is still there.
    let board_only = tweaked(RUNNING, |value| {
        value["telemetry"]
            .as_object_mut()
            .unwrap()
            .remove("cpu_active_energy_since_load_j");
    });
    let session = board_only.session.expect("session");
    close(session.active_energy_j, 287_100.0);
    assert_eq!(session.cpu_active_energy_j, None);

    // Junk is no reading.
    let junk = tweaked(RUNNING, |value| {
        value["telemetry"]["active_energy_since_load_j"] = json!("lots");
        value["telemetry"]["cpu_active_energy_since_load_j"] = json!(null);
    });
    let session = junk.session.expect("session");
    assert_eq!(session.active_energy_j, None);
    assert_eq!(session.cpu_active_energy_j, None);
}

#[test]
fn session_prefers_valid_historical_electricity_and_only_falls_back_when_absent() {
    let session = view(RUNNING).session.expect("session");
    let electricity = session.electricity.expect("electricity history");
    assert_eq!(electricity.gpu.output_tokens, 153_216);
    assert_eq!(electricity.system.energy_j, 323_000.0);
    let fallback = tweaked(RUNNING, |value| {
        value["telemetry"]
            .as_object_mut()
            .unwrap()
            .remove("electricity_history");
        value["telemetry"]["electricity_session"]["system"]["energy_j"] = json!(100.0);
    });
    assert_eq!(
        fallback
            .session
            .unwrap()
            .electricity
            .unwrap()
            .system
            .energy_j,
        100.0
    );
    for history in [json!(null), json!({}), json!("unknown")] {
        let bad = tweaked(RUNNING, |value| {
            value["telemetry"]["electricity_history"] = history;
        });
        assert_eq!(bad.session.unwrap().electricity, None);
    }
}

#[test]
fn invalid_electricity_totals_are_not_exposed_to_the_renderer() {
    for (field, bad) in [
        ("energy_j", json!(-1.0)),
        ("output_tokens", json!(153_217)),
        ("requests", json!(999)),
        ("approximate_requests", json!(999)),
    ] {
        let invalid = tweaked(RUNNING, |value| {
            value["telemetry"]["electricity_history"]["system"][field] = bad;
        });
        assert_eq!(invalid.session.unwrap().electricity, None, "{field}");
    }
}

#[test]
fn window_1h_carries_the_busy_split_and_energy() {
    let window = view(RUNNING).window_1h.expect("window");
    close(Some(window.seconds), 3595.0);
    close(window.prefill_pct, 16.690);
    close(window.decode_pct, 33.241);
    close(window.idle_pct, 50.070);
    close(window.energy_j, 341_100.0);
    assert_eq!(window.generated, Some(152_960));
}

#[test]
fn telemetry_from_another_lifecycle_is_not_shown() {
    let model = tweaked(RUNNING, |value| {
        value["telemetry"]["pid"] = json!(9999);
    });
    assert_eq!(model.session, None);
    assert!(model.recent.is_empty());
    assert_eq!(model.window_1h, None);
    assert_eq!(model.header.uptime_ms, None);
}

#[test]
fn events_are_newest_first() {
    let model = view(CRASHED);
    let kinds: Vec<&str> = model.events.iter().map(|row| row.kind.as_str()).collect();
    assert_eq!(
        kinds,
        [
            "model_stayed_stopped_after_unexpected_exit",
            "crash_log_written",
            "model_exited_unexpected",
            "switched",
            "daemon_started_idle",
        ]
    );
    let last = model.last_event.as_ref().expect("last event");
    assert_eq!(last.kind, "model_stayed_stopped_after_unexpected_exit");
    assert_eq!(last.severity, EventSeverity::Warn);
    assert_eq!(last.timestamp_ms, Some(1_893_499_140_020));
    assert_eq!(last.id, Some(5));
    assert_eq!(model.events[2].severity, EventSeverity::Error);
    assert_eq!(model.events[2].model.as_deref(), Some("example-27b-awq"));
    assert_eq!(model.events[2].pid, Some(4242));
    assert_eq!(model.events[2].duration_ms, Some(3_000_000));
    assert_eq!(model.events[4].pid, None);
}

#[test]
fn the_context_probe_is_typed() {
    let idle = view(IDLE);
    assert_eq!(idle.probe.estimate, None);
    assert_eq!(idle.probe.active, None);
    assert_eq!(idle.probe.last, None);
    assert!(!idle.probe.can_apply);
    assert_eq!(
        idle.probe.output_root.as_deref(),
        Some("/var/log/inference-brain/logs/context-probes")
    );

    let model = tweaked(RUNNING, |value| {
        value["context_probe"]["last_estimate"] = json!({
            "model": "example-27b-awq", "preset": "balanced", "configured_context": 262144,
            "metadata_context": 262144, "estimated_context": 231000,
            "confidence": "measured", "kv_mib_per_token": 0.1, "safety_margin_mib": 1024,
        });
        value["context_probe"]["last_result"] = json!({
            "id": 7, "model": "example-27b-awq", "preset": "balanced", "profile": "quick",
            "status": "completed", "output_dir": "/tmp/probe-7", "recommended_context": 200000,
            "can_apply": true,
            "rows": [{
                "requested_context": 200000, "reported_context": 200000, "status": "ok",
                "ready_model_mib": 28000, "after_model_mib": 28500, "decode_tps": 281.25,
                "draft_acceptance": "64% (10/16)", "log": "/tmp/x.log",
            }],
        });
    });
    let estimate = model.probe.estimate.expect("estimate");
    assert_eq!(estimate.estimated_context, Some(231_000));
    assert_eq!(estimate.confidence.as_deref(), Some("measured"));
    assert_eq!(estimate.safety_margin_mib, Some(1024));
    let last = model.probe.last.expect("last result");
    assert_eq!(last.id, Some(7));
    assert_eq!(last.recommended_context, Some(200_000));
    assert_eq!(last.rows.len(), 1);
    assert_eq!(last.rows[0].after_model_mib, Some(28_500));
    close(last.rows[0].decode_tps, 281.25);
    assert_eq!(
        last.rows[0].draft_acceptance.as_deref(),
        Some("64% (10/16)")
    );
    assert!(model.probe.can_apply);

    let active = tweaked(RUNNING, |value| {
        value["context_probe"]["active"] = json!({
            "id": 8, "model": "example-27b-awq", "profile": "deep", "status": "running",
            "current_context": 220000, "completed_cases": 2, "ok_cases": 2, "failed_cases": 0,
            "last_case_context": 200000, "last_reported_context": 200000,
            "last_case_status": "ok", "output_dir": "/tmp/probe-8",
        });
        value["context_probe"]["last_result"] = json!({"id": 7, "can_apply": true});
    });
    let running = active.probe.active.expect("active probe");
    assert_eq!(running.current_context, Some(220_000));
    assert_eq!(running.completed_cases, Some(2));
    assert_eq!(running.output_dir.as_deref(), Some("/tmp/probe-8"));
    assert!(!active.probe.can_apply, "not while a probe is running");
}

#[test]
fn a_dashboard_missing_components_builds_with_what_it_has() {
    let model = tweaked(RUNNING, |value| {
        let object = value.as_object_mut().expect("object");
        for key in ["gpu", "telemetry", "events", "context_probe", "transition"] {
            object.remove(key);
        }
    });
    assert_eq!(model.gpu, None);
    assert_eq!(model.session, None);
    assert!(model.events.is_empty());
    assert_eq!(model.last_event, None);
    assert_eq!(model.probe, model::ProbeView::default());
    assert_eq!(model.other_holders_mib, 0);
    // The slot still says a request is in flight.
    assert_eq!(phase_name(&model.phase), "running");
}

#[test]
fn a_disconnected_message_is_the_clients_text_with_no_words_added() {
    let mut state = AppState::loading();
    let mut data = DashboardData::from_dashboard("not json");
    data.status = Fetch::Failed("connection refused".to_string());
    state.ingest(data);
    assert_eq!(
        ViewModel::build(&state, NOW_MS).phase,
        Phase::Disconnected("connection refused".to_string())
    );
    state.data.status = Fetch::Failed(String::new());
    assert_eq!(
        ViewModel::build(&state, NOW_MS).phase,
        Phase::Disconnected(String::new()),
        "the view chooses the words when there are none"
    );
}

fn params(model: &ViewModel) -> Vec<(&'static str, &str, bool)> {
    model
        .tuning
        .params
        .iter()
        .map(|param| (param.name, param.value.as_str(), param.live))
        .collect()
}

#[test]
fn tuning_lists_the_launch_parameters_the_runtime_reports() {
    let model = view(RUNNING);
    assert_eq!(model.tuning.mode_profile, None);
    assert_eq!(
        params(&model),
        [
            ("temperature", "1.0", false),
            ("top_p", "0.95", false),
            ("top_k", "20", false),
            ("min_p", "0.0", false),
            ("repeat_penalty", "1.0", false),
            ("presence_penalty", "0.0", false),
            ("frequency_penalty", "0.0", false),
            ("dry_multiplier", "0.0", false),
            ("mirostat", "0", false),
            ("reasoning", "on", false),
        ]
    );
}

#[test]
fn tuning_prefers_what_the_live_slot_reports() {
    let model = tweaked(RUNNING, |value| {
        value["runtime"]["slots"][0]["params"] =
            json!({"temperature": 0.55, "top_k": 20, "mirostat": null, "reasoning_budget": -1});
    });
    let params = params(&model);
    assert!(params.contains(&("temperature", "0.55", true)));
    assert!(params.contains(&("top_k", "20", true)));
    assert!(params.contains(&("reasoning_budget", "-1", true)));
    assert!(
        params.iter().all(|(name, ..)| *name != "mirostat"),
        "a null is not a value"
    );
    assert!(params.contains(&("top_p", "0.95", false)));
}

/// The fixture with `profiles` published for its rows, `(key, word)`, and `loaded` running.
fn with_profiles(loaded: &str, profiles: &[(&str, &str)]) -> ViewModel {
    tweaked(RUNNING, |value| {
        value["runtime"]["primary"]["model"] = json!(loaded);
        let rows = value["models"]["models"].as_array_mut().expect("rows");
        for (key, word) in profiles {
            let row = rows.iter_mut().find(|row| row["key"] == *key);
            if let Some(row) = row {
                row["runtime_mode_profile"] = json!(word);
            }
        }
    })
}

#[test]
fn tuning_takes_the_mode_table_from_the_profile_the_models_document_publishes() {
    // The loaded model is named by key; its row says which table its modes come from.
    let profiles = [
        ("example-27b-awq", "qwen"),
        ("example-35b-a3b", "qwen38"),
        ("example-40b-iq4", "qwen40b"),
    ];
    for (key, profile) in [
        ("example-27b-awq", Some(RuntimeModeProfile::Qwen)),
        ("example-35b-a3b", Some(RuntimeModeProfile::Qwen38)),
        ("example-40b-iq4", Some(RuntimeModeProfile::Qwen40b)),
        // A row that publishes none.
        ("example-flash-262k", None),
    ] {
        let model = with_profiles(key, &profiles);
        assert_eq!(model.tuning.mode_profile, profile, "{key}");
    }
    let idle = view(IDLE);
    assert_eq!(idle.tuning.mode_profile, None);
    assert!(idle.tuning.params.is_empty());
}

#[test]
fn tuning_does_not_guess_a_mode_table_from_the_models_name() {
    // A key that looks like the qwen3.8 family, and is in no row: no profile. A row of another
    // name that publishes the profile: the profile.
    let by_name = tweaked(RUNNING, |value| {
        value["runtime"]["primary"]["model"] = json!("Qwen3.8-27B-Instruct");
    });
    assert_eq!(by_name.tuning.mode_profile, None);
    let renamed = tweaked(RUNNING, |value| {
        value["models"]["models"][0]["key"] = json!("renamed");
        value["models"]["models"][0]["runtime_mode_profile"] = json!("qwen38");
        value["runtime"]["primary"]["model"] = json!("renamed");
    });
    assert_eq!(
        renamed.tuning.mode_profile,
        Some(RuntimeModeProfile::Qwen38)
    );
    // A profile this build has no table for reads as unknown, and shows no preview: the preset
    // table would be the values of another profile (T-096).
    let newer = tweaked(RUNNING, |value| {
        value["models"]["models"][0]["runtime_mode_profile"] = json!("qwen50");
    });
    assert_eq!(newer.tuning.mode_profile, Some(RuntimeModeProfile::Unknown));
    assert!(newer.tuning.modes.is_empty(), "{:?}", newer.tuning.modes);
}

#[test]
fn tuning_shows_no_mode_previews_for_a_profile_the_catalog_declared() {
    // A profile of the catalog's own is published by its name, and its values are the catalog's:
    // the cockpit has no table for it, so it must not show the values of the `qwen` table as if
    // they were the modes of this model.
    let loaded = "example-27b-awq";
    let built_in = with_profiles(loaded, &[(loaded, "qwen")]);
    assert!(
        !built_in.tuning.modes.is_empty(),
        "a built-in profile still previews its modes"
    );
    for name in ["card", "card.v2"] {
        let model = with_profiles(loaded, &[(loaded, name)]);
        assert_eq!(model.tuning.mode_profile, Some(RuntimeModeProfile::Unknown));
        assert!(
            model.tuning.modes.is_empty(),
            "{name}: no preview of a table the build does not have: {:?}",
            model.tuning.modes
        );
        assert!(
            !model.tuning.params.is_empty(),
            "{name}: what the model runs with now is still shown"
        );
    }
}

#[test]
fn tuning_leaves_out_what_the_runtime_does_not_report() {
    // NInfer has launch parameters, but none of the sampling ones.
    assert!(view(RUNNING_NINFER).tuning.params.is_empty());
    let model = tweaked(RUNNING, |value| {
        value.as_object_mut().expect("object").remove("runtime");
    });
    assert_eq!(model.tuning, model::Tuning::default());
}

#[test]
fn the_fallback_model_is_the_daemons() {
    assert_eq!(
        view(RUNNING).fallback_model.as_deref(),
        Some("example-35b-a3b")
    );
    let model = tweaked(RUNNING, |value| {
        value["status"]["fallback_model"] = Value::Null;
    });
    assert_eq!(model.fallback_model, None);
    assert_eq!(
        view(CRASHED).fallback_model.as_deref(),
        Some("example-35b-a3b")
    );
}

#[test]
fn control_calls_are_typed_newest_first_and_empty_until_fetched() {
    assert!(view(RUNNING).calls.is_empty());
    let mut state = ingested(RUNNING);
    state.data.requests = Fetch::NotFetched;
    assert!(ViewModel::build(&state, NOW_MS).calls.is_empty());
    state.data.requests = Fetch::Loaded(json!({"requests": [
        {"id": 1, "timestamp_ms": 100, "method": "GET", "path": "/status", "status": 200, "duration_ms": 3},
        {"id": 2, "method": "POST", "path": "/switch", "status": 409},
    ]}));
    let calls = ViewModel::build(&state, NOW_MS).calls;
    assert_eq!(calls.len(), 2);
    assert_eq!(
        calls[0],
        model::CallRow {
            id: Some(2),
            timestamp_ms: None,
            method: Some("POST".to_string()),
            path: Some("/switch".to_string()),
            status: Some(409),
            duration_ms: None,
        }
    );
    assert_eq!(calls[1].id, Some(1));
    assert_eq!(calls[1].timestamp_ms, Some(100));
    assert_eq!(calls[1].duration_ms, Some(3));
}

#[test]
fn host_readings_come_from_the_dashboards_host_object() {
    let model = view(RUNNING);
    assert_eq!(
        model.host,
        HostView {
            cpu_power_w: Some(20.0),
            cpu_source: Some("hwmon".to_string()),
        }
    );
    // A daemon with no CPU source publishes an empty host and no CPU energy.
    let none = tweaked(RUNNING, |value| {
        value["host"] = json!({});
        value["telemetry"]
            .as_object_mut()
            .unwrap()
            .remove("cpu_energy_since_load_j");
    });
    assert_eq!(none.host, HostView::default());
    assert_eq!(none.session.expect("session").cpu_energy_j, None);
    // The CPU energy comes without the power reading too (a source that reports no watts).
    let energy_only = tweaked(RUNNING, |value| {
        value["host"] = json!({"cpu_source": "rapl"});
    });
    assert_eq!(energy_only.host.cpu_power_w, None);
    assert_eq!(energy_only.host.cpu_source.as_deref(), Some("rapl"));
    // Junk is no reading.
    let junk = tweaked(RUNNING, |value| {
        value["host"] = json!({"cpu_power_w": "a lot", "cpu_source": 3});
        value["telemetry"]["cpu_energy_since_load_j"] = json!("x");
    });
    assert_eq!(junk.host, HostView::default());
    assert_eq!(junk.session.expect("session").cpu_energy_j, None);
}

// ---- the big number and the poll it asks for ---------------------------------------------

#[test]
fn the_big_number_is_what_the_phase_measures() {
    use super::gauge::GaugeKind;
    // NInfer knows its live decode rate.
    let live = view(RUNNING_NINFER);
    assert_eq!(
        now_live(&live).big_number(),
        Some((GaugeKind::Decode, 128.0))
    );
    // llama.cpp has none yet: the session average, which does not move.
    let average = view(RUNNING);
    let (kind, rate) = now_live(&average).big_number().expect("an average");
    assert_eq!(kind, GaugeKind::Average);
    assert_eq!(derive::rate(rate), "128");

    let mut now = now_live(&live).clone();
    now.phase = LivePhase::Prefill;
    now.prompt_tps = Some(8_000.0);
    assert_eq!(now.big_number(), Some((GaugeKind::Prompt, 8_000.0)));
    now.prompt_tps = None;
    assert_eq!(now.big_number(), None, "no prompt rate is no number");
    now.phase = LivePhase::Queued;
    now.prompt_tps = Some(8_000.0);
    now.decode_tps = Some(128.0);
    assert_eq!(now.big_number(), None, "a queued request has no rate");
    now.phase = LivePhase::Processing;
    assert_eq!(now.big_number(), Some((GaugeKind::Decode, 128.0)));
    now.decode_tps = None;
    now.avg_decode_tps = None;
    assert_eq!(now.big_number(), None);
}

#[test]
fn only_a_request_being_worked_on_asks_for_the_fast_poll() {
    for (name, body, fast) in [
        ("running-ninfer", RUNNING_NINFER, true),
        ("running", RUNNING, true),
        ("running-ready", RUNNING_READY, false),
        ("idle", IDLE, false),
        ("loading", LOADING, false),
        ("lent", LENT, false),
        ("crashed", CRASHED, false),
    ] {
        assert_eq!(view(body).phase.is_generating(), fast, "{name}");
    }
    let mut now = now_live(&view(RUNNING_NINFER)).clone();
    for (phase, fast) in [
        (LivePhase::Prefill, true),
        (LivePhase::Decode, true),
        (LivePhase::Processing, true),
        // Waiting is not moving: the next change is seen a second late at worst.
        (LivePhase::Queued, false),
    ] {
        now.phase = phase;
        assert_eq!(
            Phase::Running(now.clone()).is_generating(),
            fast,
            "{phase:?}"
        );
    }
}

#[test]
fn warnings_come_from_the_status_documents_deadline_and_degraded_fields() {
    // Healthy fixtures say nothing, an old daemon's payload either.
    for body in [RUNNING, LOADING, IDLE, OLD_DAEMON] {
        assert!(view(body).warnings.is_empty());
    }
    let warn = |body: &str, deadline: bool, panics: Option<u64>| {
        tweaked(body, |value| {
            value["status"]["startup"]["deadline_exceeded"] = json!(deadline);
            value["status"]["degraded"] = match panics {
                Some(panics) => json!({"lifecycle_worker_panics": panics}),
                None => Value::Null,
            };
        })
        .warnings
    };
    let words = |warnings: &[model::Warning]| -> Vec<(&'static str, String)> {
        warnings
            .iter()
            .map(|warning| (warning.badge, warning.text.clone()))
            .collect()
    };
    // The deadline counts while the model is still loading, the worker whenever it panicked.
    assert_eq!(
        words(&warn(LOADING, true, Some(2))),
        [
            (
                "DEADLINE",
                "readiness deadline exceeded (still loading)".to_string()
            ),
            (
                "DEGRADED",
                "DEGRADED: lifecycle worker panicked 2×".to_string()
            ),
        ]
    );
    // Ready (startup state `ready`): a late deadline is history.
    assert_eq!(
        words(&warn(RUNNING, true, None)),
        Vec::<(&str, String)>::new()
    );
    assert_eq!(warn(RUNNING, true, Some(1)).len(), 1);
}

#[test]
fn a_missed_readiness_deadline_is_a_warning_only_while_a_model_is_loading() {
    // A slow load passed its deadline, then the model was stopped, crashed, or lent: the
    // daemon's startup document can still say `failed` + `deadline_exceeded`, and none of
    // those screens is loading anything.
    for (name, body) in [("idle", IDLE), ("lent", LENT), ("crashed", CRASHED)] {
        let stale = tweaked(body, |value| {
            value["status"]["startup"] =
                json!({"state": "failed", "deadline_exceeded": true, "last_error": "timed out"});
        });
        assert!(
            stale
                .warnings
                .iter()
                .all(|warning| warning.badge != "DEADLINE"),
            "{name}: {:?}",
            stale.warnings.iter().map(|w| &w.text).collect::<Vec<_>>()
        );
    }
    // The degraded worker is not about loading and stays on every screen.
    let degraded = tweaked(IDLE, |value| {
        value["status"]["startup"] = json!({"state": "failed", "deadline_exceeded": true});
        value["status"]["degraded"] = json!({"lifecycle_worker_panics": 1});
    });
    assert_eq!(
        degraded
            .warnings
            .iter()
            .map(|warning| warning.badge)
            .collect::<Vec<_>>(),
        ["DEGRADED"]
    );
}
