use super::gpu_samples;
use super::load_progress_tests::{ALL_IDLE, Fixture, MAIN_LOOP};
use super::*;
use crate::sync::{LockExt, RwLockExt};

/// One slot of a llama.cpp server, busy with a request or not.
fn slots(processing: bool, decoded: u64) -> String {
    json!([{
        "id": 0, "id_task": 7, "is_processing": processing, "n_ctx": 4096,
        "n_prompt_tokens_cache": 800, "n_prompt_tokens_processed": 200,
        "next_token": [{"n_decoded": decoded, "n_remain": -1}],
    }])
    .to_string()
}

/// One observer tick that reads `energy_mj` off the board and finds the slot as `slots` says.
fn tick(fixture: &Fixture, energy_mj: u64, slots: String) {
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

fn telemetry(fixture: &Fixture) -> Value {
    fixture.plane.publish(&fixture.supervisor);
    fixture.plane.published.read_recover().telemetry.clone()
}

fn pause(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

#[test]
fn energy_is_counted_only_while_a_request_runs() {
    let fixture = Fixture::start(&[MAIN_LOOP, ALL_IDLE], "ready");
    tick(&fixture, 1_000_000, slots(false, 0));
    // 400 J go through the board while nothing is asked of the model...
    pause(400);
    tick(&fixture, 1_400_000, slots(true, 1));
    // ...and 200 J while a request, first seen here, runs for half a second.
    pause(250);
    tick(&fixture, 1_500_000, slots(true, 40));
    pause(250);
    tick(&fixture, 1_600_000, slots(false, 0));

    let telemetry = telemetry(&fixture);
    let joules = telemetry["active_energy_since_load_j"]
        .as_f64()
        .expect("the finished request was counted");
    assert!((150.0..250.0).contains(&joules), "{joules} J");
    let seconds = telemetry["active_seconds_since_load"]
        .as_f64()
        .expect("and its time");
    assert!((0.4..0.7).contains(&seconds), "{seconds} s");
    assert!(
        telemetry.get("cpu_active_energy_since_load_j").is_none(),
        "no CPU source behind the fixture"
    );
}

#[test]
fn nothing_is_counted_while_no_request_has_finished() {
    let fixture = Fixture::start(&[MAIN_LOOP, ALL_IDLE], "ready");
    tick(&fixture, 1_000_000, slots(false, 0));
    pause(200);
    tick(&fixture, 2_000_000, slots(true, 1));
    pause(200);
    // Still running: its energy is counted when it ends, not while it goes on.
    tick(&fixture, 3_000_000, slots(true, 30));
    let telemetry = telemetry(&fixture);
    assert!(telemetry.get("active_energy_since_load_j").is_none());
    assert!(telemetry.get("active_seconds_since_load").is_none());
}

#[test]
fn observer_publishes_matched_electricity_and_history_without_a_refresh_delay() {
    let fixture = Fixture::start(&[MAIN_LOOP, ALL_IDLE], "ready");
    tick(&fixture, 1_000_000, slots(false, 0));
    pause(30);
    tick(&fixture, 1_400_000, slots(true, 1));
    pause(30);
    tick(&fixture, 1_500_000, slots(true, 40));
    pause(30);
    tick(&fixture, 1_600_000, slots(false, 0));
    // Read the observation directly: no publish()/refresh() may repair this assertion.
    let published = fixture.plane.published.read_recover().telemetry.clone();
    let session = &published["electricity_session"];
    let history = &published["electricity_history"];
    assert_eq!(session["gpu"]["output_tokens"], 40);
    assert_eq!(session["gpu"]["requests"], 1);
    assert!(session["gpu"]["energy_j"].as_f64().unwrap() > 0.0);
    assert_eq!(
        session, history,
        "the first launch contributes once to history"
    );
    let stored = fixture
        .supervisor
        .lock_recover()
        .performance
        .model_history()
        .active_electricity()
        .expect("profile has electricity evidence");
    assert_eq!(serde_json::to_value(stored).unwrap(), *history);
    pause(30);
    tick(&fixture, 2_000_000, slots(false, 0));
    assert_eq!(
        fixture.plane.published.read_recover().telemetry["electricity_history"],
        *history
    );
}

#[test]
fn stopping_a_model_saves_a_request_that_finished_after_the_last_observer_tick() {
    let fixture = Fixture::start(&[MAIN_LOOP, ALL_IDLE], "ready");
    tick(&fixture, 1_000_000, slots(false, 0));
    pause(30);
    tick(&fixture, 1_400_000, slots(true, 1));
    pause(30);
    tick(&fixture, 1_500_000, slots(true, 40));
    let history = fixture
        .supervisor
        .lock_recover()
        .performance
        .model_history();
    let callback_history = history.clone();
    let weak = Arc::downgrade(&fixture.plane);
    fixture
        .supervisor
        .lock_recover()
        .performance
        .set_electricity_checkpoint(Arc::new(move |backend, port, snapshot| {
            if let Some(plane) = weak.upgrade() {
                plane.checkpoint_electricity(
                    CheckpointTarget {
                        backend,
                        port,
                        snapshot,
                        history: &callback_history,
                    },
                    || Some(1_600_000),
                    |_, _| Ok(slots(false, 0)),
                )?;
            }
            Ok(())
        }));
    pause(30);
    fixture
        .supervisor
        .lock_recover()
        .stop_primary_and_approval()
        .unwrap();
    let profile = history
        .all_profiles()
        .into_iter()
        .next()
        .expect("completed work survives retirement");
    assert_eq!(profile.history.electricity.gpu.output_tokens, 40);
    assert_eq!(profile.history.electricity.gpu.requests, 1);
    assert!(profile.history.electricity.gpu.energy_j > 0.0);
}

#[test]
fn publish_carries_the_active_energy_of_this_launch_only() {
    let fixture = Fixture::start(&[MAIN_LOOP, ALL_IDLE], "ready");
    let generation = fixture.plane.published.read_recover().telemetry["lifecycle_generation"]
        .as_u64()
        .expect("a running model has a generation");
    {
        let mut energy = fixture.plane.active_energy.lock_recover();
        energy.sample(Some(Generation::from(generation)), 0, Some(0), Some(0.0));
        energy.sample(
            Some(Generation::from(generation)),
            10_000,
            Some(4_000_000),
            Some(500.0),
        );
        energy.account(&[Window {
            start_ms: 2_000,
            end_ms: 4_000,
        }]);
    }
    let published = telemetry(&fixture);
    assert_eq!(published["active_energy_since_load_j"], 800.0);
    assert_eq!(published["cpu_active_energy_since_load_j"], 100.0);
    assert_eq!(published["active_seconds_since_load"], 2.0);

    // What another launch counted is not this one's.
    fixture.plane.active_energy.lock_recover().sample(
        Some(Generation::from(generation + 1)),
        0,
        Some(0),
        Some(0.0),
    );
    let published = telemetry(&fixture);
    for key in [
        "active_energy_since_load_j",
        "cpu_active_energy_since_load_j",
        "active_seconds_since_load",
    ] {
        assert!(published.get(key).is_none(), "{key}: {published}");
    }
}
