use super::*;
use serde_json::json;

fn steady(first_s: u64, last_s: u64) -> ActiveEnergy {
    let mut energy = ActiveEnergy::new();
    for second in first_s..=last_s {
        energy.sample(
            Some(Generation::from(1)),
            second * 1_000,
            Some(second * 100_000),
            Some(second as f64 * 50.0),
        );
    }
    energy
}

fn reading(t_ms: u64, gpu_mj: Option<u64>, cpu_j: Option<f64>, cpu_epoch: Option<u64>) -> Reading {
    Reading {
        t_ms,
        gpu_mj,
        cpu_j,
        cpu_epoch,
    }
}

fn request(end_ms: u64, duration_ms: u64, output_tokens: u64) -> Value {
    json!({
        "ended_ms": end_ms,
        "duration_ms": duration_ms,
        "prompt_tokens": 20,
        "cached_tokens": 10,
        "output_tokens": output_tokens,
        "approximate": false,
    })
}

#[allow(clippy::needless_pass_by_value)] // why: every caller builds the records inline with `vec![..]`
fn observe(energy: &mut ActiveEnergy, records: Vec<Value>, output: u64) {
    energy.observe_requests(
        Some(BackendKind::Strata),
        &json!({"recent_requests": records, "totals": {"generated_tokens": output}}),
    );
}

fn close(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-6, "{actual} != {expected}");
}

#[test]
fn missing_request_energy_does_not_dilute_the_measured_output_denominator() {
    let mut energy = steady(10, 30);
    observe(
        &mut energy,
        vec![request(11_000, 1_000, 50), request(5_000, 1_000, 100)],
        150,
    );
    let totals = energy.electricity();
    close(totals.gpu.energy_j, 100.0);
    close(totals.system.energy_j, 150.0);
    assert_eq!(totals.gpu.output_tokens, 50);
    assert_eq!(totals.system.output_tokens, 50);
    assert_eq!(totals.gpu.requests, 1);
    assert_eq!(totals.observed_requests, 2);
    assert_eq!(totals.reported_output_tokens, 150);
}

#[test]
fn full_output_waits_for_the_full_request_window_even_within_clock_skew() {
    let mut energy = steady(0, 10);
    let records = vec![request(10_500, 2_500, 50)];
    observe(&mut energy, records.clone(), 50);
    let waiting = energy.electricity();
    assert_eq!(waiting.gpu.requests, 0);
    assert_eq!(waiting.gpu.output_tokens, 0);
    assert_eq!(waiting.observed_requests, 1);

    energy.sample(
        Some(Generation::from(1)),
        11_000,
        Some(1_100_000),
        Some(550.0),
    );
    observe(&mut energy, records, 50);
    let measured = energy.electricity();
    close(measured.gpu.energy_j, 250.0);
    close(measured.system.energy_j, 375.0);
    assert_eq!(measured.gpu.output_tokens, 50);
    assert_eq!(measured.observed_requests, 1);
}

#[test]
fn contained_requests_add_outputs_without_adding_the_shared_energy_twice() {
    let mut energy = steady(0, 30);
    let records = vec![request(14_000, 4_000, 100), request(13_000, 1_000, 50)];
    observe(&mut energy, records.clone(), 150);
    observe(&mut energy, records, 150);
    let totals = energy.electricity();
    close(totals.gpu.energy_j, 400.0);
    close(totals.system.energy_j, 600.0);
    assert_eq!(totals.gpu.output_tokens, 150);
    assert_eq!(totals.system.output_tokens, 150);
    assert_eq!(totals.gpu.requests, 2);
    assert_eq!(totals.observed_requests, 2);
}

#[test]
fn identical_concurrent_records_keep_their_multiplicity_on_repeated_polls() {
    let mut energy = steady(0, 30);
    let record = request(14_000, 4_000, 100);
    observe(&mut energy, vec![record.clone(), record.clone()], 200);
    observe(&mut energy, vec![record.clone()], 200);
    observe(&mut energy, vec![record.clone(), record], 200);
    let totals = energy.electricity();
    close(totals.gpu.energy_j, 400.0);
    assert_eq!(totals.gpu.output_tokens, 200);
    assert_eq!(totals.gpu.requests, 2);
    assert_eq!(totals.observed_requests, 2);
}

#[test]
fn native_request_ids_distinguish_invalid_zero_output_failures() {
    let mut energy = steady(0, 30);
    let record = json!({"request_id": 1, "ended_ms": 0, "duration_ms": 0, "output_tokens": 0});
    observe(&mut energy, vec![record.clone()], 0);
    let mut second = record.clone();
    second["request_id"] = json!(2);
    observe(&mut energy, vec![second, record], 0);
    let totals = energy.electricity();
    assert_eq!(totals.observed_requests, 2);
    assert_eq!(totals.gpu.requests, 0);
}

