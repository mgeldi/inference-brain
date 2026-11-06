//! The wire types of the energy ledger: `GET /energy/history`, `GET` and `POST /energy/tariff`,
//! the `energy` component of the dashboard, and the already-priced figures the plane writes into
//! the model rows and the telemetry (`electricity_rate`, `energy_cost_since_load`).
//!
//! The daemon builds these (`energy`, `control_plane::energy`) and the clients read them. A figure
//! that is not known is `null` and never `0`; a key the document omits (`skip_serializing_if`) is
//! said where it is declared. The query string and the `POST` body are parsed here, once, into
//! [`HistoryQuery`] and [`TariffRequest`]; start at either. Currencies travel as the three-letter
//! text the tariff validated (`energy::tariff::Currency`), because this layer sits below it.

use serde::{Deserialize, Serialize};
use std::fmt;

/// The most buckets one history answer holds; a longer range is refused.
pub(crate) const MAX_BUCKETS: usize = 2_000;

/// The latest millisecond a range may name (the end of the year 9999): a bigger number is a
/// mistake, and keeps every calendar computation inside `i64`.
const MAX_RANGE_MS: u64 = 253_402_300_799_000;

/// The width of one bucket of a history answer, by its wire word.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Step {
    #[serde(rename = "10s")]
    TenSeconds,
    #[serde(rename = "1m")]
    Minute,
    #[serde(rename = "5m")]
    FiveMinutes,
    #[serde(rename = "1h")]
    Hour,
    #[serde(rename = "1d")]
    Day,
    #[serde(rename = "1mo")]
    Month,
}

impl Step {
    /// The word on the wire.
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::TenSeconds => "10s",
            Self::Minute => "1m",
            Self::FiveMinutes => "5m",
            Self::Hour => "1h",
            Self::Day => "1d",
            Self::Month => "1mo",
        }
    }

    /// The step a wire word names.
    pub(crate) fn from_word(word: &str) -> Option<Self> {
        [
            Self::TenSeconds,
            Self::Minute,
            Self::FiveMinutes,
            Self::Hour,
            Self::Day,
            Self::Month,
        ]
        .into_iter()
        .find(|step| step.as_str() == word)
    }

    /// The width of a bucket in seconds, for the steps that have a fixed one (aligned to the
    /// epoch); the others follow the local calendar.
    pub(crate) const fn fixed_seconds(self) -> Option<u64> {
        match self {
            Self::TenSeconds => Some(10),
            Self::Minute => Some(60),
            Self::FiveMinutes => Some(300),
            Self::Hour | Self::Day | Self::Month => None,
        }
    }
}

impl fmt::Display for Step {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Why a history query was refused; the text is the 400's `error`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum QueryError {
    #[error("the query needs `{0}`")]
    MissingKey(&'static str),
    #[error("`{key}` is not a number of milliseconds")]
    BadNumber { key: &'static str },
    #[error("`{value}` is not a step; use 10s, 1m, 5m, 1h, 1d or 1mo")]
    BadStep { value: String },
    #[error("`from_ms` must be before `to_ms`")]
    EmptyRange,
}

/// The query of `GET /energy/history`: a half-open range of Unix milliseconds and the step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HistoryQuery {
    pub from_ms: u64,
    pub to_ms: u64,
    pub step: Step,
}

impl HistoryQuery {
    /// Parses `from_ms=<u64>&to_ms=<u64>&step=<word>`. Unknown keys are ignored; a key given
    /// twice takes its first value.
    pub(crate) fn parse(query: &str) -> Result<Self, QueryError> {
        let value = |key: &'static str| {
            query
                .split('&')
                .find_map(|pair| pair.strip_prefix(key)?.strip_prefix('='))
                .ok_or(QueryError::MissingKey(key))
        };
        let number = |key: &'static str| {
            value(key)?
                .parse::<u64>()
                .ok()
                .filter(|ms| *ms <= MAX_RANGE_MS)
                .ok_or(QueryError::BadNumber { key })
        };
        let from_ms = number("from_ms")?;
        let to_ms = number("to_ms")?;
        let word = value("step")?;
        let step = Step::from_word(word).ok_or_else(|| QueryError::BadStep {
            value: word.to_owned(),
        })?;
        if from_ms >= to_ms {
            return Err(QueryError::EmptyRange);
        }
        Ok(Self {
            from_ms,
            to_ms,
            step,
        })
    }

    /// The path that asks for this range: `GET /energy/history?from_ms=...&to_ms=...&step=...`.
    pub(crate) fn path(&self) -> String {
        format!(
            "/energy/history?from_ms={}&to_ms={}&step={}",
            self.from_ms, self.to_ms, self.step
        )
    }
}

/// Where the package's energy comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum CpuSourceKind {
    Rapl,
    Hwmon,
}

impl CpuSourceKind {
    /// The kind a meter names (`host_power::CpuMeter::source_name`).
    pub(crate) fn from_word(word: &str) -> Option<Self> {
        match word {
            "rapl" => Some(Self::Rapl),
            "hwmon" => Some(Self::Hwmon),
            _ => None,
        }
    }
}

/// How the board's energy is known: the driver's counter, or its power read once a second and
/// multiplied by the time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum GpuSource {
    Counter,
    Power,
}

/// What this PC reports; `null` is a part with no sensor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SourcesDto {
    pub cpu: Option<CpuSourceKind>,
    pub gpu: Option<GpuSource>,
}

/// One step of the price timeline: `per_kwh` holds from `from_ms` until the next step.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct PriceStepDto {
    pub from_ms: u64,
    pub per_kwh: f64,
}

