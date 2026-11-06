//! The bytes the TUI client puts on the control socket.
use super::actions::execute_action;
use super::*;
use crate::http_lite::fake_daemon_tests::{OK_EMPTY, serve_reply};
use crate::protocol::client::ControlClient;
use crate::protocol::client::MUTATION_TIMEOUT;
use crate::testkit::TempDir;

/// The request bytes a daemon sees when `call` talks to it.
fn sent(call: impl FnOnce(&Path)) -> String {
    let dir = TempDir::new("tui-wire");
    let (socket, server) = serve_reply(&dir, OK_EMPTY);
    call(&socket);
    String::from_utf8(server.join().unwrap()).unwrap()
}

#[test]
fn a_poll_carries_the_client_marker_and_a_zero_length() {
    let request = sent(|socket| assert_eq!(fetch_json(socket, "/status"), "{}"));

    assert_eq!(
        request,
        "GET /status HTTP/1.1\r\nX-Inference-Brain-Client: tui-poll\r\nContent-Length: 0\r\n\r\n"
    );
}

#[test]
fn a_mutation_sends_its_body_as_json_and_no_client_marker() {
    let request = sent(|socket| {
        let reply = execute_action(
            socket,
            &PendingAction::Switch {
                model: "m".to_string(),
            },
        );
        assert_eq!(reply.unwrap(), "{}");
    });

    let body = r#"{"model":"m","preset":"balanced"}"#;
    assert_eq!(
        request,
        format!(
            "POST /switch HTTP/1.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
    );
}

/// The bytes of a `POST` of `body` as JSON to `route`.
fn json_post(route: &str, body: &str) -> String {
    format!(
        "POST {route} HTTP/1.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
}

#[test]
fn a_switch_asks_for_the_preflight_override_only_when_the_owner_said_yes() {
    for (action, body) in [
        // A plain switch names no override at all: the daemon judges it on its own.
        (
            PendingAction::Switch {
                model: "m".to_string(),
            },
            r#"{"model":"m","preset":"balanced"}"#,
        ),
        (
            PendingAction::SwitchAnyway {
                model: "m".to_string(),
            },
            r#"{"model":"m","preset":"balanced","override":true}"#,
        ),
    ] {
        let request = sent(|socket| {
            let reply = execute_action(socket, &action);
            assert_eq!(reply.unwrap(), "{}");
        });

        assert_eq!(request, json_post("/switch", body), "{body}");
    }
}

#[test]
fn a_mode_change_posts_the_mode_and_the_history_policy() {
    for (mode, preserve_thinking, body) in [
        ("deep", true, r#"{"mode":"deep","preserve_thinking":true}"#),
        (
            "fast",
            false,
            r#"{"mode":"fast","preserve_thinking":false}"#,
        ),
    ] {
        let request = sent(|socket| {
            let action = PendingAction::Mode {
                mode: mode.to_string(),
                preserve_thinking,
            };
            assert_eq!(execute_action(socket, &action).unwrap(), "{}");
        });

        assert_eq!(request, json_post("/mode", body), "{mode}");
    }
}

#[test]
fn a_context_probe_estimate_posts_the_model_and_the_fixed_preset() {
    let request = sent(|socket| {
        let action = PendingAction::ContextProbeEstimate {
            model: "qwen".to_string(),
        };
        assert_eq!(execute_action(socket, &action).unwrap(), "{}");
    });

    assert_eq!(
        request,
        json_post(
            "/context-probe/estimate",
            r#"{"model":"qwen","preset":"balanced"}"#
        )
    );
}

#[test]
fn a_context_probe_start_posts_the_model_the_preset_and_the_profile() {
    let request = sent(|socket| {
        let action = PendingAction::ContextProbeStart {
            model: "qwen".to_string(),
            profile: ProbeProfile::Deep,
        };
        assert_eq!(execute_action(socket, &action).unwrap(), "{}");
    });

    assert_eq!(
        request,
        json_post(
            "/context-probe/start",
            r#"{"model":"qwen","preset":"balanced","profile":"deep"}"#
        )
    );
}

#[test]
fn an_action_without_a_body_posts_a_zero_length() {
    let request = sent(|socket| {
        assert_eq!(execute_action(socket, &PendingAction::Stop).unwrap(), "{}");
    });

    assert_eq!(request, "POST /stop HTTP/1.1\r\nContent-Length: 0\r\n\r\n");
}

#[test]
fn a_marked_mutation_puts_the_marker_before_the_length() {
    let request = sent(|socket| {
        ControlClient::new(socket)
            .with_client_tag("probe")
            .post_text("/mode", &serde_json::json!({}), MUTATION_TIMEOUT)
            .unwrap();
    });

    assert_eq!(
        request,
        "POST /mode HTTP/1.1\r\nX-Inference-Brain-Client: probe\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{}"
    );
}
