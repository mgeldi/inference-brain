//! A picture sent to a model that runs without a picture reader is refused by the gateway in its
//! own words, before anything is forwarded or switched, and only then: a request without a picture,
//! a model that reads images and a model whose row says nothing are forwarded as the client sent
//! them.
//!
//! The scan is pinned first, on bytes: the three shapes a picture is sent in are seen, text that
//! merely names one is not, and the bytes of a 60 MiB picture are read past with no tree built.
//! The rest runs through a real gateway over a fake host, which is where a refusal is a wire
//! answer, a switch that did not start and an event.

use super::super::accept_tests::recorded;
use super::super::core_tests::host_fixture_holding;
use super::super::failure_tests::{
    admitted, assert_gateway_error, assert_untouched, body_of, unserved_backend, wait_for_release,
};
use super::super::hardening_tests::header_of;
use super::super::limits::Limits;
use super::super::routing_tests::{
    CREATED, SERVED_ANSWER, alpha_row, answering, beta_row, json_answer, post,
};
use super::super::{GatewayError, GatewayPorts};
use super::scan::scan as scan_body;
use crate::backend_kind::BackendKind;
use crate::config::GatewayRouting;
use crate::protocol::gateway::GatewayCode;
use crate::protocol::routing::{RoutingModel, RoutingView};
use crate::sync::LockExt;
use crate::testkit::PATIENCE;
use std::sync::Arc;

/// A chat completion with one `image_url` part.
const CHAT: &str = r#"{"model":"served-alpha","messages":[{"role":"user","content":[{"type":"text","text":"what is this?"},{"type":"image_url","image_url":{"url":"data:image/png;base64,AAAA"}}]}]}"#;

/// An Anthropic-style message with one `image` part.
const ANTHROPIC: &str = r#"{"model":"served-alpha","max_tokens":16,"messages":[{"role":"user","content":[{"type":"image","source":{"type":"base64","media_type":"image/png","data":"AAAA"}},{"type":"text","text":"what is this?"}]}]}"#;

/// A responses request with one `input_image` part.
const RESPONSES: &str = r#"{"model":"served-alpha","input":[{"type":"message","role":"user","content":[{"type":"input_text","text":"what is this?"},{"type":"input_image","image_url":"data:image/png;base64,AAAA"}]}]}"#;

/// The three shapes with the route each is sent to.
const SHAPES: [(&str, &str); 3] = [
    ("/v1/chat/completions", CHAT),
    ("/v1/messages", ANTHROPIC),
    ("/v1/responses", RESPONSES),
];

#[test]
fn each_shape_a_picture_is_sent_in_is_seen() {
    for (path, body) in SHAPES {
        let scan = scan_body(body.as_bytes());
        assert!(!scan.malformed, "{path}");
        assert!(scan.images, "{path}: {body}");
    }
}

#[test]
fn text_that_merely_names_a_picture_is_not_one() {
    for body in [
        // The words as the whole of a content, as the text of a part, and as a name.
        r#"{"messages":[{"role":"user","content":"image_url"}]}"#,
        r#"{"messages":[{"role":"user","content":"a part of type image or image_url"}]}"#,
        r#"{"messages":[{"role":"user","content":[{"type":"text","text":"{\"type\":\"image_url\"}"}]}]}"#,
        r#"{"messages":[{"role":"user","name":"image","content":[{"type":"text","text":"image"}]}]}"#,
        // A key named like a picture part is not a part whose type says so.
        r#"{"messages":[{"role":"user","content":[{"type":"text","image_url":"x","text":"hi"}]}]}"#,
        // A picture is a part of a list: an object in its place is read past.
        r#"{"messages":[{"role":"user","content":{"type":"image"}}]}"#,
        // Members the gateway does not read, however they are named.
        r#"{"tools":[{"type":"image"}],"metadata":{"type":"image_url"},"messages":[{"role":"user","content":"hi"}]}"#,
        // The `input` of an embeddings or a responses request that holds no part.
        r#"{"input":"image_url"}"#,
        r#"{"input":["image_url","image"]}"#,
        r#"{"input":[[1,2,3],[4]]}"#,
        r#"{"input":{"type":"input_image"}}"#,
    ] {
        let scan = scan_body(body.as_bytes());
        assert!(!scan.malformed, "{body}");
        assert!(!scan.images, "{body}");
    }
}

