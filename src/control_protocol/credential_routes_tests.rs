//! The routes that replace the running model read the credentials of the replacement before they
//! lock the Supervisor and before the old model stops: a credential that cannot be read refuses
//! the request and the old model keeps serving. The requests go through the lifecycle worker, a
//! thread of its own, so the keyring is a `StandInSource` the supervisor holds: the thread-local
//! fake `secret-tool` of the other credential tests does not reach it.
use super::{ConnectionContext, dispatch};
use crate::context_probe::ContextProbeManager;
use crate::control_plane::ControlPlane;
use crate::gpu::GpuCollector;
use crate::launch::LaunchRequest;
use crate::supervisor::Supervisor;
use crate::sync::LockExt;
use crate::telemetry::{EventKind, RequestHistory};
use crate::testkit::backend::config_with_fake_server;
use crate::testkit::credentials::StandInSource;
use crate::testkit::{PATIENCE, TempDir, wait_until};
use crate::units::{Pid, Port};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, Weak};

const SECRET: &str = "fake-secret-value";
/// Takes no credential.
const SERVING: &str = "dense-test";
/// The model whose `HF_TOKEN` is `@credential:hf-token` unless a test says otherwise.
const CREDENTIALED: &str = "moe-test";
/// The catalog's fallback; it takes runtime modes.
const FALLBACK: &str = "vision-test";

struct Daemon {
    _temp: TempDir,
    launches: PathBuf,
    supervisor: Arc<Mutex<Supervisor>>,
    context: ConnectionContext,
    source: Arc<StandInSource>,
}

impl Daemon {
    /// A daemon around fake backends that log each launch (`fake <resolved|none> <arguments>`).
    /// `credentialed` models have `HF_TOKEN=@credential:hf-token`, `stored` is what the keyring
    /// holds, and `serving` is started. `watch` runs at every credential read, given the
    /// supervisor to look at.
    fn new(
        credentialed: &[&str],
        stored: &[(&str, &str)],
        serving: &str,
        watch: impl Fn(&Weak<Mutex<Supervisor>>) + Send + Sync + 'static,
    ) -> Self {
        let temp = TempDir::new("credential-routes");
        let launches = temp.join("launches.log");
        let script = format!(
            "#!/usr/bin/env bash\nif [ \"$HF_TOKEN\" = '{SECRET}' ]; then seen=resolved; else seen=none; fi\necho fake \"$seen\" \"$@\" >> '{log}'\necho 'main: starting the main loop...' >&2\necho 'srv  update_slots: all slots are idle' >&2\nsleep 60\n",
            log = launches.display()
        );
        let mut config = config_with_fake_server(&temp, &script);
        for model in config
            .models
            .iter_mut()
            .filter(|model| credentialed.contains(&model.key.as_str()))
        {
            model.env = vec![("HF_TOKEN".into(), "@credential:hf-token".into())];
        }
        let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
        let weak = Arc::downgrade(&supervisor);
        let source = StandInSource::storing_and_watching(stored, move |_| watch(&weak));
        supervisor.lock_recover().use_keyring(source.keyring());
        let gpu = Arc::new(GpuCollector::new());
        let context_probe = Arc::new(ContextProbeManager::new(PathBuf::from(
            "unused-probe-output",
        )));
        let control = ControlPlane::start(
            Arc::clone(&supervisor),
            Arc::clone(&gpu),
            Arc::clone(&context_probe),
            None,
            Arc::new(AtomicBool::new(false)),
        );
        let context = ConnectionContext {
            control,
            supervisor: Arc::clone(&supervisor),
            request_history: Arc::new(Mutex::new(RequestHistory::new(8))),
            gpu,
            context_probe,
            config_path: None,
            last_model_file: None,
            shutdown_requested: None,
            terminal_output: false,
        };
        let daemon = Self {
            _temp: temp,
            launches,
            supervisor,
            context,
            source,
        };
        daemon.start(serving);
        daemon
    }

    fn start(&self, model: &str) {
        self.supervisor
            .lock_recover()
            .start_outcome(
                LaunchRequest {
                    model: model.to_owned(),
                    preset: "balanced".to_owned(),
                    port: Some(Port::from(0)),
                    extra_args: Vec::new(),
                },
                EventKind::Started,
            )
            .unwrap();
        self.wait_for_launches(1);
    }

