//! A role's mode of a runtime mode profile the catalog declares as data (T-096, R-T096-1): the
//! gateway applies it as the mode of the launch (R-7), from the rows the file declared, on the
//! same fence and switch a built-in profile rides. The host is the daemon's gateway over a fake
//! backend, as `gateway_host`'s own switch tests build it, on a catalog that adds a profile table
//! and one role to the supervisor's fixture.

use super::*;
use crate::hibernation::{Hibernation, SwitchFence, SwitchReservation};
use crate::hibernation_policy::HibernationPolicy;
use crate::inference_gateway::{GatewayHost, GatewayPorts, SwitchAnswer, SwitchTarget};
use crate::sync::LockExt;
use crate::testkit::backend::config_with_fake_server_from;
use crate::units::Port;

/// The supervisor's fixture catalog, with a runtime mode profile the file declares as data, one
/// row on it and one role that asks a mode of it.
fn card_catalog() -> String {
    format!(
        "{}\n{}",
        include_str!("../../../tests/fixtures/supervisor-catalog.toml"),
        r#"
[runtime_mode_profiles.card]
[[runtime_mode_profiles.card.modes]]
name = "coding"
reasoning = "on"
temperature = "0.30"
top_p = "0.90"
presence_penalty = "0.00"
history = "keep"

[[runtime_mode_profiles.card.modes]]
name = "deep"
reasoning = "on"
effort = "xhigh"
temperature = "0.42"
top_p = "0.98"
presence_penalty = "0.25"
history = "keep"

[[models]]
key = "card-test"
runtime_mode_profile = "card"
file = "card.gguf"
alias = "card-test,card-alias"
context = 4096
purpose = "test"
quant = "test"
kv = "K=q8_0,V=q8_0"
backend = "llama-cpp"
hint = "Synthetic supervisor fixture"
args = []

[roles]
card-coder = { model = "card-test", mode = "deep" }
"#
    )
}

/// The daemon's gateway over the fake backend on `card_catalog`: the fallback model runs, the gate
/// says it is ready, and the public port is the one a request comes in on.
fn card_host(temp: &TempDir, log: &Path) -> (Arc<Mutex<Supervisor>>, Port, Hibernation) {
    let mut config = config_with_fake_server_from(temp, &ready_script(log), &card_catalog());
    let public = Port::from(crate::test_ports::reserve_gateway_port_claimed(true));
    config.settings.default_port = public;
    let owner = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let admission = owner.lock_recover().sleep.admission();
    let events = owner.lock_recover().event_log();
    let gateway = GatewayPorts::new(&owner, events, admission.clone()).unwrap();
    owner
        .lock_recover()
        .configure_gateway(
            gateway,
            &HibernationPolicy::default(),
            temp.join("preferences.json"),
        )
        .unwrap();
    owner.lock_recover().start_fallback().unwrap();
    wait_for_file_contains(log, "fake");
    // The readiness watcher is the gateway's `refresh_readiness`, which a test drives directly:
    // the launch is up, and the gate says so.
    admission.mark_ready();
    (owner, public, admission)
}

/// The gate's fence for one routed switch, taken as the flow takes it and kept alive by the
/// caller: while this stands the endpoint admits nothing new (BC-19).
fn take_fence(admission: &Hibernation, public: Port, model: &str) -> Box<SwitchReservation> {
    match admission.reserve_switch(public, model, None, Duration::ZERO) {
        SwitchFence::Fenced(reservation) => reservation,
        other => panic!("a quiet endpoint fences at once, not {other:?}"),
    }
}

/// The last launch the fake backend recorded, as its own line.
fn last_launch(log: &Path) -> String {
    fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .rfind(|line| line.starts_with("fake "))
        .unwrap_or_default()
        .to_owned()
}

/// A profile the catalog declares as data is a profile of the row that names it: the mode a role
/// asks is read off the catalog's own rows, the switch starts the model **in** it, and the launch
/// carries the arguments the file declared (R-7). The routing view offers the names of the data
/// rows as it offers the names of a built-in table.
#[test]
fn a_role_mode_of_a_data_profile_rides_the_switch() {
    let temp = TempDir::new("supervisor-gateway-card");
    let log = temp.join("fake.log");
    let (owner, public, admission) = card_host(&temp, &log);
    let card = "card-test".to_string();
    let _fence = take_fence(&admission, public, &card);

    let answer = owner.switch_to(&SwitchTarget {
        public,
        model_key: card.clone(),
        overridden: false,
        lock_budget: Duration::from_secs(30),
        mode: Some("deep".to_owned()),
    });

    assert_eq!(
        answer.unwrap(),
        SwitchAnswer::Switched,
        "the role's mode of a catalog profile is a mode the row can apply"
    );
    let line = last_launch(&log);
    assert!(
        line.contains("--temp 0.42") && line.contains("--presence-penalty 0.25"),
        "the launch carries the arguments the catalog declared, not a built-in table's: {line}"
    );
    assert_eq!(
        owner.lock_recover().current_mode.as_deref(),
        Some("deep"),
        "the pair the port reads is the model and the mode of the data profile"
    );
    let view = owner.lock_recover().routing_view();
    assert_eq!(
        view.row(&card).expect("a row").modes,
        ["coding", "deep"],
        "the mode names of the row are the names of its profile's rows"
    );
    owner.lock_recover().shutdown();
}
