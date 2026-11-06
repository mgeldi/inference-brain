//! The periods of the ENERGY overlay: the local boundaries with an injected offset, the
//! cycling, and a query that is stable within a minute.

use super::energy::EnergyPeriod;
use crate::protocol::energy::{PriceStepDto, Step};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// UTC.
const UTC: fn(i64) -> i64 = |_| 0;
/// Two hours east of UTC, always.
const PLUS_TWO: fn(i64) -> i64 = |_| 7_200;
/// Five hours west of UTC, always.
const MINUS_FIVE: fn(i64) -> i64 = |_| -18_000;

/// Unix ms of the day `day` (a day count since 1970-01-01) at the UTC hour and minute.
// The day counts and the times named in the tests are non-negative.
#[allow(clippy::cast_sign_loss)]
const fn ms(day: i64, hour: i64, minute: i64) -> u64 {
    ((day * 86_400 + hour * 3_600 + minute * 60) as u64) * 1_000
}

/// 2026-09-15, a Tuesday, 14:02:33 UTC.
const NOW: u64 = ms(20_711, 14, 2) + 33_000;

#[test]
fn the_periods_cycle_and_label() {
    assert_eq!(EnergyPeriod::Today.label(), "today");
    assert_eq!(EnergyPeriod::Days7.label(), "7 days");
    assert_eq!(EnergyPeriod::Days30.label(), "30 days");
    assert_eq!(EnergyPeriod::ThisMonth.label(), "this month");
    assert_eq!(EnergyPeriod::LastMonth.label(), "last month");

    assert_eq!(EnergyPeriod::Today.next(), EnergyPeriod::Days7);
    assert_eq!(EnergyPeriod::Days7.next(), EnergyPeriod::Days30);
    assert_eq!(EnergyPeriod::Days30.next(), EnergyPeriod::ThisMonth);
    assert_eq!(EnergyPeriod::ThisMonth.next(), EnergyPeriod::LastMonth);
    assert_eq!(EnergyPeriod::LastMonth.next(), EnergyPeriod::Today);

    assert_eq!(EnergyPeriod::LastMonth.prev(), EnergyPeriod::ThisMonth);
    assert_eq!(EnergyPeriod::ThisMonth.prev(), EnergyPeriod::Days30);
    assert_eq!(EnergyPeriod::Days30.prev(), EnergyPeriod::Days7);
    assert_eq!(EnergyPeriod::Days7.prev(), EnergyPeriod::Today);
    assert_eq!(EnergyPeriod::Today.prev(), EnergyPeriod::LastMonth);
}

#[test]
fn today_is_the_local_day_at_hourly_steps() {
    let query = EnergyPeriod::Today.query(NOW, UTC);
    assert_eq!(query.from_ms, ms(20_711, 0, 0));
    // `now` cut to the minute, so the query of the same minute is the same query.
    assert_eq!(query.to_ms, ms(20_711, 14, 2));
    assert_eq!(query.step, Step::Hour);
}

#[test]
fn seven_and_thirty_days_include_today() {
    let seven = EnergyPeriod::Days7.query(NOW, UTC);
    // September 15 minus six days is September 9.
    assert_eq!(seven.from_ms, ms(20_705, 0, 0));
    assert_eq!(seven.to_ms, ms(20_711, 14, 2));
    assert_eq!(seven.step, Step::Day);

    let thirty = EnergyPeriod::Days30.query(NOW, UTC);
    // September 15 minus twenty-nine days is August 17.
    assert_eq!(thirty.from_ms, ms(20_682, 0, 0));
    assert_eq!(thirty.to_ms, ms(20_711, 14, 2));
    assert_eq!(thirty.step, Step::Day);
}

#[test]
fn this_month_starts_at_the_first_and_last_month_runs_to_it() {
    let this = EnergyPeriod::ThisMonth.query(NOW, UTC);
    assert_eq!(this.from_ms, ms(20_697, 0, 0));
    assert_eq!(this.to_ms, ms(20_711, 14, 2));
    assert_eq!(this.step, Step::Day);

    let last = EnergyPeriod::LastMonth.query(NOW, UTC);
    assert_eq!(last.from_ms, ms(20_666, 0, 0));
    assert_eq!(last.to_ms, ms(20_697, 0, 0));
    assert_eq!(last.step, Step::Day);
}

