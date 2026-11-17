//! Daemon tests, one file per module under test. The helpers here are shared by them and by the
//! CLI session tests that drive a whole in-process daemon.
mod accept_wait_tests;
mod builds;
mod connection;
mod energy_stop;
mod events;
mod http;
mod last_words_tests;
mod limits_tests;
mod listener;
mod listener_user_dir;
mod lock;
mod options;
mod request_parse;
mod sampler;
mod stop_backends_tests;

use crate::config::Config;
use crate::context_probe::ContextProbeManager;
use crate::daemon::connection::{serve_connection, test_connection_context_using};
use crate::gpu::GpuCollector;
use crate::platform::ipc::UnixStream;
use crate::supervisor::Supervisor;
use crate::telemetry::RequestHistory;
use crate::testkit::backend::cache_dir_settings;
use crate::testkit::{PATIENCE, TempDir, wait_for_describing, wait_until};
use crate::units::Port;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// The config every daemon test runs on, with the gateway's public port drawn from the pool as a
/// claimed pair: the number goes into the launch's command line and into the backend child's
/// argv, and the gateway binds it, so it has to be settled before anything binds it.
///
/// The port asks for no token (`gateway_auth = "off"`). A guarded port reads its token from the
/// person's keyring at the start, and writes a new one there at a first start, on the thread that
/// runs the daemon; a test process is refused the keyring (`credentials::secret_tool`), and none of
/// the tests that run on this config is about the token. A test of the token installs a fake
/// keyring on the thread of the daemon (`daemon::gateway_token_tests`).
pub(crate) fn daemon_test_config(mut config: Config) -> Config {
    config.settings.default_port =
        Port::from(crate::test_ports::reserve_gateway_port_claimed(true));
    config.settings.gateway_auth = crate::config::GatewayAuth::Off;
    config
}

pub(crate) fn test_config_with_fake_server_text(temp: &TempDir, context: u64) -> String {
    format!(
        r#"[settings]
default_model = "moe-test"
default_preset = "balanced"
default_port = 0
llama_cpp_dir = "{}"
model_dir = "{}"
prompt_cache = false
{}
[presets.balanced]
args = []

[[models]]
key = "moe-test"
file = "moe.gguf"
alias = "inference-brain,moe-test"
purpose = "test"
context = {}
quant = "fake"
kv = "K=q8_0,V=turbo4"
backend = "raw llama.cpp"
hint = "test"
args = []
"#,
        temp.join("fake-llama").display(),
        temp.join("models").display(),
        cache_dir_settings(temp),
        context,
    )
}

pub(crate) fn wait_for_log_occurrences(path: &Path, needle: &str, count: usize) {
    wait_for_describing(
        &format!("{count} occurrences of {needle} in {}", path.display()),
        PATIENCE,
        || match fs::read_to_string(path) {
            Ok(log) if log.matches(needle).count() >= count => Ok(()),
            Ok(log) => Err(format!("the log held:\n{log}")),
            Err(error) => Err(format!("the log could not be read: {error}")),
        },
    );
}

pub(crate) fn process_is_alive(pid: u32) -> bool {
    crate::platform::process::alive(crate::units::Pid::from(pid))
}

pub(crate) fn wait_for_processes_to_exit(pids: &[u32]) {
    wait_until(&format!("processes {pids:?} to exit"), PATIENCE, || {
        pids.iter().all(|pid| !process_is_alive(*pid))
    });
}

/// Stops the backends a test started and checks that they are gone, as the last thing the test
/// does before its `TempDir` is removed.
///
/// A launch returns once the child is spawned, not once it has run. A fake server that has not
/// reached its first line yet appends to its log in the directory the test is dropping, and a
/// write that lands while `remove_dir_all` is walking the directory recreates `fake.log` after
/// the walk has passed it: the directory stays behind in `TMPDIR`, which the gate's temp-leak
/// guard reports. `Supervisor::shutdown` signals the child's group and waits for it, so after it
/// nothing the test started can write.
pub(crate) fn stop_backends(supervisor: &mut Supervisor) {
    let pids = supervisor.current_pids();
    let failures = supervisor.shutdown();
    assert!(
        failures.is_empty(),
        "the test's backends did not stop: {failures:?}"
    );
    for pid in [pids.0, pids.1].into_iter().flatten() {
        assert!(
            !crate::platform::process::alive(pid),
            "backend {pid:?} outlived its test"
        );
    }
}

