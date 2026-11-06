//! The typed shape of what the memory preflight found, as the `POST /switch` reply writes it and
//! as the `preflight_warning` event of the log carries it.
//!
//! A switch says one of three things about the memory of the machine
//! ([`docs/control-api.md`]'s "Memory preflight"): nothing, a `preflight` sentence on a success,
//! or a `409` that refuses the launch. Beside the words, both of those findings carry a
//! `preflight_facts` object of the same keys: the model key and the MiB figures the sentence was
//! written from, so a client that draws the situation reads numbers and does not parse a
//! sentence. Every reply that has the words has the figures of the same check, and the figures
//! are the reading of *that* request: the request that overrode a block measures the machine
//! again, so its own object can state other figures of the machine. `launcher::preflight`
//! measures them, `control_protocol::outcome` writes them on the `409` and on the success,
//! `supervisor::preflight` records them on the event, and `tui::preflight` reads them from
//! either; an older daemon's reply has no such key, and a reader falls back to the words.
//!
//! The object names no path, no command line and no advice: what is not a figure stays in the
//! sentence, which is the daemon's own (`launcher::preflight::Preflight::report`). A figure the
//! host did not report is absent from the object, never a zero, so a client can tell the two
//! apart. [`PreflightFacts::from_object`] reads one leniently: a body whose object this build
//! cannot read keeps the words it can.
//!
//! The type lives here, in a foundation module, and not in `protocol` with the other wire types:
//! the event log (`telemetry`, L0) writes it on a `preflight_warning` event and cannot use
//! `protocol` (L1). `protocol::preflight` re-exports it, so the path the replies name is the one
//! readers use.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What one memory-preflight finding measured: the model it is about and the figures of the
/// launch and the machine, in MiB.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PreflightFacts {
    /// The model the finding is about: the catalog key, the one the sentence names.
    pub model: String,
    /// What the launch is estimated to need of the card (a warning states it; a block, which
    /// rests on the totals alone, does not compute one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimate_mib: Option<u64>,
    /// The device memory the new model will have once the running one let go, as far as the host
    /// reported it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub available_mib: Option<u64>,
    /// The size on disk of the weights the launch loads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weights_mib: Option<u64>,
    /// Device memory of the card the launch is judged against.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vram_total_mib: Option<u64>,
    /// System memory of the host (its total, not what is free).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ram_total_mib: Option<u64>,
    /// The device memory the model that is about to stop holds, counted as free for the new one.
    /// Absent in two situations this object does **not** tell apart, and never a zero for
    /// either: a cold start, where nothing runs and there is nothing to free, and a process
    /// whose holding the host could not read, where the free memory is unknown with it. A
    /// client that needs the difference asks `GET /status`, whose `model` and `pid` say whether
    /// a model runs at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_holds_mib: Option<u64>,
}

impl PreflightFacts {
    /// The machine a block measures its weights against: the card and the system memory
    /// together, the `machine_mib` of the sentence. `None` when the host reported only one of
    /// them, which is a machine this build cannot call impossible.
    pub(crate) fn machine_mib(&self) -> Option<u64> {
        match (self.vram_total_mib, self.ram_total_mib) {
            (Some(vram), Some(ram)) => Some(vram.saturating_add(ram)),
            _ => None,
        }
    }

    /// The object as a reply wrote it: `None` for anything that is not an object naming a model,
    /// so a body this build cannot read keeps the words it does understand.
    pub(crate) fn from_object(value: &Value) -> Option<Self> {
        if !value.is_object() {
            return None;
        }
        serde_json::from_value::<Self>(value.clone())
            .ok()
            .filter(|facts| !facts.model.is_empty())
    }
}

/// The `preflight_facts` key of a reply body, read leniently: a figure of a shape this build
/// cannot read costs the numbers and not the sentence beside them.
pub(crate) fn facts_field<'de, D>(deserializer: D) -> Result<Option<PreflightFacts>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    Ok(PreflightFacts::from_object(&value))
}
