//! The slots snapshot the context probe takes of the model that runs: its backend's endpoint,
//! none for a backend without one, and "not running" for no backend at all.

use super::current_slots_json;
use super::wire::runtime_slots_snapshot;
use crate::backend_kind::BackendKind;
use crate::config::parse_config;
use crate::supervisor::Supervisor;
use std::sync::{Arc, Mutex};

fn supervisor() -> Arc<Mutex<Supervisor>> {
    let config = parse_config(include_str!("../../tests/fixtures/catalog.toml")).unwrap();
    Arc::new(Mutex::new(Supervisor::new(config, None)))
}

#[test]
fn nothing_running_is_a_model_that_is_not_running() {
    let (slots, error) = runtime_slots_snapshot(&supervisor());
    assert_eq!(slots, "[]");
    assert_eq!(error.as_deref(), Some("model is not running"));
}

#[test]
fn a_backend_without_a_slots_endpoint_has_an_empty_snapshot_and_no_error() {
    let supervisor = supervisor();
    crate::sync::LockExt::lock_recover(&*supervisor)
        .set_current_backend_for_test(Some(BackendKind::Vllm));
    let (slots, error) = runtime_slots_snapshot(&supervisor);
    assert_eq!((slots.as_str(), error), ("[]", None));
}

#[test]
fn the_probe_reads_no_slots_when_no_backend_runs_whatever_the_port() {
    // No engine stands in for a model that is not there: nothing is asked, not even at a port.
    let server = crate::testkit::serve_once(vec![crate::testkit::http_ok("[{\"id\":0}]")]);
    let slots = current_slots_json(
        Some(crate::units::Port::from(server.port)),
        None,
        std::time::Duration::from_secs(1),
    );
    assert_eq!(slots, "[]");
    assert!(server.requests().is_empty());
}
