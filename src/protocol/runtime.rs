//! The body of `GET /runtime`: the primary model's server and the approval sidecar's, as the
//! supervisor launched them, and the backend's own slot list.
//!
//! A server that is not running still has its keys: the name and port it would use, `null` for
//! what a launch would have set (`pid`, `program`), and an empty `args` and `launch_params`.
//! `slots` is whatever the backend answered, passed through; `slots_error` says why it could not
//! be read.
use crate::units::{Pid, Port};
use serde::Serialize;
use serde_json::{Map, Value};

/// The `runtime` component of the published snapshot.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct RuntimeDto {
    pub primary: RuntimeServerDto,
    pub approval: RuntimeServerDto,
    /// The backend's slot list as it answered; `[]` when it did not or could not.
    pub slots: Value,
    pub slots_error: Option<String>,
}

impl RuntimeDto {
    /// The runtime of a daemon that has read no backend: two stopped servers and no slots. The
    /// observer's slots replace it as soon as one has.
    pub(crate) fn stopped() -> Self {
        Self {
            primary: RuntimeServerDto::stopped(),
            approval: RuntimeServerDto::stopped(),
            slots: Value::Array(Vec::new()),
            slots_error: None,
        }
    }
}

/// One server: the launch it runs, or the one it last ran.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct RuntimeServerDto {
    pub state: ServerState,
    pub model: Option<String>,
    pub preset: Option<String>,
    pub mode: Option<String>,
    pub backend: Option<String>,
    pub pid: Option<Pid>,
    pub port: Option<Port>,
    pub program: Option<String>,
    pub args: Vec<String>,
    /// A key for each launch option the arguments set (`context`, `threads`, ...), in the order
    /// of the table that reads them: the option's last value, or `true` for a flag.
    pub launch_params: Map<String, Value>,
}

impl RuntimeServerDto {
    /// A server that is not running and was never launched: the keys the body always has, empty
    /// where a launch would have filled them.
    pub(crate) fn stopped() -> Self {
        Self {
            state: ServerState::Stopped,
            model: None,
            preset: None,
            mode: None,
            backend: None,
            pid: None,
            port: None,
            program: None,
            args: Vec::new(),
            launch_params: Map::new(),
        }
    }
}

/// Whether a server's process is up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ServerState {
    Running,
    Stopped,
}
