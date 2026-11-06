//! The bodies the control plane builds itself are typed: the text of `HostDto` equals, byte for
//! byte, what the map it replaced wrote, the text of the pending `/gpu` body what the `json!`
//! literal in `publish` wrote, and the keys it adds to the published `telemetry` (its recent
//! requests, its hour of history, the energy of a launch) what the `json!` assignments wrote, in
//! whatever state of the document they meet. The oracles below are those builders, kept as they
//! were.
use super::gpu_samples;
use super::load_progress_tests::{ALL_IDLE, Fixture, MAIN_LOOP};
use super::*;
use crate::active_energy::{Reading, Window as ActiveWindow};
use crate::config::parse_config;
use crate::electricity::{ElectricityTotals, EnergyLedger};
use crate::host_power::{CpuReading, CpuSource};
use crate::protocol::history::HistoryErrorDto;
use crate::protocol::telemetry::{ElectricityHistoryDto, HostEnergyDto, LaunchTelemetryDto};
use crate::protocol::to_json;
use crate::telemetry_history::Window;
use crate::testkit::TempDir;
use serde_json::json;
use std::fs;

/// The `host` component as the hand-built map wrote it before `HostDto`.
fn old_host(host: &HostCpu) -> String {
    let mut map = serde_json::Map::new();
    let Some(meter) = &host.meter else {
        return Value::Object(map).to_string();
    };
    if let Some(power_w) = host.reading.and_then(|(reading, _)| reading.power_w) {
        map.insert("cpu_power_w".into(), json!((power_w * 10.0).round() / 10.0));
    }
    map.insert("cpu_source".into(), meter.source_name().into());
    Value::Object(map).to_string()
}

fn with_meter(dir: &TempDir, source: impl FnOnce(PathBuf) -> CpuSource) -> HostCpu {
    let input = dir.join("input");
    fs::write(&input, "46800000\n").unwrap();
    HostCpu::new(Some(CpuMeter::new(source(input))))
}

fn reading(power_w: Option<f64>) -> Option<(CpuReading, Instant)> {
    Some((
        CpuReading {
            power_w,
            energy_j: 1.0,
            lifetime_j: 1.0,
            lifetime_s: 1.0,
        },
        Instant::now(),
    ))
}

fn assert_same_text(host: &HostCpu) -> String {
    let new = to_json(&host.host_dto());
    assert_eq!(new, old_host(host));
    assert_eq!(
        to_value(&host.host_dto()).to_string(),
        new,
        "the published value"
    );
    new
}

#[test]
fn without_a_source_the_body_is_an_empty_object() {
    let host = HostCpu::default();
    assert_eq!(assert_same_text(&host), "{}");
}