#[test]
fn a_positive_offset_shifts_the_day_boundaries() {
    // 22:30 UTC plus two hours is 00:30 on September 16: today's midnight is the evening of
    // the 15th.
    let now = ms(20_711, 22, 30);
    let query = EnergyPeriod::Today.query(now, PLUS_TWO);
    assert_eq!(query.from_ms, ms(20_711, 22, 0));
    assert_eq!(query.to_ms, ms(20_711, 22, 30));
}

#[test]
fn a_negative_offset_shifts_the_day_boundaries() {
    // 02:30 UTC minus five hours is 21:30 on September 14: today's midnight is 05:00 UTC.
    let now = ms(20_711, 2, 30);
    let query = EnergyPeriod::Today.query(now, MINUS_FIVE);
    assert_eq!(query.from_ms, ms(20_710, 5, 0));
    assert_eq!(query.to_ms, ms(20_711, 2, 30));
}

#[test]
fn the_query_is_stable_within_a_minute() {
    for period in [
        EnergyPeriod::Today,
        EnergyPeriod::Days7,
        EnergyPeriod::Days30,
        EnergyPeriod::ThisMonth,
    ] {
        assert_eq!(
            period.query(NOW, UTC),
            period.query(ms(20_711, 14, 2) + 59_000, UTC),
            "{period:?}"
        );
    }
}

#[test]
fn the_first_minute_of_a_day_or_a_month_is_not_an_empty_range() {
    // 00:00:30 on a Tuesday in the middle of the month: today's range would be empty.
    let first_minute = ms(20_711, 0, 0) + 30_000;
    let today = EnergyPeriod::Today.query(first_minute, UTC);
    assert_eq!(today.from_ms, ms(20_711, 0, 0));
    // The range takes one step ahead of the start instead of refusing.
    assert_eq!(today.to_ms, ms(20_711, 1, 0));

    // 00:00:30 on the first of the month: this month's range would be empty.
    let month_start = ms(20_697, 0, 0) + 30_000;
    let this = EnergyPeriod::ThisMonth.query(month_start, UTC);
    assert_eq!(this.from_ms, ms(20_697, 0, 0));
    assert_eq!(this.to_ms, ms(20_698, 0, 0));

    // Outside the first minute nothing changes.
    assert_eq!(
        EnergyPeriod::Today
            .query(ms(20_711, 0, 1) + 30_000, UTC)
            .to_ms,
        ms(20_711, 0, 1)
    );
}

#[test]
fn the_month_shifts_across_the_new_year() {
    let now = ms(20_463, 12, 0); // 2026-01-10
    let this = EnergyPeriod::ThisMonth.query(now, UTC);
    assert_eq!(this.from_ms, ms(20_454, 0, 0)); // 2026-01-01
    let last = EnergyPeriod::LastMonth.query(now, UTC);
    assert_eq!(last.from_ms, ms(20_423, 0, 0)); // 2025-12-01
    assert_eq!(last.to_ms, ms(20_454, 0, 0));
}

#[test]
fn the_month_shifts_across_leap_years() {
    // 2024 is a leap year: February runs to the 29th.
    let now = ms(19_792, 12, 0); // 2024-03-10
    let last = EnergyPeriod::LastMonth.query(now, UTC);
    assert_eq!(last.from_ms, ms(19_754, 0, 0)); // 2024-02-01
    assert_eq!(last.to_ms, ms(19_783, 0, 0)); // 2024-03-01
    // 2025 is not.
    let now = ms(20_157, 12, 0); // 2025-03-10
    let last = EnergyPeriod::LastMonth.query(now, UTC);
    assert_eq!(last.from_ms, ms(20_120, 0, 0)); // 2025-02-01
    assert_eq!(last.to_ms, ms(20_148, 0, 0)); // 2025-03-01
}