    fn launch_lines(&self) -> Vec<String> {
        launch_lines(&self.launches)
    }

    fn wait_for_launches(&self, count: usize) {
        wait_until(&format!("{count} launches"), PATIENCE, || {
            self.launch_lines().len() >= count
        });
    }

    fn pid(&self) -> Pid {
        self.supervisor
            .lock_recover()
            .current_pids()
            .0
            .expect("a model serves")
    }

    fn post(&self, path: &str, body: &str) -> (u16, String) {
        dispatch(&self.context, "POST", path, body)
    }

    /// The route is refused with the credential's error, and the model that served before still
    /// serves, in the same process, with nothing started after it.
    fn assert_refused(&self, (status, body): &(u16, String), serving: Pid) {
        assert_eq!(*status, 502, "{body}");
        assert!(body.contains("`hf-token`"), "{body}");
        assert!(!body.contains(SECRET), "{body}");
        assert_eq!(
            self.supervisor.lock_recover().current_pids().0,
            Some(serving)
        );
        assert!(
            crate::platform::process::group_alive(serving),
            "the model that served was stopped"
        );
        assert_eq!(self.launch_lines().len(), 1, "{:?}", self.launch_lines());
        let events = self.supervisor.lock_recover().events_json();
        assert!(!events.contains("model_stopped"), "{events}");
        assert!(!events.contains("fallback"), "{events}");
    }
}