#[test]
fn system_coverage_keeps_later_complete_requests_after_missing_cpu_readings() {
    let mut energy = ActiveEnergy::new();
    energy.sample(Some(Generation::from(1)), 0, Some(0), None);
    energy.sample(Some(Generation::from(1)), 10_000, Some(1_000_000), None);
    energy.sample(
        Some(Generation::from(1)),
        11_000,
        Some(1_100_000),
        Some(550.0),
    );
    energy.sample(
        Some(Generation::from(1)),
        20_000,
        Some(2_000_000),
        Some(1_000.0),
    );
    let records = vec![request(10_000, 5_000, 100), request(20_000, 9_000, 50)];
    observe(&mut energy, records.clone(), 150);
    observe(&mut energy, records, 150);
    let totals = energy.electricity();
    close(totals.gpu.energy_j, 1_400.0);
    close(totals.system.energy_j, 1_350.0);
    assert_eq!(totals.gpu.output_tokens, 150);
    assert_eq!(totals.system.output_tokens, 50);
    assert_eq!(totals.system.requests, 1);
}

#[test]
fn missing_cpu_in_an_overlapping_request_does_not_extend_the_system_union() {
    let mut energy = ActiveEnergy::new();
    for second in 0..=20 {
        energy.sample(
            Some(Generation::from(1)),
            second * 1_000,
            Some(second * 100_000),
            (second >= 12).then_some(second as f64 * 50.0),
        );
    }
    observe(
        &mut energy,
        vec![request(15_000, 5_000, 100), request(18_000, 6_000, 50)],
        150,
    );
    let totals = energy.electricity();
    close(totals.gpu.energy_j, 800.0);
    close(totals.system.energy_j, 900.0);
    assert_eq!(totals.gpu.output_tokens, 150);
    assert_eq!(totals.system.output_tokens, 50);
}

#[test]
fn timed_zero_output_failures_add_their_energy_to_the_cost_of_served_output() {
    let mut energy = steady(0, 30);
    observe(
        &mut energy,
        vec![request(11_000, 1_000, 100), request(22_000, 2_000, 0)],
        100,
    );
    let totals = energy.electricity();
    close(totals.gpu.energy_j, 300.0);
    close(totals.system.energy_j, 450.0);
    assert_eq!(totals.gpu.output_tokens, 100);
    assert_eq!(totals.gpu.requests, 2);
}

#[test]
fn approximate_records_are_counted_without_using_mutable_speed_as_identity() {
    let mut energy = steady(0, 30);
    let mut record = request(11_000, 1_000, 100);
    record["approximate"] = json!(true);
    record["decode_tps"] = json!(100.0);
    observe(&mut energy, vec![record.clone()], 100);
    record["decode_tps"] = json!(99.9);
    observe(&mut energy, vec![record], 100);
    let totals = energy.electricity();
    assert_eq!(totals.gpu.requests, 1);
    assert_eq!(totals.gpu.approximate_requests, 1);
    assert_eq!(totals.system.approximate_requests, 1);
    assert_eq!(totals.observed_requests, 1);
}

#[test]
fn coverage_uses_distinct_record_outputs_when_backend_totals_are_missing_or_reset() {
    let mut energy = steady(0, 30);
    let records = vec![request(11_000, 1_000, 100), request(21_000, 1_000, 50)];
    observe(&mut energy, records.clone(), 120);
    assert_eq!(energy.electricity().reported_output_tokens, 150);
    observe(&mut energy, records.clone(), 300);
    observe(&mut energy, records, 10);
    assert_eq!(energy.electricity().reported_output_tokens, 300);
}

#[test]
fn aged_records_still_in_the_recent_ring_are_not_counted_again() {
    let mut energy = steady(0, 30);
    let records = vec![request(11_000, 1_000, 100)];
    observe(&mut energy, records.clone(), 100);
    energy.sample(
        Some(Generation::from(1)),
        4_000_000,
        Some(400_000_000),
        Some(200_000.0),
    );
    observe(&mut energy, records, 100);
    let totals = energy.electricity();
    close(totals.gpu.energy_j, 100.0);
    assert_eq!(totals.gpu.output_tokens, 100);
    assert_eq!(totals.gpu.requests, 1);
    assert_eq!(totals.observed_requests, 1);
}

#[test]
fn a_new_generation_resets_request_identities_and_cost_evidence() {
    let mut energy = steady(0, 30);
    let records = vec![request(11_000, 1_000, 100)];
    observe(&mut energy, records, 100);
    assert_eq!(energy.electricity().gpu.output_tokens, 100);
    energy.sample(
        Some(Generation::from(2)),
        40_000,
        Some(4_000_000),
        Some(2_000.0),
    );
    assert_eq!(energy.electricity(), ElectricityTotals::default());
}

