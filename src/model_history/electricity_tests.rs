use super::tests::{PROFILE_ID, identity, snapshot};
use super::*;
use crate::electricity::{ElectricityTotals, EnergyLedger};
use crate::sync::LockExt;
use crate::testkit::TempDir;

const OTHER_PROFILE_ID: &str = "22222222222222222222222222222222";

fn profile(id: &str) -> ProfileDescriptor {
    ProfileDescriptor {
        id: id.to_owned(),
        label: format!("profile {id}"),
    }
}

fn electricity(gpu_j: f64, system_j: f64, output: u64, requests: u64) -> ElectricityTotals {
    ElectricityTotals {
        gpu: EnergyLedger {
            energy_j: gpu_j,
            output_tokens: output,
            requests,
            approximate_requests: 0,
        },
        system: EnergyLedger {
            energy_j: system_j,
            output_tokens: output,
            requests,
            approximate_requests: 0,
        },
        reported_output_tokens: output,
        observed_requests: requests,
    }
}

#[test]
fn aggregates_raw_electricity_across_launches_and_roundtrips_without_duplicates() {
    let directory = TempDir::new("model-history");
    let path = directory.path().join("model-speeds.json");
    let first = identity("model", 10, 1);
    let history = ModelHistory::open(Some(path.clone()));
    history.start_session(&first, profile(PROFILE_ID)).unwrap();
    let first_totals = electricity(3000.0, 3600.0, 100, 1);
    assert!(
        history
            .observe_electricity(Generation::from(1), &first_totals, 10)
            .unwrap()
    );
    assert!(
        !history
            .observe_electricity(Generation::from(1), &first_totals, 11)
            .unwrap()
    );
    assert_eq!(history.active_electricity(), Some(first_totals.clone()));
    assert!(!history.flush_if_due(11).unwrap());
    assert!(history.finish_session(&first));
    assert!(history.flush_if_due(12).unwrap());
    assert!(history.active_electricity().is_none());
    drop(history);

    let history = ModelHistory::open(Some(path.clone()));
    assert_eq!(
        history.lookup_electricity("model", PROFILE_ID),
        Some(first_totals)
    );
    let second = identity("model", 11, 2);
    history.start_session(&second, profile(PROFILE_ID)).unwrap();
    let second_totals = electricity(6000.0, 7200.0, 900, 2);
    assert!(
        history
            .observe_electricity(Generation::from(2), &second_totals, 20)
            .unwrap()
    );
    assert!(
        !history
            .observe_electricity(Generation::from(2), &second_totals, 21)
            .unwrap()
    );
    let combined = history.active_electricity().unwrap();
    assert_eq!(combined, electricity(9000.0, 10800.0, 1000, 3));
    // Store the ratio's operands, so both weighting and later tariff changes
    // are correct. Arithmetic average of the two launch rates would differ.
    let cost_at_tariff = |tariff: f64| {
        combined.system.energy_j / 3_600_000.0 * tariff / combined.system.output_tokens as f64
            * 1_000_000.0
    };
    assert_eq!(cost_at_tariff(1.0), 3.0);
    assert_eq!(cost_at_tariff(2.0), 6.0);
    assert_eq!(history.all_profiles()[0].history.sessions, 2);
    assert_eq!(history.all_profiles()[0].history.last_used_ms, Some(20));
    assert_eq!(history.all_profiles()[0].history.electricity, combined);
    assert!(history.flush(true, 22).unwrap());
    drop(history);
    let history = ModelHistory::open(Some(path));
    assert_eq!(
        history.lookup_electricity("model", PROFILE_ID),
        Some(combined)
    );
}

