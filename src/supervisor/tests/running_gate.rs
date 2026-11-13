//! WIN-259: turning sleep on, or a request that finds a stale "asleep" on the gate, never stops or
//! replaces the model that runs.

use super::snapshot_refusal::{REFUSING_ENGINE, wait_loaded};
use super::*;

/// A gate that says asleep on another model while the fallback runs: the shape the tester's
/// `ib hibernation` showed (`waking`, the remembered model of a refused probe).
fn stale_sleep(admission: &crate::hibernation::Hibernation) {
    let mut stale = admission.target().unwrap();
    stale.command.model_key = "dense-test".into();
    admission.loading(stale);
    admission.return_to_sleep();
    assert_eq!(admission.phase(), crate::hibernation::Phase::Sleeping);
}

#[test]
fn turning_sleep_on_or_a_stale_wake_keeps_the_model_that_runs() {
    let temp = TempDir::new("running-gate");
    let tape = temp.join("requests.log");
    let script = REFUSING_ENGINE.replace("TAPE", &format!("{:?}", tape.display().to_string()));
    let mut config = config_with_fake_server(&temp, &script);
    let public = crate::test_ports::reserve_gateway_port_claimed(true);
    config.settings.default_port = Port::from(public);
    let policy = crate::hibernation_policy::HibernationPolicy::default();
    let mut supervisor = Supervisor::new(config, None);
    supervisor.lease.set_blind_wait_for_test(Duration::ZERO);
    supervisor.fake().on_release_sample(|_| None);
    supervisor.fake().on_free_mib(|| Ok(Mib::from(u64::MAX)));
    let owner = Arc::new(Mutex::new(supervisor));
    let admission = owner.lock_recover().sleep.admission();
    let events = owner.lock_recover().event_log();
    let gateway =
        crate::inference_gateway::GatewayPorts::new(&owner, events, admission.clone()).unwrap();
    owner
        .lock_recover()
        .configure_gateway(gateway, &policy, temp.join("preferences.json"))
        .unwrap();
    owner.lock_recover().start_fallback().unwrap();
    wait_loaded(&owner);
    let pid = owner.lock_recover().primary.pid();

    stale_sleep(&admission);
    let enabled = crate::hibernation_policy::HibernationPolicy {
        enabled: true,
        ..policy
    };
    owner
        .lock_recover()
        .set_hibernation_policy(&enabled)
        .unwrap();
    assert_eq!(admission.phase(), crate::hibernation::Phase::Loaded);
    assert_eq!(
        admission.target().unwrap().command.model_key,
        FALLBACK_MODEL_KEY
    );
    assert_eq!(owner.lock_recover().primary.pid(), pid, "nothing stopped");

    stale_sleep(&admission);
    let stale = admission.target().unwrap();
    owner.lock_recover().wake_hibernated(stale).unwrap();
    assert_eq!(admission.phase(), crate::hibernation::Phase::Loaded);
    assert_eq!(
        admission.target().unwrap().command.model_key,
        FALLBACK_MODEL_KEY
    );
    assert_eq!(
        owner.lock_recover().primary.pid(),
        pid,
        "the wake stopped nothing"
    );
    let launches = fs::read_to_string(&tape)
        .unwrap()
        .lines()
        .filter(|line| *line == "launch")
        .count();
    assert_eq!(launches, 1);
    owner.lock_recover().shutdown();
}
