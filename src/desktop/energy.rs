//! The energy ledger as the window reads it: `GET /energy/history`, one range at a time.
//!
//! The background service records the energy of the CPU package and the GPU board all the time it
//! runs, keeps it in tiers, and prices it from its own tariff (`energy`, `docs/control-api.md`).
//! This module is the shell's side of the one read: [`EnergyQuery`] is what the window asks (a
//! range of Unix milliseconds and a step), [`EnergyHistory`] is the document it gets back, and
//! [`DesktopCore::energy_history`] makes the read. The webview does no energy arithmetic of its
//! own: every Wh, cost and watt it draws is a field of this document, and a figure the daemon
//! could not measure is `None` here (and `null` on the wire), never a zero.
//!
//! The types are the serde twins of `protocol::energy`, with every key optional on the way in, so
//! a daemon of another build still answers and a missing key reads as nothing. The words (`step`,
//! `kind`, the sources) travel as the daemon wrote them: the schema of
//! `desktop/ui/src/api/energy.ts` is the parse that tells a word from a mistake, as for
//! [`RoleUsage`](super::usage::RoleUsage). `desktop::energy_tests` meets the twins on the daemon's
//! own golden.
//!
//! The hand-over of an older price (`ui.toml` `energy_price`) to the daemon is in
//! [`handover`](super::energy_handover).

use super::core::DesktopCore;
use super::error::DesktopError;
use serde::{Deserialize, Serialize};

/// The width of one bucket the window asks for, by its wire word.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EnergyStep {
    /// Ten seconds: the last minutes.
    #[serde(rename = "10s")]
    TenSeconds,
    /// A minute.
    #[serde(rename = "1m")]
    Minute,
    /// Five minutes.
    #[serde(rename = "5m")]
    FiveMinutes,
    /// An hour, on the local clock.
    #[serde(rename = "1h")]
    Hour,
    /// A day, on the local clock.
    #[serde(rename = "1d")]
    Day,
    /// A month, on the local clock.
    #[serde(rename = "1mo")]
    Month,
}

impl EnergyStep {
    /// The word the query string carries.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TenSeconds => "10s",
            Self::Minute => "1m",
            Self::FiveMinutes => "5m",
            Self::Hour => "1h",
            Self::Day => "1d",
            Self::Month => "1mo",
        }
    }
}

/// One question to the ledger: the half-open range `[from_ms, to_ms)` in Unix milliseconds, cut
/// into buckets of `step`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnergyQuery {
    /// The start of the range.
    pub from_ms: u64,
    /// The end of the range.
    pub to_ms: u64,
    /// The width of a bucket.
    pub step: EnergyStep,
}

impl EnergyQuery {
    /// The path and query of `GET /energy/history` for this question.
    pub(crate) fn path(&self) -> String {
        format!(
            "/energy/history?from_ms={}&to_ms={}&step={}",
            self.from_ms,
            self.to_ms,
            self.step.as_str()
        )
    }
}

/// What this PC reports: where the CPU package's and the GPU board's energy come from. `None` is
/// a part with no sensor.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EnergySources {
    /// `rapl` or `hwmon`.
    pub cpu: Option<String>,
    /// `counter` or `power`.
    pub gpu: Option<String>,
}

/// One step of the price timeline: `per_kwh` holds from `from_ms` until the next step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EnergyPrice {
    /// The first moment the price holds, in Unix milliseconds.
    pub from_ms: u64,
    /// What one kilowatt hour costs.
    pub per_kwh: f64,
}

/// The figures of a range or of one bucket. A part nobody measured is `None` in every key of its
/// own, the total is the sum of the parts that were measured, and a cost is `None` without a
/// price.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EnergyFigures {
    /// Watt hours of the CPU package.
    pub cpu_wh: Option<f64>,
    /// Watt hours of the GPU board.
    pub gpu_wh: Option<f64>,
    /// Watt hours of both.
    pub total_wh: Option<f64>,
    /// The cost of the CPU's energy.
    pub cpu_cost: Option<f64>,
    /// The cost of the GPU's energy.
    pub gpu_cost: Option<f64>,
    /// The cost of both.
    pub total_cost: Option<f64>,
    /// Mean watts of the CPU while it was measured.
    pub cpu_mean_w: Option<f64>,
    /// Mean watts of the GPU while it was measured.
    pub gpu_mean_w: Option<f64>,
    /// Mean watts of both.
    pub total_mean_w: Option<f64>,
    /// Highest watts of the CPU.
    pub cpu_peak_w: Option<f64>,
    /// Highest watts of the GPU.
    pub gpu_peak_w: Option<f64>,
    /// Highest watts of both together.
    pub total_peak_w: Option<f64>,
    /// Seconds the sampler ran.
    pub recorded_s: u64,
    /// Seconds the CPU was measured.
    pub cpu_s: u64,
    /// Seconds the GPU was measured.
    pub gpu_s: u64,
}

/// The figures of the whole range, with the time it spans up to now.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EnergyTotals {
    /// The figures.
    #[serde(flatten)]
    pub figures: EnergyFigures,
    /// Seconds of the range up to now.
    pub span_s: u64,
}

/// One bucket `[start_ms, end_ms)`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EnergyBucket {
    /// The start of the bucket.
    pub start_ms: u64,
    /// The end of the bucket.
    pub end_ms: u64,
    /// The figures.
    #[serde(flatten)]
    pub figures: EnergyFigures,
}

/// What one owner used over the range: a model, no model, or the GPU lent to other apps.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EnergyOwner {
    /// `model`, `none` or `lent`.
    pub kind: String,
    /// The catalog key of the model.
    pub model: Option<String>,
    /// The catalog's display name; the key when the catalog no longer has the model.
    pub name: Option<String>,
    /// Watt hours of the CPU package.
    pub cpu_wh: Option<f64>,
    /// Watt hours of the GPU board.
    pub gpu_wh: Option<f64>,
    /// Watt hours of both.
    pub total_wh: Option<f64>,
    /// The cost of both.
    pub total_cost: Option<f64>,
    /// Seconds recorded while this owner had the machine.
    pub recorded_s: u64,
}

/// `GET /energy/history`: the totals, the buckets and the owners of one range.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EnergyHistory {
    /// The start of the range, as the daemon aligned it.
    pub from_ms: u64,
    /// The end of the range, as the daemon aligned it.
    pub to_ms: u64,
    /// The step served, which is coarser than the one asked for when the data is.
    pub step: String,
    /// The daemon's clock when it answered.
    pub now_ms: u64,
    /// What this PC reports.
    pub sources: EnergySources,
    /// The currency of the costs; `None` without a price.
    pub currency: Option<String>,
    /// The price steps that overlap the range.
    pub prices: Vec<EnergyPrice>,
    /// The figures of the whole range.
    pub totals: EnergyTotals,
    /// One entry per step.
    pub buckets: Vec<EnergyBucket>,
    /// Who had the machine, most energy first.
    pub owners: Vec<EnergyOwner>,
}

impl DesktopCore {
    /// The energy of one range, as the background service's ledger keeps it. A daemon of a build
    /// without the route answers with its own words for a route it does not speak, and a range it
    /// refuses (empty, more than 2,000 buckets) with the reason.
    pub fn energy_history(&self, query: &EnergyQuery) -> Result<EnergyHistory, DesktopError> {
        let path = query.path();
        let body = self.read_text(&path)?;
        serde_json::from_str(&body).map_err(|source| DesktopError::Control {
            path,
            source: DesktopError::cause(source),
        })
    }
}
