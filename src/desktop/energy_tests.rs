//! The core's read of the energy ledger (`GET /energy/history`) and the hand-over of an older
//! price to the daemon's tariff, against the fake daemon. The subject is a Unix socket, so this
//! module is gated to Unix.

use super::core::DesktopCore;
use super::core_tests::attach;
use super::daemon_fixture_tests::{
    Answers, FakeDaemon, Harness, RecordingSink, dashboard_document, quick_paces,
};
use super::dashboard::DashboardView;
use super::energy::{EnergyHistory, EnergyQuery, EnergyStep};
use super::energy_handover::Handover;
use super::prefs::{self, PrefsCell};
use crate::sync::LockExt;
use crate::testkit::{PATIENCE, TempDir, wait_until};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The daemon's own golden of a priced range: the document the daemon's tests pin.
const DAY: &str = include_str!("../../tests/fixtures/protocol/energy-history-day.json");
/// The daemon's own golden of a range with nothing in it.
const EMPTY: &str = include_str!("../../tests/fixtures/protocol/energy-history-empty.json");

const NO_ROUTE: &[u8] =
    b"HTTP/1.1 404 Not Found\r\nContent-Length: 21\r\n\r\n{\"error\":\"not found\"}";

fn query(step: EnergyStep) -> EnergyQuery {
    EnergyQuery {
        from_ms: 1_793_491_200_000,
        to_ms: 1_793_512_800_000,
        step,
    }
}

fn serving(body: &str) -> Answers {
    Answers {
        energy_history: body.to_owned(),
        shutdown_closes: true,
        ..Answers::up()
    }
}

#[test]
fn the_core_reads_a_range_from_the_ledgers_route_and_keeps_every_figure() {
    let harness = Harness::new("energy-read");
    let (core, fake, _sink) = attach(&harness, serving(DAY));

    let history = core
        .energy_history(&query(EnergyStep::Hour))
        .expect("the route answers");

    let request = fake
        .requests()
        .into_iter()
        .find(|request| request.starts_with("GET /energy/history"))
        .expect("the fake saw the read");
    assert!(
        request.starts_with(
            "GET /energy/history?from_ms=1793491200000&to_ms=1793512800000&step=1h HTTP/1.1"
        ),
        "{request}"
    );
    assert!(
        request.contains("X-Inference-Brain-Client: gui-poll"),
        "a page that asks every minute stays out of the request history: {request}"
    );
    assert_eq!(history.step, "1h");
    assert_eq!(history.sources.cpu.as_deref(), Some("hwmon"));
    assert_eq!(history.currency.as_deref(), Some("EUR"));
    assert_eq!(history.prices.len(), 2);
    assert_eq!(history.totals.figures.total_wh, Some(720.0));
    assert_eq!(history.totals.figures.total_cost, Some(0.2253));
    assert_eq!(history.totals.span_s, 19_800);
    assert!(!history.buckets.is_empty() && !history.owners.is_empty());
    core.quit(Duration::from_secs(5)).expect("quit");
}

#[test]
fn what_the_daemon_wrote_is_what_the_window_reads_nothing_added_and_nothing_lost() {
    let harness = Harness::new("energy-wire");
    for golden in [DAY, EMPTY] {
        let (core, _fake, _sink) = attach(&harness, serving(golden));

        let history = core
            .energy_history(&query(EnergyStep::Hour))
            .expect("the route answers");

        let wanted: Value = serde_json::from_str(golden).expect("the golden");
        assert_eq!(
            serde_json::to_value(&history).expect("the answer serializes"),
            wanted,
            "the twin types are the daemon's document, key for key"
        );
        core.quit(Duration::from_secs(5)).expect("quit");
    }
}

