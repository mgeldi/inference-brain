//! What a million answer tokens cost: the logic the terminal's picker and session line used to
//! duplicate, in one place.
//!
//! [`rate_of`] turns a model's raw request evidence (`electricity::ElectricityTotals`: joules and
//! the output they were matched to, never a price) into an [`ElectricityRate`]: the energy per
//! million output tokens, which readings it rests on, how much of the output they cover, and
//! whether there is enough of it to lean on. [`ElectricityRate::dto`] applies the price in force.
//! [`session_cost`] prices the energy a launch has used so far. Pure; start at [`rate_of`].

use super::{Price, round_to};
use crate::electricity::ElectricityTotals;
use crate::protocol::energy::{ElectricityRateDto, EnergyCostDto, RateBasis};

const JOULES_PER_WH: f64 = 3_600.0;
const JOULES_PER_KWH: f64 = 3_600_000.0;
/// Fewer measured requests than this, or fewer output tokens than [`FEW_TOKENS`], is "few".
const FEW_REQUESTS: u64 = 5;
const FEW_TOKENS: u64 = 5_000;

/// The energy of one million answer tokens of a model, and what the figure rests on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ElectricityRate {
    pub basis: RateBasis,
    pub wh_per_million_output: f64,
    /// How much of the output and of the requests the readings cover; `None` at full coverage.
    pub measured_pct: Option<u8>,
    pub approximate: bool,
    pub requests: u64,
    pub output_tokens: u64,
    pub few: bool,
}

/// The rate of `totals`, or `None` when there is nothing to divide by or the evidence is
/// invalid.
///
/// The package's readings need not cover every request the board was read for, so each ledger
/// keeps its own matching output: the rate rests on the CPU-and-GPU ledger, or on the GPU's alone
/// when the first has no output (`basis` says which). The coverage is the smaller of the share of
/// the reported output and the share of the observed requests the readings cover, rounded down
/// and never 100.
pub(crate) fn rate_of(totals: &ElectricityTotals) -> Option<ElectricityRate> {
    let gpu_only = totals.system.output_tokens == 0;
    let measured = if gpu_only {
        &totals.gpu
    } else {
        &totals.system
    };
    let sound = measured.output_tokens > 0
        && totals.is_valid()
        && measured.energy_j.is_finite()
        && measured.energy_j >= 0.0;
    if !sound {
        return None;
    }
    let covers_all = measured.output_tokens >= totals.reported_output_tokens
        && measured.requests >= totals.observed_requests;
    let measured_pct = (!covers_all).then(|| {
        let output = measured.output_tokens as f64 / totals.reported_output_tokens.max(1) as f64;
        let requests = measured.requests as f64 / totals.observed_requests.max(1) as f64;
        // Flooring keeps a slight gap from rounding up to a misleading 100.
        let pct = (output.min(requests) * 100.0).floor().min(99.0);
        crate::units::saturating_u32(crate::units::f64_to_u64_saturating(pct))
    });
    Some(ElectricityRate {
        basis: if gpu_only {
            RateBasis::Gpu
        } else {
            RateBasis::CpuAndGpu
        },
        wh_per_million_output: measured.energy_j / JOULES_PER_WH / measured.output_tokens as f64
            * 1e6,
        measured_pct: measured_pct.map(|pct| u8::try_from(pct).unwrap_or(99)),
        approximate: measured.approximate_requests > 0,
        requests: measured.requests,
        output_tokens: measured.output_tokens,
        few: measured.requests < FEW_REQUESTS || measured.output_tokens < FEW_TOKENS,
    })
}

impl ElectricityRate {
    /// The rate as the wire states it, with the cost at `price` when there is one.
    pub(crate) fn dto(&self, price: Option<&Price>) -> ElectricityRateDto {
        ElectricityRateDto {
            basis: self.basis,
            wh_per_million_output: round_to(self.wh_per_million_output, 4),
            cost_per_million_output: price
                .map(|price| round_to(self.wh_per_million_output / 1_000.0 * price.per_kwh, 6)),
            currency: price.map(|price| price.currency.to_string()),
            measured_pct: self.measured_pct,
            approximate: self.approximate,
            requests: self.requests,
            output_tokens: self.output_tokens,
            few: self.few,
        }
    }
}

/// What the energy a launch has used since it loaded costs at `price`: the board's, the
/// package's when it is known, and their sum. `None` for energy that is not a finite amount
/// of at least zero.
pub(crate) fn session_cost(gpu_j: f64, cpu_j: Option<f64>, price: &Price) -> Option<EnergyCostDto> {
    let sound = |joules: f64| joules.is_finite() && joules >= 0.0;
    if !sound(gpu_j) || !cpu_j.is_none_or(sound) {
        return None;
    }
    let cost = |joules: f64| round_to(joules / JOULES_PER_KWH * price.per_kwh, 6);
    Some(EnergyCostDto {
        total: cost(gpu_j + cpu_j.unwrap_or(0.0)),
        gpu: cost(gpu_j),
        cpu: cpu_j.map(cost),
        currency: price.currency.to_string(),
        basis: if cpu_j.is_some() {
            RateBasis::CpuAndGpu
        } else {
            RateBasis::Gpu
        },
    })
}