/// The shared state a request posted to the control socket is served from: the supervisor, the
/// request history, the GPU collector and the context-probe manager.
pub(crate) struct ControlState {
    pub(crate) supervisor: Arc<Mutex<Supervisor>>,
    pub(crate) requests: Arc<Mutex<RequestHistory>>,
    pub(crate) gpu: Arc<GpuCollector>,
    pub(crate) context_probe: Arc<ContextProbeManager>,
}

pub(crate) fn post_to_context_probe(state: ControlState, path: &str, body: &str) -> String {
    post_to_context_probe_with_config_path(state, None, path, body)
}

pub(crate) fn post_to_context_probe_with_config_path(
    state: ControlState,
    config_path: Option<PathBuf>,
    path: &str,
    body: &str,
) -> String {
    let (mut client, server_end) = UnixStream::pair().unwrap();
    let request = format!(
        "POST {path} HTTP/1.1\r\nContent-Length: {}\r\n\r\n{}",
        body.len(),
        body
    );
    client.write_all(request.as_bytes()).unwrap();
    client.shutdown(std::net::Shutdown::Write).unwrap();

    let ControlState {
        supervisor,
        requests,
        gpu,
        context_probe,
    } = state;
    let mut context = test_connection_context_using(supervisor, requests, gpu, context_probe, None);
    context.config_path = config_path;
    serve_connection(server_end, &context).unwrap();
    let mut response = String::new();
    client.read_to_string(&mut response).unwrap();
    response
}

#[test]
fn stop_failures_become_the_daemons_exit_error() {
    use crate::supervisor::StopFailure;

    assert!(super::report_stop_failures(Vec::new(), true).is_ok());
    let error = super::report_stop_failures(
        vec![
            StopFailure::Model(crate::supervisor::SupervisorError::CacheRestoreUnfinished),
            StopFailure::Approval(crate::supervisor::SupervisorError::ShuttingDown),
        ],
        false,
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "stopping the model failed during shutdown: prompt cache restore did not finish before \
         stop deadline; stopping the approval sidecar failed during shutdown: daemon is \
         shutting down"
    );
}

#[test]
fn the_exit_result_keeps_both_the_serving_error_and_the_stop_failures() {
    use super::exit_result;
    use crate::daemon::error::{DaemonError, ServeFailure, StopFailures};
    use crate::supervisor::{StopFailure, SupervisorError};

    let serving = || ServeFailure::Accept(std::io::Error::other("broken"));
    let stopping = || StopFailures(vec![StopFailure::Model(SupervisorError::ShuttingDown)]);

    assert!(exit_result(None, Ok(())).is_ok());
    let only_serving = exit_result(Some(serving()), Ok(())).unwrap_err();
    assert!(
        matches!(only_serving, DaemonError::Serving(_)),
        "{only_serving:?}"
    );
    assert_eq!(only_serving.to_string(), "accept: broken");
    let only_stopping = exit_result(None, Err(stopping())).unwrap_err();
    assert!(
        matches!(only_stopping, DaemonError::Stopping(_)),
        "{only_stopping:?}"
    );
    assert_eq!(
        only_stopping.to_string(),
        "stopping the model failed during shutdown: daemon is shutting down"
    );
    let both = exit_result(Some(serving()), Err(stopping())).unwrap_err();
    assert!(
        matches!(both, DaemonError::ServingAndStopping { .. }),
        "{both:?}"
    );
    assert_eq!(
        both.to_string(),
        "accept: broken; stopping the model failed during shutdown: daemon is shutting down"
    );
}