#[test]
fn electricity_and_speed_share_one_session_without_sharing_token_denominators() {
    let history = ModelHistory::open(None);
    let active = identity("model", 10, 1);
    history.start_session(&active, profile(PROFILE_ID)).unwrap();
    history
        .observe(
            &snapshot(&active, Some(300), Some(3.0), Some(1000), Some(5.0)),
            1,
        )
        .unwrap();
    history
        .observe_electricity(Generation::from(1), &electricity(10.0, 12.0, 20, 1), 2)
        .unwrap();
    let view = history.lookup("model", PROFILE_ID).unwrap();
    assert_eq!(view.sessions, 1);
    assert_eq!(view.decode_tokens, 1000);
    assert_eq!(view.electricity.system.output_tokens, 20);
    assert_eq!(view.decode_tps, Some(200.0));
}

#[test]
fn legacy_documents_retain_speed_and_peak_without_fabricating_electricity() {
    let directory = TempDir::new("model-history");
    let path = directory.path().join("model-speeds.json");
    fs::write(&path, serde_json::to_vec(&serde_json::json!({
        "schema_version": 1,
        "saved_at_ms": 100,
        "profiles": [{
            "model": "model", "profile_id": PROFILE_ID, "label": format!("profile {PROFILE_ID}"),
            "prompt_tokens": 200, "decode_tokens": 100,
            "prompt_seconds": 2.0, "decode_seconds": 4.0,
            "sessions": 2, "last_used_ms": 99, "peak_vram_mib": 12000,
        }],
    })).unwrap()).unwrap();
    let history = ModelHistory::open(Some(path.clone()));
    assert_eq!(history.persistence().status, PersistenceStatus::Writable);
    let view = history.lookup("model", PROFILE_ID).unwrap();
    assert_eq!(view.prompt_tps, Some(100.0));
    assert_eq!(view.decode_tps, Some(25.0));
    assert_eq!(view.sessions, 2);
    assert_eq!(view.electricity, ElectricityTotals::default());
    assert!(history.lookup_electricity("model", PROFILE_ID).is_none());
    assert_eq!(history.peak_vram_mib("model", PROFILE_ID), Some(12000));
    let active = identity("model", 10, 1);
    history.start_session(&active, profile(PROFILE_ID)).unwrap();
    history
        .observe_electricity(Generation::from(1), &electricity(10.0, 12.0, 20, 1), 101)
        .unwrap();
    history.flush(true, 102).unwrap();
    drop(history);
    let reloaded = ModelHistory::open(Some(path));
    let view = reloaded.lookup("model", PROFILE_ID).unwrap();
    assert_eq!(view.prompt_tokens, 200);
    assert_eq!(view.decode_tokens, 100);
    assert_eq!(view.sessions, 3);
    assert_eq!(view.electricity, electricity(10.0, 12.0, 20, 1));
    assert_eq!(reloaded.peak_vram_mib("model", PROFILE_ID), Some(12000));
}

#[test]
fn profiles_remain_isolated_and_stale_generations_cannot_contribute() {
    let history = ModelHistory::open(None);
    let first = identity("model", 10, 1);
    history.start_session(&first, profile(PROFILE_ID)).unwrap();
    history
        .observe_electricity(Generation::from(1), &electricity(10.0, 12.0, 20, 1), 1)
        .unwrap();
    let second = identity("model", 11, 2);
    history
        .start_session(&second, profile(OTHER_PROFILE_ID))
        .unwrap();
    assert!(
        !history
            .observe_electricity(Generation::from(1), &electricity(100.0, 120.0, 200, 2), 2)
            .unwrap()
    );
    assert!(history.active_electricity().is_none());
    history
        .observe_electricity(Generation::from(2), &electricity(30.0, 36.0, 40, 1), 3)
        .unwrap();
    assert_eq!(
        history.lookup_electricity("model", PROFILE_ID),
        Some(electricity(10.0, 12.0, 20, 1))
    );
    assert_eq!(
        history.active_electricity(),
        Some(electricity(30.0, 36.0, 40, 1))
    );
}

