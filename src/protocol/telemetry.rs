//! The keys that the daemon adds to the `telemetry` of its published snapshot (`GET /telemetry`,
//! and the `telemetry` of `GET /dashboard`) after the supervisor wrote the backend's own
//! `PerformanceSnapshot`: the requests the control plane saw end, the hour of history, the energy
//! of the launch, what the electricity ledger holds, and what the history file holds.
//!
//! The document is written by more than one party over its life, each adding keys to what is
//! there: a key that exists keeps its place and takes the new value, and a new one goes last.
//! `apply_to` does exactly that, so the keys of a type land where the assignments they replaced
//! put them whatever the document held. A key a type omits (an `Option` with
//! `skip_serializing_if`) is not written and not removed, except where the type says so.
use super::energy::{ElectricityRateDto, EnergyCostDto};
use super::history::HistoryErrorDto;
use crate::electricity::ElectricityTotals;
use crate::performance::RequestRecord;
use crate::telemetry_history::Window;
use serde::Serialize;
use serde_json::Value;

/// Adds the keys of `patch` to `telemetry` in the order it writes them.
fn merge(telemetry: &mut Value, patch: &impl Serialize) {
    if let Value::Object(fields) = super::to_value(patch) {
        for (key, value) in fields {
            telemetry[key.as_str()] = value;
        }
    }
}

/// Removes `key` from `telemetry` when it is an object that has it.
fn remove(telemetry: &mut Value, key: &str) {
    if let Some(fields) = telemetry.as_object_mut() {
        fields.remove(key);
    }
}

/// What the control plane recorded about the launch that is running.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct LaunchTelemetryDto<'a> {
    /// Finished requests, newest first. Left out when there are none: a backend that reports
    /// its own keeps them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recent_requests: Option<&'a [RequestRecord]>,
    /// The last hour of speed, busy time and power.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window_1h: Option<Window>,
    /// The joules the board used since the launch began.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub energy_since_load_j: Option<f64>,
}

impl<'a> LaunchTelemetryDto<'a> {
    /// Only the finished requests, `None` of them when `recent` is empty.
    pub(crate) fn recent(recent: &'a [RequestRecord]) -> Self {
        Self {
            recent_requests: (!recent.is_empty()).then_some(recent),
            window_1h: None,
            energy_since_load_j: None,
        }
    }

    pub(crate) fn apply_to(&self, telemetry: &mut Value) {
        merge(telemetry, self);
    }
}

/// What the ledger of request electricity holds for the launch, with the energy the windows of
/// its requests spent. The `active_*` keys describe one set of windows, so a new set replaces
/// the old one entirely: what the new one has not got is removed.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct ElectricitySessionDto {
    pub electricity_session: ElectricityTotals,
    #[serde(flatten)]
    pub active: ActiveEnergyDto,
}

/// The energy of the windows the requests of a launch ran in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub(crate) struct ActiveEnergyDto {
    /// Left out when no request has been counted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_energy_since_load_j: Option<f64>,
    /// Left out when the package had no reading for one of the windows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_active_energy_since_load_j: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_seconds_since_load: Option<f64>,
}

impl ElectricitySessionDto {
    pub(crate) fn apply_to(&self, telemetry: &mut Value) {
        telemetry["electricity_session"] = super::to_value(&self.electricity_session);
        for key in [
            "active_energy_since_load_j",
            "cpu_active_energy_since_load_j",
            "active_seconds_since_load",
        ] {
            remove(telemetry, key);
        }
        merge(telemetry, &self.active);
    }
}

/// The joules the CPU package used since the launch began: the machine's, not the model's.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub(crate) struct HostEnergyDto {
    pub cpu_energy_since_load_j: f64,
}

impl HostEnergyDto {
    pub(crate) const fn of(joules: f64) -> Self {
        Self {
            cpu_energy_since_load_j: joules,
        }
    }

    pub(crate) fn apply_to(&self, telemetry: &mut Value) {
        merge(telemetry, self);
    }
}

/// The body of `GET /telemetry/requests`: the launch the list belongs to, how many requests the
/// daemon kept of it, and the requests themselves, newest first. `kept` is the whole list's length,
/// so a reader whose range reaches it knows its count is a floor and not a total.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct RequestSpeedLogDto<'a> {
    /// The launch the list describes; `null` while no model runs.
    pub generation: Option<u64>,
    pub kept: u64,
    pub requests: &'a [RequestRecord],
}

/// What the history file holds of the launch's electricity, and why it could not be written.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub(crate) struct ElectricityHistoryDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub electricity_history: Option<ElectricityTotals>,
    /// A write that succeeded removes the key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub electricity_history_error: Option<HistoryErrorDto>,
}

impl ElectricityHistoryDto {
    pub(crate) fn apply_to(&self, telemetry: &mut Value) {
        merge(telemetry, self);
        if self.electricity_history_error.is_none() {
            remove(telemetry, "electricity_history_error");
        }
    }
}

/// The already-priced figures of the launch: its rate per million answer tokens and what the
/// energy since the load cost. A key the daemon has no figure for is removed, so a price cleared
/// or a launch that ended leaves none behind.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub(crate) struct EnergyRateDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub electricity_rate: Option<ElectricityRateDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub energy_cost_since_load: Option<EnergyCostDto>,
}

impl EnergyRateDto {
    pub(crate) fn apply_to(&self, telemetry: &mut Value) {
        merge(telemetry, self);
        if self.electricity_rate.is_none() {
            remove(telemetry, "electricity_rate");
        }
        if self.energy_cost_since_load.is_none() {
            remove(telemetry, "energy_cost_since_load");
        }
    }
}
