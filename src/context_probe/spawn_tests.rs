//! The probe backend is started like any other: in a group of its own, killed with the daemon,
//! torn down as a group. The backends here are bash scripts written by the testkit.

use super::child::{self, ProbeChild, ProbeStartError};
use super::status::CaseStatus;
use crate::backend_kind::BackendKind;
use crate::launch::LaunchCommand;
use crate::platform::process::{Scope, Signal, leads_own_group, signal_pid};
use crate::testkit::backend::write_fake_server;
use crate::testkit::credentials::FakeSecretTool;
use crate::testkit::plan_of;
use crate::testkit::{PATIENCE, TempDir, is_running, wait_for, wait_until};
use crate::units::{Pid, Port};
use std::fs;
use std::path::Path;
use std::process::Command;

fn command_for(program: &Path) -> LaunchCommand {
    LaunchCommand {
        program: program.to_path_buf(),
        args: Vec::new(),
        env: Vec::new(),
        model_key: "probe-model".into(),
        port: Port::from(0),
        backend: BackendKind::LlamaCpp,
        backend_label: "llama.cpp".into(),
    }
}

/// Starts the probe backend of the plan that `command` makes.
fn start_probe_child(command: &LaunchCommand, log: &Path) -> Result<ProbeChild, ProbeStartError> {
    child::start_probe_child(&plan_of(command), log)
}

/// A backend that records its own pid and the pid of a worker that ignores SIGTERM, then
/// serves (sleeps).
fn backend_with_worker(temp: &TempDir) -> (LaunchCommand, std::path::PathBuf) {
    let pids = temp.join("pids");
    let program = temp.join("fake-backend");
    write_fake_server(
        &program,
        &format!(
            "#!/usr/bin/env bash\n(trap '' TERM; exec sleep 60) &\necho \"$$ $!\" > '{}.tmp'\nmv '{0}.tmp' '{0}'\nwait\n",
            pids.display()
        ),
    );
    (command_for(&program), pids)
}

/// The backend's pid and its worker's, once the backend has written them.
fn recorded_pids(path: &Path) -> (u32, u32) {
    wait_for("the fake backend to record its pids", PATIENCE, || {
        let text = fs::read_to_string(path).ok()?;
        let (leader, worker) = text.split_once(' ')?;
        Some((leader.trim().parse().ok()?, worker.trim().parse().ok()?))
    })
}

#[test]
fn the_probe_backend_leads_its_own_group_and_goes_down_with_it() {
    let temp = TempDir::new("probe-spawn");
    let (command, pids) = backend_with_worker(&temp);

    let mut child = start_probe_child(&command, &temp.join("case.log")).unwrap();
    let (leader, worker) = recorded_pids(&pids);

    assert_eq!(child.id(), Pid::from(leader));
    assert!(
        leads_own_group(child.id()),
        "the probe backend has a group of its own"
    );
    assert!(is_running(worker));
    assert!(
        fs::read_to_string(temp.join("case.log"))
            .unwrap()
            .starts_with("cmd: "),
        "the case log starts with the command line"
    );

    child.terminate();

    wait_until(
        "the backend's worker to go with its group",
        PATIENCE,
        || !is_running(worker),
    );
    assert!(!is_running(leader));
}

#[test]
fn a_backend_that_exits_takes_the_workers_it_left_behind_with_it() {
    let temp = TempDir::new("probe-spawn");
    let pids = temp.join("pids");
    let program = temp.join("fake-backend");
    write_fake_server(
        &program,
        &format!(
            "#!/usr/bin/env bash\n(trap '' TERM; exec sleep 60) &\necho \"$$ $!\" > '{}'\nexit 3\n",
            pids.display()
        ),
    );
    let mut child = start_probe_child(&command_for(&program), &temp.join("case.log")).unwrap();
    let (_, worker) = recorded_pids(&pids);

    wait_until("the exit of the backend to be seen", PATIENCE, || {
        child.has_exited()
    });

    wait_until("the orphaned worker to be killed", PATIENCE, || {
        !is_running(worker)
    });
    assert!(
        child.has_exited(),
        "an exit that was collected stays collected"
    );
    child.terminate();
}

#[test]
fn dropping_the_probe_child_stops_the_backend() {
    let temp = TempDir::new("probe-spawn");
    let (command, pids) = backend_with_worker(&temp);
    let child = start_probe_child(&command, &temp.join("case.log")).unwrap();
    let (leader, worker) = recorded_pids(&pids);

    drop(child);

    assert!(!is_running(leader));
    wait_until("the worker to go with the dropped child", PATIENCE, || {
        !is_running(worker)
    });
}