#[test]
fn backwards_cumulative_electricity_is_ignored_without_recounting_old_work() {
    let history = ModelHistory::open(None);
    let active = identity("model", 10, 1);
    history.start_session(&active, profile(PROFILE_ID)).unwrap();
    let original = electricity(1000.0, 1200.0, 100, 1);
    history
        .observe_electricity(Generation::from(1), &original, 1)
        .unwrap();
    assert!(
        !history
            .observe_electricity(Generation::from(1), &electricity(500.0, 600.0, 50, 1), 2)
            .unwrap()
    );
    assert!(
        !history
            .observe_electricity(Generation::from(1), &original, 3)
            .unwrap()
    );
    let next = electricity(1100.0, 1320.0, 110, 2);
    assert!(
        history
            .observe_electricity(Generation::from(1), &next, 4)
            .unwrap()
    );
    assert_eq!(history.active_electricity(), Some(next));
    assert_eq!(history.all_profiles()[0].history.sessions, 1);
}

#[test]
fn zero_output_request_electricity_is_persisted_with_session_evidence() {
    let directory = TempDir::new("model-history");
    let path = directory.path().join("model-speeds.json");
    let history = ModelHistory::open(Some(path.clone()));
    let active = identity("model", 10, 1);
    history.start_session(&active, profile(PROFILE_ID)).unwrap();
    let failure = electricity(10.0, 12.0, 0, 1);
    assert!(
        history
            .observe_electricity(Generation::from(1), &failure, 7)
            .unwrap()
    );
    assert!(history.lookup("model", PROFILE_ID).is_none());
    let view = &history.all_profiles()[0].history;
    assert_eq!(view.sessions, 1);
    assert_eq!(view.last_used_ms, Some(7));
    assert_eq!(view.electricity, failure);
    history.finish_session(&active);
    assert!(history.flush_if_due(8).unwrap());
    drop(history);
    let reloaded = ModelHistory::open(Some(path));
    assert_eq!(reloaded.persistence().status, PersistenceStatus::Writable);
    assert_eq!(
        reloaded.lookup_electricity("model", PROFILE_ID),
        Some(failure)
    );
}

