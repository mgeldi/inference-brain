//! The `/mode` and `/context-probe/*` bodies: the keys they read, the words their errors keep,
//! and the bytes the clients send.
use super::requests::{ModeRequest, ProbeProfile, ProbeRequest, RequestError};
use super::to_json;
use serde_json::{Map, Value, json};

fn manual(params: Value) -> ModeRequest {
    let Value::Object(params) = params else {
        panic!("manual parameters are an object");
    };
    ModeRequest::Manual { params }
}

fn preset(mode: &str, preserve_thinking: Option<bool>) -> ModeRequest {
    ModeRequest::Preset {
        mode: mode.to_owned(),
        preserve_thinking,
    }
}

#[test]
fn a_preset_mode_body_names_the_mode_and_may_state_the_history_policy() {
    assert_eq!(
        ModeRequest::parse(r#"{"mode":"coding"}"#).unwrap(),
        preset("coding", None)
    );
    assert_eq!(
        ModeRequest::parse(r#"{"mode":"deep","preserve_thinking":false}"#).unwrap(),
        preset("deep", Some(false))
    );
    // The mode is a word the daemon's tables judge: this layer keeps any string.
    assert_eq!(
        ModeRequest::parse(r#"{"mode":"nonsense"}"#).unwrap(),
        preset("nonsense", None)
    );
}

#[test]
fn a_manual_mode_body_carries_its_parameters_in_the_order_written() {
    let request =
        ModeRequest::parse(r#"{"mode":"manual","params":{"top_k":20,"temperature":0.55}}"#)
            .unwrap();

    assert_eq!(request, manual(json!({"top_k": 20, "temperature": 0.55})));
    let ModeRequest::Manual { params } = request else {
        panic!("a manual request");
    };
    assert_eq!(params.keys().collect::<Vec<_>>(), ["top_k", "temperature"]);
    // A top-level `preserve_thinking` means nothing to a manual request; the parameter is
    // `params.preserve_thinking`.
    assert_eq!(
        ModeRequest::parse(r#"{"mode":"manual","params":{},"preserve_thinking":true}"#).unwrap(),
        manual(json!({}))
    );
}

#[test]
fn a_mode_body_refused_keeps_the_words_the_daemon_has_always_answered() {
    let malformed = ModeRequest::parse("{").unwrap_err();
    assert!(matches!(malformed, RequestError::InvalidModeBody(_)));
    assert!(
        malformed.to_string().starts_with("parse mode body: "),
        "{malformed}"
    );
    for (body, variant, text) in [
        (
            "{}",
            RequestError::MissingMode.to_string(),
            "mode body needs string field `mode`",
        ),
        (
            r#"{"mode":7}"#,
            RequestError::MissingMode.to_string(),
            "mode body needs string field `mode`",
        ),
        (
            r#"{"mode":"manual"}"#,
            RequestError::ParamsNotObject.to_string(),
            "manual mode needs object field `params`",
        ),
        (
            r#"{"mode":"manual","params":[1]}"#,
            RequestError::ParamsNotObject.to_string(),
            "manual mode needs object field `params`",
        ),
        (
            r#"{"mode":"coding","params":{}}"#,
            RequestError::PresetWithParams.to_string(),
            "preset mode requests must not include manual params",
        ),
        (
            r#"{"mode":"coding","preserve_thinking":1}"#,
            RequestError::PresetPreserveNotBoolean.to_string(),
            "preset mode `preserve_thinking` must be boolean",
        ),
    ] {
        let error = ModeRequest::parse(body).unwrap_err();
        assert_eq!(error.to_string(), text, "{body}");
        assert_eq!(variant, text, "{body}");
    }
    // Several faults at once: the same one is named first as before the body had a type.
    assert!(matches!(
        ModeRequest::parse(r#"{"mode":"nonsense","params":{},"preserve_thinking":1}"#),
        Err(RequestError::PresetWithParams)
    ));
}

#[test]
fn a_mode_request_serializes_to_the_body_clients_have_always_sent() {
    assert_eq!(to_json(&preset("coding", None)), r#"{"mode":"coding"}"#);
    assert_eq!(
        to_json(&preset("deep", Some(true))),
        r#"{"mode":"deep","preserve_thinking":true}"#
    );
    assert_eq!(
        to_json(&manual(json!({"temperature": 0.55, "reasoning": "off"}))),
        r#"{"mode":"manual","params":{"temperature":0.55,"reasoning":"off"}}"#
    );
    for request in [
        preset("fast", Some(false)),
        preset("instruct", None),
        manual(json!({"top_p": 0.9})),
        ModeRequest::Manual { params: Map::new() },
    ] {
        assert_eq!(ModeRequest::parse(&to_json(&request)).unwrap(), request);
    }
}

#[test]
fn a_probe_body_needs_a_model_and_defaults_the_preset() {
    let request = ProbeRequest::parse(r#"{"model":"alpha"}"#).unwrap();

    assert_eq!(
        request,
        ProbeRequest {
            model: "alpha".into(),
            preset: "balanced".into(),
            profile: None,
        }
    );
    let full =
        ProbeRequest::parse(r#"{"model":"alpha","preset":"fast","profile":"deep"}"#).unwrap();
    assert_eq!(full.preset, "fast");
    assert_eq!(full.profile, Some(ProbeProfile::Deep));
    assert_eq!(
        ProbeRequest::parse(r#"{"model":"alpha","profile":"quick"}"#)
            .unwrap()
            .profile,
        Some(ProbeProfile::Quick)
    );
    // A preset or a profile that is not a string reads as absent, as it always has.
    let odd = ProbeRequest::parse(r#"{"model":"alpha","preset":3,"profile":null}"#).unwrap();
    assert_eq!((odd.preset.as_str(), odd.profile), ("balanced", None));
}

#[test]
fn a_probe_body_refused_keeps_the_words_the_daemon_has_always_answered() {
    let malformed = ProbeRequest::parse("{").unwrap_err();
    assert!(matches!(malformed, RequestError::InvalidProbeBody(_)));
    assert!(
        malformed.to_string().starts_with("invalid JSON: "),
        "{malformed}"
    );
    for body in ["{}", r#"{"model":7}"#, r#"{"preset":"fast"}"#, "[]"] {
        let error = ProbeRequest::parse(body).unwrap_err();
        assert!(matches!(error, RequestError::ProbeNeedsModel), "{body}");
        assert_eq!(error.to_string(), "context probe request needs model");
    }
    for body in [
        r#"{"model":"m","profile":"slow"}"#,
        r#"{"model":"m","profile":""}"#,
        r#"{"model":"m","profile":"Quick"}"#,
    ] {
        let error = ProbeRequest::parse(body).unwrap_err();
        assert!(matches!(error, RequestError::InvalidProbeProfile), "{body}");
        assert_eq!(
            error.to_string(),
            "context probe profile must be quick or deep"
        );
    }
}

#[test]
fn a_probe_request_serializes_to_the_body_clients_have_always_sent() {
    let estimate = ProbeRequest {
        model: "qwen".into(),
        preset: "balanced".into(),
        profile: None,
    };
    let start = ProbeRequest {
        profile: Some(ProbeProfile::Deep),
        ..estimate.clone()
    };

    assert_eq!(
        to_json(&estimate),
        r#"{"model":"qwen","preset":"balanced"}"#
    );
    assert_eq!(
        to_json(&start),
        r#"{"model":"qwen","preset":"balanced","profile":"deep"}"#
    );
    for request in [estimate, start] {
        assert_eq!(ProbeRequest::parse(&to_json(&request)).unwrap(), request);
    }
}

#[test]
fn a_probe_profile_is_its_wire_word() {
    for (profile, word) in [(ProbeProfile::Quick, "quick"), (ProbeProfile::Deep, "deep")] {
        assert_eq!(profile.as_str(), word);
        assert_eq!(profile.to_string(), word);
        assert_eq!(
            serde_json::to_string(&profile).unwrap(),
            format!("\"{word}\"")
        );
    }
}
