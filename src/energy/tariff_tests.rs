//! The price timeline: the validators, every rule of `apply`, `price_at`, and the file.

use super::tariff::*;
use crate::protocol::energy::{AppliesWord, TariffRequest};
use crate::testkit::TempDir;

fn price(amount: f64) -> PricePerKwh {
    PricePerKwh::new(amount).unwrap()
}

fn eur() -> Currency {
    "EUR".parse().unwrap()
}

fn chf() -> Currency {
    "chf".parse().unwrap()
}

fn set(amount: f64, currency: Currency, applies: Applies, if_absent: bool) -> TariffChange {
    TariffChange::Set {
        per_kwh: price(amount),
        currency,
        applies,
        if_absent,
    }
}

fn from_now(amount: f64) -> TariffChange {
    set(amount, eur(), Applies::FromNow, false)
}

/// The timeline as `(from_ms, per_kwh)` pairs.
fn steps(tariff: &Tariff) -> Vec<(u64, f64)> {
    tariff
        .steps()
        .iter()
        .map(|step| (step.from_ms, step.per_kwh.get()))
        .collect()
}

fn applied(
    current: Option<Tariff>,
    change: &TariffChange,
    now_ms: u64,
) -> (Option<Tariff>, Applied) {
    apply(current, change, now_ms).unwrap()
}

#[test]
fn a_price_is_a_finite_amount_from_zero_to_ten() {
    assert_eq!(PricePerKwh::new(f64::NAN), Err(PriceError::NotANumber));
    assert_eq!(PricePerKwh::new(f64::INFINITY), Err(PriceError::NotANumber));
    assert_eq!(PricePerKwh::new(-1.0), Err(PriceError::Negative));
    assert_eq!(PricePerKwh::new(10.01), Err(PriceError::TooHigh));
    assert_eq!(PricePerKwh::new(0.0).map(PricePerKwh::get), Ok(0.0));
    assert_eq!(PricePerKwh::new(10.0).map(PricePerKwh::get), Ok(10.0));
}

#[test]
fn a_currency_is_three_letters_in_capitals() {
    assert_eq!("eur".parse::<Currency>().unwrap().as_str(), "EUR");
    assert_eq!(" Chf ".parse::<Currency>().unwrap().to_string(), "CHF");
    for bad in ["EU", "E1R", "EURO", "", "€€€"] {
        assert_eq!(
            bad.parse::<Currency>(),
            Err(PriceError::NotACurrency),
            "{bad}"
        );
    }
    assert_eq!(Currency::default().as_str(), "EUR");
}

#[test]
fn the_first_price_covers_the_whole_history_whatever_it_asks() {
    for applies in [Applies::FromNow, Applies::WholeHistory] {
        let (tariff, applied) = applied(None, &set(0.30, chf(), applies, false), 1_000);
        assert_eq!(applied, Applied::Changed);
        let tariff = tariff.unwrap();
        assert_eq!(steps(&tariff), [(0, 0.30)]);
        assert_eq!(tariff.currency(), chf());
    }
    let (tariff, applied) = applied(None, &set(0.30, eur(), Applies::FromNow, true), 1_000);
    assert_eq!(
        (steps(&tariff.unwrap()), applied),
        (vec![(0, 0.30)], Applied::Changed)
    );
}

#[test]
fn if_absent_leaves_a_tariff_that_exists_alone() {
    let current = Tariff::flat(eur(), price(0.30));
    let (tariff, applied) = applied(
        Some(current.clone()),
        &set(0.50, chf(), Applies::WholeHistory, true),
        9_000,
    );
    assert_eq!(applied, Applied::Unchanged);
    assert_eq!(tariff, Some(current));
}

#[test]
fn the_whole_history_replaces_the_timeline_and_may_change_the_currency() {
    let mut tariff = Tariff::flat(eur(), price(0.30));
    tariff = applied(Some(tariff), &from_now(0.32), 5_000).0.unwrap();
    assert_eq!(steps(&tariff), [(0, 0.30), (5_000, 0.32)]);

    let (tariff, applied) = applied(
        Some(tariff),
        &set(0.40, chf(), Applies::WholeHistory, false),
        9_000,
    );
    assert_eq!(applied, Applied::Changed);
    let tariff = tariff.unwrap();
    assert_eq!(steps(&tariff), [(0, 0.40)]);
    assert_eq!(tariff.currency(), chf());
}

