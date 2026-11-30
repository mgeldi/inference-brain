use super::tests::{TestNinferLog, ninfer_server_start, ninfer_throughput};
use super::*;

#[test]
fn ninfer_modern_schemas_keep_rates_history_and_exact_energy_windows() {
    use crate::active_energy::ActiveEnergy;
    use crate::backend_kind::BackendKind;

    for version in [20, 21, 23, 24, 25] {
        let mut records: Vec<serde_json::Value> =
            include_str!("../../tests/fixtures/telemetry/ninfer-v25.jsonl")
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect();
        for record in &mut records {
            record["schema_version"] = serde_json::json!(version);
        }
        let log = TestNinferLog::new();
        log.append_records(&records[..4]);
        let mut collector = NinferLogCollector::new(log.path());
        let active = collector.poll().unwrap();
        assert!(active.available, "schema {version}: {:?}", active.error);
        assert!(!active.stale, "schema {version}: {:?}", active.error);
        assert_eq!(active.current.phase.as_deref(), Some("decode"));
        assert_eq!(active.current.decode_tps, Some(50.0));

        log.append_records(&records[4..]);
        let finished = collector.poll().unwrap();
        assert!(finished.available, "schema {version}: {:?}", finished.error);
        assert!(!finished.stale, "schema {version}: {:?}", finished.error);
        assert_eq!(finished.totals.evaluated_prompt_tokens, Some(200));
        assert_eq!(finished.totals.cached_prompt_tokens, Some(20));
        assert_eq!(finished.totals.generated_tokens, Some(101));
        assert_eq!(finished.averages.prompt_tps, Some(200.0));
        assert_eq!(finished.averages.decode_tps, Some(50.0));
        assert_eq!(finished.averages.mtp_acceptance_ratio, Some(0.5));
        assert_eq!(finished.finished_requests, Some(1));
        assert_eq!(finished.current.phase.as_deref(), Some("idle"));
        assert_eq!(finished.recent_requests.len(), 1);
        assert_eq!(finished.energy_requests.len(), 1);
        let request = &finished.energy_requests[0];
        assert_eq!(request.ended_ms, 4_000);
        assert_eq!(request.duration_ms, 3_000);
        assert_eq!(request.output_tokens, 101);
        assert_eq!(request.ttft_ms, Some(1_000));
        assert_eq!(request.request_id.as_deref(), Some("fixture-server:7"));
        assert!(!request.approximate);

        let mut energy = ActiveEnergy::new();
        for seconds in [0, 1, 4, 10] {
            energy.sample(
                Some(Generation::from(1)),
                seconds * 1_000,
                Some(seconds * 100_000),
                Some(seconds as f64 * 50.0),
            );
        }
        let telemetry = serde_json::to_value(&finished).unwrap();
        energy.observe_requests(Some(BackendKind::NInfer), &telemetry);
        let priced = energy.electricity();
        assert_eq!(priced.gpu.energy_j, 300.0);
        assert_eq!(priced.system.energy_j, 450.0);
        assert_eq!(priced.gpu.output_tokens, 101);
        assert_eq!(priced.system.output_tokens, 101);
        assert_eq!(priced.gpu.requests, 1);
        assert_eq!(priced.observed_requests, 1);

        // Idle meter growth and a repeated telemetry poll never inflate token pricing.
        energy.sample(
            Some(Generation::from(1)),
            20_000,
            Some(2_000_000),
            Some(1_000.0),
        );
        energy.observe_requests(Some(BackendKind::NInfer), &telemetry);
        let idle = energy.electricity();
        assert_eq!(idle.gpu.energy_j, priced.gpu.energy_j);
        assert_eq!(idle.system.energy_j, priced.system.energy_j);
        assert_eq!(idle.gpu.output_tokens, priced.gpu.output_tokens);
    }
}

#[test]
fn ninfer_modern_materializing_request_is_processing_without_fake_rates() {
    let log = TestNinferLog::new();
    let mut materializing = ninfer_throughput("server-a", [0, 0, 0, 0], (300.0, 100.0));
    materializing["scheduler"]["materializing"] = serde_json::json!(1);
    log.append_records(&[ninfer_server_start("server-a"), materializing]);
    let mut collector = NinferLogCollector::new(log.path());
    let snapshot = collector.poll().unwrap();
    assert_eq!(snapshot.current.phase.as_deref(), Some("processing"));
    assert_eq!(snapshot.current.processing_requests, Some(1));
    assert_eq!(snapshot.current.prompt_tps, None);
    assert_eq!(snapshot.current.decode_tps, None);
    assert_eq!(
        snapshot.next_poll_interval(Duration::from_secs(2)),
        Duration::from_millis(250)
    );
}

