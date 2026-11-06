//! The shared steps of the history: reading one entry, updating the active one and adding
//! cumulative readings to a total.
use super::tests::{PROFILE_ID, identity, snapshot};
use super::*;
use crate::testkit::TempDir;

const OTHER_PROFILE_ID: &str = "22222222222222222222222222222222";

fn profile(id: &str) -> ProfileDescriptor {
    ProfileDescriptor {
        id: id.to_owned(),
        label: format!("profile {id}"),
    }
}

fn totals(gpu_j: f64, system_j: f64, output: u64, requests: u64) -> ElectricityTotals {
    let ledger = |energy_j| EnergyLedger {
        energy_j,
        output_tokens: output,
        requests,
        approximate_requests: 0,
    };
    ElectricityTotals {
        gpu: ledger(gpu_j),
        system: ledger(system_j),
        reported_output_tokens: output,
        observed_requests: requests,
    }
}

#[test]
fn with_entry_and_with_active_see_the_same_state_as_the_old_accessors() {
    let history = ModelHistory::open(None);
    let first = identity("alpha", 10, 1);
    history.start_session(&first, profile(PROFILE_ID)).unwrap();
    assert!(
        history
            .observe(
                &snapshot(&first, Some(100), Some(2.0), Some(50), Some(5.0)),
                10
            )
            .unwrap()
    );
    history.record_peak_vram(9_000);
    let spent = totals(3_000.0, 3_600.0, 100, 1);
    assert!(
        history
            .observe_electricity(Generation::from(1), &spent, 11)
            .unwrap()
    );

    // The active profile has everything, and every reader agrees on it.
    let view = history.lookup("alpha", PROFILE_ID).expect("speed history");
    assert_eq!((view.prompt_tps, view.decode_tps), (Some(50.0), Some(10.0)));
    assert_eq!(view.sessions, 1);
    assert_eq!(history.peak_vram_mib("alpha", PROFILE_ID), Some(9_000));
    assert_eq!(history.active_peak_vram_mib(), Some(9_000));
    assert_eq!(history.active_electricity(), Some(spent.clone()));
    assert_eq!(
        history.lookup_electricity("alpha", PROFILE_ID),
        Some(spent.clone())
    );
    assert_eq!(
        history.with_active(|entry| Some(entry.sessions)),
        history.with_entry("alpha", PROFILE_ID, |entry| Some(entry.sessions)),
        "the active entry is the entry of the active key"
    );

    // A profile that holds only a peak has no speed and no electricity to show, but a peak.
    let second = identity("alpha", 11, 2);
    history
        .start_session(&second, profile(OTHER_PROFILE_ID))
        .unwrap();
    history.record_peak_vram(5_000);
    assert_eq!(history.lookup("alpha", OTHER_PROFILE_ID), None);
    assert_eq!(
        history.peak_vram_mib("alpha", OTHER_PROFILE_ID),
        Some(5_000)
    );
    assert_eq!(history.active_peak_vram_mib(), Some(5_000));
    assert_eq!(history.active_electricity(), None);
    assert_eq!(history.lookup_electricity("alpha", OTHER_PROFILE_ID), None);
    assert_eq!(
        history.with_active(|entry| Some(entry.peak_vram_mib)),
        history.with_entry("alpha", OTHER_PROFILE_ID, |entry| Some(entry.peak_vram_mib)),
    );
    // The first profile is still readable by key while another one is active.
    assert_eq!(history.lookup_electricity("alpha", PROFILE_ID), Some(spent));
    assert_eq!(history.peak_vram_mib("alpha", PROFILE_ID), Some(9_000));

    // An entry that does not exist reads as absent through every accessor.
    assert_eq!(history.lookup("alpha", "f".repeat(32).as_str()), None);
    assert_eq!(history.lookup("beta", PROFILE_ID), None);
    assert_eq!(history.peak_vram_mib("beta", PROFILE_ID), None);
    assert_eq!(history.lookup_electricity("beta", PROFILE_ID), None);
    assert_eq!(history.with_entry("beta", PROFILE_ID, |_| Some(())), None);

    // With no active session there is no active entry.
    assert!(history.finish_session(&second));
    assert_eq!(history.active_peak_vram_mib(), None);
    assert_eq!(history.active_electricity(), None);
    assert_eq!(history.with_active(|_| Some(())), None);
}