#[test]
fn a_part_nobody_measured_stays_unknown_and_is_never_a_zero() {
    let harness = Harness::new("energy-null");
    let body = json!({
        "from_ms": 0, "to_ms": 3_600_000, "step": "1h", "now_ms": 3_600_000,
        "sources": {"cpu": null, "gpu": "counter"}, "currency": null, "prices": [],
        "totals": {"cpu_wh": null, "gpu_wh": 12.5, "total_wh": 12.5, "cpu_cost": null,
                   "gpu_cost": null, "total_cost": null, "recorded_s": 60, "cpu_s": 0,
                   "gpu_s": 60, "span_s": 3600},
        "buckets": [], "owners": []
    });
    let (core, _fake, _sink) = attach(&harness, serving(&body.to_string()));

    let history = core
        .energy_history(&query(EnergyStep::Hour))
        .expect("reads");

    assert_eq!(history.totals.figures.cpu_wh, None);
    assert_eq!(history.totals.figures.total_cost, None, "no price, no cost");
    assert_eq!(history.sources.cpu, None);
    let written = serde_json::to_value(&history).expect("serializes");
    assert_eq!(written["totals"]["cpu_wh"], Value::Null);
    core.quit(Duration::from_secs(5)).expect("quit");
}

#[test]
fn a_document_that_states_only_some_keys_reads_the_rest_as_nothing() {
    let harness = Harness::new("energy-partial");
    let (core, _fake, _sink) = attach(&harness, serving(r#"{"step":"1d","now_ms":5}"#));

    let history = core.energy_history(&query(EnergyStep::Day)).expect("reads");

    assert_eq!(history.step, "1d");
    assert_eq!(history.now_ms, 5);
    assert_eq!(
        history,
        EnergyHistory {
            step: "1d".into(),
            now_ms: 5,
            ..EnergyHistory::default()
        }
    );
    core.quit(Duration::from_secs(5)).expect("quit");
}

#[test]
fn a_daemon_without_the_route_is_refused_with_the_route_in_the_words() {
    let harness = Harness::new("energy-404");
    let answers = Answers {
        energy_history_raw: Some(NO_ROUTE.to_vec()),
        shutdown_closes: true,
        ..Answers::up()
    };
    let (core, _fake, _sink) = attach(&harness, answers);

    let words = core
        .energy_history(&query(EnergyStep::Hour))
        .expect_err("a 404 is an error")
        .to_string();

    assert!(words.contains("/energy/history"), "{words}");
    assert!(
        !words.contains(&harness.socket.display().to_string()),
        "the words name no socket of this machine: {words}"
    );
    core.quit(Duration::from_secs(5)).expect("quit");
}

#[test]
fn every_step_has_its_word_on_the_wire_and_in_the_query() {
    for (step, word) in [
        (EnergyStep::TenSeconds, "10s"),
        (EnergyStep::Minute, "1m"),
        (EnergyStep::FiveMinutes, "5m"),
        (EnergyStep::Hour, "1h"),
        (EnergyStep::Day, "1d"),
        (EnergyStep::Month, "1mo"),
    ] {
        assert_eq!(step.as_str(), word);
        assert_eq!(serde_json::to_value(step).unwrap(), json!(word));
        assert_eq!(
            serde_json::from_value::<EnergyStep>(json!(word)).unwrap(),
            step
        );
    }
    assert!(serde_json::from_value::<EnergyStep>(json!("2h")).is_err());
    assert!(
        serde_json::from_str::<EnergyQuery>(r#"{"from_ms":1,"to_ms":2,"step":"1h","x":1}"#).is_ok(),
        "the window's extra keys are not the core's concern"
    );
}

// --- the hand-over of an older price -------------------------------------------------------------

/// A dashboard with an `energy` component: `tariff` and the persistence status.
fn dashboard_with_energy(tariff: &Value, status: &str) -> String {
    let mut document: Value = serde_json::from_str(&dashboard_document("full")).expect("document");
    document["energy"] = json!({
        "tariff": tariff,
        "sources": {"cpu": "hwmon", "gpu": "counter"},
        "persistence": {"status": status, "error": null},
        "recorded_since_ms": null,
    });
    document.to_string()
}

fn handing_over(tariff: &Value, status: &str) -> Answers {
    Answers {
        dashboards: vec![dashboard_with_energy(tariff, status)],
        shutdown_closes: true,
        ..Answers::up()
    }
}

const OLD_PRICE: &str =
    "wizard_done = true\nenergy_price = 0.32\nenergy_currency = \"CHF\"\nfuture = 1\n";

fn start(harness: &Harness, answers: Answers) -> (DesktopCore, FakeDaemon) {
    std::fs::write(harness.prefs_path(), OLD_PRICE).expect("an older ui.toml");
    let fake = FakeDaemon::serving(harness, answers);
    let sink = RecordingSink::shared();
    let core = harness
        .start_at(harness.options(), quick_paces(), &sink)
        .expect("the core starts");
    (core, fake)
}

fn ui_toml(harness: &Harness) -> toml::Table {
    std::fs::read_to_string(harness.prefs_path())
        .expect("ui.toml")
        .parse()
        .expect("TOML")
}

fn tariff_posts(fake: &FakeDaemon) -> Vec<String> {
    fake.requests()
        .into_iter()
        .filter(|request| request.starts_with("POST /energy/tariff"))
        .collect()
}

#[test]
fn an_older_price_goes_to_the_daemon_once_and_then_leaves_ui_toml() {
    let harness = Harness::new("energy-handover");
    let (core, fake) = start(&harness, handing_over(&Value::Null, "writable"));

    wait_until("the key to leave ui.toml", PATIENCE, || {
        !ui_toml(&harness).contains_key("energy_price")
    });
    fake.wait_for_polls(3);

    let posts = tariff_posts(&fake);
    assert_eq!(
        posts.len(),
        1,
        "once per core, not once per poll: {posts:?}"
    );
    let body: Value = serde_json::from_str(posts[0].split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(
        body,
        json!({"per_kwh": 0.32, "currency": "CHF", "applies": "whole_history", "if_absent": true})
    );
    let table = ui_toml(&harness);
    assert!(!table.contains_key("energy_currency"), "{table:?}");
    assert_eq!(
        table["wizard_done"].as_bool(),
        Some(true),
        "the other keys stay"
    );
    assert_eq!(
        table["future"].as_integer(),
        Some(1),
        "a key of a newer build stays"
    );
    assert_eq!(core.prefs().energy_price, None);
    core.quit(Duration::from_secs(5)).expect("quit");
}

#[test]
fn an_older_price_the_daemon_refused_stays_for_the_next_start() {
    let harness = Harness::new("energy-handover-500");
    let mut answers = handing_over(&Value::Null, "writable");
    answers.tariff_raw = Some(
        b"HTTP/1.1 500 Error\r\nContent-Length: 38\r\n\r\n{\"error\":\"x\",\"code\":\"tariff_not_saved\"}"
            .to_vec(),
    );
    let (core, fake) = start(&harness, answers);

    fake.wait_for_polls(3);

    assert_eq!(tariff_posts(&fake).len(), 1, "one try per core");
    assert!(ui_toml(&harness).contains_key("energy_price"));
    assert!(core.prefs().energy_price.is_some());
    core.quit(Duration::from_secs(5)).expect("quit");
}

#[test]
fn a_daemon_that_has_a_price_is_sent_nothing_and_the_older_price_is_dropped() {
    let harness = Harness::new("energy-handover-priced");
    let tariff = json!({"per_kwh": 0.4, "currency": "EUR", "since_ms": 0});
    let (core, fake) = start(&harness, handing_over(&tariff, "writable"));

    wait_until("the key to leave ui.toml", PATIENCE, || {
        !ui_toml(&harness).contains_key("energy_price")
    });
    fake.wait_for_polls(2);

    assert!(tariff_posts(&fake).is_empty(), "{:?}", fake.requests());
    core.quit(Duration::from_secs(5)).expect("quit");
}

#[test]
fn a_daemon_that_cannot_keep_a_price_is_not_given_one() {
    let harness = Harness::new("energy-handover-memory");
    let (core, fake) = start(&harness, handing_over(&Value::Null, "memory_only"));

    fake.wait_for_polls(3);

    assert!(tariff_posts(&fake).is_empty(), "{:?}", fake.requests());
    assert!(ui_toml(&harness).contains_key("energy_price"));
    core.quit(Duration::from_secs(5)).expect("quit");
}

#[test]
fn a_daemon_of_an_older_build_with_no_energy_component_is_waited_for() {
    let harness = Harness::new("energy-handover-old-daemon");
    let (core, fake) = start(
        &harness,
        Answers {
            shutdown_closes: true,
            ..Answers::up()
        },
    );

    fake.wait_for_polls(3);

    assert!(tariff_posts(&fake).is_empty());
    assert!(ui_toml(&harness).contains_key("energy_price"));
    core.quit(Duration::from_secs(5)).expect("quit");
}

#[test]
fn the_window_cannot_write_the_price_back_through_its_preferences() {
    let harness = Harness::new("energy-prefs-door");
    let (core, fake) = start(&harness, handing_over(&Value::Null, "writable"));
    wait_until("the key to leave ui.toml", PATIENCE, || {
        !ui_toml(&harness).contains_key("energy_price")
    });
    fake.wait_for_polls(1);
    // the window still holds the preferences it read at its start, price included
    let stale = super::prefs::UiPrefs {
        energy_price: super::energy_price::PricePerKwh::new(0.32).ok(),
        theme: super::prefs::Theme::Light,
        ..super::prefs::UiPrefs::default()
    };

    core.set_prefs(stale).expect("the preferences are written");

    let table = ui_toml(&harness);
    assert_eq!(
        table["theme"].as_str(),
        Some("light"),
        "the change itself is kept"
    );
    assert!(!table.contains_key("energy_price"), "{table:?}");
    assert_eq!(core.prefs().energy_price, None);
    core.quit(Duration::from_secs(5)).expect("quit");
}

// --- the hand-over, offered one dashboard at a time, and what it tells the log ----------------------

/// The lines the hand-overs of these tests said; each test names its own price, so they do not mix.
static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn say(line: &str) {
    LINES.lock_recover().push(line.to_owned());
}

fn said(price: &str) -> Vec<String> {
    LINES
        .lock_recover()
        .iter()
        .filter(|line| line.contains(&format!("price {price} ")))
        .cloned()
        .collect()
}

/// A hand-over over `harness`'s fake daemon for a `ui.toml` at `path` that holds `price`.
fn handing(harness: &Harness, path: &std::path::Path, price: &str) -> (Handover, Arc<PrefsCell>) {
    std::fs::write(
        path,
        format!("theme = \"light\"\nenergy_price = {price}\nenergy_currency = \"CHF\"\n"),
    )
    .expect("an older ui.toml");
    let cell = Arc::new(PrefsCell::new(prefs::load(path).0));
    let over = Handover::saying(&harness.socket, path.to_path_buf(), Arc::clone(&cell), say);
    (over, cell)
}

fn dashboard(tariff: &Value, status: &str) -> DashboardView {
    DashboardView::from_body(&dashboard_with_energy(tariff, status)).expect("a dashboard")
}

#[test]
fn the_first_client_to_hand_over_wins_and_a_later_one_sends_nothing_and_keeps_no_old_key() {
    let harness = Harness::new("energy-first-wins");
    let fake = FakeDaemon::serving(&harness, handing_over(&Value::Null, "writable"));
    let other = TempDir::new("energy-first-wins-other");
    let (first, first_cell) = handing(&harness, &other.join("ui.toml"), "0.27");

    first.offer(&dashboard(&Value::Null, "writable"));

    assert_eq!(
        tariff_posts(&fake).len(),
        1,
        "the first client's price went to the daemon"
    );
    assert_eq!(first_cell.get().energy_price, None);
    assert!(
        said("0.27")
            .iter()
            .any(|line| line.contains("was handed over")),
        "{:?}",
        said("0.27")
    );

    // the daemon has a price now; a second client, with a price of its own, finds it
    let tariff = json!({"per_kwh": 0.27, "currency": "CHF", "since_ms": 0});
    let later = TempDir::new("energy-first-wins-later");
    let (second, second_cell) = handing(&harness, &later.join("ui.toml"), "0.26");
    second.offer(&dashboard(&tariff, "writable"));

    assert_eq!(
        tariff_posts(&fake).len(),
        1,
        "a later client never overwrites the daemon's price"
    );
    assert_eq!(
        second_cell.get().energy_price,
        None,
        "it drops its own old price"
    );
    let file = std::fs::read_to_string(later.join("ui.toml")).expect("ui.toml");
    assert!(
        !file.contains("energy_price") && file.contains("theme"),
        "{file}"
    );
    assert!(
        said("0.26")
            .iter()
            .any(|line| line
                .contains("was not handed over: the background service already has a price")),
        "the drop is in the log, with the value: {:?}",
        said("0.26")
    );
}

#[test]
fn a_price_the_daemon_refused_is_told_in_the_log_and_stays() {
    let harness = Harness::new("energy-handover-refused-log");
    let mut answers = handing_over(&Value::Null, "writable");
    answers.tariff_raw = Some(b"HTTP/1.1 500 Error\r\nContent-Length: 2\r\n\r\n{}".to_vec());
    let _fake = FakeDaemon::serving(&harness, answers);
    let dir = TempDir::new("energy-handover-refused-log-file");
    let (over, cell) = handing(&harness, &dir.join("ui.toml"), "0.24");

    over.offer(&dashboard(&Value::Null, "writable"));

    assert_eq!(cell.get().energy_price.map(|price| price.get()), Some(0.24));
    assert!(
        said("0.24").iter().any(|line| line.contains("stays")),
        "{:?}",
        said("0.24")
    );
}

#[test]
fn a_price_that_cannot_be_kept_yet_waits_and_says_nothing() {
    let harness = Harness::new("energy-handover-waits-log");
    let fake = FakeDaemon::serving(&harness, handing_over(&Value::Null, "memory_only"));
    let dir = TempDir::new("energy-handover-waits-log-file");
    let (over, cell) = handing(&harness, &dir.join("ui.toml"), "0.23");

    over.offer(&dashboard(&Value::Null, "memory_only"));

    assert!(tariff_posts(&fake).is_empty());
    assert!(cell.get().energy_price.is_some());
    assert!(said("0.23").is_empty());
    // and it still decides when the ledger can keep it
    over.offer(&dashboard(&Value::Null, "writable"));
    assert_eq!(tariff_posts(&fake).len(), 1);
}

#[test]
fn a_theme_chosen_while_the_price_is_taken_out_is_kept_and_the_price_does_not_come_back() {
    let harness = Harness::new("energy-handover-race");
    let _fake = FakeDaemon::serving(&harness, handing_over(&Value::Null, "writable"));
    let dir = TempDir::new("energy-handover-race-file");
    let path = dir.join("ui.toml");
    let (over, cell) = handing(&harness, &path, "0.22");
    let window = {
        let (cell, path) = (Arc::clone(&cell), path.clone());
        std::thread::spawn(move || {
            // what the core's `set_prefs` does for the window: the price keys stay the core's own
            for _ in 0..40 {
                cell.change(&path, |current| super::prefs::UiPrefs {
                    theme: super::prefs::Theme::Dark,
                    energy_price: current.energy_price,
                    energy_currency: current.energy_currency,
                    ..current
                })
                .expect("written");
            }
        })
    };

    over.offer(&dashboard(&Value::Null, "writable"));
    window.join().expect("no panic");

    let (read, _) = prefs::load(&path);
    assert_eq!(read.energy_price, None, "the price is not written back");
    assert_eq!(
        read.theme,
        super::prefs::Theme::Dark,
        "the theme is not lost"
    );
    assert_eq!(cell.get(), read);
}