#[test]
fn a_new_currency_from_now_is_refused() {
    let current = Tariff::flat(eur(), price(0.30));
    let refusal = apply(
        Some(current),
        &set(0.40, chf(), Applies::FromNow, false),
        9_000,
    );
    assert_eq!(refusal.unwrap_err(), TariffError::CurrencyNeedsWholeHistory);
    assert_eq!(
        TariffError::CurrencyNeedsWholeHistory.code(),
        "currency_needs_whole_history"
    );
}

#[test]
fn a_price_from_now_adds_a_step_unless_it_is_the_price_in_force() {
    let current = Tariff::flat(eur(), price(0.30));
    let (same, applied_same) = applied(Some(current.clone()), &from_now(0.30), 5_000);
    assert_eq!(
        (same, applied_same),
        (Some(current.clone()), Applied::Unchanged)
    );

    let (next, applied_next) = applied(Some(current), &from_now(0.32), 5_000);
    assert_eq!(applied_next, Applied::Changed);
    let next = next.unwrap();
    assert_eq!(steps(&next), [(0, 0.30), (5_000, 0.32)]);
    assert_eq!(next.current().per_kwh.get(), 0.32);
    assert_eq!(next.current().from_ms, 5_000);
}

#[test]
fn a_clock_that_went_back_replaces_the_last_price() {
    let mut tariff = Tariff::flat(eur(), price(0.30));
    tariff = applied(Some(tariff), &from_now(0.32), 5_000).0.unwrap();
    for now_ms in [5_000, 4_000] {
        let (next, applied) = applied(Some(tariff.clone()), &from_now(0.35), now_ms);
        assert_eq!(applied, Applied::Changed, "{now_ms}");
        assert_eq!(
            steps(&next.unwrap()),
            [(0, 0.30), (5_000, 0.35)],
            "{now_ms}"
        );
    }
    // Back to the first step: the first step takes the price and keeps its place at 0.
    let one = Tariff::flat(eur(), price(0.30));
    let (next, _) = applied(Some(one), &from_now(0.33), 0);
    assert_eq!(steps(&next.unwrap()), [(0, 0.33)]);
}

#[test]
fn the_257th_step_is_refused() {
    let mut tariff = Tariff::flat(eur(), price(0.0));
    for index in 1..MAX_STEPS {
        let amount = f64::from(u32::try_from(index).unwrap()) / 100.0;
        let index = u64::try_from(index).unwrap();
        tariff = applied(Some(tariff), &from_now(amount), index * 1_000)
            .0
            .unwrap();
    }
    assert_eq!(tariff.steps().len(), MAX_STEPS);
    let refusal = apply(Some(tariff), &from_now(9.0), 1_000_000);
    assert_eq!(refusal.unwrap_err(), TariffError::Full { max: MAX_STEPS });
    assert_eq!(TariffError::Full { max: 256 }.code(), "tariff_full");
}

#[test]
fn clear_removes_the_timeline() {
    let current = Tariff::flat(eur(), price(0.30));
    assert_eq!(
        apply(Some(current), &TariffChange::Clear, 1).unwrap(),
        (None, Applied::Changed)
    );
    assert_eq!(
        apply(None, &TariffChange::Clear, 1).unwrap(),
        (None, Applied::Unchanged)
    );
}

#[test]
fn the_price_at_a_moment_is_the_last_step_that_began_by_then() {
    let mut tariff = Tariff::flat(eur(), price(0.30));
    tariff = applied(Some(tariff), &from_now(0.32), 5_000).0.unwrap();
    assert_eq!(tariff.price_at(0), 0.30);
    assert_eq!(tariff.price_at(4_999), 0.30);
    assert_eq!(tariff.price_at(5_000), 0.32);
    assert_eq!(tariff.price_at(u64::MAX), 0.32);
}

#[test]
fn the_steps_that_matter_to_a_range_are_the_one_in_force_and_those_inside() {
    let mut tariff = Tariff::flat(eur(), price(0.30));
    tariff = applied(Some(tariff), &from_now(0.32), 5_000).0.unwrap();
    tariff = applied(Some(tariff), &from_now(0.34), 8_000).0.unwrap();
    let covered = |from, to| -> Vec<u64> {
        tariff
            .steps_overlapping(from, to)
            .iter()
            .map(|step| step.from_ms)
            .collect()
    };
    assert_eq!(covered(0, 4_000), [0]);
    assert_eq!(covered(6_000, 7_000), [5_000]);
    assert_eq!(covered(6_000, 9_000), [5_000, 8_000]);
    assert_eq!(covered(5_000, 8_000), [5_000]);
    assert_eq!(covered(0, 20_000), [0, 5_000, 8_000]);
}