/// The bound the scan has always been read by: the count of the top level's members, which a tree
/// of the body would exceed with every nested key. A picture of 60 MiB is one string of one part
/// of one message, read past in the one visit, and so is a part nested past any reader's depth.
#[test]
fn a_picture_of_sixty_mebibytes_is_read_past_and_no_tree_is_built() {
    let url = format!("data:image/png;base64,{}", "A".repeat(60 * 1024 * 1024));
    let body = format!(
        r#"{{"model":"alpha","messages":[{{"role":"user","content":[{{"type":"image_url","image_url":{{"url":"{url}"}}}}]}}],"stream":false}}"#
    );

    let scan = scan_body(body.as_bytes());

    assert!(!scan.malformed, "the picture was read to its end");
    assert!(scan.images);
    assert_eq!(scan.model.as_deref(), Some("alpha"));
    assert_eq!(scan.stream, Some(false));
    assert_eq!(
        scan.keys, 3,
        "three members of the top level, and no nested key"
    );

    let deep = scan_body(
        format!(
            r#"{{"messages":[{{"role":"user","content":[{{"source":{},"type":"image"}}]}}]}}"#,
            "[".repeat(20_000) + &"]".repeat(20_000)
        )
        .as_bytes(),
    );
    assert!(!deep.malformed, "a part nested past the depth is read past");
    assert!(deep.images);
    assert_eq!(deep.keys, 1);
}

/// The catalog of the fixture, `alpha` running and `beta` routable, each stating `vision`.
fn view(epoch: u64, alpha: Option<bool>, beta: Option<bool>) -> Arc<RoutingView> {
    Arc::new(RoutingView {
        version: 1,
        epoch: Some(epoch),
        serving: Some("alpha".to_owned()),
        default: Some("alpha".to_owned()),
        created: CREATED,
        models: vec![
            RoutingModel {
                vision: alpha,
                ..alpha_row(true)
            },
            RoutingModel {
                vision: beta,
                ..beta_row(false)
            },
        ],
    })
}

/// The sentence of a model that runs with images off.
const OFF: &str = "alpha runs with images off, so it cannot read the image in this request. Switch on \"Understand images (Vision)\" on the model's page in Inference Brain, or send the request without the image.";

/// The sentence of a model whose engine has no way to read images (PolyStrata): the model's page
/// has no switch for it. Every other engine that runs without a reader, a text-only model on
/// llama.cpp included, is told the first, because its page offers the switch.
const CANNOT: &str = "alpha does not read images. Send the request without the image, or use a model whose entry in GET /v1/models says \"vision\": true.";

/// The `gateway_image_refused` events of the log, as the documents a client reads.
fn refusals(gateway: &GatewayPorts) -> Vec<serde_json::Value> {
    let log: serde_json::Value =
        serde_json::from_str(&gateway.events.lock_recover().json()).expect("the log is JSON");
    log["events"]
        .as_array()
        .expect("the events are a list")
        .iter()
        .filter(|event| event["kind"] == "gateway_image_refused")
        .cloned()
        .collect()
}

#[test]
fn a_picture_for_a_model_with_images_off_is_refused_in_the_gateways_own_words() {
    let (_host, admission, _clock, public, private, gateway) =
        host_fixture_holding(Limits::DEFAULT, "alpha", None);
    gateway.publish_routing_view(view(admission.epoch(), Some(false), None));
    let backend = unserved_backend(private);

    for (path, body) in SHAPES {
        let response = post(public, path, body);

        assert_gateway_error(&response, 400, "alpha runs with images off");
        let error = &body_of(&response)["error"];
        assert_eq!(error["code"], "vision_unavailable", "{path}: {response}");
        assert_eq!(error["type"], "inference_gateway", "{path}: {response}");
        assert_eq!(error["message"], OFF, "{path}: {response}");
        assert_eq!(
            header_of(&response, "retry-after"),
            None,
            "asking again with the picture changes nothing"
        );
    }

    assert_untouched(&backend);
    assert_eq!(admitted(&admission), 0, "a refusal never entered the queue");
}

