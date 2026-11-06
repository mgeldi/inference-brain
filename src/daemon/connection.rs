//! One control-socket connection: the state every handler thread shares, and the request loop.

use super::error::ConnectionError;
use super::http::{HistoryEntry, read_http_request, write_http_response};
#[cfg(all(test, unix))]
use crate::context_probe::ContextProbeManager;
use crate::control_error::ControlError;
#[cfg(all(test, unix))]
use crate::control_plane;
use crate::control_protocol;
use crate::control_protocol::context::ConnectionContext;
#[cfg(all(test, unix))]
use crate::gpu::GpuCollector;
use crate::http_lite;
use crate::platform::ipc::UnixStream;
#[cfg(all(test, unix))]
use crate::supervisor::Supervisor;
use crate::sync::LockExt;
#[cfg(all(test, unix))]
use crate::telemetry::RequestHistory;
use std::io::Write;
#[cfg(all(test, unix))]
use std::path::PathBuf;
#[cfg(all(test, unix))]
use std::sync::atomic::AtomicBool;
#[cfg(all(test, unix))]
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(all(test, unix))]
pub(super) fn test_connection_context(
    supervisor: Arc<Mutex<Supervisor>>,
    request_history: Arc<Mutex<RequestHistory>>,
) -> ConnectionContext {
    let gpu = Arc::new(GpuCollector::new());
    let context_probe = Arc::new(ContextProbeManager::new(PathBuf::from("benchmark-results")));
    test_connection_context_using(supervisor, request_history, gpu, context_probe, None)
}

#[cfg(all(test, unix))]
pub(super) fn test_connection_context_using(
    supervisor: Arc<Mutex<Supervisor>>,
    request_history: Arc<Mutex<RequestHistory>>,
    gpu: Arc<GpuCollector>,
    context_probe: Arc<ContextProbeManager>,
    shutdown_requested: Option<Arc<AtomicBool>>,
) -> ConnectionContext {
    let shutdown = shutdown_requested
        .clone()
        .unwrap_or_else(|| Arc::new(AtomicBool::new(false)));
    let control = control_plane::ControlPlane::start(
        Arc::clone(&supervisor),
        Arc::clone(&gpu),
        Arc::clone(&context_probe),
        None,
        shutdown,
    );
    control.wait_for_initial_observation();
    ConnectionContext {
        control,
        supervisor,
        request_history,
        gpu,
        context_probe,
        config_path: None,
        last_model_file: None,
        shutdown_requested,
        terminal_output: false,
    }
}

#[cfg(all(test, unix))]
pub(super) fn handle_connection(
    stream: UnixStream,
    supervisor: Arc<Mutex<Supervisor>>,
    request_history: Arc<Mutex<RequestHistory>>,
    last_model_file: Option<PathBuf>,
) -> Result<(), ConnectionError> {
    let mut context = test_connection_context(supervisor, request_history);
    context.last_model_file = last_model_file;
    serve_connection(stream, &context)
}

#[cfg(all(test, unix))]
pub(super) fn handle_connection_with_shutdown(
    stream: UnixStream,
    supervisor: Arc<Mutex<Supervisor>>,
    request_history: Arc<Mutex<RequestHistory>>,
    last_model_file: Option<PathBuf>,
    shutdown_requested: Option<Arc<AtomicBool>>,
) -> Result<(), ConnectionError> {
    let mut context = test_connection_context_using(
        supervisor,
        request_history,
        Arc::new(GpuCollector::new()),
        Arc::new(ContextProbeManager::new(PathBuf::from("benchmark-results"))),
        shutdown_requested,
    );
    context.last_model_file = last_model_file;
    serve_connection(stream, &context)
}

pub(super) fn serve_connection(
    mut stream: UnixStream,
    context: &ConnectionContext,
) -> Result<(), ConnectionError> {
    let request_history = &context.request_history;
    context
        .control
        .set_config_path(context.config_path.as_deref());
    let started_at = Instant::now();
    // A stalled or dead client must not pin this handler thread forever. The
    // event stream sends one line per write, so the per-write timeout does not
    // limit how long the connection itself may stay open.
    // best effort: the timeout only bounds a stuck peer; the request is served without it
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    // best effort: the timeout only bounds a stuck peer; the reply is written without it
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let mut buffer = Vec::new();
    if let Err(error) = read_http_request(&mut stream, &mut buffer) {
        return write_http_response(
            &mut stream,
            ControlError::request_validation(error).reply(),
            &HistoryEntry {
                method: "invalid",
                path: "",
                started_at,
                skip_request_history: false,
            },
            request_history,
        );
    }
    let text = String::from_utf8_lossy(&buffer);
    let request = http_lite::parse_request(&text);
    let (method, path) = (request.method, request.path);
    let skip_request_history =
        crate::protocol::is_poll_tag(request.header(crate::protocol::CLIENT_HEADER));
    if method == "GET" && path == "/events/stream" {
        if !skip_request_history {
            request_history.lock_recover().record(
                method,
                path,
                200,
                started_at.elapsed().as_millis(),
            );
        }
        return handle_event_stream(stream, context);
    }
    let (status, response) = control_protocol::dispatch(context, method, path, request.body);
    write_http_response(
        &mut stream,
        (status, response),
        &HistoryEntry {
            method,
            path,
            started_at,
            skip_request_history,
        },
        request_history,
    )
}

pub(super) fn handle_event_stream(
    mut stream: UnixStream,
    context: &ConnectionContext,
) -> Result<(), ConnectionError> {
    let rx = context.control.subscribe_events();
    let Some((_, snapshot)) = context.control.read("/status") else {
        return Err(ConnectionError::NoStatusSnapshot);
    };
    stream
        .write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n",
        )
        .map_err(ConnectionError::WriteStreamHeaders)?;
    let snapshot = format!("{{\"type\":\"snapshot\",\"status\":{snapshot}}}\n");
    stream
        .write_all(snapshot.as_bytes())
        .map_err(ConnectionError::WriteStreamSnapshot)?;
    loop {
        if context.control.shutting_down() {
            break;
        }
        // A request may be half-closed while its client keeps reading. Only a
        // full hangup/error retires an idle stream; no heartbeat bytes needed.
        if crate::platform::ipc::peer_disconnected(&stream) {
            break;
        }
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(line) if stream.write_all(line.as_bytes()).is_err() => break,
            Ok(_) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    Ok(())
}
