//! A start the engine refused: the daemon is told why, not only that the process ended. The fake
//! server prints what a Basalt 0.4.1 server printed on an RTX 5090 when the 27B pack's sessions did
//! not fit the card (`[server] error: qwen35: 2 session(s) of 131072 cells need 11182 MiB, 13679
//! MiB are free; lower --max-context or --parallel`) and ends with status 1. The reason is the
//! launch's `startup.last_error`, an error event of the model, and the words of the exit's events;
//! a server of another engine that prints the same line has no such reason.

use super::*;
use crate::testkit::backend::config_with_fake_server_from;

const REASON: &str = "qwen35: 2 session(s) of 131072 cells need 11182 MiB, 13679 MiB are free; lower --max-context or --parallel";

const CATALOG: &str = r#"
[settings]
default_model = "basalt-test"
default_preset = "balanced"
default_port = 8081
model_dir = "models"

[presets.balanced]
args = []

[backends.basalt]
kind = "basalt"
program = "runtimes/basalt/bin/basalt"

[[models]]
key = "basalt-test"
file = "Qwen3.8-27B-QUASAR-NVFP4.basalt"
alias = "qwen38_27b"
purpose = "test"
context = 262144
quant = "NVFP4"
kv = "int8"
backend = "basalt"
backend_kind = "basalt"
hint = "Synthetic fixture"
args = ["--kv", "int8", "--parallel", "2"]
"#;

fn refusing_server() -> String {
    format!(
        "#!/usr/bin/env bash\n\
         echo '[server] loading cuda0 14.0 / 16.0 GiB' >&2\n\
         echo '[server] error: {REASON}' >&2\n\
         exit 1\n"
    )
}

fn supervisor(temp: &TempDir) -> Supervisor {
    let mut config = config_with_fake_server_from(temp, &refusing_server(), CATALOG);
    config
        .backends
        .get_mut("basalt")
        .expect("the fixture's backend")
        .program = temp.join("fake-llama/build/bin/llama-server");
    let supervisor = Supervisor::with_terminal_output(config, None, false);
    supervisor.fake().on_oom_score_adj(|_, _| Ok(()));
    supervisor
}

fn status(supervisor: &mut Supervisor) -> serde_json::Value {
    serde_json::from_str(&supervisor.status_json()).expect("the status is JSON")
}

fn events(supervisor: &Supervisor) -> Vec<serde_json::Value> {
    let document: serde_json::Value =
        serde_json::from_str(&supervisor.events_json()).expect("the event log is JSON");
    document["events"].as_array().cloned().unwrap_or_default()
}

fn launch(supervisor: &mut Supervisor) {
    let request = LaunchRequest {
        model: "basalt-test".to_string(),
        preset: "balanced".to_string(),
        port: Some(Port::from(unused_loopback_port())),
        extra_args: Vec::new(),
    };
    supervisor.switch(request, EventKind::Started).unwrap();
    // The refusal is read from the pipe by the log watcher, on its own thread; the daemon reaps
    // the process on its own tick. Waiting for the line first keeps this test off the race.
    wait_until("the engine's refusal to be read", PATIENCE, || {
        status(supervisor)["startup"]["last_error"].is_string()
    });
    wait_until("the recovery decision", PATIENCE, || {
        supervisor.recover_exited_model("test");
        supervisor.recovery.record().is_some()
    });
}

#[test]
fn the_reason_the_engine_gave_is_in_the_start_error_the_status_and_the_events() {
    let temp = TempDir::new("start-refusal");
    let mut supervisor = supervisor(&temp);
    launch(&mut supervisor);

    let status = status(&mut supervisor);
    assert_eq!(status["startup"]["last_error"], REASON);
    assert_eq!(
        status["last_event"],
        format!("model_stayed_stopped_after_unexpected_exit: {REASON}")
    );
    let events = events(&supervisor);
    let find = |kind: &str| events.iter().find(|event| event["kind"] == kind);
    let refused = find("model_start_refused").expect("the engine's refusal is an event");
    assert_eq!(refused["severity"], "error");
    assert_eq!(
        refused["message"],
        format!("the engine refused the start: {REASON}")
    );
    let exited = find("model_exited_unexpected").expect("the exit is an event");
    assert!(
        exited["message"]
            .as_str()
            .is_some_and(|message| message.ends_with(&format!(" reason={REASON}"))),
        "{exited}"
    );
    let stayed = find("model_stayed_stopped_after_unexpected_exit").expect("the recovery event");
    assert!(
        stayed["message"]
            .as_str()
            .is_some_and(|message| message.ends_with(&format!(" reason={REASON}"))),
        "{stayed}"
    );
}
