//! `[settings].load_last_model`: an idle daemon loads the remembered model and nothing else.
use crate::app::client::MUTATION_TIMEOUT;
use crate::cli::session::{join_daemon, request_daemon_shutdown, wait_for_daemon_ready};
use crate::config::{Config, PreStartHook};
use crate::daemon::error::DaemonError;
use crate::daemon::options::DaemonOptions;
use crate::daemon::run_daemon;
use crate::daemon::tests::daemon_test_config;
use crate::pre_start_hook::test_server::Server;
use crate::protocol::client::{ControlClient, READ_TIMEOUT};
use crate::protocol::status::{HibernationState, ProcessState, StatusDto};
use crate::testkit::backend::{config_with_fake_server, ready_script};
use crate::testkit::{PATIENCE, TempDir, wait_until};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

fn config_loading_last(load_last_model: bool, temp: &TempDir) -> Config {
    let mut config = daemon_test_config(config_with_fake_server(
        temp,
        &ready_script(&temp.join("fake.log")),
    ));
    config.settings.load_last_model = load_last_model;
    config
}

/// An idle daemon on a thread of the test, over the files of its `TempDir`, and the way to stop it.
struct Idle {
    socket: PathBuf,
    shutdown: Arc<AtomicBool>,
    thread: JoinHandle<Result<(), DaemonError>>,
}

impl Idle {
    /// Starts an idle daemon on `config` with the last-model file `temp/last-model`.
    fn start(config: Config, temp: &TempDir) -> Self {
        let socket = temp.join("control.sock");
        let last_model_file = temp.join("last-model");
        let shutdown = Arc::new(AtomicBool::new(false));
        let daemon_shutdown = Arc::clone(&shutdown);
        let thread = std::thread::spawn({
            let socket = socket.clone();
            move || {
                run_daemon(
                    config,
                    DaemonOptions {
                        socket,
                        config_path: None,
                        last_model_file: Some(last_model_file),
                        log_dir: None,
                        terminal_output: false,
                        idle: true,
                        release_stderr: false,
                    },
                    &daemon_shutdown,
                )
            }
        });
        Self {
            socket,
            shutdown,
            thread,
        }
    }

    fn status(&self) -> String {
        ControlClient::new(&self.socket)
            .get_text("/status", READ_TIMEOUT)
            .unwrap()
    }

    fn post(&self, path: &str) {
        ControlClient::new(&self.socket)
            .post_empty_text(path, MUTATION_TIMEOUT)
            .unwrap();
    }

    fn stop(self) {
        request_daemon_shutdown(&self.socket).unwrap();
        self.shutdown.store(true, Ordering::SeqCst);
        join_daemon(self.thread).unwrap();
    }
}

/// An idle daemon on `config`, remembering `last` in its last-model file; the answer of its status
/// once it listens, and the daemon stopped again.
fn idle_status(config: Config, temp: &TempDir, last: Option<&str>, expected: bool) -> String {
    if let Some(model) = last {
        fs::write(temp.join("last-model"), format!("{model}\n")).unwrap();
    }
    let daemon = Idle::start(config, temp);
    wait_for_daemon_ready(&daemon.socket, PATIENCE).unwrap();
    let launched = launched_within(&temp.join("fake.log"), expected);
    let status = daemon.status();
    daemon.stop();
    format!("launched={launched}\n{status}")
}

/// How many times the fake server was launched.
fn launches(log: &Path) -> usize {
    fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter(|line| line.starts_with("fake "))
        .count()
}

/// Whether the fake server was launched: a launch that is expected is waited for with
/// `PATIENCE`, and the absence of one is observed over a short window (a negative assertion has no
/// event to wait for).
fn launched_within(log: &Path, expected: bool) -> bool {
    if expected {
        wait_until("the remembered model to launch", PATIENCE, || {
            fs::read_to_string(log).is_ok_and(|text| text.contains("fake"))
        });
        return true;
    }
    // negative assertion: bounded observation window
    std::thread::sleep(Duration::from_millis(300));
    fs::read_to_string(log).is_ok_and(|text| text.contains("fake"))
}

#[test]
fn an_idle_daemon_with_the_setting_on_loads_the_remembered_model_at_once() {
    let temp = TempDir::new("daemon");
    let config = config_loading_last(true, &temp);

    let answer = idle_status(config, &temp, Some("dense-test"), true);

    assert!(answer.starts_with("launched=true"), "{answer}");
    assert!(answer.contains("dense-test"), "{answer}");
}

#[test]
fn an_idle_daemon_with_the_setting_off_or_nothing_remembered_loads_nothing() {
    for (on, last) in [
        (false, Some("dense-test")),
        (true, None),
        (true, Some("not-in-the-catalog")),
    ] {
        let temp = TempDir::new("daemon");
        let config = config_loading_last(on, &temp);

        let answer = idle_status(config, &temp, last, false);

        assert!(
            answer.starts_with("launched=false"),
            "{on} {last:?}: {answer}"
        );
        assert!(
            answer.contains("\"state\":\"stopped\""),
            "{on} {last:?}: {answer}"
        );
    }
}

