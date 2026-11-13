//! The admission of a routed decision whose view the gate has moved past (WIN-177): while the
//! launch that moved it is still coming up the port is switching, and a request (one that names
//! no model among them) hears `model_switching` with the switch's `Retry-After`, not an immediate
//! `stale_authority`; once that launch serves, the stale decision keeps its own word.

use super::{AdmissionError, GatewayError, Hibernation, Port, admit};
use crate::backend_kind::BackendKind;
use crate::hibernation::{RememberedTarget, RestoreMode};
use crate::hibernation_policy::HibernationPolicy;
use crate::launch::LaunchCommand;
use crate::protocol::gateway::GatewayCode;

const PORT: u16 = 8081;

fn target(key: &str) -> RememberedTarget {
    RememberedTarget {
        command: LaunchCommand {
            program: "/bin/false".into(),
            args: vec![],
            env: vec![],
            model_key: key.into(),
            port: Port::from(PORT),
            backend: BackendKind::Strata,
            backend_label: "fixture".into(),
        },
        preset: "balanced".into(),
        mode: None,
        public_port: Port::from(PORT),
        restore_mode: RestoreMode::None,
    }
}

fn admitted(gate: &Hibernation, epoch: u64) -> Result<bool, GatewayError> {
    admit(
        &hyper::Method::POST,
        "/v1/chat/completions",
        Port::from(PORT),
        gate,
        Some(epoch),
    )
    .map(|permit| permit.is_some())
}

#[test]
fn a_route_read_before_a_launch_that_is_still_coming_up_hears_model_switching() {
    let gate = Hibernation::new(HibernationPolicy::default());
    gate.loading(target("old"));
    gate.mark_ready();
    let read_before = gate.epoch();
    gate.loading(target("new"));

    let switching = admitted(&gate, read_before).expect_err("the view is behind the launch");
    assert!(
        matches!(&switching, GatewayError::ModelSwitching { model } if model == "new"),
        "{switching:?}"
    );
    assert_eq!(switching.code(), GatewayCode::ModelSwitching);

    gate.mark_ready();
    let stale = admitted(&gate, read_before).expect_err("the launch serves now");
    assert!(
        matches!(
            stale,
            GatewayError::Admission(AdmissionError::AuthorityChangedWhileWaiting)
        ),
        "{stale:?}"
    );
    assert!(admitted(&gate, gate.epoch()).expect("a fresh view is admitted"));
}