/// The figures of a range or of one bucket. A part nobody measured is `null` in every key of its
/// own, and the total is the sum of the parts that were measured.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct FiguresDto {
    pub cpu_wh: Option<f64>,
    pub gpu_wh: Option<f64>,
    pub total_wh: Option<f64>,
    pub cpu_cost: Option<f64>,
    pub gpu_cost: Option<f64>,
    pub total_cost: Option<f64>,
    pub cpu_mean_w: Option<f64>,
    pub gpu_mean_w: Option<f64>,
    pub total_mean_w: Option<f64>,
    pub cpu_peak_w: Option<f64>,
    pub gpu_peak_w: Option<f64>,
    pub total_peak_w: Option<f64>,
    /// The time the sampler ran, and the time each part was measured, in whole seconds.
    pub recorded_s: u64,
    pub cpu_s: u64,
    pub gpu_s: u64,
}

/// The figures of the whole range, with the time it spans up to now.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct TotalsDto {
    #[serde(flatten)]
    pub figures: FiguresDto,
    pub span_s: u64,
}

/// One bucket `[start_ms, end_ms)`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct BucketDto {
    pub start_ms: u64,
    pub end_ms: u64,
    #[serde(flatten)]
    pub figures: FiguresDto,
}

/// Who had the machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum OwnerKind {
    Model,
    None,
    Lent,
}

/// What one owner used over the range.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct OwnerDto {
    pub kind: OwnerKind,
    pub model: Option<String>,
    /// The catalog's display name; the key when the catalog no longer has the model; `null` for
    /// `none` and `lent`.
    pub name: Option<String>,
    pub cpu_wh: Option<f64>,
    pub gpu_wh: Option<f64>,
    pub total_wh: Option<f64>,
    pub total_cost: Option<f64>,
    pub recorded_s: u64,
}

/// `GET /energy/history`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct EnergyHistoryDto {
    pub from_ms: u64,
    pub to_ms: u64,
    /// The step served, which is coarser than the one asked for when the data is.
    pub step: Step,
    pub now_ms: u64,
    pub sources: SourcesDto,
    /// `null` without a tariff, and then every `*_cost` is `null` and `prices` is empty.
    pub currency: Option<String>,
    pub prices: Vec<PriceStepDto>,
    pub totals: TotalsDto,
    pub buckets: Vec<BucketDto>,
    pub owners: Vec<OwnerDto>,
}

/// The price in force now.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct CurrentPriceDto {
    pub per_kwh: f64,
    pub since_ms: u64,
}

/// `GET /energy/tariff`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct TariffDto {
    pub currency: Option<String>,
    pub steps: Vec<PriceStepDto>,
    pub current: Option<CurrentPriceDto>,
    /// Grows on every change of the timeline.
    pub revision: u64,
}

/// The answer of `POST /energy/tariff`: the timeline, and whether the request changed it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct TariffAppliedDto {
    #[serde(flatten)]
    pub tariff: TariffDto,
    pub applied: bool,
}

/// From when a new price holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AppliesWord {
    #[default]
    FromNow,
    WholeHistory,
}

/// The body of `POST /energy/tariff`: `{"per_kwh":0.32,"currency":"EUR","applies":"from_now",
/// "if_absent":false}` or `{"clear":true}`. A key the body does not know is refused.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TariffRequest {
    pub per_kwh: Option<f64>,
    pub currency: Option<String>,
    #[serde(default)]
    pub applies: AppliesWord,
    #[serde(default)]
    pub if_absent: bool,
    #[serde(default)]
    pub clear: bool,
}

/// Whether the ledger can keep what it records.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PersistenceStatus {
    Writable,
    MemoryOnly,
    /// Another daemon holds the writer lock of the directory.
    Locked,
    Failed,
}

/// A stable `code` and the words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct EnergyErrorDto {
    pub code: String,
    pub message: String,
}

/// `energy.persistence`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct EnergyPersistenceDto {
    pub status: PersistenceStatus,
    pub error: Option<EnergyErrorDto>,
}

/// `energy.tariff`: the price in force now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct DashboardTariffDto {
    pub per_kwh: f64,
    pub currency: String,
    pub since_ms: u64,
}

/// The `energy` component of the dashboard.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct EnergyDto {
    pub tariff: Option<DashboardTariffDto>,
    pub sources: SourcesDto,
    pub persistence: EnergyPersistenceDto,
    /// The oldest bucket the ledger holds, in memory or on disk; `null` before the first.
    pub recorded_since_ms: Option<u64>,
}

impl Default for EnergyDto {
    /// A plane whose ledger has not been asked: no price, no sensor, nothing kept.
    fn default() -> Self {
        Self {
            tariff: None,
            sources: SourcesDto::default(),
            persistence: EnergyPersistenceDto {
                status: PersistenceStatus::MemoryOnly,
                error: None,
            },
            recorded_since_ms: None,
        }
    }
}

/// Which readings a rate rests on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RateBasis {
    CpuAndGpu,
    Gpu,
}

/// The energy of one million answer tokens of a model, with the price applied when there is one:
/// `performance_history.electricity_rate` of a model row, and `telemetry.electricity_rate`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct ElectricityRateDto {
    pub basis: RateBasis,
    pub wh_per_million_output: f64,
    /// Without a tariff, this and `currency` are absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost_per_million_output: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    /// How much of the output and of the requests the figure rests on; absent at full coverage.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub measured_pct: Option<u8>,
    pub approximate: bool,
    pub requests: u64,
    pub output_tokens: u64,
    /// Fewer than 5 measured requests or fewer than 5,000 measured output tokens.
    pub few: bool,
}

/// `telemetry.energy_cost_since_load`: what the launch has used so far, at the current price.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct EnergyCostDto {
    pub total: f64,
    pub gpu: f64,
    /// Absent, with `basis` `gpu`, when the package's energy since the load is not known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu: Option<f64>,
    pub currency: String,
    pub basis: RateBasis,
}