/// The remembered model is loaded by a job of its own, after the daemon answers: the shell waits
/// ten seconds for a first answer and stops a daemon that gives none, and a load behind a locked
/// keyring or a slow pre-start hook takes longer than that.
#[test]
fn a_slow_resume_does_not_keep_the_daemon_from_answering() {
    let temp = TempDir::new("daemon");
    let release = Arc::new(AtomicBool::new(false));
    let tenant = {
        let release = Arc::clone(&release);
        // a tenant that frees the card when the test says so (bounded, so a failure ends)
        Server::start(move |_| {
            wait_until("the test to release the tenant", PATIENCE, || {
                release.load(Ordering::SeqCst)
            });
            200
        })
    };
    let mut config = config_loading_last(true, &temp);
    config.settings.pre_start_hooks = vec![
        PreStartHook::new(
            "tenant".to_owned(),
            tenant.url("/release"),
            Some(15_000),
            Vec::new(),
        )
        .unwrap(),
    ];
    fs::write(temp.join("last-model"), "dense-test\n").unwrap();
    let daemon = Idle::start(config, &temp);
    wait_until("the resume to call the tenant", PATIENCE, || {
        !tenant.requests().is_empty()
    });

    // The tenant holds the resume, and the hook would give up only after its timeout: a daemon that
    // answers while nothing has been launched did not wait for the resume. One that waits answers
    // only after the hook's timeout, with the model launched by then.
    let answered = wait_for_daemon_ready(&daemon.socket, PATIENCE);
    let launched = launches(&temp.join("fake.log"));
    let status = answered.is_ok().then(|| daemon.status());
    release.store(true, Ordering::SeqCst);

    answered.expect("the daemon answers");
    assert_eq!(launched, 0, "the daemon answered only after the resume");
    let status = status.expect("a status was read");
    assert!(status.contains("\"state\":\"stopped\""), "{status}");
    wait_until("the remembered model to load", PATIENCE, || {
        daemon.status().contains("\"model\":\"dense-test\"")
    });
    assert_eq!(launches(&temp.join("fake.log")), 1);
    daemon.stop();
}

/// `/unload` keeps the last-model file and leaves the idle daemon waiting for a request even with
/// eager resume enabled.
#[test]
fn a_model_the_owner_unloaded_parks_across_a_restart_of_the_daemon() {
    let temp = TempDir::new("daemon");
    let log = temp.join("fake.log");
    fs::write(temp.join("last-model"), "dense-test\n").unwrap();
    let first = Idle::start(config_loading_last(true, &temp), &temp);
    wait_until("the remembered model to launch", PATIENCE, || {
        launches(&log) == 1
    });
    first.post("/unload");
    first.stop();
    assert_eq!(
        fs::read_to_string(temp.join("last-model")).unwrap(),
        "dense-test\n",
        "the unload keeps the remembered model for `ib start`"
    );

    let second = Idle::start(config_loading_last(true, &temp), &temp);
    wait_for_daemon_ready(&second.socket, PATIENCE).unwrap();
    // negative assertion: bounded observation window
    std::thread::sleep(Duration::from_millis(500));
    let status = second.status();
    second.stop();

    assert_eq!(launches(&log), 1, "nothing was launched again");
    let status: StatusDto = serde_json::from_str(&status).unwrap();
    assert_eq!(status.state, ProcessState::Stopped);
    assert_eq!(status.hibernation.state, HibernationState::Sleeping);
}

#[test]
fn a_conditional_unload_mark_keeps_the_endpoint_stopped_after_restart() {
    let temp = TempDir::new("daemon");
    crate::last_model::mark_unloaded(
        &temp.join("last-model"),
        crate::last_model::UnloadMark::Held,
    )
    .unwrap();
    let result = idle_status(
        config_loading_last(true, &temp),
        &temp,
        Some("dense-test"),
        false,
    );

    let (launched, status) = result.split_once('\n').unwrap();
    assert_eq!(launched, "launched=false");
    let status: StatusDto = serde_json::from_str(status).unwrap();
    assert_eq!(status.hibernation.state, HibernationState::Stopped);
    assert_eq!(
        status.hibernation.blocked_reason.as_deref(),
        Some("manually unloaded")
    );
}

/// A model that is loaded after an unload is the owner's last word: the next start resumes it.
#[test]
fn a_model_started_after_an_unload_is_resumed_again() {
    let temp = TempDir::new("daemon");
    let log = temp.join("fake.log");
    fs::write(temp.join("last-model"), "dense-test\n").unwrap();
    let first = Idle::start(config_loading_last(true, &temp), &temp);
    wait_until("the remembered model to launch", PATIENCE, || {
        launches(&log) == 1
    });
    first.post("/unload");
    first.post("/start");
    wait_until("the started model to launch", PATIENCE, || {
        launches(&log) == 2
    });
    first.stop();

    let second = Idle::start(config_loading_last(true, &temp), &temp);

    wait_until("the model to be resumed", PATIENCE, || launches(&log) == 3);
    second.stop();
}
