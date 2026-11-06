//! The rate per million answer tokens and the cost since load. The cases are the ones the
//! terminal's picker and session line were tested with, so the figures stay what they showed.

use super::rate::*;
use super::{Price, round_to};
use crate::electricity::{ElectricityTotals, EnergyLedger};
use crate::protocol::energy::RateBasis;

fn ledger(energy_j: f64, output_tokens: u64, requests: u64, approximate: u64) -> EnergyLedger {
    EnergyLedger {
        energy_j,
        output_tokens,
        requests,
        approximate_requests: approximate,
    }
}

/// The picker's historical fixture: GPU 2.7 MJ and system 3.6 MJ over 2M tokens in 20 requests.
fn model_history() -> ElectricityTotals {
    ElectricityTotals {
        gpu: ledger(2_700_000.0, 2_000_000, 20, 0),
        system: ledger(3_600_000.0, 2_000_000, 20, 0),
        reported_output_tokens: 2_000_000,
        observed_requests: 20,
    }
}

/// The running fixture of the session line: 323 kJ (287.1 kJ of it the board's) over 153 216
/// tokens in 32 requests.
fn running() -> ElectricityTotals {
    ElectricityTotals {
        gpu: ledger(287_100.0, 153_216, 32, 0),
        system: ledger(323_000.0, 153_216, 32, 0),
        reported_output_tokens: 153_216,
        observed_requests: 32,
    }
}

fn price(per_kwh: f64) -> Price {
    Price {
        per_kwh,
        currency: "EUR".parse().unwrap(),
    }
}

#[test]
fn the_rate_of_a_model_is_its_energy_over_its_output_with_the_price_applied() {
    let rate = rate_of(&model_history()).unwrap();
    assert_eq!(rate.basis, RateBasis::CpuAndGpu);
    assert_eq!(rate.wh_per_million_output, 500.0);
    assert_eq!((rate.measured_pct, rate.approximate), (None, false));
    assert_eq!(
        (rate.requests, rate.output_tokens, rate.few),
        (20, 2_000_000, false)
    );
    let dto = rate.dto(Some(&price(0.32)));
    assert_eq!(
        dto.cost_per_million_output,
        Some(0.16),
        "the picker's EUR 0.16"
    );
    assert_eq!(dto.currency.as_deref(), Some("EUR"));
    let free = rate.dto(None);
    assert_eq!((free.cost_per_million_output, free.currency), (None, None));
    assert_eq!(free.wh_per_million_output, 500.0);
}

#[test]
fn a_launch_session_costs_what_the_session_line_showed() {
    let rate = rate_of(&running()).unwrap();
    let dto = rate.dto(Some(&price(0.32)));
    // 323 000 J over 153 216 tokens at 32 cents is EUR 0.187 per million, shown as 0.19.
    assert_eq!(round_to(dto.cost_per_million_output.unwrap(), 2), 0.19);
    assert!(
        (dto.wh_per_million_output - 585.6).abs() < 0.1,
        "{}",
        dto.wh_per_million_output
    );
    assert!(!dto.few && dto.measured_pct.is_none());
}

#[test]
fn a_ledger_without_package_readings_is_priced_on_the_gpu_alone() {
    let mut totals = model_history();
    totals.system = ledger(0.0, 0, 0, 0);
    totals.gpu.approximate_requests = 20;
    totals.reported_output_tokens = 4_000_000;
    let rate = rate_of(&totals).unwrap();
    assert_eq!(rate.basis, RateBasis::Gpu);
    assert_eq!(rate.measured_pct, Some(50), "half of the reported output");
    assert!(rate.approximate);
    assert_eq!(
        rate.dto(Some(&price(0.32))).cost_per_million_output,
        Some(0.12),
        "the picker's EUR 0.12"
    );

    // The session fixture without a system ledger: 287 100 J over 153 216 tokens, EUR 0.17.
    let mut session = running();
    session.system = ledger(0.0, 0, 0, 0);
    let rate = rate_of(&session).unwrap();
    assert_eq!(rate.basis, RateBasis::Gpu);
    assert_eq!(
        round_to(
            rate.dto(Some(&price(0.32)))
                .cost_per_million_output
                .unwrap(),
            2
        ),
        0.17
    );
}

