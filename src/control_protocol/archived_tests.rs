//! The `model_archived` code of a lifecycle refusal, at the control route. The words of the refusal
//! are the catalog's; the code is what a client branches on, so the route answers with both, and the
//! status stays the plain `400` of a request that named a model that starts nowhere.
//!
//! The daemon is the real supervisor over the fake-backend fixture catalog of `testkit`; nothing is
//! started, no socket is dialed, no machine path is read.

use super::ConnectionContext;
use super::archived::is_archived_refusal;
use super::dispatch;
use crate::config::{ModelArchive, ModelConfig};
use crate::context_probe::ContextProbeManager;
use crate::control_plane::ControlPlane;
use crate::gpu::GpuCollector;
use crate::supervisor::Supervisor;
use crate::telemetry::RequestHistory;
use crate::testkit::TempDir;
use crate::testkit::backend::{config_with_fake_server, ready_script};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

/// A daemon whose catalog has a live row `dense-test` and a card `card-test`.
fn context(temp: &TempDir) -> ConnectionContext {
    let mut config = config_with_fake_server(temp, &ready_script(&temp.join("launches.log")));
    let mut card: ModelConfig = config.models[0].clone();
    card.key = "card-test".to_owned();
    card.display_name = "card-test".to_owned();
    card.file = "card-test.gguf".to_owned();
    card.alias = "card-test".to_owned();
    card.archive = Some(ModelArchive {
        archived_at: "2026-11-04T09:12:31Z".to_owned(),
        freed_bytes: 4096,
    });
    config.models.push(card);
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let gpu = Arc::new(GpuCollector::new());
    let context_probe = Arc::new(ContextProbeManager::new(PathBuf::from(
        "unused-probe-output",
    )));
    let control = ControlPlane::start(
        Arc::clone(&supervisor),
        Arc::clone(&gpu),
        Arc::clone(&context_probe),
        None,
        Arc::new(AtomicBool::new(false)),
    );
    ConnectionContext {
        control,
        supervisor,
        request_history: Arc::new(Mutex::new(RequestHistory::new(8))),
        gpu,
        context_probe,
        config_path: None,
        last_model_file: None,
        shutdown_requested: None,
        terminal_output: false,
    }
}

/// The reply of a switch to `model`, as the route answers it.
fn switch(temp: &TempDir, model: &str) -> (u16, Value) {
    let context = context(temp);
    let (status, body) = dispatch(
        &context,
        "POST",
        "/switch",
        &format!(r#"{{"model":"{model}"}}"#),
    );
    let parsed = serde_json::from_str(&body).expect("the refusal is JSON");
    (status, parsed)
}

#[test]
fn a_switch_that_names_a_card_answers_the_archived_code_with_the_words() {
    let temp = TempDir::new("switch-archived-code");
    let (status, body) = switch(&temp, "card-test");
    assert_eq!(status, 400, "{body}");
    assert_eq!(body["ok"], Value::Bool(false), "{body}");
    assert_eq!(
        body["error_code"],
        Value::String("model_archived".to_owned()),
        "{body}"
    );
    let words = body["error"].as_str().expect("the words ride the code");
    assert!(words.contains("card-test"), "{words}");
    assert!(words.contains("archived"), "{words}");
}

#[test]
fn a_switch_that_names_a_live_row_keeps_the_reply_it_always_had() {
    // The code is only ever added to the refusal that names a card: every other reply of the route
    // is the bytes it was, with no `error_code` key at all.
    let temp = TempDir::new("switch-live-no-code");
    let context = context(&temp);
    let (status, body) = dispatch(&context, "POST", "/switch", r#"{"model":"no-such-model"}"#);
    let parsed: Value = serde_json::from_str(&body).expect("the refusal is JSON");
    assert_eq!(status, 400, "{body}");
    assert!(
        parsed["error"]
            .as_str()
            .is_some_and(|words| words.contains("no-such-model")),
        "{parsed}"
    );
    assert!(
        parsed.get("error_code").is_none(),
        "an unknown model is refused as it always was: {parsed}"
    );
}

#[test]
fn the_code_is_read_from_the_typed_refusal_and_from_nothing_else() {
    // Rule 3: no client and no route branches on the words of an error. The code is derived from the
    // typed cause, and a refusal of the same words that is not the catalog's carries no code.
    #[derive(Debug, thiserror::Error)]
    #[error("model `x` is archived: its card is kept and its data was deleted")]
    struct Words;
    let lookalike = crate::control_error::ControlError::request_validation(Words);
    assert!(
        !is_archived_refusal(&lookalike),
        "the words alone name nothing"
    );
    let temp = TempDir::new("switch-archived-typed");
    let context = context(&temp);
    let (_, body) = dispatch(&context, "POST", "/switch", r#"{"model":"card-test"}"#);
    assert!(
        body.contains("model_archived"),
        "the typed refusal of the same route carries the code: {body}"
    );
}
