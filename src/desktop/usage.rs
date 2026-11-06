//! The day of the Roles screen, as the shell reads it: the requests of every name the public port
//! routed, and the routed switches of the current local day (`GET /gateway/usage`, T-09L).
//!
//! [`RoleUsage`] is the webview's document and the daemon's at once: the same keys, the same
//! names. The daemon writes them (`protocol::role_usage`, from the port's own leaf
//! `inference_gateway::role_usage`), the core reads them from the socket, and the window reads
//! them from the shell's one command — the schema of `desktop/ui/src/api/roleUsage.ts` is the
//! TypeScript twin of the types here, and `desktop::usage_tests` meets the two on the daemon's own
//! golden.
//!
//! Every key is optional on the way in and defaults to nothing, so a daemon of an older build (no
//! such read at all) leaves the command to fail in its own words, and a document missing a key
//! reads as an empty day and never as a zero a person reads as a fact. The keys that count **since
//! the start** (`requests_total`, `since_start`, `refused_since_start`) ride through untouched:
//! the window shows the day's figures and a later reader can tell a quiet day from a fresh daemon.
//!
//! The figures are the port's memory of the run: nothing here is persisted, so a daemon restart
//! starts the day again.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The day's figures, as the window reads them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RoleUsage {
    /// Requests of the current local day, by the name the client sent as `model`: a role name, a
    /// key, an alias, a served id. A name the day saw no request of is absent, never a zero.
    pub requests: BTreeMap<String, u64>,
    /// The same counts since the daemon's port was built.
    pub requests_total: BTreeMap<String, u64>,
    /// The routed switches of the day.
    pub switches: SwitchUsage,
}

/// The routed switches: how many of the day landed, the last one, how many a rule refused.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SwitchUsage {
    /// Switches that landed today.
    pub today: u64,
    /// Switches that landed since the port was built.
    pub since_start: u64,
    /// The last one that landed today; `None` while the day has seen none.
    pub last: Option<LastSwitch>,
    /// Switches a rule of the port turned away today: the minimum run time (the dwell), the
    /// switches per minute, the backoff after a switch that failed.
    pub refused: u64,
    /// The same refusals since the port was built.
    pub refused_since_start: u64,
}

/// One routed switch that landed: its moment, the pair it moved between, and the name that asked.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LastSwitch {
    /// Milliseconds since the epoch, of the moment the switch landed.
    pub at_ms: u64,
    /// The model the endpoint moved away from; `None` while it ran no launch of its own.
    pub from: Option<String>,
    /// The mode that ran there.
    pub from_mode: Option<String>,
    /// The model it moved to.
    pub to: String,
    /// The mode the switch carried, `None` for a name that asked no mode.
    pub to_mode: Option<String>,
    /// The name of the request that asked for the switch — a role name when a role caused it.
    pub role: Option<String>,
}
