//! The core tells its product service how to ask whether a model serves (`tell_the_service_when_a_model_serves`),
//! which is what holds the device check of an install back while one does: a service nobody told
//! assumes a model serves and so asks nothing, so a core that did not tell it would turn the check
//! off in silence. The answer is the same rule the window's version probe uses: the connection not
//! settled, or a view with no readable status, holds the check; a connection announced gone with
//! no view yet is no model.

use super::core_tests::attach;
use super::daemon_fixture_tests::{Answers, Harness, RecordingSink, quick_paces};
use super::dashboard::ServingState;
use super::events::ConnectionState;
use crate::testkit::{PATIENCE, wait_until};

#[test]
fn a_core_with_no_daemon_tells_its_service_that_no_model_serves() {
    let harness = Harness::new("service-asks-core-first-run");
    harness.remove_catalog();
    let sink = RecordingSink::shared();
    let core = harness
        .start_at(harness.options(), quick_paces(), &sink)
        .expect("a first run starts without a catalog");
    wait_until("the window is told there is no daemon", PATIENCE, || {
        core.connection_known() == Some(ConnectionState::Gone)
    });

    assert_eq!(
        core.serving_state(),
        ServingState::NotServing,
        "a connection gone with no view yet is no model"
    );
    assert!(
        !core.holds_version_probe(),
        "the probe runs: no model serves"
    );
    assert!(
        !core.service().model_serving(),
        "the service asks the core, and does not assume what an untold service assumes"
    );
}

#[test]
fn a_core_attached_to_a_daemon_with_a_model_up_tells_its_service_that_one_serves() {
    let harness = Harness::new("service-asks-core-attached");
    let (core, _fake, _sink) = attach(&harness, Answers::up());

    wait_until("the dashboard says a model serves", PATIENCE, || {
        core.serving_state() == ServingState::Serving
    });

    assert!(core.service().model_serving());
}
