//! A wake that is refused before it starts anything gives its claim back.
use super::Supervisor;
use crate::config;
use crate::hibernation::{Phase, RememberedTarget, RestoreMode};
use crate::launch::LaunchCommand;
use crate::units::Port;

#[test]
fn a_wake_refused_while_the_card_is_measured_can_be_claimed_again() {
    let config =
        config::parse_config(include_str!("../../tests/fixtures/supervisor-catalog.toml")).unwrap();
    let mut owner = Supervisor::with_terminal_output_and_log_dir(config, None, false, None);
    let port = Port::from(1);
    let target = RememberedTarget {
        command: LaunchCommand {
            program: "never-started".into(),
            args: vec![],
            env: vec![],
            model_key: "fixture".into(),
            port,
            backend: crate::backend_kind::BackendKind::LlamaCpp,
            backend_label: "fixture".into(),
        },
        preset: "exact".into(),
        mode: None,
        public_port: port,
        restore_mode: RestoreMode::ColdReload,
    };
    let gate = owner.sleep.admission();
    assert!(gate.park(target));
    let request = gate.admit(port).unwrap();
    let claimed = request.claim_wake().unwrap().expect("the wake is claimed");
    assert_eq!(gate.phase(), Phase::Waking);

    let _measurement = owner.lease.reserve_lifecycle();
    assert!(owner.wake_hibernated(claimed).is_err());

    assert_eq!(gate.phase(), Phase::Sleeping);
    assert!(
        request.claim_wake().unwrap().is_some(),
        "the next request may try"
    );
}