#[test]
fn a_source_without_a_reading_names_only_the_source() {
    let dir = TempDir::new("host-wire");
    let hwmon = with_meter(&dir, |path| CpuSource::Hwmon { path });
    assert_eq!(assert_same_text(&hwmon), r#"{"cpu_source":"hwmon"}"#);
    let rapl = with_meter(&dir, |path| CpuSource::Rapl {
        path,
        max_range_uj: 1 << 32,
    });
    assert_eq!(assert_same_text(&rapl), r#"{"cpu_source":"rapl"}"#);
}

#[test]
fn a_reading_adds_the_power_before_the_source_rounded_to_a_tenth() {
    let dir = TempDir::new("host-wire");
    let mut host = with_meter(&dir, |path| CpuSource::Hwmon { path });
    for power_w in [0.0, 46.8, 46.84, 46.86, 123.456, 1e-9, 1e12] {
        host.reading = reading(Some(power_w));
        let text = assert_same_text(&host);
        assert!(text.starts_with(r#"{"cpu_power_w":"#), "{text}");
        assert!(text.ends_with(r#","cpu_source":"hwmon"}"#), "{text}");
    }
}

#[test]
fn a_reading_without_power_and_a_power_that_is_not_finite_match_the_old_text() {
    let dir = TempDir::new("host-wire");
    let mut host = with_meter(&dir, |path| CpuSource::Hwmon { path });
    host.reading = reading(None);
    assert_eq!(assert_same_text(&host), r#"{"cpu_source":"hwmon"}"#);
    for power_w in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        host.reading = reading(Some(power_w));
        assert_eq!(
            assert_same_text(&host),
            r#"{"cpu_power_w":null,"cpu_source":"hwmon"}"#
        );
    }
}

/// The `gpu` body `publish` set until the first observation, as `json!` wrote it before
/// `GpuDto::pending`.
fn old_pending_gpu() -> Value {
    json!({"available": false, "error": "GPU observation pending"})
}

#[test]
fn the_pending_gpu_body_matches_the_old_text() {
    let new = to_json(&GpuDto::pending());
    assert_eq!(new, old_pending_gpu().to_string());
    assert_eq!(
        new,
        r#"{"available":false,"error":"GPU observation pending"}"#
    );
    assert_eq!(to_value(&GpuDto::pending()), old_pending_gpu());
}

/// The board as a plane read through the `nvidia-smi` path, with the model's process listed.
/// `model_rss_mib` joined the shape in UI7 (the model's resident system memory) and
/// `model_mapped_mib` / `model_disk_only_mib` with Task AA4 (what of the model's own files the
/// backend has mapped, and how much of that stands on the disk); a sample built by
/// `gpu_samples::fields()` reports `null` for all three, as a test host has no backend to read.
const BOARD_TEXT: &str = r#"{"available":true,"cached":false,"index":0,"name":"Synthetic Board","gpu_utilization_pct":25,"memory_utilization_pct":3,"memory_total_mib":32607,"memory_used_mib":2290,"memory_free_mib":30317,"temperature_c":40,"power_draw_w":26.1,"power_limit_w":480.0,"model_pid":null,"model_memory_mib":12000,"model_rss_mib":null,"model_mapped_mib":null,"model_disk_only_mib":null,"approval_pid":null,"approval_memory_mib":null}"#;

/// The three shapes `/gpu` serves, each with the text that shape has always had: the pending body
/// as `json!` wrote it, the unavailable body as `json!` wrote it, and a board with the keys the
/// `nvidia-smi` path writes and the two clocks, the throttle, the counter and the process list
/// left out. The whole board of the NVML path, every key it reports, is pinned where the DTO is
/// built (`gpu::wire_tests`).
fn gpu_shapes() -> Vec<(&'static str, GpuDto, &'static str)> {
    vec![
        (
            "the pending shape",
            gpu_samples::pending(),
            r#"{"available":false,"error":"GPU observation pending"}"#,
        ),
        (
            "the unavailable shape",
            gpu_samples::unavailable("nvidia-smi is not installed"),
            r#"{"available":false,"cached":false,"error":"nvidia-smi is not installed"}"#,
        ),
        (
            "a board read through nvidia-smi",
            gpu_samples::board(Some(12_000)),
            BOARD_TEXT,
        ),
    ]
}

/// The bytes a route served one board sample before the snapshot was typed: the collector's text
/// parsed into the snapshot's `Value`, which the route wrote back with `Value::to_string`.
fn gpu_text_of_the_value(dto: &GpuDto) -> String {
    serde_json::from_str::<Value>(&to_json(dto))
        .expect("the collector writes JSON")
        .to_string()
}

/// One observation of `board`, on the plane of a running model.
fn observe_board(fixture: &Fixture, board: GpuDto) {
    fixture.plane.observe_with_gpu(
        &fixture.supervisor,
        &fixture.probe,
        Sensors {
            sample_gpu: move |_, _| board,
            read_energy_mj: || None,
            fetch_slots: |_, _| Err(HttpError::Connect("no backend behind the fixture".into())),
        },
    );
}

/// The observer hands the plane what the collector built, and each route serializes it once: every
/// shape is served as the text of the DTO, byte for byte what the `Value` of the same sample
/// wrote, on `/gpu` and in the `gpu` part of `/dashboard`.
#[test]
fn every_gpu_shape_is_served_on_both_routes_as_the_text_of_the_dto() {
    let fixture = Fixture::start(&[MAIN_LOOP, ALL_IDLE], "ready");
    for (shape, dto, text) in gpu_shapes() {
        if matches!(dto, GpuDto::Pending(_)) {
            // The pending shape is a publish's own, with nothing observed.
            fixture.plane.publish(&fixture.supervisor);
        } else {
            observe_board(&fixture, dto.clone());
        }
        assert_eq!(
            text,
            gpu_text_of_the_value(&dto),
            "{shape}: the DTO writes the text the `Value` wrote"
        );

        let (code, body) = fixture.plane.read("/gpu").expect("the route exists");
        assert_eq!(code, 200);
        assert_eq!(body, text, "{shape} on `/gpu`");
        assert_eq!(
            body,
            to_json(&dto),
            "{shape} on `/gpu` is the DTO serialized once"
        );

        let (code, dashboard) = fixture.plane.read("/dashboard").expect("the route exists");
        assert_eq!(code, 200);
        let document: Value = serde_json::from_str(&dashboard).expect("the dashboard is JSON");
        assert_eq!(
            document["gpu"].to_string(),
            text,
            "the `gpu` part of `/dashboard` serves the {shape} as it stands"
        );
        assert_eq!(
            document["gpu"]
                .as_object()
                .expect("the part is an object")
                .keys()
                .len(),
            serde_json::from_str::<Value>(&body)
                .expect("the board body is JSON")
                .as_object()
                .expect("the part is an object")
                .keys()
                .len(),
            "the dashboard's `gpu` has every key `/gpu` serves"
        );
    }
}

/// Nothing has observed the board: the plane has only published what the supervisor knows.
#[test]
fn before_the_first_observation_the_gpu_routes_serve_the_pending_body() {
    let catalog = parse_config(include_str!("../../tests/fixtures/catalog.toml")).unwrap();
    let supervisor = Arc::new(Mutex::new(Supervisor::new(catalog, None)));
    let (plane, _receiver) = ControlPlane::new(&supervisor, None, Arc::new(AtomicBool::new(false)));
    plane.publish(&supervisor);
    let (code, body) = plane.read("/gpu").expect("the route exists");
    assert_eq!(code, 200);
    assert_eq!(body, old_pending_gpu().to_string());
    let (_, dashboard) = plane.read("/dashboard").expect("the route exists");
    let dashboard: Value = serde_json::from_str(&dashboard).unwrap();
    assert_eq!(dashboard["gpu"], old_pending_gpu());
}

fn record(ended_ms: u64, approximate: bool) -> RequestRecord {
    RequestRecord {
        request_id: ended_ms
            .is_multiple_of(2)
            .then(|| format!("req-{ended_ms}")),
        ended_ms,
        prompt_tokens: 200,
        cached_tokens: 100,
        output_tokens: 40,
        ttft_ms: Some(120),
        prompt_ms: Some(118.4),
        decode_tps: Some(87.654),
        duration_ms: 900,
        approximate,
    }
}

fn totals(energy_j: f64) -> ElectricityTotals {
    let ledger = EnergyLedger {
        energy_j,
        output_tokens: 40,
        requests: 1,
        approximate_requests: 0,
    };
    ElectricityTotals {
        gpu: ledger.clone(),
        system: ledger,
        reported_output_tokens: 40,
        observed_requests: 1,
    }
}

/// The published `telemetry` in the states the writers meet it in: a snapshot of a backend that
/// reports nothing of its own, one that reports requests, one that has every key already, one
/// that holds keys a stopped session left, and one that is not there at all.
fn published_telemetry() -> Vec<Value> {
    let snapshot =
        json!({"available": true, "lifecycle_generation": 7, "totals": {"generated_tokens": 3}});
    let reporting = json!({"available": true, "recent_requests": [{"ended_ms": 5}], "error": null});
    let full = json!({
        "available": true, "recent_requests": [], "window_1h": {"seconds": 1.0},
        "energy_since_load_j": 1.5, "electricity_session": {"stale": true},
        "active_energy_since_load_j": 1.0, "cpu_active_energy_since_load_j": 2.0,
        "active_seconds_since_load": 3.0, "cpu_energy_since_load_j": 4.0,
        "electricity_history": {"stale": true}, "electricity_history_error": {"code": "x"},
        "last": 1,
    });
    let stale = json!({"available": true, "active_seconds_since_load": 9.0, "x": 1,
        "cpu_active_energy_since_load_j": 8.0});
    vec![snapshot, reporting, full, stale, json!({}), Value::Null]
}

fn old_set_recent_requests(telemetry: &mut Value, recent: &[RequestRecord]) {
    if !recent.is_empty() {
        telemetry["recent_requests"] = json!(recent);
    }
}

/// What the plane may have to say of a launch: no hour of history or one, and no energy, none
/// or some, with and without finished requests.
fn launch_cases() -> Vec<(Vec<RequestRecord>, Option<Window>, Option<f64>)> {
    let window = Window {
        seconds: 3600.0,
        prefill_pct: Some(12.5),
        decode_pct: Some(30.0),
        idle_pct: None,
        energy_j: Some(1234.5),
        generated: Some(900),
    };
    let mut cases = Vec::new();
    for recent in [Vec::new(), vec![record(10, false), record(11, true)]] {
        for window in [None, Some(window)] {
            for energy in [None, Some(0.0), Some(1_234.567)] {
                cases.push((recent.clone(), window, energy));
            }
        }
    }
    cases
}

#[test]
fn the_launch_keys_match_the_old_text_in_every_state() {
    for start in published_telemetry() {
        for (recent, window, energy) in launch_cases() {
            let mut old = start.clone();
            old_set_recent_requests(&mut old, &recent);
            if let Some(window) = window {
                old["window_1h"] = json!(window);
            }
            if let Some(joules) = energy {
                old["energy_since_load_j"] = json!(joules);
            }
            let mut new = start.clone();
            LaunchTelemetryDto {
                window_1h: window,
                energy_since_load_j: energy,
                ..LaunchTelemetryDto::recent(&recent)
            }
            .apply_to(&mut new);
            assert_eq!(new.to_string(), old.to_string(), "from {start}");
        }
    }
}

/// `publish_electricity_session` before `ElectricitySessionDto`.
fn old_publish_electricity_session(telemetry: &mut Value, measured: &ActiveEnergy) {
    telemetry["electricity_session"] = json!(measured.electricity());
    if let Some(fields) = telemetry.as_object_mut() {
        for key in [
            "active_energy_since_load_j",
            "cpu_active_energy_since_load_j",
            "active_seconds_since_load",
        ] {
            fields.remove(key);
        }
    }
    if let Some(active) = measured.active() {
        telemetry["active_energy_since_load_j"] = json!(to_millis(active.gpu_j));
        if let Some(cpu_j) = active.cpu_j {
            telemetry["cpu_active_energy_since_load_j"] = json!(to_millis(cpu_j));
        }
        telemetry["active_seconds_since_load"] = json!(to_millis(active.seconds));
    }
}

/// A launch that drew 800 J on the board and, when `cpu_j` reads, 300 J on the package in the two
/// seconds a request ran.
fn measured(cpu_j: Option<f64>) -> ActiveEnergy {
    let mut energy = ActiveEnergy::new();
    let generation = Some(Generation::from(1));
    let reading = |t_ms, gpu_mj, cpu_j| Reading {
        t_ms,
        gpu_mj: Some(gpu_mj),
        cpu_j,
        cpu_epoch: cpu_j.map(|_| 1),
    };
    energy.sample_with_cpu_epoch(generation, reading(1_000, 1_000_000, cpu_j.map(|_| 100.0)));
    energy.sample_with_cpu_epoch(
        generation,
        reading(3_000, 1_800_000, cpu_j.map(|j| 100.0 + j)),
    );
    energy.account(&[ActiveWindow {
        start_ms: 1_000,
        end_ms: 3_000,
    }]);
    energy
}

#[test]
fn the_electricity_session_matches_the_old_text_in_every_state() {
    let nothing_counted = ActiveEnergy::new();
    for energy in [nothing_counted, measured(Some(300.0)), measured(None)] {
        for start in published_telemetry() {
            let mut old = start.clone();
            old_publish_electricity_session(&mut old, &energy);
            let mut new = start.clone();
            electricity_session(&energy).apply_to(&mut new);
            assert_eq!(new.to_string(), old.to_string(), "from {start}");
        }
    }
    let mut counted = json!({"available": true});
    publish_electricity_session(&mut counted, &measured(Some(300.0)));
    assert_eq!(counted["cpu_active_energy_since_load_j"], 300.0);
    assert_eq!(counted["active_seconds_since_load"], 2.0);
}

#[test]
fn the_cpu_energy_key_matches_the_old_text() {
    for start in published_telemetry() {
        for joules in [0.0, 12.5, 1e9] {
            let mut old = start.clone();
            old["cpu_energy_since_load_j"] = json!(joules);
            let mut new = start.clone();
            HostEnergyDto::of(joules).apply_to(&mut new);
            assert_eq!(new.to_string(), old.to_string(), "from {start}");
        }
    }
}

/// The observer's two writes, before `ElectricityHistoryDto`.
fn old_observed_history(
    telemetry: &mut Value,
    history: Option<&ElectricityTotals>,
    error: Option<&HistoryErrorDto>,
) {
    if let Some(totals) = history {
        telemetry["electricity_history"] = json!(totals);
    }
    match error {
        None => {
            if let Some(fields) = telemetry.as_object_mut() {
                fields.remove("electricity_history_error");
            }
        }
        Some(error) => telemetry["electricity_history_error"] = json!(error),
    }
}

#[test]
fn the_observed_electricity_history_matches_the_old_text() {
    let failure = HistoryErrorDto {
        code: Some("history_io".to_owned()),
        message: "failed to write \"x\"".to_owned(),
    };
    for start in published_telemetry() {
        for history in [None, Some(totals(2_500.5))] {
            for error in [None, Some(&failure)] {
                let mut old = start.clone();
                old_observed_history(&mut old, history.as_ref(), error);
                let mut new = start.clone();
                ElectricityHistoryDto {
                    electricity_history: history.clone(),
                    electricity_history_error: error.cloned(),
                }
                .apply_to(&mut new);
                assert_eq!(new.to_string(), old.to_string(), "from {start}");
            }
        }
    }
}