#[test]
fn the_file_round_trips_and_clear_deletes_it() {
    let dir = TempDir::new("tariff");
    let path = dir.join("tariff.json");
    assert!(
        load(&path).unwrap().is_none(),
        "a missing file is no tariff"
    );

    let mut tariff = Tariff::flat(chf(), price(0.30));
    tariff = applied(
        Some(tariff),
        &set(0.32, chf(), Applies::FromNow, false),
        1_762_000_000_000,
    )
    .0
    .unwrap();
    save(&path, Some(&tariff)).unwrap();
    assert_eq!(load(&path).unwrap(), Some(tariff));
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        text.contains(r#""schema":1"#) && text.contains(r#""currency":"CHF""#),
        "{text}"
    );

    save(&path, None).unwrap();
    assert!(!path.exists());
    save(&path, None).unwrap();
}

#[test]
fn a_file_that_is_no_tariff_is_an_error() {
    let dir = TempDir::new("tariff");
    for (name, text) in [
        ("garbage", "not json"),
        (
            "schema",
            r#"{"schema":2,"currency":"EUR","steps":[{"from_ms":0,"per_kwh":0.3}]}"#,
        ),
        ("empty", r#"{"schema":1,"currency":"EUR","steps":[]}"#),
        (
            "first",
            r#"{"schema":1,"currency":"EUR","steps":[{"from_ms":5,"per_kwh":0.3}]}"#,
        ),
        (
            "unsorted",
            r#"{"schema":1,"currency":"EUR","steps":[{"from_ms":0,"per_kwh":0.3},{"from_ms":9,"per_kwh":0.3},{"from_ms":4,"per_kwh":0.3}]}"#,
        ),
        (
            "twice",
            r#"{"schema":1,"currency":"EUR","steps":[{"from_ms":0,"per_kwh":0.3},{"from_ms":0,"per_kwh":0.4}]}"#,
        ),
        (
            "price",
            r#"{"schema":1,"currency":"EUR","steps":[{"from_ms":0,"per_kwh":-1}]}"#,
        ),
        (
            "currency",
            r#"{"schema":1,"currency":"EU","steps":[{"from_ms":0,"per_kwh":0.3}]}"#,
        ),
    ] {
        let path = dir.write(format!("{name}.json"), text);
        assert!(load(&path).is_err(), "{name}");
    }
}

#[test]
fn a_request_becomes_a_change_with_its_defaults() {
    let request = |text: &str| serde_json::from_str::<TariffRequest>(text).unwrap();
    assert_eq!(
        TariffChange::from_request(&request(r#"{"per_kwh":0.32}"#)).unwrap(),
        set(0.32, eur(), Applies::FromNow, false)
    );
    assert_eq!(
        TariffChange::from_request(&request(
            r#"{"per_kwh":0.4,"currency":"chf","applies":"whole_history","if_absent":true}"#
        ))
        .unwrap(),
        set(0.4, chf(), Applies::WholeHistory, true)
    );
    assert_eq!(
        TariffChange::from_request(&request(r#"{"clear":true}"#)).unwrap(),
        TariffChange::Clear
    );
    assert_eq!(request(r#"{"per_kwh":1}"#).applies, AppliesWord::FromNow);
}

#[test]
fn a_request_that_is_no_change_is_refused_in_the_validators_words() {
    let refusal = |text: &str| {
        let request = serde_json::from_str::<TariffRequest>(text).unwrap();
        TariffChange::from_request(&request)
            .unwrap_err()
            .to_string()
    };
    assert_eq!(
        refusal(r#"{"per_kwh":10.01}"#),
        "the price of a kilowatt hour cannot be more than 10"
    );
    assert_eq!(
        refusal(r#"{"per_kwh":-1}"#),
        "the price of a kilowatt hour cannot be negative"
    );
    assert_eq!(
        refusal(r#"{"per_kwh":1,"currency":"EU"}"#),
        "a currency is a code of three letters"
    );
    assert!(refusal(r#"{}"#).contains("per_kwh"));
    assert!(refusal(r#"{"clear":true,"per_kwh":1}"#).contains("clears"));
    // The body is parsed strictly: a key it does not know is an error.
    assert!(serde_json::from_str::<TariffRequest>(r#"{"per_kwh":1,"price":2}"#).is_err());
    assert!(serde_json::from_str::<TariffRequest>(r#"{"per_kwh":"x"}"#).is_err());
    assert!(serde_json::from_str::<TariffRequest>(r#"{"per_kwh":1,"applies":"later"}"#).is_err());
}