/// `finite_rate` as `model_history` had it before the shared one in `performance` replaced it.
fn former_finite_rate(tokens: u64, seconds: f64) -> Option<f64> {
    if tokens == 0 || !seconds.is_finite() || seconds <= 0.0 {
        return None;
    }
    let rate = tokens as f64 / seconds;
    rate.is_finite().then_some(rate)
}

#[test]
fn history_speed_keeps_its_former_rules_on_the_shared_finite_rate() {
    let readings = [
        (0, 0.0),
        (0, 5.0),
        (10, 0.0),
        (10, -1.0),
        (10, f64::NAN),
        (10, f64::INFINITY),
        (10, f64::NEG_INFINITY),
        (10, 2.0),
        (1, 3.0),
        (u64::MAX, 1.0),
        (u64::MAX, f64::MIN_POSITIVE),
        (7, 1e-320),
    ];
    for (tokens, seconds) in readings {
        let aggregate = Aggregate {
            prompt_tokens: tokens,
            prompt_seconds: seconds,
            decode_tokens: tokens,
            decode_seconds: seconds,
            ..Aggregate::default()
        };
        let view = history_view(&aggregate);
        let expected = former_finite_rate(tokens, seconds);
        assert_eq!(view.prompt_tps, expected, "{tokens} tokens in {seconds} s");
        assert_eq!(view.decode_tps, expected, "{tokens} tokens in {seconds} s");
    }
}

#[test]
fn add_delta_keeps_each_overflow_text() {
    // Counters add the growth between two readings and say "counter" when they run out.
    let mut counter = 100_u64;
    counter.add_delta(&10, &15).unwrap();
    assert_eq!(counter, 105);
    let mut full = u64::MAX;
    let error = full.add_delta(&0, &1).unwrap_err();
    assert_eq!(error.code(), "history_counter_overflow");
    assert_eq!(error.to_string(), "history electricity counter overflow");
    assert_eq!(full, u64::MAX, "a failed add leaves the total as it was");

    // Joules add the same way and say "energy"; a total that is not a finite amount is refused.
    let mut joules = 1.5_f64;
    joules.add_delta(&2.0, &4.0).unwrap();
    assert_eq!(joules, 3.5);
    let mut huge = f64::MAX;
    let error = huge.add_delta(&0.0, &f64::MAX).unwrap_err();
    assert_eq!(error.code(), "history_counter_overflow");
    assert_eq!(error.to_string(), "history request energy overflow");

    // A reading adds every ledger and counter of it.
    let mut total = totals(100.0, 200.0, 10, 1);
    total
        .add_delta(&totals(1.0, 2.0, 3, 1), &totals(4.0, 8.0, 7, 2))
        .unwrap();
    assert_eq!(total.gpu.energy_j, 103.0);
    assert_eq!(total.system.energy_j, 206.0);
    assert_eq!(total.gpu.output_tokens, 14);
    assert_eq!(total.system.requests, 2);
    assert_eq!(total.reported_output_tokens, 14);
    assert_eq!(total.observed_requests, 2);

    // The first thing that runs out names itself: a ledger's energy before its counters.
    let mut ledger = EnergyLedger {
        energy_j: f64::MAX,
        output_tokens: u64::MAX,
        requests: 0,
        approximate_requests: 0,
    };
    let grown = EnergyLedger {
        energy_j: f64::MAX,
        output_tokens: 1,
        ..EnergyLedger::default()
    };
    let error = ledger
        .add_delta(&EnergyLedger::default(), &grown)
        .unwrap_err();
    assert_eq!(error.to_string(), "history request energy overflow");
    ledger.energy_j = 0.0;
    let error = ledger
        .add_delta(&EnergyLedger::default(), &grown)
        .unwrap_err();
    assert_eq!(error.to_string(), "history electricity counter overflow");
}

