//! The shape of the memory preflight's typed reply object: the model key and the MiB figures,
//! nothing else. The words a person reads stay in the sentence the daemon wrote (`preflight` on a
//! success, `error` on the `409`), so the object carries no advice for a command line and no local
//! path: it is what a client draws its memory rail from, and it is read on both replies.

use super::preflight::PreflightFacts;
use serde_json::{Value, json};

/// The keys of the object, in the order the type writes them.
const KEYS: [&str; 7] = [
    "model",
    "estimate_mib",
    "available_mib",
    "weights_mib",
    "vram_total_mib",
    "ram_total_mib",
    "engine_holds_mib",
];

fn facts() -> PreflightFacts {
    PreflightFacts {
        model: "example-gguf".to_owned(),
        estimate_mib: Some(45_000),
        available_mib: Some(32_000),
        weights_mib: Some(40_000),
        vram_total_mib: Some(32_768),
        ram_total_mib: Some(65_536),
        engine_holds_mib: Some(24_000),
    }
}

fn object(facts: &PreflightFacts) -> Value {
    serde_json::to_value(facts).expect("a plain struct serializes")
}

#[test]
fn no_path_or_hint_is_in_the_object() {
    let document = object(&facts());
    let keys: Vec<&str> = document
        .as_object()
        .expect("an object")
        .keys()
        .map(String::as_str)
        .collect();

    assert_eq!(keys, KEYS, "the object is its closed set of keys");
    // The model key is the one string in it; every other key is a number.
    for (key, value) in document.as_object().expect("an object") {
        if key == "model" {
            assert_eq!(value.as_str(), Some("example-gguf"), "{key}");
        } else {
            assert!(value.is_number(), "{key} is a figure: {value}");
        }
    }
    // No hint for a command line and no path of the machine, anywhere in the object's text.
    let text = document.to_string();
    for forbidden in ["override", "switch", "/", "\\", "~", "MiB"] {
        assert!(!text.contains(forbidden), "{forbidden:?} is in {text}");
    }
}

#[test]
fn a_figure_the_host_did_not_report_is_absent_and_reads_back_as_none() {
    let partial = PreflightFacts {
        estimate_mib: None,
        available_mib: None,
        weights_mib: Some(100_000),
        vram_total_mib: Some(10),
        ram_total_mib: Some(92_000),
        engine_holds_mib: None,
        ..facts()
    };
    let document = object(&partial);

    assert_eq!(
        document.as_object().expect("an object").keys().len(),
        4,
        "{document}"
    );
    assert!(
        document.get("estimate_mib").is_none(),
        "an unknown is no zero"
    );
    assert_eq!(PreflightFacts::from_object(&document), Some(partial));
}

#[test]
fn the_machine_of_a_block_is_the_two_totals_the_object_carries() {
    let block = PreflightFacts {
        estimate_mib: None,
        available_mib: None,
        weights_mib: Some(100_000),
        vram_total_mib: Some(32_000),
        ram_total_mib: Some(60_000),
        engine_holds_mib: None,
        ..facts()
    };

    assert_eq!(
        block.machine_mib(),
        Some(92_000),
        "the sum is what the words state"
    );
    let half_known = PreflightFacts {
        ram_total_mib: None,
        ..block
    };
    assert_eq!(half_known.machine_mib(), None, "a machine only half read");
}

#[test]
fn an_object_that_is_not_a_finding_is_no_facts() {
    // A body this build cannot read keeps the words it does understand: only an object naming a
    // model is a finding.
    for document in [
        json!(null),
        json!({}),
        json!({"estimate_mib": 45_000}),
        json!("model x may not fit"),
        json!([45_000, 32_000]),
        json!({"model": "", "weights_mib": 1}),
        json!({"model": "x", "weights_mib": "a lot"}),
    ] {
        assert_eq!(PreflightFacts::from_object(&document), None, "{document}");
    }
}

#[test]
fn a_reply_body_keeps_its_words_when_the_object_is_not_one() {
    // `ErrorBody::parse` reads the object leniently: a figure of the wrong type costs the numbers
    // and not the sentence.
    let body = r#"{"ok":false,"error":"model x cannot fit","error_code":"preflight_blocked","preflight_facts":{"model":"x","weights_mib":"a lot"}}"#;
    let parsed = crate::protocol::error::ErrorBody::parse(body).expect("the words still parse");

    assert_eq!(parsed.error, "model x cannot fit");
    assert_eq!(parsed.preflight_facts, None, "the object is not readable");
}
