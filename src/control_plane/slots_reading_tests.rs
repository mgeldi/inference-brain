//! What a pass of the observer reads of the slots, by the backend of the model it observes: the
//! endpoint of that backend, nothing for a backend without one, and "not running" for no backend
//! at all (no engine stands in for a model that is not there).

use super::observation::read_slots_of;
use crate::backend_kind::BackendKind;
use crate::http_lite::HttpError;
use crate::units::Port;
use serde_json::json;

const PORT: u16 = 8080;

fn body(port: Port, path: &'static str) -> Result<String, HttpError> {
    assert_eq!(port, Port::from(PORT));
    Ok(format!("[{{\"path\":\"{path}\"}}]"))
}

#[test]
fn a_running_backend_is_asked_at_its_own_endpoint() {
    let (slots, error) = read_slots_of(Some(BackendKind::LlamaCpp), Some(Port::from(PORT)), body);
    assert_eq!(slots, json!([{"path": "/slots"}]));
    assert_eq!(error, None);
}

#[test]
fn a_backend_without_a_slots_endpoint_has_no_slots_and_no_error() {
    let (slots, error) = read_slots_of(Some(BackendKind::Vllm), Some(Port::from(PORT)), body);
    assert_eq!((slots, error), (json!([]), None));
}

#[test]
fn a_model_that_is_not_running_is_an_error_whatever_its_backend() {
    let not_running = Some("model is not running".to_string());
    // Backend and port are cleared together when the model stops.
    assert_eq!(
        read_slots_of(None, None, body),
        (json!([]), not_running.clone())
    );
    // A backend whose process has no port yet is not running either.
    assert_eq!(
        read_slots_of(Some(BackendKind::LlamaCpp), None, body),
        (json!([]), not_running)
    );
}