#[test]
fn ninfer_modern_paused_requests_remain_waiting_instead_of_idle() {
    let log = TestNinferLog::new();
    let mut paused = ninfer_throughput("server-a", [0, 0, 0, 1], (300.0, 100.0));
    paused["scheduler"]["paused"] = serde_json::json!(2);
    log.append_records(&[ninfer_server_start("server-a"), paused]);
    let mut collector = NinferLogCollector::new(log.path());
    let snapshot = collector.poll().unwrap();
    assert_eq!(snapshot.current.phase.as_deref(), Some("queued"));
    assert_eq!(snapshot.current.processing_requests, Some(0));
    assert_eq!(snapshot.current.queued_requests, Some(3));
    assert_eq!(snapshot.current.prompt_tps, None);
    assert_eq!(snapshot.current.decode_tps, None);
}

#[test]
fn ninfer_modern_scheduler_does_not_count_resident_substates_twice() {
    let log = TestNinferLog::new();
    let mut throughput = ninfer_throughput("server-a", [2, 0, 0, 0], (0.0, 0.0));
    for name in ["replaying", "capture_pending", "terminal_pending"] {
        throughput["scheduler"][name] = serde_json::json!(1);
    }
    throughput["scheduler"]["materializing"] = serde_json::json!(1);
    log.append_records(&[ninfer_server_start("server-a"), throughput]);
    let mut collector = NinferLogCollector::new(log.path());
    let snapshot = collector.poll().unwrap();
    assert_eq!(snapshot.current.processing_requests, Some(3));
    assert_eq!(snapshot.current.phase.as_deref(), Some("processing"));
}

#[test]
fn ninfer_modern_scheduler_rejects_invalid_optional_counts() {
    for (field, value) in [
        ("materializing", serde_json::json!(-1)),
        ("paused", serde_json::json!("2")),
        ("materializing", serde_json::json!(u64::MAX)),
        ("paused", serde_json::json!(u64::MAX)),
    ] {
        let log = TestNinferLog::new();
        let mut throughput = ninfer_throughput("server-a", [1, 0, 0, 1], (0.0, 0.0));
        throughput["scheduler"][field] = value;
        log.append_records(&[ninfer_server_start("server-a"), throughput]);
        let mut collector = NinferLogCollector::new(log.path());
        let snapshot = collector.poll().unwrap();
        assert!(
            snapshot.error.is_some(),
            "invalid {field} was silently accepted"
        );
    }
}

#[test]
fn ninfer_modern_unknown_and_unpublished_schemas_are_rejected() {
    for version in [19, 22, 26] {
        let mut start = ninfer_server_start("server-a");
        start["schema_version"] = serde_json::json!(version);
        let log = TestNinferLog::new();
        log.append_records(&[start]);
        let mut collector = NinferLogCollector::new(log.path());
        let snapshot = collector.poll().unwrap();
        assert!(
            !snapshot.available,
            "unreviewed schema {version} was accepted"
        );
        let error = format!("{:?}", snapshot.error);
        assert!(
            error.contains("schema_version is not one of 20, 21, 23, 24, 25, 27, 29 or 33"),
            "schema {version}: {error}"
        );
    }
}

#[test]
fn ninfer_gsq_fork_v27_log_is_available_with_counters() {
    let records: Vec<serde_json::Value> =
        include_str!("../../tests/fixtures/telemetry/ninfer-gsq-v27.jsonl")
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
    let log = TestNinferLog::new();
    log.append_records(&records);
    let mut collector = NinferLogCollector::new(log.path());
    let snapshot = collector.poll().unwrap();
    assert!(snapshot.available, "{:?}", snapshot.error);
    assert!(!snapshot.stale, "{:?}", snapshot.error);
    assert_eq!(snapshot.error, None);
    assert!(snapshot.finished_requests.unwrap_or(0) >= 3, "{snapshot:?}");
    assert!(
        snapshot.totals.generated_tokens.unwrap_or(0) > 0,
        "{snapshot:?}"
    );
    assert!(
        snapshot.totals.evaluated_prompt_tokens.unwrap_or(0) > 0,
        "{snapshot:?}"
    );
}