#[test]
fn a_dst_offset_change_moves_only_the_boundaries_it_crosses() {
    // A zone that moves from one to two hours east at 2026-03-28 01:00 UTC.
    let offset = |s: i64| if s < 1_774_659_600 { 3_600 } else { 7_200 };
    let now = ms(20_542, 12, 0); // 2026-03-30, after the change
    let this = EnergyPeriod::ThisMonth.query(now, offset);
    // March 1 was still one hour east: its midnight is 23:00 UTC on February 28.
    assert_eq!(this.from_ms, ms(20_512, 23, 0));
    assert_eq!(this.to_ms, ms(20_542, 12, 0));
    let seven = EnergyPeriod::Days7.query(now, offset);
    // March 24 at noon is still one hour east (the change is March 28): its midnight is
    // 23:00 UTC on March 23.
    assert_eq!(seven.from_ms, ms(20_535, 23, 0));
    assert_eq!(seven.to_ms, ms(20_542, 12, 0));
}

// ---- what the overlay draws ---------------------------------------------------------------

use super::app_tests::{RUNNING, cockpit, render_rows};
use crate::protocol::energy::EnergyHistoryDto;
use crate::tui::{EnergyAnswer, Fetch};
use serde_json::{Value, json};

/// Two days of measured days and an unmeasured third: 200 Wh, then 585 Wh, then nothing, with
/// one model that had the machine 20 h of the recorded day.
fn history(sources: &Value, currency: Option<&Value>) -> EnergyHistoryDto {
    let value = json!({
        "from_ms": 0,
        "to_ms": 172_800_000,
        "step": "1d",
        "now_ms": 172_800_000,
        "sources": sources,
        "currency": currency,
        "prices": [
            { "from_ms": 0, "per_kwh": 0.32 }
        ],
        "totals": {
            "cpu_wh": null,
            "gpu_wh": 785.0,
            "total_wh": 785.0,
            "total_cost": 0.2512,
            "recorded_s": 86_400,
            "cpu_s": 0,
            "gpu_s": 86_400,
            "span_s": 172_800
        },
        "buckets": [
            {
                "start_ms": 0,
                "end_ms": 86_400_000,
                "total_wh": 200.0,
                "total_cost": 0.064,
                "recorded_s": 86_400,
                "cpu_s": 0,
                "gpu_s": 86_400
            },
            {
                "start_ms": 86_400_000,
                "end_ms": 172_800_000,
                "total_wh": 585.0,
                "total_cost": 0.1872,
                "recorded_s": 86_400,
                "cpu_s": 0,
                "gpu_s": 86_400
            },
            {
                "start_ms": 172_800_000,
                "end_ms": 259_200_000,
                "recorded_s": 0,
                "cpu_s": 0,
                "gpu_s": 0
            }
        ],
        "owners": [
            {
                "kind": "model",
                "model": "example-27b-awq",
                "name": "Example 27B AWQ",
                "total_wh": 500.0,
                "total_cost": 0.16,
                "recorded_s": 72_000
            }
        ]
    });
    serde_json::from_value(value).unwrap()
}

/// The running fixture's cockpit with a period's history served and the overlay open on it.
/// The answer is daemon-shaped: it carries the query it was served for, and its end is the
/// daemon's — aligned up to the step, not the end the query asked for.
fn energy_cockpit(mut history: EnergyHistoryDto, tariff: bool) -> super::state::Cockpit {
    if !tariff {
        history.prices = Vec::new();
    }
    let mut body: Value = serde_json::from_str(RUNNING).unwrap();
    if !tariff {
        body["energy"]["tariff"] = Value::Null;
    }
    let mut cockpit = cockpit(&body.to_string());
    let asked = EnergyPeriod::Days7.query(cockpit.vm.now_ms, crate::platform::local_offset);
    history.from_ms = asked.from_ms;
    history.to_ms = super::energy::aligned_end(&asked, crate::platform::local_offset);
    history.step = asked.step;
    history.now_ms = cockpit.vm.now_ms;
    cockpit.vm.energy_history = Fetch::Loaded(EnergyAnswer { asked, history });
    cockpit.overlay = super::state::Overlay::Energy(EnergyPeriod::Days7);
    cockpit
}