#[test]
fn invalid_electricity_observation_is_transactional_and_preserves_disk_history() {
    let directory = TempDir::new("model-history");
    let path = directory.path().join("model-speeds.json");
    let history = ModelHistory::open(Some(path.clone()));
    let active = identity("model", 10, 1);
    history.start_session(&active, profile(PROFILE_ID)).unwrap();
    let original = electricity(10.0, 12.0, 20, 1);
    history
        .observe_electricity(Generation::from(1), &original, 1)
        .unwrap();
    history.flush(true, 2).unwrap();
    let bytes = fs::read(&path).unwrap();
    let revision = history.revision();
    let mut invalid = Vec::new();
    for bad_energy in [f64::NAN, f64::INFINITY, -1.0] {
        let mut bad = original.clone();
        bad.gpu.energy_j = bad_energy;
        invalid.push(bad);
    }
    let mut bad = original.clone();
    bad.system.approximate_requests = 2;
    invalid.push(bad);
    let mut bad = original.clone();
    bad.gpu.output_tokens = 21;
    invalid.push(bad);
    let mut bad = original.clone();
    bad.gpu.requests = 0;
    invalid.push(bad);
    for bad in invalid {
        assert!(
            history
                .observe_electricity(Generation::from(1), &bad, 3)
                .is_err()
        );
        assert_eq!(history.active_electricity(), Some(original.clone()));
        assert_eq!(history.revision(), revision);
        assert!(!history.persistence().dirty);
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
    // The cursor must also remain untouched after a rejected observation.
    assert!(
        history
            .observe_electricity(Generation::from(1), &electricity(20.0, 24.0, 40, 2), 4)
            .unwrap()
    );
    assert_eq!(
        history.active_electricity(),
        Some(electricity(20.0, 24.0, 40, 2))
    );
}

#[test]
fn invalid_persisted_electricity_is_preserved_instead_of_replaced() {
    let directory = TempDir::new("model-history");
    let path = directory.path().join("model-speeds.json");
    let contents = serde_json::to_vec(&serde_json::json!({
        "schema_version": 1, "saved_at_ms": 100,
        "profiles": [{
            "model": "model", "profile_id": PROFILE_ID, "label": format!("profile {PROFILE_ID}"),
            "prompt_tokens": 200, "decode_tokens": 100,
            "prompt_seconds": 2.0, "decode_seconds": 4.0,
            "sessions": 2, "last_used_ms": 99,
            "electricity": {
                "gpu": {"energy_j": -1.0, "output_tokens": 0, "requests": 1, "approximate_requests": 0},
                "system": {"energy_j": 0.0, "output_tokens": 0, "requests": 0, "approximate_requests": 0},
                "reported_output_tokens": 0, "observed_requests": 1,
            },
        }],
    })).unwrap();
    fs::write(&path, &contents).unwrap();
    let history = ModelHistory::open(Some(path.clone()));
    assert_eq!(history.persistence().status, PersistenceStatus::Error);
    assert_eq!(
        history.persistence().error.unwrap().code(),
        "history_corrupt"
    );
    let active = identity("model", 10, 1);
    history.start_session(&active, profile(PROFILE_ID)).unwrap();
    history
        .observe_electricity(Generation::from(1), &electricity(10.0, 12.0, 20, 1), 101)
        .unwrap();
    assert!(history.flush(true, 102).is_err());
    assert_eq!(fs::read(&path).unwrap(), contents);
}

#[test]
fn matched_electricity_denominators_and_coverage_survive_roundtrip() {
    let directory = TempDir::new("model-history");
    let path = directory.path().join("model-speeds.json");
    let history = ModelHistory::open(Some(path.clone()));
    let active = identity("model", 10, 1);
    history.start_session(&active, profile(PROFILE_ID)).unwrap();
    let totals = ElectricityTotals {
        gpu: EnergyLedger {
            energy_j: 30.0,
            output_tokens: 100,
            requests: 2,
            approximate_requests: 1,
        },
        system: EnergyLedger {
            energy_j: 20.0,
            output_tokens: 40,
            requests: 1,
            approximate_requests: 1,
        },
        reported_output_tokens: 200,
        observed_requests: 3,
    };
    history
        .observe_electricity(Generation::from(1), &totals, 1)
        .unwrap();
    history.flush(true, 2).unwrap();
    drop(history);
    let history = ModelHistory::open(Some(path));
    assert_eq!(
        history.lookup_electricity("model", PROFILE_ID),
        Some(totals)
    );
}

#[test]
fn electricity_aggregate_overflow_does_not_advance_launch_cursor_or_revision() {
    for first_totals in [
        electricity(1.0, 1.0, u64::MAX, 1),
        electricity(f64::MAX, f64::MAX, 1, 1),
    ] {
        let history = ModelHistory::open(None);
        let first = identity("model", 10, 1);
        history.start_session(&first, profile(PROFILE_ID)).unwrap();
        history
            .observe_electricity(Generation::from(1), &first_totals, 1)
            .unwrap();
        let second = identity("model", 11, 2);
        history.start_session(&second, profile(PROFILE_ID)).unwrap();
        let revision = history.revision();
        let next = if first_totals.system.energy_j == f64::MAX {
            electricity(f64::MAX, f64::MAX, 1, 1)
        } else {
            electricity(1.0, 1.0, 1, 1)
        };
        let error = history
            .observe_electricity(Generation::from(2), &next, 2)
            .unwrap_err();
        assert_eq!(error.code(), "history_counter_overflow");
        assert_eq!(history.revision(), revision);
        assert_eq!(history.active_electricity(), Some(first_totals));
        let state = history.inner.state.lock_recover();
        assert_eq!(
            state.active.as_ref().unwrap().electricity,
            ElectricityTotals::default()
        );
    }
}
