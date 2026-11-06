//! The probe backend is moved into a systemd scope of its own like every other backend, and the
//! case log says how that went. In a test process the real user manager is refused
//! (`platform::scope`), so the line is the refusal; the placement itself is tested in
//! `platform::scope`.

use super::child;
use crate::backend_kind::BackendKind;
use crate::launch::LaunchCommand;
use crate::testkit::TempDir;
use crate::testkit::backend::write_fake_server;
use crate::testkit::plan_of;
use crate::units::Port;
use std::fs;

#[test]
fn the_case_log_says_where_the_probe_backend_runs_and_the_case_goes_on() {
    let temp = TempDir::new("probe-scope");
    let program = temp.join("fake-backend");
    write_fake_server(&program, "#!/usr/bin/env bash\nsleep 60\n");
    let command = LaunchCommand {
        program,
        args: Vec::new(),
        env: Vec::new(),
        model_key: "probe-model".into(),
        port: Port::from(0),
        backend: BackendKind::LlamaCpp,
        backend_label: "llama.cpp".into(),
    };
    let log = temp.join("case.log");

    let mut backend = child::start_probe_child(&plan_of(&command), &log).unwrap();
    backend.terminate();

    let text = fs::read_to_string(&log).unwrap();
    let line = text
        .lines()
        .find(|line| line.starts_with("scope="))
        .unwrap_or_else(|| panic!("no scope= line in the case log: {text}"));
    assert_eq!(
        line,
        "scope=stays in the daemon's control group: a test process never reaches the real user manager"
    );
}