fn launch_lines(log: &Path) -> Vec<String> {
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

#[test]
fn pre_resolution_runs_before_the_supervisor_lock() {
    let lock_was_free = Arc::new(Mutex::new(Vec::new()));
    let daemon = Daemon::new(&[CREDENTIALED], &[("hf-token", SECRET)], SERVING, {
        let lock_was_free = Arc::clone(&lock_was_free);
        move |supervisor| {
            // The keyring is read on the lifecycle worker, which takes no lock for it. Threads
            // that serve the model take the same lock for their short reads — the readiness
            // watcher, the GPU collector, a status cache refill — so one instant `try_lock`
            // probe lands inside one of them on a loaded gate and says the route held a lock it
            // never took (`[false]` against `[true]`). What the rule claims is that the lock is
            // obtainable during the read, so the proof is a wait for that moment.
            let free = supervisor.upgrade().is_some_and(|supervisor| {
                wait_until(
                    "the Supervisor lock to be free while the keyring is read",
                    PATIENCE,
                    || supervisor.try_lock_recover().is_some(),
                );
                true
            });
            lock_was_free.lock_recover().push(free);
        }
    });

    let (status, body) = daemon.post("/switch", &format!(r#"{{"model":"{CREDENTIALED}"}}"#));

    assert_eq!(status, 200, "{body}");
    assert_eq!(daemon.source.asked_for(), ["hf-token"], "read once");
    assert_eq!(
        *lock_was_free.lock_recover(),
        [true],
        "the Supervisor was free while the keyring was read, with the old model serving"
    );
    daemon.wait_for_launches(2);
    assert_eq!(
        daemon.launch_lines()[1].split_whitespace().nth(1),
        Some("resolved")
    );
}

#[test]
fn a_switch_to_a_model_without_credentials_reads_the_keyring_zero_times() {
    let daemon = Daemon::new(&[CREDENTIALED], &[("hf-token", SECRET)], SERVING, |_| {});

    let (status, body) = daemon.post("/switch", &format!(r#"{{"model":"{FALLBACK}"}}"#));

    assert_eq!(status, 200, "{body}");
    assert!(daemon.source.asked_for().is_empty());
}

#[test]
fn switch_refuses_a_missing_credential_and_the_old_model_keeps_serving() {
    let daemon = Daemon::new(&[CREDENTIALED], &[], SERVING, |_| {});
    let serving = daemon.pid();

    let reply = daemon.post("/switch", &format!(r#"{{"model":"{CREDENTIALED}"}}"#));

    daemon.assert_refused(&reply, serving);
    assert_eq!(daemon.source.asked_for(), ["hf-token"]);
}

#[test]
fn fallback_refuses_a_missing_credential_and_the_old_model_keeps_serving() {
    let daemon = Daemon::new(&[FALLBACK], &[], SERVING, |_| {});
    let serving = daemon.pid();

    let reply = daemon.post("/fallback", "");

    daemon.assert_refused(&reply, serving);
    assert_eq!(daemon.source.asked_for(), ["hf-token"]);
}

#[test]
fn restart_refuses_a_missing_credential_and_the_old_model_keeps_serving() {
    let daemon = Daemon::new(
        &[CREDENTIALED],
        &[("hf-token", SECRET)],
        CREDENTIALED,
        |_| {},
    );
    let serving = daemon.pid();
    daemon.source.forget("hf-token");

    let reply = daemon.post("/restart", "");

    daemon.assert_refused(&reply, serving);
    assert_eq!(daemon.source.asked_for(), ["hf-token", "hf-token"]);
}

#[test]
fn mode_refuses_a_missing_credential_and_the_old_model_keeps_serving() {
    let daemon = Daemon::new(&[FALLBACK], &[("hf-token", SECRET)], FALLBACK, |_| {});
    let serving = daemon.pid();
    daemon.source.forget("hf-token");

    let reply = daemon.post("/mode", r#"{"mode":"coding"}"#);

    daemon.assert_refused(&reply, serving);
    assert_eq!(daemon.source.asked_for(), ["hf-token", "hf-token"]);
}

#[test]
fn restart_and_mode_read_once_and_start_the_model_with_its_secret() {
    let daemon = Daemon::new(&[FALLBACK], &[("hf-token", SECRET)], FALLBACK, |_| {});

    let (status, body) = daemon.post("/restart", "");
    assert_eq!(status, 200, "{body}");
    daemon.wait_for_launches(2);
    let (status, body) = daemon.post("/mode", r#"{"mode":"coding"}"#);
    assert_eq!(status, 200, "{body}");
    daemon.wait_for_launches(3);

    assert_eq!(
        daemon.source.asked_for(),
        ["hf-token", "hf-token", "hf-token"],
        "the first start, the restart and the mode change read once each"
    );
    assert!(
        daemon
            .launch_lines()
            .iter()
            .all(|line| line.split_whitespace().nth(1) == Some("resolved")),
        "{:?}",
        daemon.launch_lines()
    );
}

#[test]
fn editor_restart_only_relaunches_the_model_whose_settings_were_saved() {
    let daemon = Daemon::new(&[], &[], SERVING, |_| {});
    let original = daemon.pid();
    let route = "/restart-if-current";
    let saved = format!(r#"{{"model":"{CREDENTIALED}","override":true}}"#);
    let skipped = serde_json::json!({"ok": true, "restarted": false});
    let (status, body) = daemon.post(route, &saved);
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&body).unwrap(),
        skipped
    );
    assert_eq!(daemon.pid(), original);
    assert_eq!(daemon.launch_lines().len(), 1);
    let (status, body) = daemon.post(route, &format!(r#"{{"model":"{SERVING}"}}"#));
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&body).unwrap()["active_model"],
        SERVING
    );
    daemon.wait_for_launches(2);
    assert_ne!(original, daemon.pid());
    assert_eq!(daemon.post("/unload", "").0, 200);
    let (status, body) = daemon.post(route, &saved);
    assert_eq!(status, 200);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&body).unwrap(),
        skipped
    );
    assert!(daemon.supervisor.lock_recover().current_pids().0.is_none());
}

#[test]
fn editor_restart_keeps_a_replacement_that_started_during_the_credential_read() {
    use std::sync::atomic::Ordering;
    let armed = Arc::new(AtomicBool::new(false));
    let swap = Arc::clone(&armed);
    let daemon = Daemon::new(
        &[CREDENTIALED],
        &[("hf-token", SECRET)],
        CREDENTIALED,
        move |weak| {
            if swap.swap(false, Ordering::AcqRel) {
                weak.upgrade()
                    .unwrap()
                    .lock_recover()
                    .switch_selected_model_outcome(
                        LaunchRequest {
                            model: SERVING.into(),
                            preset: "balanced".into(),
                            port: Some(Port::from(0)),
                            extra_args: vec![],
                        },
                        EventKind::Switched,
                    )
                    .unwrap();
            }
        },
    );
    armed.store(true, Ordering::Release);
    let (status, body) = daemon.post(
        "/restart-if-current",
        &format!(r#"{{"model":"{CREDENTIALED}"}}"#),
    );
    assert_eq!(status, 200);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&body).unwrap(),
        serde_json::json!({"ok":true,"restarted":false})
    );
    daemon.wait_for_launches(2);
    assert_eq!(
        daemon
            .supervisor
            .lock_recover()
            .current_model_key()
            .as_deref(),
        Some(SERVING)
    );
    assert_eq!(daemon.launch_lines().len(), 2);
}

/// A context probe holds the primary lifecycle: the locked section of every route that replaces
/// the model answers 409 for it.
fn reserve(daemon: &Daemon) -> crate::supervisor::ContextProbeLease {
    daemon
        .supervisor
        .lock_recover()
        .acquire_context_probe_lease()
        .unwrap()
}

/// With the lifecycle reserved, `route` answers 409 as it always did, and the keyring is not read
/// for a request that is refused anyway: `asked` is what it had been asked before the route.
fn assert_reserved(daemon: &Daemon, route: &str, body: &str, asked: usize) {
    let lease = reserve(daemon);

    let (status, reply) = daemon.post(route, body);

    assert_eq!(status, 409, "{reply}");
    assert!(
        reply.contains(crate::supervisor::PRIMARY_LIFECYCLE_RESERVED_ERROR),
        "{reply}"
    );
    assert_eq!(
        daemon.source.asked_for().len(),
        asked,
        "the keyring was read for a request the lifecycle refuses: {:?}",
        daemon.source.asked_for()
    );
    daemon
        .supervisor
        .lock_recover()
        .lease
        .release_context_probe_lease(&lease)
        .unwrap();
}

#[test]
fn a_reserved_lifecycle_answers_a_switch_with_409_and_reads_no_credential() {
    let daemon = Daemon::new(&[CREDENTIALED], &[], SERVING, |_| {});

    assert_reserved(
        &daemon,
        "/switch",
        &format!(r#"{{"model":"{CREDENTIALED}"}}"#),
        0,
    );
}

#[test]
fn a_reserved_lifecycle_answers_a_fallback_with_409_and_reads_no_credential() {
    let daemon = Daemon::new(&[FALLBACK], &[], SERVING, |_| {});

    assert_reserved(&daemon, "/fallback", "", 0);
}

#[test]
fn a_reserved_lifecycle_answers_a_restart_with_409_and_reads_no_credential() {
    let daemon = Daemon::new(
        &[CREDENTIALED],
        &[("hf-token", SECRET)],
        CREDENTIALED,
        |_| {},
    );
    daemon.source.forget("hf-token");

    // The first start asked once; the restart asks no more.
    assert_reserved(&daemon, "/restart", "", 1);
}

#[test]
fn a_reserved_lifecycle_answers_a_mode_change_with_409_and_reads_no_credential() {
    let daemon = Daemon::new(&[FALLBACK], &[("hf-token", SECRET)], FALLBACK, |_| {});
    daemon.source.forget("hf-token");

    assert_reserved(&daemon, "/mode", r#"{"mode":"coding"}"#, 1);
}

#[test]
fn a_reservation_that_begins_while_the_keyring_is_read_still_answers_409() {
    let leases = Arc::new(Mutex::new(Vec::new()));
    let daemon = Daemon::new(&[CREDENTIALED], &[], SERVING, {
        let leases = Arc::clone(&leases);
        move |supervisor| {
            // A context probe starts just as the route reads the keyring.
            if let Some(supervisor) = supervisor.upgrade()
                && let Ok(lease) = supervisor.lock_recover().acquire_context_probe_lease()
            {
                leases.lock_recover().push(lease);
            }
        }
    });

    let (status, reply) = daemon.post("/switch", &format!(r#"{{"model":"{CREDENTIALED}"}}"#));

    assert_eq!(daemon.source.asked_for(), ["hf-token"], "it was read once");
    assert_eq!(
        status, 409,
        "the reservation wins over the credential: {reply}"
    );
    for lease in leases.lock_recover().drain(..) {
        daemon
            .supervisor
            .lock_recover()
            .lease
            .release_context_probe_lease(&lease)
            .unwrap();
    }
}