/// PolyStrata has no picture reader, so a picture is refused here, in this product's words, before
/// it reaches the engine, with the sentence that says the model's page has no switch for it.
#[test]
fn an_engine_that_has_no_way_to_read_images_is_told_so() {
    let (_host, admission, _clock, public, private, gateway) =
        host_fixture_holding(Limits::DEFAULT, "alpha", None);
    gateway.publish_routing_view(Arc::new(RoutingView {
        models: vec![RoutingModel {
            engine: BackendKind::PolyStrata,
            vision: Some(false),
            ..alpha_row(true)
        }],
        ..(*view(admission.epoch(), None, None)).clone()
    }));
    let backend = unserved_backend(private);

    let response = post(public, "/v1/chat/completions", CHAT);

    assert_gateway_error(&response, 400, "alpha does not read images");
    let error = &body_of(&response)["error"];
    assert_eq!(error["code"], "vision_unavailable", "{response}");
    assert_eq!(error["message"], CANNOT, "{response}");
    assert_untouched(&backend);
}

/// The fixture's catalog with `alpha` an Edge0 row that states `vision`.
fn edge0_view(epoch: u64, vision: Option<bool>) -> Arc<RoutingView> {
    Arc::new(RoutingView {
        models: vec![RoutingModel {
            engine: BackendKind::Edge0,
            vision,
            ..alpha_row(true)
        }],
        ..(*view(epoch, None, None)).clone()
    })
}

/// Edge0's server forwards a picture to its engine unchanged, and the engine reads one once the
/// launch states images: an Edge0 row that runs with images off is refused with the sentence of
/// every engine that has a switch (the model's page offers it), not the one of an engine that has
/// none.
#[test]
fn edge0_with_images_off_is_refused_with_the_sentence_of_an_engine_with_a_switch() {
    let (_host, admission, _clock, public, private, gateway) =
        host_fixture_holding(Limits::DEFAULT, "alpha", None);
    gateway.publish_routing_view(edge0_view(admission.epoch(), Some(false)));
    let backend = unserved_backend(private);

    for (path, body) in SHAPES {
        let response = post(public, path, body);

        assert_gateway_error(&response, 400, "alpha runs with images off");
        let error = &body_of(&response)["error"];
        assert_eq!(error["code"], "vision_unavailable", "{path}: {response}");
        assert_eq!(error["message"], OFF, "{path}: {response}");
    }
    assert_untouched(&backend);
}

/// An Edge0 row whose launch states images is forwarded the picture as the client sent it.
#[test]
fn a_picture_for_an_edge0_row_that_reads_images_is_forwarded_untouched() {
    let (_host, admission, _clock, public, private, gateway) =
        host_fixture_holding(Limits::DEFAULT, "alpha", None);
    gateway.publish_routing_view(edge0_view(admission.epoch(), Some(true)));
    let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));

    let response = post(public, "/v1/chat/completions", CHAT);

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert_eq!(
        String::from_utf8_lossy(&arrived.recv_timeout(PATIENCE).unwrap()),
        CHAT,
        "the engine gets the bytes the client sent"
    );
    backend.join().unwrap();
    wait_for_release(&admission, "the forwarded request to release admission");
    assert!(refusals(&gateway).is_empty());
}

/// A request is forwarded as the client sent it unless it carries a picture to a row that states
/// it reads none: a row that reads images, a row that says nothing, and a request with no picture
/// for a row that reads none.
#[test]
fn everything_but_a_picture_for_a_model_with_images_off_is_forwarded_untouched() {
    let text = r#"{"model":"served-alpha","messages":[{"role":"user","content":"hi"}]}"#;
    for (vision, body) in [
        (Some(true), CHAT),
        (None, CHAT),
        (None, ANTHROPIC),
        (None, RESPONSES),
        (Some(false), text),
    ] {
        let (_host, admission, _clock, public, private, gateway) =
            host_fixture_holding(Limits::DEFAULT, "alpha", None);
        gateway.publish_routing_view(view(admission.epoch(), vision, None));
        let (arrived, backend) = answering(private, &json_answer(SERVED_ANSWER));

        let response = post(public, "/v1/chat/completions", body);

        assert!(
            response.starts_with("HTTP/1.1 200"),
            "{vision:?}: {response}"
        );
        assert_eq!(
            String::from_utf8_lossy(&arrived.recv_timeout(PATIENCE).unwrap()),
            body,
            "{vision:?}: the backend gets the bytes the client sent"
        );
        backend.join().unwrap();
        wait_for_release(&admission, "the forwarded request to release admission");
        assert!(refusals(&gateway).is_empty(), "{vision:?}");
    }
}

