//! A model whose worker leaves the model's process group, the way Strata's workers do: the card's
//! memory is the worker's, and the model's stop has to reach it. The fake server starts a worker
//! of its own group and writes its pid; the fake card names that worker as the holder.

use super::*;
use crate::sync::LockExt;
use crate::testkit::{is_running, wait_for};
use std::sync::Mutex;

/// What the fake card says the processes hold: the worker's pid and the MiB it holds.
static CARD: Mutex<Vec<(Pid, Mib)>> = Mutex::new(Vec::new());

/// The fake card's answer for the model `pid`: 300 MiB free, and what its family holds on it.
fn held_by_the_family(pid: Pid) -> Option<(Mib, Mib)> {
    Some((
        Mib::from(300),
        crate::gpu::held_by_family(&CARD.lock_recover(), pid),
    ))
}

/// How the worker of a fake server behaves: what runs before it is forked, so that it inherits
/// what that sets (`trap '' TERM;` for one that ignores SIGTERM), and the worker itself, a command
/// for a subshell of its own process group (`exec sleep 60` by default).
struct Worker<'a> {
    before: &'a str,
    command: &'a str,
}

impl Worker<'static> {
    const SLEEPS: Self = Self {
        before: "",
        command: "exec sleep 60",
    };
    const IGNORES_SIGTERM: Self = Self {
        before: "trap '' TERM;",
        command: "exec sleep 60",
    };
}

/// A server that starts a worker in a process group of its own and says which process it is.
fn server_with_a_worker(log: &Path, pid_file: &Path, worker: &Worker) -> String {
    format!(
        "#!/usr/bin/env bash\necho fake >> {log}\necho 'main: starting the main loop...' >&2\n\
         set -m\n{before}\n({command}) &\ntrap - TERM\necho $! > {pid_file}.tmp\n\
         mv {pid_file}.tmp {pid_file}\nset +m\nsleep 60\n",
        log = log.display(),
        before = worker.before,
        command = worker.command,
        pid_file = pid_file.display(),
    )
}

#[test]
fn a_lease_frees_what_the_worker_held_and_ends_the_worker() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("fake.log");
    let worker_file = temp.join("worker.pid");
    let config = config_with_fake_server(
        &temp,
        &server_with_a_worker(&log, &worker_file, &Worker::SLEEPS),
    );
    let mut supervisor = Supervisor::new(config, None);
    supervisor.fake().on_release_sample(held_by_the_family);
    supervisor.fake().on_free_mib(|| Ok(Mib::from(40_000)));
    supervisor.start_fallback().unwrap();
    wait_for_launches(&log, 1);
    let worker = wait_for("the worker to be started", PATIENCE, || {
        fs::read_to_string(&worker_file)
            .ok()
            .and_then(|text| text.trim().parse::<u32>().ok())
    });
    let model = supervisor
        .current_pids()
        .0
        .expect("the model has a process");
    assert_ne!(
        crate::platform::process::family(Pid::from(worker)),
        Some(model),
        "the worker leads a process group of its own"
    );
    CARD.lock_recover()
        .push((Pid::from(worker), Mib::from(28_000)));

    let grant = supervisor
        .acquire_gpu_lease("render", Pid::from(std::process::id()), None)
        .unwrap();

    assert_eq!(
        grant.freed_mib,
        Mib::from(28_000),
        "the worker's memory is the model's, and the lease frees it"
    );
    assert!(
        !is_running(worker),
        "the model is stopped and its worker with it"
    );
    CARD.lock_recover().retain(|(pid, _)| pid.get() != worker);
}

/// The native shutdown of Strata and PolyStrata, as the stop meets it: the backend is asked over
/// HTTP to unload, and its leader exits on it before any teardown begins, so the terminate that
/// follows finds the leader gone and sends no signal. The workers it started in groups of their
/// own are nobody's from then on, which is why the stop notes them before it asks.
#[cfg(target_os = "linux")]
mod native_shutdown {
    use super::*;
    use crate::platform::process::{Scope, Signal, signal_pid};
    use crate::supervisor::stop::WORKER_GRACE;
    use std::io::BufReader;

    /// The leader exits, and is gone (a zombie is gone) when this returns.
    fn end_the_leader(leader: Pid) {
        signal_pid(leader, Scope::Process, Signal::Kill).unwrap();
        wait_until("the leader to end", PATIENCE, || {
            !process_is_alive(leader.get())
        });
    }

