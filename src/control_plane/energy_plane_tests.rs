//! The energy routes and the figures they reprice, on a real plane over the fixture catalog: the
//! two reads, `POST /energy/tariff` in every case, the dashboard's `energy`, the rows' and the
//! launch's rates, and the telemetry the observer republishes.

use super::gpu_samples;
use super::load_progress_tests::{ALL_IDLE, Fixture, MAIN_LOOP};
use super::*;
use crate::energy::meter::{Part, Tick};
use crate::energy::{Force, Owner};
use crate::protocol::energy::GpuSource;
use crate::protocol::history::PerformanceHistoryDto;
use crate::testkit::TempDir;

const CATALOG: &str = include_str!("../../tests/fixtures/catalog.toml");

fn plane() -> Arc<ControlPlane> {
    let config = crate::config::parse_config(CATALOG).unwrap();
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let (plane, _receiver) = ControlPlane::new(&supervisor, None, Arc::new(AtomicBool::new(false)));
    plane.publish(&supervisor);
    plane
}

fn get(plane: &ControlPlane, path: &str) -> (u16, Value) {
    let (code, body) = plane.read(path).expect("the route exists");
    (
        code,
        serde_json::from_str(&body).expect("the daemon answers JSON"),
    )
}

fn post(plane: &ControlPlane, body: &str) -> (u16, Value) {
    let (code, body) = plane.set_tariff(body);
    (
        code,
        serde_json::from_str(&body).expect("the daemon answers JSON"),
    )
}

/// Returns once the wall clock has read a later millisecond: what a pause between two requests
/// is for here (the price steps and the request windows are told apart by it).
fn the_clock_moves_on() {
    let then = crate::clock::unix_ms();
    crate::testkit::wait_until("the clock to move on", crate::testkit::PATIENCE, || {
        crate::clock::unix_ms() > then
    });
}

/// A one-second tick that ended `ago_ms` before now.
fn recent_tick(ago_ms: u64, owner: Owner) -> Tick {
    let part = |watts: f64| Part {
        joules: watts,
        seconds: 1.0,
        watts,
    };
    Tick {
        at_ms: crate::clock::unix_ms() - ago_ms,
        seconds: 1.0,
        cpu: Some(part(60.0)),
        gpu: Some(part(240.0)),
        gpu_source: Some(GpuSource::Counter),
        owner,
    }
}

#[test]
fn the_tariff_read_without_a_price_says_so() {
    let plane = plane();
    let (code, body) = get(&plane, "/energy/tariff");
    assert_eq!(code, 200);
    assert_eq!(
        body,
        json!({"currency": null, "steps": [], "current": null, "revision": 0})
    );
}

#[test]
fn the_history_read_answers_from_the_ledger_with_the_catalogs_names() {
    let plane = plane();
    for ago in (0..120u64).rev() {
        plane.energy().add(&recent_tick(
            ago * 1_000 + 1_000,
            Owner::Model("llama-test".into()),
        ));
    }
    let now = crate::clock::unix_ms();
    let query = format!(
        "/energy/history?from_ms={}&to_ms={}&step=1h",
        now - 2 * 3_600_000,
        now + 1
    );
    let (code, body) = get(&plane, &query);
    assert_eq!(code, 200, "{body}");
    assert_eq!(body["step"], "1h");
    assert_eq!(body["currency"], Value::Null);
    assert_eq!(
        body["totals"]["cpu_wh"].as_f64().map(|wh| wh > 0.0),
        Some(true)
    );
    assert_eq!(body["totals"]["recorded_s"], 120);
    assert_eq!(body["owners"][0]["model"], "llama-test");
    assert_eq!(
        body["owners"][0]["name"], "llama-test",
        "the fixture catalog's display name"
    );
    assert!(
        body["buckets"]
            .as_array()
            .is_some_and(|buckets| !buckets.is_empty())
    );
}