#[test]
fn the_energy_overlay_prices_the_period_and_names_the_owners() {
    let both = json!({ "cpu": "hwmon", "gpu": "counter" });
    let cockpit = energy_cockpit(history(&both, Some(&json!("EUR"))), true);
    let screen = render_rows(&cockpit, 120, 40).join("\n");
    // The tabs, the summary and the coverage, priced at the tariff in force.
    assert!(screen.contains("7 days"), "{screen}");
    assert!(
        screen.contains("today") && screen.contains("30 days") && screen.contains("this month"),
        "{screen}"
    );
    assert!(screen.contains("per day, total"), "{screen}");
    assert!(
        screen.contains("GPU 785 Wh") && screen.contains("Total 785 Wh €0.25"),
        "{screen}"
    );
    assert!(screen.contains("CPU —"), "{screen}");
    let coverage = screen
        .lines()
        .find(|line| line.contains("measured 1 d 0 h of 2 d 0 h"))
        .expect("the coverage line");
    // The price is the period's own, from the step that stands at the period's start: no
    // "since", and the number as the file holds it.
    assert!(coverage.contains("price €0.32/kWh"), "{coverage}");
    assert!(!coverage.contains("since"), "{coverage}");
    // The buckets: the two measured days with their bars and figures, the gap as words.
    assert!(
        screen.contains("200 Wh") && screen.contains("€0.06"),
        "{screen}"
    );
    assert!(
        screen.contains("585 Wh") && screen.contains("€0.19"),
        "{screen}"
    );
    assert!(screen.contains('█'), "{screen}");
    assert!(screen.contains("not measured"), "{screen}");
    // The owners, with their share of the energy and their hours, models only.
    assert!(
        screen.contains("by model, while loaded (estimate)"),
        "{screen}"
    );
    assert!(screen.contains("Example 27B AWQ"), "{screen}");
    assert!(
        screen.contains("€0.16") && screen.contains("64 %") && screen.contains("20 h"),
        "{screen}"
    );
}

#[test]
fn without_a_tariff_the_energy_overlay_keeps_its_energy_and_drops_the_money() {
    let both = json!({ "cpu": "hwmon", "gpu": "counter" });
    let cockpit = energy_cockpit(history(&both, None), false);
    let screen = render_rows(&cockpit, 120, 40).join("\n");
    assert!(!screen.contains('€'), "{screen}");
    // The energy stays, whole, and so do the owner's share and hours.
    assert!(screen.contains("GPU 785 Wh"), "{screen}");
    assert!(
        screen.contains("200 Wh") && screen.contains("585 Wh"),
        "{screen}"
    );
    assert!(screen.contains("not measured"), "{screen}");
    assert!(
        screen.contains("Example 27B AWQ") && screen.contains("64 %"),
        "{screen}"
    );
}

#[test]
fn the_energy_overlay_says_which_source_is_missing() {
    let neither = json!({});
    let cockpit = energy_cockpit(history(&neither, Some(&json!("EUR"))), true);
    let screen = render_rows(&cockpit, 120, 40).join("\n");
    assert!(screen.contains("this PC reports no CPU power"), "{screen}");
    assert!(screen.contains("this PC reports no GPU power"), "{screen}");
    // Only the CPU is missing: only that note.
    let gpu = json!({ "gpu": "counter" });
    let cockpit = energy_cockpit(history(&gpu, Some(&json!("EUR"))), true);
    let screen = render_rows(&cockpit, 120, 40).join("\n");
    assert!(screen.contains("this PC reports no CPU power"), "{screen}");
    assert!(!screen.contains("GPU power"), "{screen}");
}

#[test]
fn the_energy_overlay_fits_the_smallest_terminal_with_bar_and_figures_together() {
    let both = json!({ "cpu": "hwmon", "gpu": "counter" });
    let cockpit = energy_cockpit(history(&both, Some(&json!("EUR"))), true);
    // 60x16 is the smallest terminal the TUI draws for.
    let screen = render_rows(&cockpit, 60, 16).join("\n");
    let line = screen
        .lines()
        .find(|line| line.contains("€0.06"))
        .expect("the cost stays");
    assert!(line.contains("200 Wh") && line.contains('█'), "{line}");
}

