//! The state a connection handler gives the control routes: the daemon builds one per daemon and
//! every handler thread shares it. It lives with the routes that read it, so the routes do not
//! depend on the daemon that serves them.

use crate::context_probe::ContextProbeManager;
use crate::control_plane;
use crate::gpu::GpuCollector;
use crate::supervisor::Supervisor;
use crate::telemetry::RequestHistory;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

/// Shared daemon state handed to every connection handler thread.
#[derive(Clone)]
pub(crate) struct ConnectionContext {
    pub(crate) control: Arc<control_plane::ControlPlane>,
    pub(crate) supervisor: Arc<Mutex<Supervisor>>,
    pub(crate) request_history: Arc<Mutex<RequestHistory>>,
    pub(crate) gpu: Arc<GpuCollector>,
    pub(crate) context_probe: Arc<ContextProbeManager>,
    pub(crate) config_path: Option<PathBuf>,
    pub(crate) last_model_file: Option<PathBuf>,
    pub(crate) shutdown_requested: Option<Arc<AtomicBool>>,
    /// Whether the daemon was started on a terminal, which is where it reports a connection that
    /// ended in an error.
    pub(crate) terminal_output: bool,
}