#[test]
fn energy_request_records_take_precedence_over_the_recent_display_ring() {
    let mut energy = steady(0, 30);
    energy.observe_requests(
        Some(BackendKind::NInfer),
        &json!({
            "recent_requests": [request(11_000, 1_000, 100)],
            "energy_requests": [request(11_000, 1_000, 100), request(22_000, 2_000, 0)],
            "totals": {"generated_tokens": 100},
        }),
    );
    let totals = energy.electricity();
    close(totals.gpu.energy_j, 300.0);
    assert_eq!(totals.observed_requests, 2);
}

#[test]
fn a_reset_counter_inside_a_window_cannot_supply_complete_energy() {
    let mut energy = ActiveEnergy::new();
    energy.sample(Some(Generation::from(1)), 0, Some(100_000), Some(0.0));
    energy.sample(Some(Generation::from(1)), 5_000, Some(600_000), Some(250.0));
    energy.sample(Some(Generation::from(1)), 6_000, Some(0), Some(300.0));
    energy.sample(
        Some(Generation::from(1)),
        20_000,
        Some(1_400_000),
        Some(1_000.0),
    );
    observe(&mut energy, vec![request(20_000, 20_000, 100)], 100);
    let totals = energy.electricity();
    assert_eq!(totals.gpu.requests, 0);
    assert_eq!(totals.system.requests, 0);
    assert_eq!(totals.observed_requests, 1);
}

#[test]
fn untimed_backends_report_coverage_without_claiming_measured_energy() {
    let mut energy = steady(0, 30);
    energy.observe_requests(
        Some(BackendKind::FreeToken),
        &json!({"recent_requests": [request(11_000, 1_000, 100)], "totals": {"generated_tokens": 100}}),
    );
    let totals = energy.electricity();
    assert_eq!(totals.observed_requests, 1);
    assert_eq!(totals.reported_output_tokens, 100);
    assert_eq!(totals.gpu.requests, 0);
}

#[test]
fn a_cpu_epoch_change_between_observer_ticks_excludes_the_whole_system_window() {
    let mut energy = ActiveEnergy::new();
    energy.sample_with_cpu_epoch(
        Some(Generation::from(1)),
        reading(0, Some(0), Some(0.0), Some(1)),
    );
    energy.sample_with_cpu_epoch(
        Some(Generation::from(1)),
        reading(30_000, Some(3_000_000), Some(500.0), Some(2)),
    );
    observe(&mut energy, vec![request(25_000, 20_000, 100)], 100);
    let totals = energy.electricity();
    close(totals.gpu.energy_j, 2_000.0);
    assert_eq!(totals.gpu.requests, 1);
    assert_eq!(totals.system.requests, 0);
}

#[test]
fn system_windows_resume_after_a_cpu_epoch_gap_without_bridging_it() {
    let mut energy = ActiveEnergy::new();
    energy.sample_with_cpu_epoch(
        Some(Generation::from(1)),
        reading(0, Some(0), Some(0.0), Some(1)),
    );
    energy.sample_with_cpu_epoch(
        Some(Generation::from(1)),
        reading(10_000, Some(1_000_000), Some(100.0), Some(2)),
    );
    energy.sample_with_cpu_epoch(
        Some(Generation::from(1)),
        reading(11_000, Some(1_100_000), Some(150.0), Some(2)),
    );
    observe(
        &mut energy,
        vec![request(10_000, 10_000, 100), request(11_000, 1_000, 50)],
        150,
    );
    let totals = energy.electricity();
    close(totals.gpu.energy_j, 1_100.0);
    close(totals.system.energy_j, 150.0);
    assert_eq!(totals.gpu.output_tokens, 150);
    assert_eq!(totals.system.output_tokens, 50);
}

#[test]
fn a_missing_cpu_reading_inside_a_window_prevents_system_measurement() {
    let mut energy = ActiveEnergy::new();
    energy.sample(Some(Generation::from(1)), 0, Some(0), Some(0.0));
    energy.sample(Some(Generation::from(1)), 5_000, Some(500_000), None);
    energy.sample(
        Some(Generation::from(1)),
        10_000,
        Some(1_000_000),
        Some(500.0),
    );
    observe(&mut energy, vec![request(10_000, 10_000, 100)], 100);
    let totals = energy.electricity();
    assert_eq!(totals.gpu.requests, 1);
    assert_eq!(totals.system.requests, 0);
}

#[test]
fn a_missing_cpu_epoch_cannot_support_a_system_window() {
    let mut energy = ActiveEnergy::new();
    energy.sample_with_cpu_epoch(
        Some(Generation::from(1)),
        reading(0, Some(0), Some(0.0), None),
    );
    energy.sample_with_cpu_epoch(
        Some(Generation::from(1)),
        reading(10_000, Some(1_000_000), Some(500.0), None),
    );
    observe(&mut energy, vec![request(10_000, 10_000, 100)], 100);
    let totals = energy.electricity();
    assert_eq!(totals.gpu.requests, 1);
    assert_eq!(totals.system.requests, 0);
}