#[test]
fn a_price_that_begins_in_the_period_says_when() {
    let both = json!({ "cpu": "hwmon", "gpu": "counter" });
    let mut cockpit = energy_cockpit(history(&both, Some(&json!("EUR"))), true);
    // The price began in the period, not at its start.
    if let Fetch::Loaded(mut served) =
        std::mem::replace(&mut cockpit.vm.energy_history, Fetch::NotFetched)
    {
        served.history.prices = vec![PriceStepDto {
            from_ms: served.history.from_ms + 86_400_000,
            per_kwh: 0.32,
        }];
        cockpit.vm.energy_history = Fetch::Loaded(served);
    }
    let screen = render_rows(&cockpit, 120, 40).join("\n");
    let coverage = screen
        .lines()
        .find(|line| line.contains("measured"))
        .expect("the coverage line");
    assert!(coverage.contains("price €0.32/kWh since"), "{coverage}");
}

#[test]
fn a_period_that_saw_a_price_change_names_both_prices() {
    let both = json!({ "cpu": "hwmon", "gpu": "counter" });
    let mut cockpit = energy_cockpit(history(&both, Some(&json!("EUR"))), true);
    // The price stood at the period's start, then changed inside it.
    if let Fetch::Loaded(mut served) =
        std::mem::replace(&mut cockpit.vm.energy_history, Fetch::NotFetched)
    {
        served.history.prices = vec![
            PriceStepDto {
                from_ms: served.history.from_ms,
                per_kwh: 0.28,
            },
            PriceStepDto {
                from_ms: served.history.from_ms + 86_400_000,
                per_kwh: 0.35,
            },
        ];
        cockpit.vm.energy_history = Fetch::Loaded(served);
    }
    let screen = render_rows(&cockpit, 120, 40).join("\n");
    let coverage = screen
        .lines()
        .find(|line| line.contains("measured"))
        .expect("the coverage line");
    assert!(
        coverage.contains("price from €0.28 to €0.35/kWh"),
        "{coverage}"
    );
}

#[test]
fn an_older_daemon_gets_one_sentence_and_no_fetch() {
    // The build before the energy component: no history, and nothing to fetch.
    let mut value: Value = serde_json::from_str(RUNNING).unwrap();
    value["energy"] = Value::Null;
    let mut cockpit = cockpit(&value.to_string());
    assert!(cockpit.vm.energy.is_none());
    cockpit.overlay = super::state::Overlay::Energy(EnergyPeriod::Today);
    assert!(
        cockpit.refresh_interest().energy.is_none(),
        "the worker must not poll the endpoint that answers 404"
    );
    let screen = render_rows(&cockpit, 120, 40).join("\n");
    assert!(
        screen.contains("this background service keeps no energy history yet"),
        "{screen}"
    );
    assert!(!screen.contains("loading"), "{screen}");
}

/// The daemon answers an open period with the end aligned up to the step, so the answer's
/// bounds never match the request. It is still the answer for the open period: the query it
/// was asked for, carried with it, is what the overlay compares against.
#[test]
fn a_daemon_shaped_answer_is_shown_not_loading() {
    let both = json!({ "cpu": "hwmon", "gpu": "counter" });
    let cockpit = energy_cockpit(history(&both, Some(&json!("EUR"))), true);
    let answer = cockpit
        .vm
        .energy_history
        .loaded()
        .expect("the helper serves an answer");
    let asked = EnergyPeriod::Days7.query(cockpit.vm.now_ms, crate::platform::local_offset);
    assert_eq!(answer.asked, asked);
    assert!(
        answer.history.to_ms > asked.to_ms,
        "the daemon aligns the end up to the step"
    );
    let screen = render_rows(&cockpit, 120, 40).join("\n");
    assert!(!screen.contains("loading the history"), "{screen}");
    assert!(screen.contains("per day, total"), "{screen}");
}