#[test]
fn a_query_that_is_wrong_is_a_400_in_the_parsers_words() {
    let plane = plane();
    for (path, words) in [
        ("/energy/history", "the query needs `from_ms`"),
        (
            "/energy/history?from_ms=1&to_ms=2",
            "the query needs `step`",
        ),
        (
            "/energy/history?from_ms=1&to_ms=2&step=2h",
            "`2h` is not a step",
        ),
        (
            "/energy/history?from_ms=2&to_ms=2&step=1h",
            "`from_ms` must be before `to_ms`",
        ),
        (
            "/energy/history?from_ms=1&to_ms=1000000000000&step=1m",
            "at most 2000 are served",
        ),
    ] {
        let (code, body) = get(&plane, path);
        assert_eq!(code, 400, "{path}");
        let error = body["error"].as_str().unwrap();
        assert!(error.contains(words), "{path}: {error}");
        assert_eq!(body["ok"], false);
    }
}

#[test]
fn a_first_price_covers_the_history_and_a_later_one_starts_from_now() {
    let plane = plane();
    let (code, first) = post(&plane, r#"{"per_kwh":0.30}"#);
    assert_eq!(code, 200, "{first}");
    assert_eq!(first["applied"], true);
    assert_eq!(first["currency"], "EUR");
    assert_eq!(first["steps"], json!([{"from_ms": 0, "per_kwh": 0.30}]));
    assert_eq!(first["current"], json!({"per_kwh": 0.30, "since_ms": 0}));
    assert_eq!(first["revision"], 1);

    let (code, same) = post(&plane, r#"{"per_kwh":0.30}"#);
    assert_eq!(
        (code, same["applied"].clone(), same["revision"].clone()),
        (200, json!(false), json!(1))
    );

    let (code, later) = post(&plane, r#"{"per_kwh":0.32,"applies":"from_now"}"#);
    assert_eq!(code, 200);
    assert_eq!(later["steps"].as_array().map(Vec::len), Some(2));
    assert_eq!(later["steps"][1]["per_kwh"], 0.32);
    assert!(later["steps"][1]["from_ms"].as_u64().unwrap() > 0);
    assert_eq!(later["current"]["per_kwh"], 0.32);
    assert_eq!(later["revision"], 2);

    // The read serves the same document, without `applied`.
    let (_, read) = get(&plane, "/energy/tariff");
    let mut expected = later;
    expected.as_object_mut().unwrap().remove("applied");
    assert_eq!(read, expected);
}

#[test]
fn the_whole_history_replaces_the_timeline_and_may_change_the_currency() {
    let plane = plane();
    post(&plane, r#"{"per_kwh":0.30}"#);
    post(&plane, r#"{"per_kwh":0.32}"#);
    let (code, body) = post(
        &plane,
        r#"{"per_kwh":0.40,"currency":"chf","applies":"whole_history"}"#,
    );
    assert_eq!(code, 200, "{body}");
    assert_eq!(body["currency"], "CHF");
    assert_eq!(body["steps"], json!([{"from_ms": 0, "per_kwh": 0.40}]));
    assert_eq!(body["applied"], true);
}

#[test]
fn a_new_currency_from_now_is_a_409_with_its_code() {
    let plane = plane();
    post(&plane, r#"{"per_kwh":0.30}"#);
    let (code, body) = post(&plane, r#"{"per_kwh":0.40,"currency":"CHF"}"#);
    assert_eq!(code, 409);
    assert_eq!(body["code"], "currency_needs_whole_history");
    assert_eq!(body["error"], "a new currency applies to the whole history");
    assert_eq!(
        get(&plane, "/energy/tariff").1["currency"],
        "EUR",
        "nothing changed"
    );
}

#[test]
fn the_257th_price_is_a_409_tariff_full() {
    let plane = plane();
    post(&plane, r#"{"per_kwh":0.01}"#);
    for index in 1..256 {
        // Each step must begin after the last: the clock moves on between requests.
        the_clock_moves_on();
        let (code, body) = post(
            &plane,
            &format!(r#"{{"per_kwh":{}}}"#, f64::from(index + 1) / 1_000.0),
        );
        assert_eq!(code, 200, "{index}: {body}");
    }
    // In the same millisecond as the last step a price replaces it, so the clock moves on first.
    the_clock_moves_on();
    let (code, body) = post(&plane, r#"{"per_kwh":9.0}"#);
    assert_eq!((code, body["code"].clone()), (409, json!("tariff_full")));
}

#[test]
fn if_absent_applies_to_a_ledger_without_a_price_only() {
    let plane = plane();
    let (_, first) = post(
        &plane,
        r#"{"per_kwh":0.30,"if_absent":true,"applies":"whole_history"}"#,
    );
    assert_eq!(first["applied"], true);
    let (code, second) = post(
        &plane,
        r#"{"per_kwh":0.99,"if_absent":true,"applies":"whole_history"}"#,
    );
    assert_eq!(code, 200, "an answer, not an error");
    assert_eq!(second["applied"], false);
    assert_eq!(second["current"]["per_kwh"], 0.30);
}

#[test]
fn clear_removes_the_whole_timeline() {
    let plane = plane();
    post(&plane, r#"{"per_kwh":0.30}"#);
    let (code, cleared) = post(&plane, r#"{"clear":true}"#);
    assert_eq!(code, 200);
    assert_eq!(
        cleared,
        json!({"currency": null, "steps": [], "current": null, "revision": 2, "applied": true})
    );
    let (_, again) = post(&plane, r#"{"clear":true}"#);
    assert_eq!(again["applied"], false);
}

#[test]
fn a_body_that_is_no_price_is_a_400_in_the_validators_words() {
    let plane = plane();
    for (body, words) in [
        ("", "EOF"),
        ("not json", "expected"),
        (r#"{"per_kwh":"cheap"}"#, "invalid type"),
        (r#"{"per_kwh":0.3,"price":1}"#, "unknown field"),
        (r#"{"per_kwh":0.3,"applies":"never"}"#, "unknown variant"),
        (r#"{"per_kwh":10.5}"#, "cannot be more than 10"),
        (r#"{"per_kwh":-1}"#, "cannot be negative"),
        (
            r#"{"per_kwh":0.3,"currency":"EU"}"#,
            "a code of three letters",
        ),
        (r#"{}"#, "sets a price"),
        (r#"{"clear":true,"per_kwh":0.3}"#, "no other key"),
    ] {
        let (code, answer) = post(&plane, body);
        assert_eq!(code, 400, "{body}");
        let error = answer["error"].as_str().unwrap();
        assert!(error.contains(words), "{body}: {error}");
    }
    assert_eq!(get(&plane, "/energy/tariff").1["revision"], 0);
}

#[test]
fn the_dashboard_carries_the_energy_component_and_a_price_change_reaches_it_at_once() {
    let plane = plane();
    let (_, before) = get(&plane, "/dashboard");
    assert_eq!(
        before["energy"],
        json!({
            "tariff": null,
            "sources": {"cpu": null, "gpu": null},
            "persistence": {"status": "memory_only", "error": null},
            "recorded_since_ms": null
        })
    );
    let keys: Vec<&str> = before
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    let host = keys.iter().position(|key| *key == "host").unwrap();
    assert_eq!(keys[host + 1], "energy", "after host");

    post(&plane, r#"{"per_kwh":0.32}"#);
    let (_, after) = get(&plane, "/dashboard");
    let tariff = &after["energy"]["tariff"];
    assert_eq!(
        (
            tariff["per_kwh"].clone(),
            tariff["currency"].clone(),
            tariff["since_ms"].clone()
        ),
        (json!(0.32), json!("EUR"), json!(0))
    );
    assert!(
        after["revision"].as_u64() > before["revision"].as_u64(),
        "a client sees a change"
    );
}

/// The first model row, with the evidence of 2M answer tokens: 2.7 MJ on the board, 3.6 MJ with
/// the package.
fn measured_row(plane: &ControlPlane) {
    let ledger = |energy_j| crate::electricity::EnergyLedger {
        energy_j,
        output_tokens: 2_000_000,
        requests: 20,
        approximate_requests: 0,
    };
    let mut published = plane.published.write_recover();
    let PerformanceHistoryDto::Profiled(profiled) =
        &mut published.models.models[0].performance_history
    else {
        panic!("the fixture rows are profiled");
    };
    profiled.electricity = Some(crate::electricity::ElectricityTotals {
        gpu: ledger(2_700_000.0),
        system: ledger(3_600_000.0),
        reported_output_tokens: 2_000_000,
        observed_requests: 20,
    });
}

#[test]
fn a_price_reprices_the_rows_and_moves_the_revision_of_the_list() {
    let plane = plane();
    measured_row(&plane);
    let revision = |plane: &ControlPlane| {
        get(plane, "/dashboard").1["models_revision"]
            .as_u64()
            .unwrap()
    };
    // The first decoration is the first write of the rates.
    post(&plane, r#"{"per_kwh":0.32}"#);
    let priced = revision(&plane);
    let (_, models) = get(&plane, "/models");
    let rate = &models["models"][0]["performance_history"]["electricity_rate"];
    assert_eq!(rate["cost_per_million_output"], 0.16);
    assert_eq!(rate["currency"], "EUR");
    assert_eq!(rate["wh_per_million_output"], 500.0);

    post(&plane, r#"{"per_kwh":0.40}"#);
    assert!(
        revision(&plane) > priced,
        "a client holding the list is sent it again"
    );
    let (_, models) = get(&plane, "/models");
    assert_eq!(
        models["models"][0]["performance_history"]["electricity_rate"]["cost_per_million_output"],
        0.2
    );
    assert!(
        models["models"][1]["performance_history"]
            .get("electricity_rate")
            .is_none()
    );

    post(&plane, r#"{"clear":true}"#);
    let (_, models) = get(&plane, "/models");
    let free = &models["models"][0]["performance_history"]["electricity_rate"];
    assert!(
        free.get("cost_per_million_output").is_none() && free["wh_per_million_output"] == 500.0
    );
}

#[test]
fn the_launch_telemetry_has_its_cost_since_load_at_the_price() {
    let plane = plane();
    {
        let mut published = plane.published.write_recover();
        published.telemetry = json!({
            "lifecycle_generation": 1,
            "energy_since_load_j": 341_100.0,
            "cpu_energy_since_load_j": 72_000.0
        });
    }
    post(&plane, r#"{"per_kwh":0.32}"#);
    let (_, telemetry) = get(&plane, "/telemetry");
    assert_eq!(telemetry["energy_cost_since_load"]["total"], 0.03672);
    assert_eq!(telemetry["energy_cost_since_load"]["currency"], "EUR");
    post(&plane, r#"{"clear":true}"#);
    let (_, telemetry) = get(&plane, "/telemetry");
    assert!(telemetry.get("energy_cost_since_load").is_none());
}

/// One observer pass that reads `energy_mj` off the board and finds the slot as `slots` says.
fn observe(fixture: &Fixture, energy_mj: u64, slots: &str) {
    let slots = slots.to_owned();
    fixture.plane.observe_with_gpu(
        &fixture.supervisor,
        &fixture.probe,
        Sensors {
            sample_gpu: |_, _| gpu_samples::board(None),
            read_energy_mj: || Some(energy_mj),
            fetch_slots: |_, _| Ok(slots),
        },
    );
}

fn busy(processing: bool, decoded: u64) -> String {
    json!([{
        "id": 0, "id_task": 7, "is_processing": processing, "n_ctx": 4096,
        "n_prompt_tokens_cache": 800, "n_prompt_tokens_processed": 200,
        "next_token": [{"n_decoded": decoded, "n_remain": -1}],
    }])
    .to_string()
}

#[test]
fn the_observer_republishes_the_launchs_rate_at_the_current_price() {
    let fixture = Fixture::start(&[MAIN_LOOP, ALL_IDLE], "ready");
    let (code, _) = fixture.plane.set_tariff(r#"{"per_kwh":0.32}"#);
    assert_eq!(code, 200);
    observe(&fixture, 1_000_000, &busy(false, 0));
    the_clock_moves_on();
    observe(&fixture, 1_400_000, &busy(true, 1));
    the_clock_moves_on();
    observe(&fixture, 1_500_000, &busy(true, 40));
    the_clock_moves_on();
    observe(&fixture, 1_600_000, &busy(false, 0));

    // Read the route directly: no publish may repair this assertion.
    let (code, telemetry) = get(&fixture.plane, "/telemetry");
    assert_eq!(code, 200);
    let rate = &telemetry["electricity_rate"];
    assert_eq!(rate["basis"], "gpu", "no CPU source behind the fixture");
    assert_eq!(rate["output_tokens"], 40);
    assert_eq!(rate["currency"], "EUR");
    let wh = rate["wh_per_million_output"].as_f64().unwrap();
    let cost = rate["cost_per_million_output"].as_f64().unwrap();
    assert!(
        (cost - wh / 1_000.0 * 0.32).abs() < 1e-5,
        "{cost} for {wh} Wh"
    );

    // A price removed leaves the rate in energy only, at the next pass.
    fixture.plane.set_tariff(r#"{"clear":true}"#);
    the_clock_moves_on();
    observe(&fixture, 1_700_000, &busy(false, 0));
    let (_, telemetry) = get(&fixture.plane, "/telemetry");
    assert!(
        telemetry["electricity_rate"]
            .get("cost_per_million_output")
            .is_none()
    );
}

#[test]
fn a_ledger_on_disk_reports_a_tariff_that_cannot_be_saved_and_keeps_the_one_it_has() {
    let dir = TempDir::new("energy-plane");
    let config = crate::config::parse_config(CATALOG).unwrap();
    let supervisor = Arc::new(Mutex::new(Supervisor::with_terminal_output_and_log_dir(
        config,
        None,
        false,
        Some(dir.path().to_path_buf()),
    )));
    let (plane, _receiver) = ControlPlane::new(&supervisor, None, Arc::new(AtomicBool::new(false)));
    plane.publish(&supervisor);
    assert_eq!(
        get(&plane, "/dashboard").1["energy"]["persistence"]["status"],
        "writable"
    );
    post(&plane, r#"{"per_kwh":0.30}"#);
    // A directory where the file belongs: the write cannot replace it.
    let path = dir.join("telemetry/energy/tariff.json");
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir_all(path.join("keep")).unwrap();

    let (code, body) = post(&plane, r#"{"per_kwh":0.50}"#);
    assert_eq!(code, 500, "{body}");
    assert_eq!(body["code"], "tariff_not_saved");
    assert!(body["error"].as_str().unwrap().contains("tariff.json"));
    let (_, tariff) = get(&plane, "/energy/tariff");
    assert_eq!(
        tariff["current"]["per_kwh"], 0.30,
        "the one in memory is as it was"
    );
    assert_eq!(tariff["revision"], 1);

    // The ledger flushes what it recorded, and a restart reads it back.
    plane.energy().add(&recent_tick(1_000, Owner::None));
    plane.energy().flush(Force::Yes).unwrap();
    assert!(dir.join("telemetry/energy").read_dir().unwrap().count() >= 2);
}

#[test]
fn the_routes_answer_while_the_lifecycle_lock_is_held() {
    let config = crate::config::parse_config(CATALOG).unwrap();
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let (plane, _receiver) = ControlPlane::new(&supervisor, None, Arc::new(AtomicBool::new(false)));
    plane.publish(&supervisor);
    plane.energy().add(&recent_tick(1_000, Owner::None));
    let now = crate::clock::unix_ms();
    let history = format!(
        "/energy/history?from_ms={}&to_ms={}&step=1m",
        now - 600_000,
        now
    );

    // Held on this thread for the whole call: a route that waited for it would never answer.
    let held = supervisor.lock_recover();
    let (sender, receiver) = mpsc::channel();
    let asking = Arc::clone(&plane);
    std::thread::spawn(move || {
        let answers = (
            asking.set_tariff(r#"{"per_kwh":0.32}"#).0,
            asking.read("/energy/tariff").map(|answer| answer.0),
            asking.read(&history).map(|answer| answer.0),
            asking.read("/dashboard").map(|answer| answer.0),
        );
        // best effort: the test thread waits for this and a timeout is its failure
        let _ = sender.send(answers);
    });
    let answers = receiver
        .recv_timeout(crate::testkit::PATIENCE)
        .expect("the energy routes do not wait for the Supervisor");
    drop(held);
    assert_eq!(answers, (200, Some(200), Some(200), Some(200)));
}
