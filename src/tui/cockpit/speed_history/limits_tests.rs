//! The parts of reading the daemon's history: expanding a sample over the seconds it covers,
//! and merging the seconds of the daemon with the live ones.
use super::*;

fn sample(t_ms: u64, decode: Option<f64>, gpu: Option<f64>) -> Sample {
    Sample {
        t_ms,
        decode_tps: decode,
        prompt_tps: None,
        gpu_util: gpu,
        power_w: None,
    }
}

#[test]
fn a_live_sample_wins_and_the_seeded_one_fills_in_what_it_does_not_know() {
    let seeded = Sample {
        t_ms: 5_000,
        decode_tps: Some(10.0),
        prompt_tps: Some(20.0),
        gpu_util: Some(30.0),
        power_w: Some(40.0),
    };
    let live = sample(5_400, Some(99.0), None);

    let merged = prefer_live(seeded, live);

    assert_eq!(merged.t_ms, 5_400, "the live time");
    assert_eq!(merged.decode_tps, Some(99.0));
    assert_eq!(merged.prompt_tps, Some(20.0));
    assert_eq!(merged.gpu_util, Some(30.0));
    assert_eq!(merged.power_w, Some(40.0));
}

#[test]
fn seconds_merge_in_order_and_a_second_both_know_is_one_sample() {
    let seeded = vec![
        sample(1_000, Some(1.0), None),
        sample(2_000, Some(2.0), Some(5.0)),
        sample(4_000, Some(4.0), None),
    ];
    let live = vec![
        sample(2_500, Some(22.0), None),
        sample(3_000, Some(3.0), None),
    ];

    let merged = merge_by_second(seeded, live);

    let seconds: Vec<u64> = merged.iter().map(|s| s.t_ms / SECOND_MS).collect();
    assert_eq!(seconds, [1, 2, 3, 4]);
    assert_eq!(merged[1].decode_tps, Some(22.0), "live wins");
    assert_eq!(merged[1].gpu_util, Some(5.0), "seeded fills in");
}

#[test]
fn a_merge_keeps_only_the_newest_hour() {
    let seeded: Vec<Sample> = (0..CAPACITY as u64 + 10)
        .map(|second| sample(second * SECOND_MS, Some(1.0), None))
        .collect();

    let merged = merge_by_second(seeded, Vec::new());

    assert_eq!(merged.len(), CAPACITY);
    assert_eq!(merged[0].t_ms, 10 * SECOND_MS, "the oldest ten went");
}

#[test]
fn a_history_sample_stands_for_the_seconds_it_covers_ending_at_its_time() {
    let history = serde_json::json!({"decode_tps": 7.5, "gpu_util": null});
    let mut seeded = Vec::new();

    expand_sample(&mut seeded, &history, 10_000, 3);

    let seconds: Vec<u64> = seeded.iter().map(|s| s.t_ms / SECOND_MS).collect();
    assert_eq!(seconds, [8, 9, 10]);
    assert!(
        seeded
            .iter()
            .all(|s| s.decode_tps == Some(7.5) && s.gpu_util.is_none())
    );
}

#[test]
fn a_second_already_seeded_is_not_seeded_again() {
    let history = serde_json::json!({"decode_tps": 7.5});
    let mut seeded = vec![sample(9_000, Some(1.0), None)];

    expand_sample(&mut seeded, &history, 10_000, 3);

    let seconds: Vec<u64> = seeded.iter().map(|s| s.t_ms / SECOND_MS).collect();
    assert_eq!(
        seconds,
        [9, 10],
        "second 8 is before the last held one, and 9 is held"
    );
    assert_eq!(seeded[0].decode_tps, Some(1.0));
}

#[test]
fn a_history_of_another_lifecycle_or_without_samples_is_not_read() {
    let history = r#"{"generation": 4, "samples": [{"t_ms": 5000, "decode_tps": 1.0}]}"#;
    assert!(parse_history(history, Some(4)).is_some());
    assert!(parse_history(history, Some(5)).is_none());
    assert!(parse_history(history, None).is_none());
    assert!(parse_history(r#"{"generation": 4}"#, Some(4)).is_none());
    assert!(parse_history("not json", Some(4)).is_none());
}

#[test]
fn the_counters_of_a_history_sample_become_a_reading_only_when_both_are_there() {
    let history = r#"{"generation": 1, "interval_ms": 1000, "samples": [
        {"t_ms": 1000, "energy_mj": 5, "generated": 7},
        {"t_ms": 2000, "energy_mj": 6}
    ]}"#;

    let (samples, readings) = parse_history(history, Some(1)).expect("a history");

    assert_eq!(samples.len(), 2);
    assert_eq!(readings.len(), 1);
    assert_eq!(readings[0].t_ms, 1_000);
}