#[test]
fn partial_package_coverage_uses_the_matched_ledger_and_the_smaller_coverage() {
    let mut totals = model_history();
    totals.system = ledger(900_000.0, 1_000_000, 10, 10);
    totals.gpu.approximate_requests = 10;
    totals.observed_requests = 40;
    let rate = rate_of(&totals).unwrap();
    assert_eq!(rate.basis, RateBasis::CpuAndGpu);
    // 900 kJ over 1M tokens at 32 cents: EUR 0.08. 10 of 40 requests (25 %) is below the 50 % of output.
    assert_eq!(
        rate.dto(Some(&price(0.32))).cost_per_million_output,
        Some(0.08)
    );
    assert_eq!(rate.measured_pct, Some(25));
    assert!(rate.approximate);
}

#[test]
fn coverage_is_rounded_down_and_never_100() {
    let mut totals = model_history();
    totals.gpu = ledger(1.0, 1_999_999, 20, 0);
    totals.system = ledger(1.0, 1_999_999, 20, 0);
    assert_eq!(rate_of(&totals).unwrap().measured_pct, Some(99));
    totals.observed_requests = 21;
    totals.system.requests = 20;
    totals.gpu.requests = 20;
    assert_eq!(
        rate_of(&totals).unwrap().measured_pct,
        Some(95),
        "20 of 21 requests"
    );
    totals.reported_output_tokens = 2_000_000;
    totals.gpu = ledger(1.0, 2_000_000, 20, 0);
    totals.system = ledger(1.0, 2_000_000, 20, 0);
    totals.observed_requests = 20;
    assert_eq!(rate_of(&totals).unwrap().measured_pct, None);
}

#[test]
fn few_means_fewer_than_five_requests_or_five_thousand_tokens() {
    let few = |requests, tokens| {
        let totals = ElectricityTotals {
            gpu: ledger(100.0, tokens, requests, 0),
            system: ledger(100.0, tokens, requests, 0),
            reported_output_tokens: tokens,
            observed_requests: requests,
        };
        rate_of(&totals).unwrap().few
    };
    assert!(few(4, 1_000_000));
    assert!(few(10, 4_999));
    assert!(!few(5, 5_000));
}

#[test]
fn no_output_to_divide_by_and_invalid_evidence_are_no_rate() {
    assert_eq!(rate_of(&ElectricityTotals::default()), None);
    let mut totals = model_history();
    totals.gpu = ledger(0.0, 0, 0, 0);
    totals.system = ledger(0.0, 0, 0, 0);
    assert_eq!(rate_of(&totals), None, "nothing was measured");

    let mut broken = model_history();
    broken.system.energy_j = f64::NAN;
    assert_eq!(rate_of(&broken), None, "energy that is not a number");
    let mut negative = model_history();
    negative.system.energy_j = -1.0;
    assert_eq!(rate_of(&negative), None);
    let mut inconsistent = model_history();
    inconsistent.system.requests = 30;
    assert_eq!(
        rate_of(&inconsistent),
        None,
        "more system requests than GPU ones"
    );
}

#[test]
fn the_cost_since_load_prices_the_board_the_package_and_their_sum() {
    let cost = session_cost(341_100.0, Some(72_000.0), &price(0.32)).unwrap();
    // 413 100 J is 114.75 Wh; at 32 cents the total is 3.672 cents.
    assert_eq!(cost.total, 0.036_72);
    assert_eq!((cost.gpu, cost.cpu), (0.030_32, Some(0.006_4)));
    assert_eq!(
        (cost.currency.as_str(), cost.basis),
        ("EUR", RateBasis::CpuAndGpu)
    );
    assert_eq!(round_to(cost.total, 2), 0.04, "the session line's EUR 0.04");

    let board = session_cost(341_100.0, None, &price(0.32)).unwrap();
    assert_eq!(
        (board.total, board.cpu, board.basis),
        (board.gpu, None, RateBasis::Gpu)
    );
}

#[test]
fn energy_that_is_not_an_amount_has_no_cost() {
    for (gpu, cpu) in [
        (f64::NAN, None),
        (-1.0, None),
        (f64::INFINITY, Some(1.0)),
        (1.0, Some(-1.0)),
        (1.0, Some(f64::NAN)),
    ] {
        assert_eq!(session_cost(gpu, cpu, &price(0.32)), None, "{gpu} {cpu:?}");
    }
    assert!(session_cost(0.0, Some(0.0), &price(0.32)).is_some());
}
