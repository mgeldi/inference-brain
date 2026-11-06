//! The helpers the telemetry consumers share: following a launch and decoding a published
//! `telemetry` value.
use super::*;
use crate::active_energy::{ActiveEnergy, Window};
use crate::telemetry_history::{GpuPoint, Observed, TelemetryRing};
use serde_json::json;

fn ring_sample_count(ring: &TelemetryRing) -> usize {
    serde_json::from_str::<Value>(&ring.json()).expect("the ring serializes")["samples"]
        .as_array()
        .expect("samples are a list")
        .len()
}

#[test]
fn follow_matches_both_former_copies() {
    let board = GpuPoint {
        util: None,
        power_w: None,
        energy_mj: Some(1_000),
    };
    let mut ring = TelemetryRing::new();
    ring.observe(
        Some(Generation::from(1)),
        0,
        Observed {
            totals: &Totals::default(),
            gpu: board,
            live: Live::default(),
        },
    );
    let mut energy = ActiveEnergy::new();
    energy.sample(Some(Generation::from(1)), 0, Some(0), Some(0.0));
    energy.sample(
        Some(Generation::from(1)),
        10_000,
        Some(1_000_000),
        Some(100.0),
    );
    energy.account(&[Window {
        start_ms: 2_000,
        end_ms: 4_000,
    }]);
    assert_eq!(ring_sample_count(&ring), 1);
    assert!(energy.active().is_some());

    // The launch it already follows: nothing is dropped.
    ring.follow(Some(Generation::from(1)));
    energy.follow(Some(Generation::from(1)));
    assert_eq!(ring_sample_count(&ring), 1, "the ring keeps its samples");
    assert!(energy.active().is_some(), "the meter keeps its windows");
    assert_eq!(
        (ring.generation(), energy.generation()),
        (Some(Generation::from(1)), Some(Generation::from(1)))
    );

    // Another launch: both start over under the new generation.
    ring.follow(Some(Generation::from(2)));
    energy.follow(Some(Generation::from(2)));
    assert_eq!(ring_sample_count(&ring), 0);
    assert_eq!(energy.active(), None);
    assert_eq!(
        (ring.generation(), energy.generation()),
        (Some(Generation::from(2)), Some(Generation::from(2)))
    );

    // A stopped model keeps nothing and follows no launch.
    ring.observe(
        Some(Generation::from(2)),
        0,
        Observed {
            totals: &Totals::default(),
            gpu: board,
            live: Live::default(),
        },
    );
    energy.sample(Some(Generation::from(2)), 0, Some(0), Some(0.0));
    ring.follow(None);
    energy.follow(None);
    assert_eq!(ring_sample_count(&ring), 0);
    assert_eq!(energy.active(), None);
    assert_eq!((ring.generation(), energy.generation()), (None, None));
}

/// `Totals::from_telemetry` as `telemetry_history` had it before `decode` replaced it.
fn former_totals(telemetry: &Value) -> Option<Totals> {
    if telemetry["available"].as_bool() != Some(true) {
        return None;
    }
    if telemetry["stale"].as_bool() == Some(true) {
        return Some(Totals::default());
    }
    let totals = &telemetry["totals"];
    Some(Totals {
        evaluated: totals["evaluated_prompt_tokens"].as_u64(),
        generated: totals["generated_tokens"].as_u64(),
        prompt_s: totals["prompt_seconds"].as_f64(),
        decode_s: totals["decode_seconds"].as_f64(),
    })
}

/// `Live::from_telemetry` as `telemetry_history` had it before `decode` replaced it.
fn former_live(telemetry: &Value) -> Live {
    if telemetry["stale"].as_bool() == Some(true) {
        return Live::default();
    }
    let current = &telemetry["current"];
    Live {
        prompt_tps: current["prompt_tps"].as_f64(),
        decode_tps: current["decode_tps"].as_f64(),
    }
}

#[allow(clippy::needless_pass_by_value)] // why: every caller passes a `json!` literal
fn reporting(overrides: Value) -> Value {
    let mut telemetry = json!({
        "available": true,
        "stale": false,
        "totals": {
            "evaluated_prompt_tokens": 120,
            "generated_tokens": 45,
            "prompt_seconds": 1.5,
            "decode_seconds": 2.25,
        },
        "current": {"prompt_tps": 80.5, "decode_tps": 20.0},
    });
    if let (Some(fields), Some(overrides)) = (telemetry.as_object_mut(), overrides.as_object()) {
        fields.extend(overrides.clone());
    }
    telemetry
}

#[test]
fn decode_accepts_what_both_decoders_accepted_and_rejects_the_same_inputs() {
    let inputs = [
        // What a decoder is given when no daemon has published telemetry yet, or anything else.
        Value::Null,
        json!([]),
        json!("telemetry"),
        json!({}),
        // Not reporting: every spelling that is not the boolean true.
        json!({"available": false}),
        json!({"available": null}),
        json!({"available": "true"}),
        json!({"available": 1}),
        json!({"available": false, "current": {"prompt_tps": 3.0}}),
        // Reporting, with the counters and speeds it has.
        json!({"available": true}),
        reporting(json!({})),
        reporting(json!({"stale": null})),
        reporting(json!({"stale": "true"})),
        reporting(json!({"totals": null})),
        reporting(json!({"current": null})),
        reporting(json!({"totals": {"generated_tokens": 7}})),
        reporting(json!({"current": {"decode_tps": 9.5}})),
        // Counters and speeds of the wrong kind read as unknown, not as zero.
        reporting(json!({"totals": {
            "evaluated_prompt_tokens": -1,
            "generated_tokens": 1.5,
            "prompt_seconds": "3",
            "decode_seconds": null,
        }})),
        reporting(json!({"current": {"prompt_tps": "fast", "decode_tps": null}})),
        reporting(json!({"totals": {"evaluated_prompt_tokens": 18446744073709551615u64}})),
        // A stale snapshot repeats old counters and describes a moment that has passed.
        reporting(json!({"stale": true})),
        json!({"available": true, "stale": true}),
        json!({"available": false, "stale": true}),
    ];
    for input in inputs {
        let expected = former_totals(&input).map(|totals| TelemetrySample {
            totals,
            live: former_live(&input),
        });
        assert_eq!(decode(&input), expected, "decoding {input}");
    }
    let stale = decode(&reporting(json!({"stale": true}))).expect("a stale snapshot is reporting");
    assert_eq!(stale, TelemetrySample::default(), "and it says nothing");
    assert_eq!(decode(&json!({"available": false})), None);
}