#[test]
fn no_switch_is_started_for_a_refused_picture() {
    let (host, admission, _clock, public, private, gateway) =
        host_fixture_holding(Limits::DEFAULT, "alpha", None);
    gateway.publish_routing_view(view(admission.epoch(), None, Some(false)));
    let backend = unserved_backend(private);

    let response = post(
        public,
        "/v1/chat/completions",
        r#"{"model":"beta","messages":[{"role":"user","content":[{"type":"image_url","image_url":{"url":"data:,"}}]}]}"#,
    );

    assert_gateway_error(&response, 400, "beta runs with images off");
    assert_eq!(
        body_of(&response)["error"]["code"],
        "vision_unavailable",
        "{response}"
    );
    assert_eq!(host.switch_calls(), 0, "the host was never asked to switch");
    assert!(host.switches().is_empty());
    assert!(gateway.switch_fences().is_empty(), "nothing was fenced");
    assert!(gateway.switch_starts().is_empty());
    assert_untouched(&backend);
    assert_eq!(admitted(&admission), 0);
}

#[test]
fn the_refusal_is_one_warning_an_interval_that_names_the_model() {
    let (_host, admission, _clock, public, _private, gateway) =
        host_fixture_holding(Limits::DEFAULT, "alpha", None);
    gateway.publish_routing_view(view(admission.epoch(), Some(false), Some(false)));

    for body in [
        CHAT,
        CHAT,
        r#"{"model":"beta","input":[{"content":[{"type":"input_image"}]}]}"#,
    ] {
        let response = post(public, "/v1/responses", body);
        assert!(response.starts_with("HTTP/1.1 400 "), "{response}");
    }

    let events = refusals(&gateway);
    assert_eq!(events.len(), 1, "three refusals, one interval: {events:?}");
    assert_eq!(events[0]["severity"], "warn", "{events:?}");
    assert_eq!(events[0]["model"], "alpha", "{events:?}");
    let message = events[0]["message"].as_str().unwrap_or_default();
    assert!(message.contains(OFF), "{message}");
    assert_eq!(
        recorded(&gateway, "gateway_image_refused").len(),
        1,
        "and nothing else of the log says it"
    );
}

/// The refusal is the last step of the decision, whichever table made it: the model that runs
/// serves any name on a `loaded` port, and the picture is refused for it; a `fixed` port keeps
/// its own 409 for another model, and refuses a picture for the one it answers for.
#[test]
fn every_routing_word_refuses_a_picture_for_the_model_it_forwards_to() {
    let loaded = Limits::DEFAULT.with_routing(GatewayRouting::Loaded);
    let fixed = Limits::DEFAULT.with_routing(GatewayRouting::Fixed);
    for (limits, name, status, code) in [
        (loaded, "beta", 400, "vision_unavailable"),
        (fixed, "alpha", 400, "vision_unavailable"),
        (fixed, "beta", 409, "model_not_served"),
    ] {
        let (host, admission, _clock, public, private, gateway) =
            host_fixture_holding(limits, "alpha", None);
        gateway.publish_routing_view(view(admission.epoch(), Some(false), Some(false)));
        let backend = unserved_backend(private);
        let body = CHAT.replace("served-alpha", name);

        let response = post(public, "/v1/chat/completions", &body);

        assert!(
            response.starts_with(&format!("HTTP/1.1 {status} ")),
            "{name}: {response}"
        );
        assert_eq!(body_of(&response)["error"]["code"], code, "{response}");
        if status == 400 {
            assert!(
                response.contains("alpha runs with images off"),
                "the refusal names the model that would have served: {response}"
            );
        }
        assert_eq!(host.switch_calls(), 0);
        assert_untouched(&backend);
    }
}

#[test]
fn the_refusal_has_its_status_and_its_word() {
    let error = GatewayError::VisionUnavailable {
        model: "alpha".to_owned(),
        why: super::super::error::NoVision::Off,
    };

    assert_eq!(error.status(), 400);
    assert_eq!(error.code(), GatewayCode::VisionUnavailable);
    assert_eq!(error.to_string(), OFF);
    assert_eq!(error.detail(), None);
}
