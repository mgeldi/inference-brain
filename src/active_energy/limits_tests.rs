//! The helpers `observe_requests` and `window_energy` were split into.
use super::*;
use serde_json::json;

fn reading(t_ms: u64, gpu_mj: Option<u64>, cpu_j: Option<f64>, cpu_epoch: Option<u64>) -> Reading {
    Reading {
        t_ms,
        gpu_mj,
        cpu_j,
        cpu_epoch,
    }
}

#[test]
fn a_request_id_from_the_backend_is_its_identity_whatever_else_the_record_says() {
    let mut occurrences = BTreeMap::new();
    let text = RequestIdentity::of(
        &json!({"request_id": "abc", "ended_ms": 5}),
        &mut occurrences,
    );
    let number = RequestIdentity::of(&json!({"request_id": 7, "ended_ms": 5}), &mut occurrences);
    assert_eq!(text, RequestIdentity::Backend("string:abc".into()));
    assert_eq!(number, RequestIdentity::Backend("number:7".into()));
    assert!(occurrences.is_empty());
}

#[test]
fn a_record_without_a_usable_id_is_told_apart_by_its_place_among_identical_ones() {
    let mut occurrences = BTreeMap::new();
    let record = json!({"request_id": "", "ended_ms": 5, "duration_ms": 2, "output_tokens": 9});
    let first = RequestIdentity::of(&record, &mut occurrences);
    let second = RequestIdentity::of(&record, &mut occurrences);
    let fingerprint = [Some(5), Some(2), None, None, Some(9)];
    assert_eq!(first, RequestIdentity::Sampled(fingerprint, 0));
    assert_eq!(second, RequestIdentity::Sampled(fingerprint, 1));
    let other = RequestIdentity::of(&json!({"ended_ms": 6}), &mut occurrences);
    assert_eq!(
        other,
        RequestIdentity::Sampled([Some(6), None, None, None, None], 0)
    );
}

fn walk(include_cpu: bool) -> CounterWalk {
    CounterWalk {
        gpu_mj: 100.0,
        cpu_j: 10.0,
        cpu_epoch: Some(1),
        include_cpu,
    }
}

#[test]
fn the_walk_follows_counters_that_only_run_forward() {
    let mut walk = walk(true);
    assert!(
        walk.step(&reading(1, Some(150), Some(12.0), Some(1)))
            .is_some()
    );
    assert!(walk.step(&reading(2, None, Some(12.0), Some(1))).is_some());
    assert_eq!((walk.gpu_mj, walk.cpu_j), (150.0, 12.0));
}

#[test]
fn the_walk_stops_at_a_counter_that_went_backwards_or_a_changed_cpu_epoch() {
    assert!(
        walk(true)
            .step(&reading(1, Some(99), Some(12.0), Some(1)))
            .is_none()
    );
    assert!(
        walk(true)
            .step(&reading(1, Some(150), Some(9.0), Some(1)))
            .is_none()
    );
    assert!(
        walk(true)
            .step(&reading(1, Some(150), Some(f64::NAN), Some(1)))
            .is_none()
    );
    assert!(
        walk(true)
            .step(&reading(1, Some(150), Some(12.0), Some(2)))
            .is_none()
    );
    assert!(
        walk(true)
            .step(&reading(1, Some(150), None, Some(1)))
            .is_none()
    );
}

#[test]
fn a_gpu_only_walk_ignores_the_cpu_meter() {
    let mut walk = walk(false);
    assert!(walk.step(&reading(1, Some(150), None, Some(9))).is_some());
    assert_eq!((walk.gpu_mj, walk.cpu_j), (150.0, 10.0));
    assert!(walk.step(&reading(2, Some(149), None, None)).is_none());
}

#[test]
fn a_known_record_keeps_its_evidence_and_a_new_one_counts_as_observed() {
    let mut energy = ActiveEnergy::new();
    let record = json!({"request_id": "one", "ended_ms": 1_000, "output_tokens": 4});
    let identity = RequestIdentity::of(&record, &mut BTreeMap::new());
    let first = energy.evidence_for(&identity, &record, false).unwrap();
    assert_eq!(first.output_tokens, 4);
    assert_eq!(energy.observed_record_requests, 1);
    assert_eq!(energy.observed_output_tokens, 4);
    energy.requests.insert(identity.clone(), first);
    assert!(energy.evidence_for(&identity, &record, false).is_some());
    assert_eq!(energy.observed_record_requests, 1);
    assert_eq!(energy.observed_output_tokens, 4);
}

#[test]
fn a_retired_record_has_no_evidence_and_is_not_counted_again() {
    let mut energy = ActiveEnergy::new();
    let record = json!({"request_id": "gone", "ended_ms": 1_000, "output_tokens": 4});
    let identity = RequestIdentity::of(&record, &mut BTreeMap::new());
    let evidence = energy.evidence_for(&identity, &record, false).unwrap();
    energy.retired_requests.insert(identity.clone(), evidence);
    assert!(energy.evidence_for(&identity, &record, false).is_none());
    assert_eq!(energy.observed_record_requests, 1);
    assert_eq!(energy.observed_output_tokens, 4);
}