#[test]
fn terminal_request_counts_include_failures_that_fell_out_of_the_record_ring() {
    let mut energy = steady(0, 30);
    energy.observe_requests(
        Some(BackendKind::NInfer),
        &json!({
            "energy_requests": [request(11_000, 1_000, 0)],
            "finished_requests": 40,
            "totals": {"generated_tokens": 0},
        }),
    );
    assert_eq!(energy.electricity().observed_requests, 40);
    energy.observe_requests(
        Some(BackendKind::NInfer),
        &json!({"finished_requests": 2, "totals": {"generated_tokens": 0}}),
    );
    assert_eq!(energy.electricity().observed_requests, 40);
}

#[test]
fn completed_native_requests_release_full_evidence_and_keep_replays_idempotent() {
    let mut energy = steady(0, 0);
    for index in 1..=2_000 {
        energy.sample(
            Some(Generation::from(1)),
            index * 1_000,
            Some(index * 100_000),
            Some(index as f64 * 50.0),
        );
        let mut record = request(index * 1_000, 1_000, 1);
        record["request_id"] = json!(format!("native-instance:{index}"));
        observe(&mut energy, vec![record], index);
    }
    assert!(
        energy.requests.len() <= 1,
        "completed evidence must leave the active map"
    );
    let before = energy.electricity();
    let mut replay = request(1_000, 1_000, 1);
    replay["request_id"] = json!("native-instance:1");
    observe(&mut energy, vec![replay.clone()], 2_000);
    energy.sample(
        Some(Generation::from(1)),
        6_000_000,
        Some(600_000_000),
        Some(300_000.0),
    );
    observe(&mut energy, vec![replay], 2_000);
    assert_eq!(energy.electricity(), before);
    assert!(energy.retired_requests.timed.is_empty());
}

#[test]
fn untimed_sequential_native_failures_keep_compact_exact_dedup_after_retirement() {
    let mut energy = steady(0, 0);
    for index in 1..=2_000 {
        observe(
            &mut energy,
            vec![
                json!({"request_id": format!("native-instance:{index}"), "ended_ms": 0,
                       "duration_ms": 0, "output_tokens": 0}),
            ],
            0,
        );
    }
    assert!(
        energy.requests.len() <= 1,
        "untimed failures must leave the active map"
    );
    let before = energy.electricity();
    observe(
        &mut energy,
        vec![json!({"request_id": "native-instance:1", "ended_ms": 0,
                    "duration_ms": 0, "output_tokens": 0})],
        0,
    );
    assert_eq!(energy.electricity(), before);
    assert_eq!(before.observed_requests, 2_000);
    assert_eq!(energy.retired_requests.untimed_numeric.len(), 1);
    assert_eq!(
        energy
            .retired_requests
            .untimed_numeric
            .values()
            .next()
            .unwrap()
            .runs(),
        [(1, 2_000)]
    );
}

#[test]
fn pending_window_survives_ring_eviction_until_the_counters_reach_its_end() {
    let mut energy = steady(0, 10);
    observe(&mut energy, vec![request(11_000, 1_000, 50)], 50);
    observe(&mut energy, vec![], 50);
    energy.sample(
        Some(Generation::from(1)),
        11_000,
        Some(1_100_000),
        Some(550.0),
    );
    let totals = energy.electricity();
    close(totals.gpu.energy_j, 100.0);
    close(totals.system.energy_j, 150.0);
    assert_eq!(totals.gpu.output_tokens, 50);
    assert_eq!(totals.observed_requests, 1);
}

#[test]
fn compact_native_tombstones_do_not_drop_late_ids_in_a_gap() {
    let mut energy = steady(0, 0);
    for id in [1, 3, 2, 1, 3, 2] {
        observe(
            &mut energy,
            vec![
                json!({"request_id": format!("native-instance:{id}"), "ended_ms": 0,
                       "duration_ms": 0, "output_tokens": 0}),
            ],
            0,
        );
    }
    assert_eq!(energy.electricity().observed_requests, 3);
}

#[test]
fn untimed_opaque_identity_tombstones_preserve_exact_replay_detection() {
    let mut energy = steady(0, 0);
    for id in ["failure-abc", "failure-def", "failure-abc", "failure-def"] {
        observe(
            &mut energy,
            vec![json!({"request_id": id, "ended_ms": 0, "duration_ms": 0, "output_tokens": 0})],
            0,
        );
    }
    assert_eq!(energy.electricity().observed_requests, 2);
    assert!(energy.requests.len() <= 1);
}