    /// The backend's side: answers what the stop asks of a Strata (its request log) with nothing,
    /// and takes the unload by ending its leader, answering once the leader is gone.
    fn serve_unload_that_ends_the_leader(listener: &TcpListener, leader: Pid) {
        loop {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let (request, _) =
                read_request_line_and_body(&mut BufReader::new(socket.try_clone().unwrap()));
            let unload = request.starts_with("POST /unload ");
            if unload {
                end_the_leader(leader);
            }
            let reply = if unload {
                r#"{"status":"unloaded"}"#
            } else {
                "{}"
            };
            write!(
                socket,
                "HTTP/1.1 200 Test\r\nContent-Length: {}\r\n\r\n{reply}",
                reply.len()
            )
            .unwrap();
            if unload {
                return;
            }
        }
    }

    /// A stop of a model with a worker of its own group, over a native shutdown that ends the
    /// leader. Returns what the test looks at: the worker, and how long the stop took.
    fn stop_over_a_native_shutdown(worker: &super::Worker) -> (u32, Duration, serde_json::Value) {
        let temp = TempDir::new("supervisor");
        let log = temp.join("fake.log");
        let worker_file = temp.join("worker.pid");
        let mut config =
            config_with_fake_server(&temp, &server_with_a_worker(&log, &worker_file, worker));
        config.settings.default_port = Port::from(unused_loopback_port());
        let port = config.settings.default_port;
        let mut supervisor = Supervisor::with_terminal_output(config, None, false);
        supervisor.start_fallback().unwrap();
        wait_for_launches(&log, 1);
        let worker = wait_for("the worker to be started", PATIENCE, || {
            fs::read_to_string(&worker_file)
                .ok()
                .and_then(|text| text.trim().parse::<u32>().ok())
        });
        let leader = supervisor
            .current_pids()
            .0
            .expect("the model has a process");
        // The fixture owns a real process group; the learned-profile option is what makes the
        // stop ask the backend to unload, as for Strata.
        supervisor.primary.backend = Some(BackendKind::Strata);
        let mut launch = supervisor.primary.launch.clone().unwrap();
        launch.backend = BackendKind::Strata;
        launch.args.extend([
            "--expert-profile-save".into(),
            temp.join("parent.experts").display().to_string(),
        ]);
        supervisor.set_current_launch_for_test(launch);
        let listener = TcpListener::bind(("127.0.0.1", port.get())).unwrap();
        let server =
            std::thread::spawn(move || serve_unload_that_ends_the_leader(&listener, leader));
        assert!(is_running(worker), "the worker runs before the stop");

        let started = Instant::now();
        supervisor.stop_child().unwrap();
        let took = started.elapsed();

        server.join().unwrap();
        assert!(!process_is_alive(leader.get()));
        let events: serde_json::Value = serde_json::from_str(&supervisor.events_json()).unwrap();
        let shutdown = events["events"]
            .as_array()
            .unwrap()
            .iter()
            .find(|event| event["kind"] == "backend_shutdown")
            .cloned()
            .expect("the stop asked the backend to shut down");
        (worker, took, shutdown)
    }

    /// Ends the worker of a test that failed before the stop did.
    struct Survivor(u32);

    impl Drop for Survivor {
        fn drop(&mut self) {
            // best effort: the worker is gone when the stop did its work
            let _ = signal_pid(Pid::from(self.0), Scope::Process, Signal::Kill);
        }
    }

    #[test]
    fn the_worker_of_a_model_whose_leader_exits_on_the_native_shutdown_is_gone_when_the_stop_returns()
     {
        let (worker, _, shutdown) = stop_over_a_native_shutdown(&super::Worker::SLEEPS);
        let worker = Survivor(worker);

        assert_eq!(
            shutdown["severity"], "info",
            "the native shutdown was taken"
        );
        assert!(
            !is_running(worker.0),
            "a worker outlived the stop of its model: it must be noted before the native shutdown \
             ends the leader, and ended after the terminate"
        );
    }

    #[test]
    fn a_worker_that_ignores_sigterm_gets_its_grace_and_then_the_kill_after_a_native_shutdown() {
        let (worker, took, _) = stop_over_a_native_shutdown(&super::Worker::IGNORES_SIGTERM);
        let worker = Survivor(worker);

        assert!(
            !is_running(worker.0),
            "a worker outlived the stop of its model"
        );
        assert!(
            took >= WORKER_GRACE,
            "the worker was given its grace ({took:?} against {WORKER_GRACE:?})"
        );
    }

    #[test]
    fn a_worker_is_told_to_stop_before_it_is_killed_after_a_native_shutdown() {
        let temp = TempDir::new("supervisor-told");
        let told = temp.join("told");
        let follows = super::Worker {
            before: "",
            command: &format!(
                "trap 'echo term > {}; kill $!; exit 0' TERM; sleep 60 & wait",
                told.display()
            ),
        };

        let (worker, _, _) = stop_over_a_native_shutdown(&follows);
        let worker = Survivor(worker);

        assert!(
            !is_running(worker.0),
            "a worker outlived the stop of its model"
        );
        assert!(
            told.exists(),
            "the worker was killed without having been asked to stop"
        );
    }
}