#[test]
fn the_same_period_a_minute_ago_stays_on_the_screen_while_it_refreshes() {
    let both = json!({ "cpu": "hwmon", "gpu": "counter" });
    let mut cockpit = energy_cockpit(history(&both, Some(&json!("EUR"))), true);
    let now_ms = cockpit.vm.now_ms;
    let Fetch::Loaded(answer) = &mut cockpit.vm.energy_history else {
        panic!("the helper serves an answer");
    };
    // The answer was asked for a minute ago; the minute rolled and the refetch has not landed.
    answer.asked = EnergyPeriod::Days7.query(now_ms - 60_000, crate::platform::local_offset);
    let screen = render_rows(&cockpit, 120, 40).join("\n");
    assert!(!screen.contains("loading the history"), "{screen}");
    assert!(screen.contains("per day, total"), "{screen}");
}

#[test]
fn an_answer_of_another_period_is_no_answer_until_the_fetch_returns() {
    let both = json!({ "cpu": "hwmon", "gpu": "counter" });
    let mut cockpit = energy_cockpit(history(&both, Some(&json!("EUR"))), true);
    // The answer of the period before, still on the screen under the open period's label:
    // it was fetched for another period's query.
    let mut stale = history(&both, Some(&json!("EUR")));
    let asked = EnergyPeriod::Today.query(cockpit.vm.now_ms, crate::platform::local_offset);
    stale.from_ms = asked.from_ms;
    stale.to_ms = super::energy::aligned_end(&asked, crate::platform::local_offset);
    stale.step = asked.step;
    stale.now_ms = cockpit.vm.now_ms;
    cockpit.vm.energy_history = Fetch::Loaded(EnergyAnswer {
        asked,
        history: stale,
    });
    let screen = render_rows(&cockpit, 120, 40).join("\n");
    assert!(screen.contains("loading the history…"), "{screen}");
    assert!(!screen.contains("per day, total"), "{screen}");
}

#[test]
fn the_tabs_drop_whole_when_the_pop_up_is_narrow() {
    let both = json!({ "cpu": "hwmon", "gpu": "counter" });
    let cockpit = energy_cockpit(history(&both, Some(&json!("EUR"))), true);
    // Wide enough: every tab.
    let wide = render_rows(&cockpit, 120, 40).join("\n");
    assert!(wide.contains("last month"), "{wide}");
    // Narrow: the far tab drops as a whole word, not into a dangling dot.
    let narrow = render_rows(&cockpit, 60, 40).join("\n");
    let tabs = narrow
        .lines()
        .find(|line| line.contains("today") && line.contains("7 days"))
        .expect("the tab row");
    assert!(!tabs.trim_end().ends_with('·'), "{tabs}");
    assert!(!narrow.contains("last month"), "{narrow}");
}

#[test]
fn the_total_keeps_its_place_when_the_summary_line_is_narrow() {
    let both = json!({ "cpu": "hwmon", "gpu": "counter" });
    let cockpit = energy_cockpit(history(&both, Some(&json!("EUR"))), true);
    // 60 columns: the parts may fall away, the total stays.
    let narrow = render_rows(&cockpit, 60, 40).join("\n");
    let summary = narrow
        .lines()
        .find(|line| line.contains("7 days") && line.contains("CPU"))
        .expect("the summary line");
    assert!(summary.contains("Total"), "{summary}");
    // 90 columns: everything.
    let wide = render_rows(&cockpit, 90, 40).join("\n");
    let summary = wide
        .lines()
        .find(|line| line.contains("7 days") && line.contains("CPU"))
        .expect("the summary line");
    assert!(
        summary.contains("GPU 785 Wh") && summary.contains("Total 785 Wh"),
        "{summary}"
    );
}

#[test]
fn the_bottom_key_does_not_trap_the_energy_scroll() {
    let both = json!({ "cpu": "hwmon", "gpu": "counter" });
    let mut cockpit = energy_cockpit(history(&both, Some(&json!("EUR"))), true);
    let key = |code: KeyCode| KeyEvent::new(code, KeyModifiers::NONE);
    // G jumps to the bottom: the scroll lands on the last bucket, not beyond it.
    assert_eq!(
        cockpit.handle_key(key(KeyCode::Char('G'))),
        super::state::Effect::None
    );
    assert_eq!(cockpit.energy_scroll, 2);
    // And an up key reaches it back.
    assert_eq!(
        cockpit.handle_key(key(KeyCode::Char('k'))),
        super::state::Effect::None
    );
    assert_eq!(cockpit.energy_scroll, 1);
}
