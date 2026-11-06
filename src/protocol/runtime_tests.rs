//! `GET /runtime` has a body type: the text of `RuntimeDto` equals, byte for byte, what the
//! `json!` builders of the supervisor's views write today. The oracle below is those builders,
//! kept as they are, and the producer a `RuntimeDto` stands for is the helper `dto`, which does
//! what the supervisor will do once it builds the type.
use super::runtime::{RuntimeDto, RuntimeServerDto, ServerState};
use super::to_json;
use crate::backend_kind::BackendKind;
use crate::launch::LaunchCommand;
use crate::launch::params::launch_params_json;
use crate::units::{Pid, Port};
use serde_json::{Map, Value, json};
use std::path::PathBuf;

/// What the supervisor knows of one server, as `RuntimeServerState` holds it.
#[derive(Clone, Copy)]
struct Server<'a> {
    running: bool,
    model: Option<&'a str>,
    preset: Option<&'a str>,
    backend: Option<&'a str>,
    mode: Option<&'a str>,
    model_pid: Option<Pid>,
    port: Option<Port>,
    launch: Option<&'a LaunchCommand>,
}

/// `runtime_server_value` of `supervisor/views.rs`.
fn old_server_value(state: Server<'_>) -> Value {
    let (program, args, launch_params) = match state.launch {
        Some(launch) => (
            json!(launch.program.display().to_string()),
            json!(launch.args),
            launch_params_json(&launch.args),
        ),
        None => (Value::Null, json!([]), json!({})),
    };
    json!({
        "state": if state.running { "running" } else { "stopped" },
        "model": state.model,
        "preset": state.preset,
        "mode": state.mode,
        "backend": state.backend,
        "pid": state.model_pid,
        "port": state.port,
        "program": program,
        "args": args,
        "launch_params": launch_params,
    })
}

/// `runtime_json_unchecked` of `supervisor/views.rs`.
fn old_runtime_json(
    primary: Server<'_>,
    approval: Server<'_>,
    slots: &str,
    slots_error: Option<&str>,
) -> String {
    let slots_value = serde_json::from_str::<Value>(slots).unwrap_or_else(|_| json!([]));
    json!({
        "primary": old_server_value(primary),
        "approval": old_server_value(approval),
        "slots": slots_value,
        "slots_error": slots_error,
    })
    .to_string()
}

fn server_dto(state: Server<'_>) -> RuntimeServerDto {
    let (program, args, launch_params) = match state.launch {
        Some(launch) => {
            let Value::Object(params) = launch_params_json(&launch.args) else {
                unreachable!("launch_params_json returns an object");
            };
            (
                Some(launch.program.display().to_string()),
                launch.args.clone(),
                params,
            )
        }
        None => (None, Vec::new(), Map::new()),
    };
    RuntimeServerDto {
        state: if state.running {
            ServerState::Running
        } else {
            ServerState::Stopped
        },
        model: state.model.map(Into::into),
        preset: state.preset.map(Into::into),
        mode: state.mode.map(Into::into),
        backend: state.backend.map(Into::into),
        pid: state.model_pid,
        port: state.port,
        program,
        args,
        launch_params,
    }
}

fn dto(
    primary: Server<'_>,
    approval: Server<'_>,
    slots: &str,
    slots_error: Option<&str>,
) -> RuntimeDto {
    RuntimeDto {
        primary: server_dto(primary),
        approval: server_dto(approval),
        slots: serde_json::from_str(slots).unwrap_or_else(|_| json!([])),
        slots_error: slots_error.map(Into::into),
    }
}

fn assert_same_text(
    primary: Server<'_>,
    approval: Server<'_>,
    slots: &str,
    slots_error: Option<&str>,
) -> String {
    let new = to_json(&dto(primary, approval, slots, slots_error));
    assert_eq!(new, old_runtime_json(primary, approval, slots, slots_error));
    new
}

fn command(args: &[&str]) -> LaunchCommand {
    LaunchCommand {
        program: PathBuf::from("/opt/engine/bin/server \"x\""),
        args: args.iter().map(ToString::to_string).collect(),
        env: Vec::new(),
        model_key: "qwen".into(),
        port: Port::from(8081),
        backend: BackendKind::LlamaCpp,
        backend_label: "llama.cpp".into(),
    }
}

fn stopped() -> Server<'static> {
    Server {
        running: false,
        model: None,
        preset: None,
        backend: None,
        mode: None,
        model_pid: None,
        port: None,
        launch: None,
    }
}

#[test]
fn two_stopped_servers_match_the_old_text() {
    let text = assert_same_text(stopped(), stopped(), "[]", None);
    assert_eq!(
        text,
        concat!(
            r#"{"primary":{"state":"stopped","model":null,"preset":null,"mode":null,"#,
            r#""backend":null,"pid":null,"port":null,"program":null,"args":[],"#,
            r#""launch_params":{}},"approval":{"state":"stopped","model":null,"#,
            r#""preset":null,"mode":null,"backend":null,"pid":null,"port":null,"#,
            r#""program":null,"args":[],"launch_params":{}},"slots":[],"slots_error":null}"#,
        )
    );
}

#[test]
fn running_servers_with_a_launch_match_the_old_text() {
    let launch = command(&[
        "-m",
        "model.gguf",
        "-c",
        "8192",
        "--threads",
        "8",
        "--parallel",
        "2",
        "--kv-dtype",
        "fp8",
        "--preserve-thinking",
        "--vision",
        "--unknown-flag",
    ]);
    let primary = Server {
        running: true,
        model: Some("qwen \"3\""),
        preset: Some("default"),
        backend: Some("llama.cpp"),
        mode: Some("fast"),
        model_pid: Some(Pid::from(4242)),
        port: Some(Port::from(8081)),
        launch: Some(&launch),
    };
    let approval = Server {
        running: true,
        model: Some("small"),
        preset: Some("approval"),
        backend: Some("llama.cpp"),
        mode: None,
        model_pid: Some(Pid::from(u32::MAX)),
        port: Some(Port::from(u16::MAX)),
        launch: Some(&launch),
    };
    let text = assert_same_text(primary, approval, "[]", None);
    assert!(
        text.contains(r#""launch_params":{"context":"8192""#),
        "{text}"
    );
}

#[test]
fn a_server_that_stopped_with_a_launch_and_one_that_runs_without_one_match() {
    let launch = command(&[]);
    let stopped_with_launch = Server {
        model: Some("qwen"),
        preset: Some("default"),
        launch: Some(&launch),
        ..stopped()
    };
    let running_without = Server {
        running: true,
        model_pid: Some(Pid::from(1)),
        port: Some(Port::from(8080)),
        ..stopped()
    };
    assert_same_text(stopped_with_launch, running_without, "[]", None);
}

#[test]
fn slots_are_passed_through_whatever_the_backend_sent() {
    let slots = [
        r#"[{"id":0,"n_ctx":8192,"is_processing":false,"nested":{"b":1,"a":[1,2.50,null]}}]"#,
        r#"{"not":"a list"}"#,
        "[]",
        "null",
        "3.0",
        "not json",
        "",
        r#"[{"z":1,"a":2}]"#,
    ];
    for slots in slots {
        assert_same_text(stopped(), stopped(), slots, None);
    }
}

#[test]
fn a_slots_error_matches_the_old_text() {
    for error in [
        None,
        Some(""),
        Some("primary changed while polling slots"),
        Some("a \"b\"\n"),
    ] {
        assert_same_text(stopped(), stopped(), "[]", error);
    }
}