/// The owner side of [`the_probe_backend_dies_when_its_daemon_dies`]: starts a probe backend and
/// ends without any cleanup, the way a daemon that is killed does. Does nothing in a normal run.
#[cfg(target_os = "linux")]
#[test]
fn daemon_death_probe_fixture() {
    let Some(pid_file) = std::env::var_os("INFERENCE_BRAIN_TEST_CHILD_PID_FILE") else {
        return;
    };
    let pid_file = std::path::PathBuf::from(pid_file);
    let directory = pid_file.parent().unwrap();
    let command = command_for(&directory.join("fake-backend"));
    let child = start_probe_child(&command, &directory.join("case.log")).unwrap();
    fs::write(&pid_file, child.id().to_string()).unwrap();
    std::mem::forget(child);
    // No `Drop`, no teardown: only the death of this process can stop the backend.
    std::process::exit(0);
}

#[cfg(target_os = "linux")]
#[test]
fn the_probe_backend_dies_when_its_daemon_dies() {
    let temp = TempDir::new("probe-spawn");
    backend_with_worker(&temp);
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "context_probe::spawn_tests::daemon_death_probe_fixture",
            "--nocapture",
        ])
        .env(
            "INFERENCE_BRAIN_TEST_CHILD_PID_FILE",
            temp.join("child-pid"),
        )
        .status()
        .unwrap();
    assert!(status.success());
    let pid: u32 = fs::read_to_string(temp.join("child-pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();

    let exited = std::panic::catch_unwind(|| {
        wait_until(
            "the probe backend to exit with its daemon",
            PATIENCE,
            || !is_running(pid),
        );
    });
    // best effort: the death signal reaches the backend and not the worker in its group, which
    // the test must not leave behind, passing or not
    let _ = signal_pid(Pid::from(pid), Scope::Group, Signal::Kill);
    assert!(
        exited.is_ok(),
        "the probe backend {pid} outlived the process that started it"
    );
}

#[test]
fn a_case_without_a_log_or_a_backend_reports_why_in_the_status_the_wire_has_always_had() {
    let temp = TempDir::new("probe-spawn");

    let no_log = start_probe_child(
        &command_for(Path::new("/bin/true")),
        &temp.join("missing/case.log"),
    )
    .err()
    .expect("the log directory does not exist");
    assert!(matches!(no_log, ProbeStartError::Log { .. }), "{no_log}");
    assert_eq!(no_log.case_status(), CaseStatus::LoadFailed);
    assert_eq!(no_log.case_status().to_string(), "load_failed");

    let log = temp.join("case.log");
    let no_backend = start_probe_child(&command_for(&temp.join("no-such-backend")), &log)
        .err()
        .expect("the backend does not exist");
    assert!(
        matches!(no_backend, ProbeStartError::Spawn { .. }),
        "{no_backend}"
    );
    assert_eq!(no_backend.case_status(), CaseStatus::SpawnFailed);
    assert_eq!(no_backend.case_status().to_string(), "spawn_failed");
    assert!(fs::read_to_string(&log).unwrap().contains("spawn_error="));
}

#[test]
fn the_probe_backend_gets_the_secret_not_the_marker_and_the_log_shows_the_marker() {
    let temp = TempDir::new("probe-spawn");
    let _keyring = FakeSecretTool::install(&temp, &[("hf-token", "fake-secret-value")]);
    let program = temp.join("fake-backend");
    write_fake_server(
        &program,
        "#!/usr/bin/env bash\nif [ \"$HF_TOKEN\" = 'fake-secret-value' ]; then echo resolved; else echo unresolved; fi\n",
    );
    let mut command = command_for(&program);
    command.env = vec![("HF_TOKEN".into(), "@credential:hf-token".into())];
    let log = temp.join("case.log");

    let mut child = start_probe_child(&command, &log).unwrap();

    wait_until("the backend to say what it got", PATIENCE, || {
        fs::read_to_string(&log).is_ok_and(|text| text.contains("resolved"))
    });
    let text = fs::read_to_string(&log).unwrap();
    assert!(!text.contains("unresolved"), "{text}");
    assert!(text.contains("@credential:hf-token"), "{text}");
    assert!(
        !text.contains("fake-secret-value"),
        "the case log holds the secret"
    );
    child.terminate();
}

#[test]
fn a_probe_case_whose_credential_cannot_be_read_is_not_started_and_says_why() {
    let temp = TempDir::new("probe-spawn");
    let _keyring = FakeSecretTool::install(&temp, &[]);
    let started = temp.join("started");
    let program = temp.join("fake-backend");
    write_fake_server(
        &program,
        &format!(
            "#!/usr/bin/env bash\necho started > '{}'\n",
            started.display()
        ),
    );
    let mut command = command_for(&program);
    command.env = vec![("HF_TOKEN".into(), "@credential:hf-token".into())];
    let log = temp.join("case.log");

    let error = start_probe_child(&command, &log)
        .err()
        .expect("the credential is not stored");

    assert!(matches!(error, ProbeStartError::Credential(_)), "{error}");
    assert_eq!(error.case_status(), CaseStatus::SpawnFailed);
    let text = fs::read_to_string(&log).unwrap();
    assert!(text.contains("spawn_error="), "{text}");
    assert!(text.contains("`hf-token`"), "{text}");
    assert!(
        !started.exists(),
        "the backend was started without its secret"
    );
}
