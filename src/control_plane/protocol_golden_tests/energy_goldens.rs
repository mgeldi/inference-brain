//! The goldens of the energy routes: `GET /energy/history` (a day with a price change, an idle
//! stretch and three kinds of owner; and a ledger with nothing in it) and `GET /energy/tariff`.
//!
//! The ledger is filled with stated ticks and asked at a stated moment and zone, so the files do
//! not depend on the clock, the machine or the order of anything: they pin the wire a client
//! reads. The routes serve these documents as they are, with the clock of the daemon in
//! `now_ms`; `energy_plane_tests` reads the routes themselves.

use super::*;
use crate::energy::meter::{Part, Tick};
use crate::energy::query::Env;
use crate::energy::tariff::{Applies, Currency, PricePerKwh, TariffChange};
use crate::energy::{EnergyLedger, Owner};
use crate::protocol::energy::{GpuSource, HistoryQuery, Step};

/// 2026-11-01T00:00:00Z.
const MIDNIGHT_MS: u64 = 1_793_491_200_000;
const HOUR_MS: u64 = 3_600_000;

/// One tick per second from `from` to `to` (hours after midnight, UTC) at the stated watts.
fn run(ledger: &EnergyLedger, hours: (u64, u64), owner: &Owner, watts: (Option<f64>, Option<f64>)) {
    let part = |watts: f64| Part {
        joules: watts,
        seconds: 1.0,
        watts,
    };
    let (from, to) = (hours.0 * HOUR_MS, hours.1 * HOUR_MS);
    let mut at = from;
    while at < to {
        ledger.add(&Tick {
            at_ms: MIDNIGHT_MS + at,
            seconds: 1.0,
            cpu: watts.0.map(part),
            gpu: watts.1.map(part),
            gpu_source: watts.1.map(|_| GpuSource::Counter),
            owner: owner.clone(),
        });
        at += 1_000;
    }
}

fn set(per_kwh: f64) -> TariffChange {
    TariffChange::Set {
        per_kwh: PricePerKwh::new(per_kwh).expect("a price"),
        currency: Currency::default(),
        applies: Applies::FromNow,
        if_absent: false,
    }
}

fn names(key: &str) -> Option<String> {
    (key == "example-27b").then(|| "Example 27B".to_owned())
}

fn history_of(ledger: &EnergyLedger, now_ms: u64) -> Value {
    let env = Env {
        now_ms,
        offset: &|_| 0,
        names: &names,
    };
    let query = HistoryQuery {
        from_ms: MIDNIGHT_MS,
        to_ms: MIDNIGHT_MS + 6 * HOUR_MS,
        step: Step::Hour,
    };
    to_value(&ledger.history(query, &env).expect("a history"))
}

/// Six hours of a day, asked at 05:30 so that the last bucket is partial: a model for two hours
/// (the price rises at 01:00), nothing recorded in the third (the daemon was not running), the
/// card lent for a while, then an hour with no model.
pub(super) fn energy_history_day() -> Value {
    let ledger = EnergyLedger::memory_only(MIDNIGHT_MS);
    ledger.set_cpu_source(Some("hwmon"));
    ledger
        .apply_tariff(&set(0.30), MIDNIGHT_MS)
        .expect("the first price");
    ledger
        .apply_tariff(&set(0.32), MIDNIGHT_MS + HOUR_MS)
        .expect("the second price");
    run(
        &ledger,
        (0, 2),
        &Owner::Model("example-27b".into()),
        (Some(45.0), Some(210.0)),
    );
    run(&ledger, (3, 4), &Owner::Lent, (Some(30.0), Some(120.0)));
    run(&ledger, (4, 5), &Owner::None, (Some(25.0), Some(35.0)));
    history_of(&ledger, MIDNIGHT_MS + 5 * HOUR_MS + 30 * 60_000)
}

/// A daemon that has recorded nothing and has no price or sensor: buckets of nulls.
pub(super) fn energy_history_empty() -> Value {
    history_of(
        &EnergyLedger::memory_only(MIDNIGHT_MS),
        MIDNIGHT_MS + 3 * HOUR_MS,
    )
}

/// The price timeline after two prices.
pub(super) fn energy_tariff() -> Value {
    let ledger = EnergyLedger::memory_only(MIDNIGHT_MS);
    ledger
        .apply_tariff(&set(0.30), MIDNIGHT_MS)
        .expect("the first price");
    ledger
        .apply_tariff(&set(0.32), MIDNIGHT_MS + HOUR_MS)
        .expect("the second price");
    to_value(&ledger.tariff())
}

/// The energy routes that have a golden file, by file name.
pub(super) fn energy_situations() -> Vec<(&'static str, Value)> {
    vec![
        ("energy-history-day", energy_history_day()),
        ("energy-history-empty", energy_history_empty()),
        ("energy-tariff", energy_tariff()),
    ]
}

#[test]
fn energy_history_matches_golden_day() {
    assert_eq!(energy_history_day(), golden("energy-history-day"));
}

#[test]
fn energy_history_matches_golden_empty() {
    assert_eq!(energy_history_empty(), golden("energy-history-empty"));
}

#[test]
fn energy_tariff_matches_golden() {
    assert_eq!(energy_tariff(), golden("energy-tariff"));
}

#[test]
fn the_day_golden_states_the_nulls_the_partial_hour_and_the_owners() {
    let day = energy_history_day();
    let buckets = day["buckets"].as_array().expect("buckets");
    assert_eq!(buckets.len(), 6, "the hour that holds now is the last");
    assert_eq!(
        buckets[2]["total_wh"],
        Value::Null,
        "an hour nobody recorded"
    );
    assert_eq!(buckets[2]["recorded_s"], 0);
    assert_eq!(day["totals"]["span_s"], 5 * 3_600 + 30 * 60);
    let kinds: Vec<&Value> = day["owners"]
        .as_array()
        .expect("owners")
        .iter()
        .map(|owner| &owner["kind"])
        .collect();
    assert_eq!(kinds, ["model", "lent", "none"]);
    assert_eq!(day["prices"].as_array().map(Vec::len), Some(2));
    let empty = energy_history_empty();
    assert_eq!(empty["currency"], Value::Null);
    assert_eq!(empty["totals"]["total_cost"], Value::Null);
}