#[test]
fn a_full_session_counter_names_the_update_that_ran_out_of_it() {
    let directory = TempDir::new("model-history");
    let path = directory.path().join("model-speeds.json");
    fs::write(
        &path,
        serde_json::to_vec(&serde_json::json!({
            "schema_version": 1,
            "saved_at_ms": 1,
            "profiles": [{
                "model": "model",
                "profile_id": PROFILE_ID,
                "label": format!("profile {PROFILE_ID}"),
                "prompt_tokens": 10,
                "decode_tokens": 5,
                "prompt_seconds": 1.0,
                "decode_seconds": 1.0,
                "sessions": u64::MAX,
                "last_used_ms": 1
            }]
        }))
        .unwrap(),
    )
    .unwrap();
    let history = ModelHistory::open(Some(path));
    let active = identity("model", 10, 1);
    history.start_session(&active, profile(PROFILE_ID)).unwrap();

    let error = history
        .observe(&snapshot(&active, Some(1), Some(1.0), None, None), 2)
        .unwrap_err();
    assert_eq!(error.code(), "history_counter_overflow");
    assert_eq!(error.to_string(), "history session count overflow");
    let error = history
        .observe_electricity(Generation::from(1), &totals(10.0, 12.0, 1, 1), 3)
        .unwrap_err();
    assert_eq!(error.code(), "history_counter_overflow");
    assert_eq!(error.to_string(), "history electricity counter overflow");

    // Neither failed update left anything behind.
    let unchanged = history.lookup("model", PROFILE_ID).unwrap();
    assert_eq!(
        (unchanged.prompt_tokens, unchanged.sessions),
        (10, u64::MAX)
    );
    assert_eq!(unchanged.last_used_ms, Some(1));
    assert_eq!(history.revision(), 0);
}

#[test]
fn an_update_without_a_matching_session_changes_nothing() {
    let history = ModelHistory::open(None);
    let active = identity("model", 10, 1);
    // No session yet: a snapshot and a reading of electricity have no profile to join.
    assert!(
        !history
            .observe(&snapshot(&active, Some(1), Some(1.0), None, None), 1)
            .unwrap()
    );
    assert!(
        !history
            .observe_electricity(Generation::from(1), &totals(1.0, 1.0, 1, 1), 1)
            .unwrap()
    );
    history.start_session(&active, profile(PROFILE_ID)).unwrap();
    // Another launch's snapshot and generation are not this session's.
    let stranger = identity("model", 99, 7);
    assert!(
        !history
            .observe(&snapshot(&stranger, Some(1), Some(1.0), None, None), 2)
            .unwrap()
    );
    assert!(
        !history
            .observe_electricity(Generation::from(7), &totals(1.0, 1.0, 1, 1), 2)
            .unwrap()
    );
    assert_eq!(history.revision(), 0);
    assert_eq!(history.lookup("model", PROFILE_ID), None);
}

#[test]
fn a_counter_reset_moves_the_cursor_without_a_new_revision() {
    let history = ModelHistory::open(None);
    let active = identity("model", 10, 1);
    history.start_session(&active, profile(PROFILE_ID)).unwrap();
    assert!(
        history
            .observe(&snapshot(&active, Some(100), Some(2.0), None, None), 1)
            .unwrap()
    );
    let revision = history.revision();
    // The backend restarted its counters below the cursor: nothing is added, the cursor
    // follows them down, and the next reading counts from there.
    assert!(
        !history
            .observe(&snapshot(&active, Some(10), Some(0.5), None, None), 2)
            .unwrap()
    );
    assert_eq!(history.revision(), revision);
    assert!(
        history
            .observe(&snapshot(&active, Some(30), Some(1.5), None, None), 3)
            .unwrap()
    );
    let view = history.lookup("model", PROFILE_ID).unwrap();
    assert_eq!(view.prompt_tokens, 100 + 20);
    assert_eq!(view.prompt_seconds, 2.0 + 1.0);
    assert_eq!(view.sessions, 1, "the session counts once");
}
