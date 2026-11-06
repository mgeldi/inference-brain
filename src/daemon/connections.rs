//! The accept loop's bookkeeping: one handler thread per live connection, capped.

use super::connection::serve_connection;
use super::error::ConnectionError;
use super::http::http_response;
use crate::control_protocol::context::ConnectionContext;
use crate::platform::ipc::UnixStream;
use crate::platform::stdio::error_line;
use crate::protocol::CAPACITY_REJECTION_BODY;
use std::io::{Read, Write};
use std::net::Shutdown;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// Live connection handlers, including event-stream subscribers that stay open.
/// Beyond it the accept loop answers 503 with `CAPACITY_REJECTION_BODY`.
pub(crate) const MAX_CONNECTION_TASKS: usize = 64;

pub(super) struct ConnectionTask {
    shutdown_stream: UnixStream,
    handle: JoinHandle<()>,
}

impl ConnectionTask {
    pub(super) fn spawn(
        stream: UnixStream,
        context: Arc<ConnectionContext>,
    ) -> Result<Self, ConnectionError> {
        Self::spawn_with(stream, context, |job| {
            thread::Builder::new()
                .name("inference-control-connection".to_string())
                .spawn(job)
        })
    }

    pub(super) fn spawn_with<F>(
        stream: UnixStream,
        context: Arc<ConnectionContext>,
        spawn_thread: F,
    ) -> Result<Self, ConnectionError>
    where
        F: FnOnce(Box<dyn FnOnce() + Send + 'static>) -> std::io::Result<JoinHandle<()>>,
    {
        let shutdown_stream = stream.try_clone().map_err(ConnectionError::Clone)?;
        let job: Box<dyn FnOnce() + Send + 'static> = Box::new(move || {
            // The client's view of the failure is its own reply; the daemon's is this line, shown
            // only where an operator is watching.
            if let Err(error) = serve_connection(stream, &context)
                && context.terminal_output
            {
                error_line!("[inference-brain] control connection ended with an error: {error}");
            }
        });
        let handle = spawn_thread(job).map_err(ConnectionError::SpawnHandler)?;
        Ok(Self {
            shutdown_stream,
            handle,
        })
    }

    pub(super) fn disconnect(&self) {
        // best effort: the peer may have closed already
        let _ = self.shutdown_stream.shutdown(Shutdown::Both);
    }

    pub(super) fn join(self) {
        // best effort: a panicking handler thread already printed its panic
        let _ = self.handle.join();
    }
}

pub(super) fn reap_finished_connection_tasks(tasks: &mut Vec<ConnectionTask>) {
    let mut index = 0;
    while index < tasks.len() {
        if tasks[index].handle.is_finished() {
            tasks.swap_remove(index).join();
        } else {
            index += 1;
        }
    }
}

pub(super) fn disconnect_and_join_connection_tasks(tasks: &mut Vec<ConnectionTask>) {
    for task in tasks.iter() {
        task.disconnect();
    }
    for task in tasks.drain(..) {
        task.join();
    }
}

/// Answers a connection the accept loop cannot hand to a handler thread. The
/// reply stays tiny and bounded in time because it runs on the accept loop.
pub(super) fn reject_connection_at_capacity(mut stream: UnixStream) {
    // Closing with the client's request still unread resets the peer, which
    // would discard this reply on the client's side; drain what has arrived.
    if stream.set_nonblocking(true).is_ok() {
        let mut sink = [0; 8192];
        for _ in 0..8 {
            if !matches!(stream.read(&mut sink), Ok(1..)) {
                break;
            }
        }
    }
    let response = http_response(503, CAPACITY_REJECTION_BODY);
    // best effort: the capacity reply is a courtesy to a client that may be gone
    let _ = stream.set_nonblocking(false);
    // best effort: the capacity reply is a courtesy to a client that may be gone
    let _ = stream.set_write_timeout(Some(Duration::from_millis(200)));
    // best effort: the capacity reply is a courtesy to a client that may be gone
    let _ = stream.write_all(response.as_bytes());
    // best effort: the capacity reply is a courtesy to a client that may be gone
    let _ = stream.shutdown(Shutdown::Both);
}
