//! The pop-ups: the model picker, tune (modes, the electricity price, the context probe),
//! debug, the confirmation box, and the keys that open, drive and close them.

use super::app::{LateReply, apply, collect_action, install_panic_hook_with, sync_interest};
use super::app_tests::{
    CRASHED, FIXTURES, IDLE, LENT, LOADING, RUNNING, RUNNING_READY, cockpit, fresh, now_at, render,
    render_rows,
};
use super::colors::{ColorChoice, ModeChoice, Slot};
use super::layout::is_too_small;
use super::model::{Logs, Phase, ViewModel};
use super::state::{
    Cockpit, DebugTab, Effect, Overlay, PickerSort, SettingsRow, ToastKind, TuneTab,
};
use super::theme::{Family, Mode};
use super::view::wrap_words;
use crate::protocol::models::RuntimeModeProfile;
use crate::protocol::requests::ProbeProfile;
use crate::tui::error::failure_with_text;
use crate::tui::{ActionWorker, DashboardData, Fetch, PendingAction, RefreshInterest};
use crate::units::saturating_u16_from_usize;
use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::style::Color;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn ch(c: char) -> KeyEvent {
    key(KeyCode::Char(c))
}

/// Presses `letters` one after the other and returns what the last one asked for.
pub(super) fn press(cockpit: &mut Cockpit, letters: &str) -> Effect {
    let mut effect = Effect::None;
    for letter in letters.chars() {
        effect = cockpit.handle_key(ch(letter));
    }
    effect
}

pub(super) fn enter(cockpit: &mut Cockpit) -> Effect {
    cockpit.handle_key(key(KeyCode::Enter))
}

pub(super) fn escape(cockpit: &mut Cockpit) -> Effect {
    cockpit.handle_key(key(KeyCode::Esc))
}

fn tab(cockpit: &mut Cockpit) {
    cockpit.handle_key(key(KeyCode::Tab));
}

fn tweaked(body: &str, edit: impl FnOnce(&mut Value)) -> Cockpit {
    let mut value: Value = serde_json::from_str(body).expect("a fixture is valid JSON");
    edit(&mut value);
    cockpit(&value.to_string())
}

/// Takes a snapshot of `body` with the raw logs and control calls the pop-up tabs fetch.
pub(super) fn ingest_fetched(
    cockpit: &mut Cockpit,
    body: &str,
    at_ms: u64,
    logs: Option<&Value>,
    requests: Option<&Value>,
) {
    let mut data = DashboardData::from_dashboard(body);
    if let Some(logs) = logs {
        data.raw_logs = Fetch::Loaded(logs.clone());
    }
    if let Some(requests) = requests {
        data.requests = Fetch::Loaded(requests.clone());
    }
    cockpit.ingest(data, now_at(at_ms));
}

fn row_with<'a>(rows: &'a [String], needle: &str) -> &'a str {
    rows.iter()
        .find(|row| row.contains(needle))
        .unwrap_or_else(|| panic!("no row with {needle:?} in\n{}", rows.join("\n")))
}

/// The row of the open pop-up (they are the only ones with a border) that has `needle`.
fn popup_row<'a>(rows: &'a [String], needle: &str) -> &'a str {
    rows.iter()
        .find(|row| row.contains(needle) && row.contains('│'))
        .unwrap_or_else(|| panic!("no pop-up row with {needle:?} in\n{}", rows.join("\n")))
}

/// The words of a pop-up row, between its borders.
fn cells(row: &str) -> Vec<&str> {
    let start = row.find('│').map_or(0, |at| at + '│'.len_utf8());
    let end = row.rfind('│').unwrap_or(row.len());
    row[start..end.max(start)].split_whitespace().collect()
}

/// The idle fixture where the model used last is the one that sorts last by name, so the
/// picker's first row is not the model idle would load.
fn idle_flash_body() -> String {
    let mut value: Value = serde_json::from_str(IDLE).unwrap();
    let models = value["models"]["models"].as_array_mut().unwrap();
    let flash = models
        .iter_mut()
        .find(|model| model["key"] == "example-flash-262k")
        .unwrap();
    flash["performance_history"]["history"]["last_used_ms"] = json!(1_893_499_201_000_u64);
    value.to_string()
}

fn idle_with_flash_last() -> Cockpit {
    cockpit(&idle_flash_body())
}

/// The text of the open confirmation box: its rows between the borders, joined by spaces.
pub(super) fn box_text(cockpit: &Cockpit) -> String {
    let rows = render_rows(cockpit, 105, 40);
    let top = rows
        .iter()
        .position(|row| row.contains("╭ Confirm"))
        .unwrap();
    let bottom = rows[top..]
        .iter()
        .position(|row| row.contains('╰'))
        .unwrap()
        + top;
    rows[top + 1..bottom]
        .iter()
        .flat_map(|row| cells(row))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The lent fixture once every lease has ended: nobody holds the GPU, the model waits for
/// the card to settle.
fn waiting_for_the_card() -> Cockpit {
    tweaked(LENT, |value| {
        value["status"]["lease"] = json!({
            "holders": [],
            "resume": {"model": "example-27b-awq", "need_mib": 30_000, "free_mib": 900}
        });
    })
}

fn with_holders(names: &[&str]) -> Cockpit {
    tweaked(LENT, |value| {
        let holders = value["status"]["lease"]["holders"].as_array_mut().unwrap();
        holders.clear();
        for (index, name) in names.iter().enumerate() {
            holders.push(json!({
                "id": format!("l{index}"), "holder": name, "pid": 100 + index,
                "reason": null, "since_ms": 1_893_498_600_000_u64
            }));
        }
    })
}

fn names(cockpit: &Cockpit) -> Vec<String> {
    cockpit
        .picker_rows()
        .iter()
        .map(|row| row.key.clone())
        .collect()
}

// ---- the model picker -------------------------------------------------------------------------

/// The rate a model row would carry once the daemon has priced it.
fn published_rate(cost: f64, basis: &str, measured: Option<u8>, approximate: bool) -> Value {
    json!({
        "basis": basis,
        "wh_per_million_output": 585.593,
        "cost_per_million_output": cost,
        "currency": "EUR",
        "measured_pct": measured,
        "approximate": approximate,
        "requests": 32,
        "output_tokens": 1_000_000,
        "few": false
    })
}

#[test]
fn model_comparison_shows_the_daemons_published_rates() {
    let mut cockpit = tweaked(RUNNING, |value| {
        value["models"]["models"][0]["performance_history"]["electricity_rate"] =
            published_rate(0.16, "cpu_and_gpu", None, false);
        value["models"]["models"][1]["performance_history"]["electricity_rate"] =
            published_rate(0.32, "cpu_and_gpu", None, false);
    });
    press(&mut cockpit, "m");
    let rows = render_rows(&cockpit, 220, 40);
    assert!(
        popup_row(&rows, "model").contains("avg €/1M out"),
        "{}",
        rows.join("\n")
    );
    assert!(
        popup_row(&rows, "Example 27B AWQ").contains("€0.16"),
        "{}",
        rows.join("\n")
    );
    assert!(
        popup_row(&rows, "Example 27B MTP5").contains("€0.32"),
        "{}",
        rows.join("\n")
    );
    // The loaded marker and the published rates coexist; a row without a rate is a dash.
    assert!(popup_row(&rows, "Example 27B AWQ").contains("● Example 27B AWQ"));
    let no_rate = popup_row(&rows, "Example Flash");
    assert!(!no_rate.contains("€0."), "{no_rate}");
    assert!(no_rate.contains('—'), "{no_rate}");
}

#[test]
fn model_comparison_drops_its_complete_aligned_electricity_column_at_narrow_widths() {
    let mut cockpit = tweaked(RUNNING, |value| {
        value["models"]["models"][0]["performance_history"]["electricity_rate"] =
            published_rate(0.12, "gpu", Some(50), true);
        value["models"]["models"][1]["performance_history"]["electricity_rate"] =
            published_rate(0.16, "cpu_and_gpu", None, false);
    });
    press(&mut cockpit, "m");
    for width in 60..=220 {
        let rows = render_rows(&cockpit, width, 40);
        let head = popup_row(&rows, "model");
        let gpu = popup_row(&rows, "Example 27B AWQ");
        let system = popup_row(&rows, "Example 27B MTP5");
        if width >= 150 {
            assert!(
                head.contains("decode") && head.contains("avg €/1M out"),
                "{width}: {head}"
            );
        }
        if head.contains("avg €/1M out") {
            assert!(
                gpu.contains("€0.12 GPU only · 50% measured · approx"),
                "{width}: {gpu}"
            );
            assert!(system.contains("€0.16"), "{width}: {system}");
            // Right aligned column: both rates end at the same display column, even though
            // the first has coverage/source qualifiers and the second does not.
            let gpu_end = gpu[..gpu.find("approx").unwrap() + "approx".len()]
                .chars()
                .count();
            let system_end = system[..system.find("€0.16").unwrap() + "€0.16".len()]
                .chars()
                .count();
            assert_eq!(gpu_end, system_end, "{width}: {gpu}\n{system}");
        } else {
            assert!(
                !gpu.contains("€0.12") && !gpu.contains("GPU only"),
                "{width}: {gpu}"
            );
            assert!(!system.contains("€0.16"), "{width}: {system}");
        }
    }
}

#[test]
fn the_published_rate_qualifiers_are_kept_with_the_figure() {
    let mut cockpit = tweaked(RUNNING, |value| {
        value["models"]["models"][0]["performance_history"]["electricity_rate"] =
            published_rate(0.08, "cpu_and_gpu", Some(25), true);
    });
    press(&mut cockpit, "m");
    let rows = render_rows(&cockpit, 220, 40);
    let row = popup_row(&rows, "Example 27B AWQ");
    assert!(row.contains("€0.08 · 25% measured · approx"), "{row}");
    assert!(!row.contains("GPU only") && !row.contains("100%"), "{row}");
}

#[test]
fn unpriced_and_unmeasured_model_rows_have_a_dash_instead_of_an_invented_average() {
    let mut cockpit = tweaked(RUNNING, |value| {
        // The fixture's daemon holds a tariff, so the column is there; the row carries a rate
        // with no cost applied (no price in force for it).
        value["models"]["models"][0]["performance_history"]["electricity_rate"] = json!({
            "basis": "cpu_and_gpu",
            "wh_per_million_output": 585.593,
            "cost_per_million_output": null,
            "currency": null,
            "measured_pct": null,
            "approximate": false,
            "requests": 32,
            "output_tokens": 1_000_000,
            "few": false
        });
    });
    press(&mut cockpit, "m");
    let rows = render_rows(&cockpit, 220, 40);
    let awq = popup_row(&rows, "Example 27B AWQ");
    assert!(popup_row(&rows, "model").contains("avg €/1M out"));
    assert!(!awq.contains("€0."), "{awq}");
    assert!(awq.contains('—'), "{awq}");
    let unknown = popup_row(&rows, "Example 27B MTP5");
    assert!(!unknown.contains("€0."), "{unknown}");
    assert!(unknown.contains('—'), "{unknown}");
    let cost_end = end_of(popup_row(&rows, "model"), "avg €/1M out");
    assert_eq!(unknown.chars().nth(cost_end - 1), Some('—'), "{unknown}");
}

#[test]
fn picker_marks_fit_and_short() {
    let mut cockpit = cockpit(IDLE);
    press(&mut cockpit, "m");
    let rows = render_rows(&cockpit, 105, 40);
    // The synthetic card has 32 GiB and other processes hold 1 GiB: 31 GiB remain.
    let awq = popup_row(&rows, "Example 27B AWQ");
    assert!(awq.contains("16.0 GiB") && awq.contains("fits"), "{awq}");
    assert!(!awq.contains("SHORT"), "{awq}");
    let mtp = popup_row(&rows, "Example 27B MTP5");
    assert!(mtp.contains("32.0 GiB"), "{mtp}");
    assert!(mtp.contains(" 1.0 GiB SHORT "), "{mtp}");
    assert!(!mtp.contains("fits"), "{mtp}");
    // The column heads are on screen; at 105 the average cost keeps its column and prompt,
    // the marks and the last use are what the screen drops.
    let head = popup_row(&rows, "VRAM need");
    for column in ["model", "decode", "avg €/1M out", "ctx", "fit"] {
        assert!(head.contains(column), "no {column} in {head}");
    }
    for column in ["prompt", "vision", "think", "last used"] {
        assert!(!head.contains(column), "{column} in {head}");
    }
    let wide = render_rows(&cockpit, 160, 40);
    let head = popup_row(&wide, "VRAM need");
    for column in ["vision", "think", "last used"] {
        assert!(head.contains(column), "no {column} in {head}");
    }
    let flash = popup_row(&wide, "Example Flash · IQ4");
    assert!(flash.contains("●"), "vision is marked: {flash}");
    assert!(popup_row(&rows, "sort: name").contains("1/5"));
    // The note under the rows is about the selected row.
    assert!(
        popup_row(&rows, "needs 16.0 GiB").contains("15.0 GiB to spare"),
        "{}",
        rows.join("\n")
    );
    press(&mut cockpit, "j");
    let rows = render_rows(&cockpit, 105, 40);
    assert!(popup_row(&rows, "needs 32.0 GiB").contains("short by 1.0 GiB"));
}

#[test]
fn picker_fit_is_judged_against_the_card_less_the_other_holders() {
    // With a bigger process on the card the model that fitted no longer does.
    let mut cockpit = tweaked(IDLE, |value| {
        value["gpu"]["processes"][0]["used_mib"] = json!(20_000);
    });
    press(&mut cockpit, "m");
    let rows = render_rows(&cockpit, 105, 40);
    // 32768 - (20000 + 256 + 256) = 12256 MiB: the 16 GiB model is short by 4 GiB.
    assert!(popup_row(&rows, "Example 27B AWQ").contains("4.0 GiB SHORT"));
}

#[test]
fn picker_marks_the_loaded_model_and_the_cursor_and_dims_what_is_not_on_disk() {
    let mut cockpit = cockpit(RUNNING);
    press(&mut cockpit, "mj");
    let rows = render_rows(&cockpit, 105, 40);
    let running = popup_row(&rows, "Example 27B AWQ");
    assert!(running.contains("● Example 27B AWQ"), "{running}");
    let pointed = popup_row(&rows, "Example 27B MTP5");
    assert!(pointed.contains("▸ "), "{pointed}");
    assert!(!running.contains("▸"), "{running}");
    // A model that is not on disk is only listed with `a`, and says nothing of fit when it
    // has no recorded peak.
    assert!(!rows.join("\n").contains("NVFP4"));
    press(&mut cockpit, "a");
    let rows = render_rows(&cockpit, 105, 40);
    let missing = popup_row(&rows, "Example 27B NVFP4");
    assert!(
        !missing.contains("fits") && !missing.contains("SHORT"),
        "{missing}"
    );
    assert!(missing.contains("—"), "{missing}");
    assert!(popup_row(&rows, "sort: name").contains("/8"));
    // The cursor on it says why it cannot be loaded.
    while cockpit.picker_rows()[cockpit.picker.selected].available {
        press(&mut cockpit, "j");
    }
    assert!(
        render(&cockpit, 105, 40).contains("not on disk: it cannot be loaded"),
        "{}",
        render(&cockpit, 105, 40)
    );
    // A missing model that has a peak still gets a judgement (it is only dimmed).
    let cockpit = tweaked(IDLE, |value| {
        let models = value["models"]["models"].as_array_mut().unwrap();
        models[5]["performance_history"]["peak_vram_mib"] = json!(40_000);
    });
    let mut cockpit = cockpit;
    press(&mut cockpit, "ma");
    let rows = render_rows(&cockpit, 105, 40);
    assert!(popup_row(&rows, "Example 27B NVFP4").contains("SHORT"));
}

#[test]
fn enter_while_idle_loads_without_confirm() {
    let mut cockpit = cockpit(IDLE);
    press(&mut cockpit, "m");
    // The cursor starts on the model idle would load, which is the one used last.
    let last = cockpit.vm.last_model.clone().expect("a last model").key;
    assert_eq!(cockpit.picker_rows()[cockpit.picker.selected].key, last);
    assert_eq!(
        enter(&mut cockpit),
        Effect::Start(PendingAction::Switch { model: last })
    );
    assert_eq!(cockpit.overlay, Overlay::None, "no question first");
    assert!(cockpit.dirty);

    // Another row loads just the same.
    let mut cockpit = self::cockpit(IDLE);
    press(&mut cockpit, "mj");
    let second = cockpit.picker_rows()[1].key.clone();
    assert_eq!(
        enter(&mut cockpit),
        Effect::Start(PendingAction::Switch { model: second })
    );
    assert_eq!(cockpit.overlay, Overlay::None);
}

#[test]
fn enter_on_a_model_that_is_not_on_disk_only_says_so() {
    let mut cockpit = cockpit(IDLE);
    press(&mut cockpit, "ma");
    while cockpit.picker_rows()[cockpit.picker.selected].available {
        press(&mut cockpit, "j");
    }
    assert_eq!(enter(&mut cockpit), Effect::None);
    assert_eq!(cockpit.overlay, Overlay::Models);
    let toast = cockpit.toast.clone().expect("a notice");
    assert_eq!(toast.kind, ToastKind::Info);
    assert!(toast.text.ends_with("is not on disk"), "{}", toast.text);
    assert!(toast.expires.is_some(), "a notice clears itself");
}

#[test]
fn enter_while_running_confirms_switch() {
    let mut cockpit = cockpit(RUNNING);
    press(&mut cockpit, "mj");
    let target = cockpit.picker_rows()[1].key.clone();
    assert_ne!(Some(target.as_str()), cockpit.vm.header.model.as_deref());
    assert_eq!(enter(&mut cockpit), Effect::None);
    let action = PendingAction::Switch { model: target };
    assert_eq!(cockpit.overlay, Overlay::Confirm(action.clone()));
    let screen = render(&cockpit, 105, 40);
    assert!(
        screen.contains("Switch to Example 27B MTP5 · 200k?"),
        "{screen}"
    );
    assert!(
        screen.contains("The running request will be cut."),
        "{screen}"
    );
    assert!(screen.contains("y / ⏎ yes"), "{screen}");
    assert!(screen.contains("n / Esc no"), "{screen}");
    assert!(screen.contains("╭ Confirm"), "a rounded box");
    // Yes starts it, and the main screen is what is left to watch.
    assert_eq!(press(&mut cockpit, "y"), Effect::Start(action));
    assert_eq!(cockpit.overlay, Overlay::None);
}

#[test]
fn a_switch_that_is_not_confirmed_goes_back_to_the_picker() {
    for cancel in [ch('n'), key(KeyCode::Esc)] {
        let mut cockpit = cockpit(RUNNING);
        press(&mut cockpit, "mj");
        enter(&mut cockpit);
        assert_eq!(cockpit.handle_key(cancel), Effect::None);
        assert_eq!(cockpit.overlay, Overlay::Models);
        assert_eq!(cockpit.picker.selected, 1, "the cursor is where it was");
    }
}

#[test]
fn enter_on_the_loaded_model_says_it_is_loaded() {
    let mut cockpit = cockpit(RUNNING);
    press(&mut cockpit, "m");
    // The cursor starts on the model in use.
    assert!(cockpit.picker_rows()[cockpit.picker.selected].running);
    assert_eq!(enter(&mut cockpit), Effect::None);
    assert_eq!(cockpit.overlay, Overlay::Models);
    assert!(
        cockpit
            .toast
            .as_ref()
            .unwrap()
            .text
            .ends_with("is already loaded")
    );
}

#[test]
fn other_states_confirm_a_switch_too_and_no_daemon_has_nothing_to_load() {
    for (body, expected) in [
        (RUNNING_READY, "is stopped first."),
        (LOADING, "The model that is loading is dropped."),
    ] {
        let mut cockpit = cockpit(body);
        press(&mut cockpit, "m");
        // Pick a model that is not the loaded one.
        while cockpit.picker_rows()[cockpit.picker.selected].running {
            press(&mut cockpit, "j");
        }
        assert_eq!(enter(&mut cockpit), Effect::None);
        assert!(matches!(
            cockpit.overlay,
            Overlay::Confirm(PendingAction::Switch { .. })
        ));
        assert!(render(&cockpit, 105, 40).contains(expected), "{expected}");
    }
    let mut lent = cockpit(LENT);
    press(&mut lent, "m");
    assert_eq!(enter(&mut lent), Effect::None);
    assert!(
        matches!(lent.overlay, Overlay::Confirm(_)),
        "a lent GPU asks first too"
    );

    // Without a daemon there is no list: the pop-up says why, and Enter has nothing to load.
    let mut none = fresh();
    press(&mut none, "m");
    assert_eq!(enter(&mut none), Effect::None);
    assert_eq!(none.overlay, Overlay::Models);
    assert!(render(&none, 105, 40).contains("waiting for the daemon…"));
    let mut gone = cockpit("not json");
    press(&mut gone, "m");
    assert_eq!(enter(&mut gone), Effect::None);
    assert!(render(&gone, 105, 40).contains("the daemon is not reachable"));
}

#[test]
fn picker_sorts_by_name_decode_vram_and_last_used_and_filters() {
    let mut cockpit = cockpit(IDLE);
    press(&mut cockpit, "m");
    let listed = |cockpit: &Cockpit| names(cockpit);
    // Name: alphabetical by the name on screen.
    assert_eq!(
        listed(&cockpit),
        [
            "example-27b-awq",
            "example-27b-mtp",
            "example-27b-vllm",
            "example-35b-a3b",
            "example-flash-262k"
        ]
    );
    // Decode: the fastest first, the unmeasured last.
    press(&mut cockpit, "o");
    assert_eq!(cockpit.picker.sort, PickerSort::Decode);
    assert_eq!(
        listed(&cockpit),
        [
            "example-27b-awq",
            "example-35b-a3b",
            "example-27b-mtp",
            "example-flash-262k",
            "example-27b-vllm"
        ]
    );
    // VRAM: the smallest need first.
    press(&mut cockpit, "o");
    assert_eq!(
        listed(&cockpit),
        [
            "example-35b-a3b",
            "example-flash-262k",
            "example-27b-awq",
            "example-27b-vllm",
            "example-27b-mtp"
        ]
    );
    // Last used: the newest first, never-used last.
    press(&mut cockpit, "o");
    assert_eq!(
        listed(&cockpit),
        [
            "example-27b-awq",
            "example-27b-mtp",
            "example-flash-262k",
            "example-35b-a3b",
            "example-27b-vllm"
        ]
    );
    assert!(render(&cockpit, 105, 40).contains("sort: last used"));

    // The filter matches the name or the key, in any case, and the cursor starts over.
    press(&mut cockpit, "j");
    press(&mut cockpit, "/");
    press(&mut cockpit, "FLASH-262");
    assert_eq!(listed(&cockpit), ["example-flash-262k"]);
    assert_eq!(cockpit.picker.selected, 0);
    let screen = render(&cockpit, 105, 40);
    assert!(
        screen.contains("/ FLASH-262▏"),
        "the field shows what is typed\n{screen}"
    );
    enter(&mut cockpit);
    press(&mut cockpit, "x");
    assert!(cockpit.picker.filter.starts_with("FLASH-262") && cockpit.overlay == Overlay::Models);
    // `/` edits the filter again; Esc drops it and stays in the picker.
    press(&mut cockpit, "/");
    escape(&mut cockpit);
    assert!(cockpit.picker.filter.is_empty() && cockpit.overlay == Overlay::Models);
    assert_eq!(listed(&cockpit).len(), 5);
    press(&mut cockpit, "/");
    press(&mut cockpit, "nomatch");
    assert!(listed(&cockpit).is_empty());
    let screen = render(&cockpit, 105, 40);
    assert!(screen.contains("no model matches"), "{screen}");
    // Enter keeps the filter (there is nothing to load under it); Esc closes the picker, and
    // opening it again starts unfiltered.
    assert_eq!(enter(&mut cockpit), Effect::None);
    assert_eq!(enter(&mut cockpit), Effect::None);
    assert_eq!(cockpit.picker.filter, "nomatch");
    escape(&mut cockpit);
    assert_eq!(cockpit.overlay, Overlay::None);
    press(&mut cockpit, "m");
    assert!(cockpit.picker.filter.is_empty());
    assert_eq!(listed(&cockpit).len(), 5);
}

#[test]
fn picker_keeps_the_cursor_in_view_when_the_list_is_longer_than_the_pop_up() {
    let mut cockpit = tweaked(IDLE, |value| {
        let models = value["models"]["models"].as_array_mut().unwrap();
        for index in 0..30 {
            let mut copy = models[0].clone();
            copy["key"] = json!(format!("bulk-{index:02}"));
            copy["display_name"] = json!(format!("Bulk model {index:02}"));
            models.push(copy);
        }
    });
    press(&mut cockpit, "mG");
    let last = cockpit.picker_rows().len() - 1;
    assert_eq!(cockpit.picker.selected, last);
    for (width, height) in [(60, 16), (80, 24), (105, 40)] {
        let rows = render_rows(&cockpit, width, height);
        let pointed = row_with(&rows, "▸ ");
        let key = &cockpit.picker_rows()[last].name;
        assert!(pointed.contains(key), "{width}x{height}: {pointed}");
        assert!(row_with(&rows, "sort: name").contains(&format!("{}/{}", last + 1, last + 1)));
    }
}

// ---- tune: the modes --------------------------------------------------------------------------

#[test]
fn tune_mode_apply_confirms() {
    let mut cockpit = cockpit(RUNNING);
    press(&mut cockpit, "t");
    // The fixture's model keeps its thinking in the history.
    assert_eq!(press(&mut cockpit, "2"), Effect::None);
    let action = PendingAction::Mode {
        mode: "coding".to_string(),
        preserve_thinking: true,
    };
    assert_eq!(cockpit.overlay, Overlay::Confirm(action.clone()));
    let screen = render(&cockpit, 105, 40);
    assert!(
        screen.contains("Apply runtime mode coding with preserve thinking on?"),
        "{screen}"
    );
    assert!(screen.contains("restarts with it."), "{screen}");
    // The shorter model name moves the wrap point inside this sentence.
    assert!(screen.contains("request will be cut."), "{screen}");
    // No is back in the pop-up it came from; nothing was started.
    assert_eq!(press(&mut cockpit, "n"), Effect::None);
    assert_eq!(cockpit.overlay, Overlay::Tune(TuneTab::Modes));
    // Every number asks, and yes starts it.
    for (number, mode) in [('1', "fast"), ('3', "thinking"), ('4', "deep")] {
        press(&mut cockpit, &number.to_string());
        assert!(matches!(
            &cockpit.overlay,
            Overlay::Confirm(PendingAction::Mode { mode: chosen, .. }) if chosen == mode
        ));
        press(&mut cockpit, "n");
    }
    press(&mut cockpit, "2");
    assert_eq!(press(&mut cockpit, "y"), Effect::Start(action));
    assert_eq!(cockpit.overlay, Overlay::None);
}

#[test]
fn v_toggles_preserve_thinking_and_the_next_mode_carries_it() {
    let mut cockpit = cockpit(RUNNING);
    press(&mut cockpit, "t");
    assert!(cockpit.preserve_thinking());
    assert!(render(&cockpit, 105, 40).contains("preserve thinking   on"));
    press(&mut cockpit, "v");
    assert!(!cockpit.preserve_thinking());
    let screen = render(&cockpit, 105, 40);
    assert!(screen.contains("preserve thinking   off"), "{screen}");
    press(&mut cockpit, "1");
    assert_eq!(
        cockpit.overlay,
        Overlay::Confirm(PendingAction::Mode {
            mode: "fast".to_string(),
            preserve_thinking: false,
        })
    );
    assert!(render(&cockpit, 105, 40).contains("with preserve thinking off?"));
    press(&mut cockpit, "n");
    press(&mut cockpit, "v");
    assert!(cockpit.preserve_thinking());

    // A model that says nothing about it starts at off.
    let mut cockpit = tweaked(RUNNING, |value| {
        let args = value["runtime"]["primary"]["args"].as_array_mut().unwrap();
        args.retain(|arg| arg != "--reasoning-preserve");
    });
    press(&mut cockpit, "t");
    assert!(!cockpit.preserve_thinking());
}

#[test]
fn tune_modes_apply_to_a_loaded_model_only() {
    let mut idle = cockpit(IDLE);
    press(&mut idle, "t");
    assert_eq!(press(&mut idle, "2"), Effect::None);
    assert_eq!(idle.overlay, Overlay::Tune(TuneTab::Modes), "no question");
    assert_eq!(
        idle.toast.as_ref().unwrap().text,
        "no model is loaded to tune"
    );
    let screen = render(&idle, 105, 40);
    assert!(screen.contains("no model is loaded: modes apply to the loaded model"));
    assert!(
        !screen.contains("sampling"),
        "no table without a model\n{screen}"
    );
    // The keys of the other tab do nothing here.
    assert_eq!(press(&mut idle, "Q"), Effect::None);
    assert_eq!(idle.overlay, Overlay::Tune(TuneTab::Modes));
}

#[test]
fn tune_modes_and_preserve_do_nothing_without_a_running_or_ready_model() {
    for (name, body) in [
        ("idle", IDLE),
        ("loading", LOADING),
        ("crashed", CRASHED),
        ("lent", LENT),
    ] {
        let mut cockpit = cockpit(body);
        press(&mut cockpit, "t");
        assert_eq!(cockpit.overlay, Overlay::Tune(TuneTab::Modes), "{name}");
        let before = cockpit.preserve_thinking();
        for key in ["1", "2", "3", "4", "v"] {
            cockpit.toast = None;
            assert_eq!(press(&mut cockpit, key), Effect::None, "{name} {key}");
            assert_eq!(
                cockpit.overlay,
                Overlay::Tune(TuneTab::Modes),
                "{name} {key}"
            );
            assert_eq!(
                cockpit.toast.as_ref().map(|toast| toast.text.as_str()),
                Some("no model is loaded to tune"),
                "{name} {key}"
            );
        }
        assert_eq!(
            cockpit.preserve_thinking(),
            before,
            "{name}: v remembers nothing"
        );
    }
}

#[test]
fn tune_shows_no_mode_columns_for_a_profile_the_catalog_declared() {
    // The catalog's own profile is published by its name: the values of its modes are the
    // daemon's, and the cockpit must not fill the columns with another table's (T-096).
    let mut card = tweaked(RUNNING, |value| {
        load_with_profile(value, "example-27b-awq", "card");
    });
    press(&mut card, "t");
    let rows = render_rows(&card, 105, 40);
    let head = popup_row(&rows, " now ");
    assert!(
        !head.contains("fast") && !head.contains("deep"),
        "no column of a mode this build has no values for: {head}"
    );
    let temperature = cells(popup_row(&rows, "temperature"));
    assert_eq!(
        temperature.len(),
        2,
        "the name and what the model runs with now, and no mode's value: {temperature:?}"
    );
}

#[test]
fn tune_shows_the_mode_table_of_the_models_family() {
    // A llama.cpp model of no known family gets the preset table.
    let mut preset = cockpit(RUNNING);
    press(&mut preset, "t");
    let rows = render_rows(&preset, 105, 40);
    let head = popup_row(&rows, " now ");
    assert!(
        head.contains("preset") && head.contains("fast") && head.contains("deep"),
        "{head}"
    );
    let selector = popup_row(&rows, "runtime mode");
    assert!(
        selector.contains("1 fast") && selector.contains("4 deep ●"),
        "{selector}"
    );
    // What the model runs now, and what each mode would set.
    let presence = cells(popup_row(&rows, "presence_penalty"));
    assert_eq!(
        presence,
        ["presence_penalty", "0.0", "1.5", "0.0", "1.5", "1.5"]
    );
    let temperature = popup_row(&rows, "temperature");
    assert!(
        temperature.contains("0.7") && temperature.contains("0.6"),
        "{temperature}"
    );

    // The Qwen 3.8 model gets its own table, where no mode sets a presence penalty.
    let mut qwen = tweaked(RUNNING, |value| {
        load_with_profile(value, "example-35b-a3b", "qwen38");
    });
    press(&mut qwen, "t");
    let rows = render_rows(&qwen, 105, 40);
    assert!(popup_row(&rows, " now ").contains("qwen 3.8"));
    let presence = cells(popup_row(&rows, "presence_penalty"));
    assert_eq!(
        presence,
        ["presence_penalty", "0.0", "0.0", "0.0", "0.0", "0.0"]
    );
    assert!(!rows.join("\n").contains("preset  "));
    // The 40B model gets the third table, where thinking takes no presence penalty either.
    let mut dense = tweaked(RUNNING, |value| {
        load_with_profile(value, "example-40b-iq4", "qwen40b");
    });
    press(&mut dense, "t");
    let rows = render_rows(&dense, 105, 40);
    assert!(popup_row(&rows, " now ").contains("qwen 40b"));
    assert_eq!(
        cells(popup_row(&rows, "presence_penalty")),
        ["presence_penalty", "0.0", "1.5", "0.0", "0.0", "0.0"]
    );
    // A backend that reports no sampling parameters still shows what the modes set.
    let mut ninfer = cockpit(super::app_tests::RUNNING_NINFER);
    press(&mut ninfer, "t");
    let rows = render_rows(&ninfer, 105, 40);
    assert!(
        popup_row(&rows, "temperature").contains("—"),
        "nothing to say for now"
    );
}

#[test]
fn the_tune_tab_keys_belong_to_their_tab() {
    let mut cockpit = cockpit(RUNNING);
    press(&mut cockpit, "t");
    cockpit.dirty = false;
    // The context probe's keys do nothing on the modes tab, and no redraw either.
    for letter in "eQDcA".chars() {
        assert_eq!(press(&mut cockpit, &letter.to_string()), Effect::None);
    }
    assert_eq!(cockpit.overlay, Overlay::Tune(TuneTab::Modes));
    assert!(!cockpit.dirty);
    // And the modes' keys do nothing on the probe tab.
    tab(&mut cockpit);
    for letter in "1234vp".chars() {
        assert_eq!(press(&mut cockpit, &letter.to_string()), Effect::None);
    }
    assert_eq!(cockpit.overlay, Overlay::Tune(TuneTab::Probe));
    assert!(cockpit.settings.price_edit.is_none() && cockpit.tune.preserve.is_none());
}

// ---- tune: the electricity price --------------------------------------------------------------

#[test]
fn the_price_row_says_its_state() {
    let mut tuned = cockpit(RUNNING);
    press(&mut tuned, "t");
    // The fixture's daemon holds the price; the row shows it.
    let screen = render(&tuned, 105, 40);
    assert!(screen.contains("electricity price"), "{screen}");
    assert!(screen.contains("€0.32/kWh"), "{screen}");
    assert!(screen.contains("p edits it in Settings"), "{screen}");
    // Without a tariff the row says not set.
    let mut value: Value = serde_json::from_str(RUNNING).unwrap();
    value["energy"]["tariff"] = Value::Null;
    let mut unset = cockpit(&value.to_string());
    press(&mut unset, "t");
    let screen = render(&unset, 105, 40);
    assert!(screen.contains("not set"), "{screen}");
    assert!(screen.contains("p sets it"), "{screen}");
    // The price is the daemon's, not a setting: the idle fixture holds it too.
    let mut idle = cockpit(IDLE);
    press(&mut idle, "t");
    assert!(render(&idle, 105, 40).contains("€0.32/kWh"));
}

#[test]
fn the_price_field_starts_with_the_daemons_price_and_sends_a_set() {
    let mut cockpit = cockpit(RUNNING);
    press(&mut cockpit, "t");
    assert_eq!(press(&mut cockpit, "p"), Effect::None);
    // The field starts with the daemon's price, so Enter alone changes nothing.
    assert_eq!(cockpit.settings.price_edit.as_ref().unwrap().text, "0.32");
    // Typing edits it; the field shows what is there.
    press(&mut cockpit, "9");
    let screen = render(&cockpit, 105, 40);
    assert!(screen.contains("0.329▏ €/kWh"), "{screen}");
    assert!(
        screen.contains("⏎ saves · Esc keeps the old one"),
        "{screen}"
    );
    // Enter hands the number to the loop; the field closes. The tariff is the daemon's, so
    // the effect is a set, with the currency the daemon publishes.
    assert_eq!(
        enter(&mut cockpit),
        Effect::Start(PendingAction::SetTariff {
            per_kwh: 0.329,
            currency: "EUR".to_string()
        })
    );
    assert!(cockpit.settings.price_edit.is_none());
}

#[test]
fn escape_keeps_the_daemons_price() {
    let mut cockpit = cockpit(RUNNING);
    press(&mut cockpit, "t");
    press(&mut cockpit, "p");
    // The field starts with the daemon's price, so Esc keeps it.
    assert_eq!(cockpit.settings.price_edit.as_ref().unwrap().text, "0.32");
    press(&mut cockpit, "9");
    assert_eq!(cockpit.settings.price_edit.as_ref().unwrap().text, "0.329");
    assert_eq!(escape(&mut cockpit), Effect::None);
    assert!(cockpit.settings.price_edit.is_none());
    assert_eq!(
        cockpit.overlay,
        Overlay::Settings,
        "Esc closed the field, not the pop-up"
    );
    assert!(render(&cockpit, 105, 40).contains("€0.32/kWh"));
    // Enter on the price row opens the field again, and on the untouched field it sends the
    // same price.
    assert_eq!(enter(&mut cockpit), Effect::None);
    assert_eq!(
        enter(&mut cockpit),
        Effect::Start(PendingAction::SetTariff {
            per_kwh: 0.32,
            currency: "EUR".to_string()
        })
    );
}

#[test]
fn the_price_readout_keeps_the_field_number_and_currency() {
    // 0.3285 CHF: the readout keeps four decimals, and the field unit is the tariff's own.
    let mut value: Value = serde_json::from_str(RUNNING).unwrap();
    value["energy"]["tariff"]["per_kwh"] = json!(0.3285);
    value["energy"]["tariff"]["currency"] = json!("CHF");
    let mut francs = cockpit(&value.to_string());
    press(&mut francs, "p");
    let screen = render(&francs, 105, 40);
    assert!(screen.contains("0.3285"), "{screen}");
    assert!(screen.contains("CHF/kWh"), "{screen}");
    assert!(!screen.contains("€0.33"), "{screen}");
    // The edit field keeps the number and shows the unit in the same currency.
    assert_eq!(enter(&mut francs), Effect::None);
    assert_eq!(francs.settings.price_edit.as_ref().unwrap().text, "0.3285");
    let screen = render(&francs, 105, 40);
    assert!(screen.contains("CHF/kWh"), "{screen}");
    // A euro tariff reads with the euro sign, as before.
    let mut euros = cockpit(RUNNING);
    press(&mut euros, "p");
    assert!(render(&euros, 105, 40).contains("€0.32/kWh"));
}

#[test]
fn an_empty_price_asks_before_it_clears() {
    let mut cockpit = cockpit(RUNNING);
    press(&mut cockpit, "tp");
    for _ in 0..4 {
        cockpit.handle_key(key(KeyCode::Backspace));
    }
    assert_eq!(cockpit.settings.price_edit.as_ref().unwrap().text, "");
    assert_eq!(enter(&mut cockpit), Effect::None);
    assert_eq!(
        cockpit.overlay,
        Overlay::Confirm(PendingAction::ClearTariff),
        "the clear empties the timeline of both clients, so it asks"
    );
    // No goes back to where the question came from, with the old price intact.
    assert_eq!(press(&mut cockpit, "n"), Effect::None);
    assert_eq!(cockpit.overlay, Overlay::Settings);
    assert!(render(&cockpit, 105, 40).contains("€0.32/kWh"));
    // And yes does the clearing: the field reopens on the price row with the old price.
    assert_eq!(enter(&mut cockpit), Effect::None);
    assert_eq!(cockpit.settings.price_edit.as_ref().unwrap().text, "0.32");
    for _ in 0..4 {
        cockpit.handle_key(key(KeyCode::Backspace));
    }
    assert_eq!(enter(&mut cockpit), Effect::None);
    assert_eq!(
        press(&mut cockpit, "y"),
        Effect::Start(PendingAction::ClearTariff)
    );
}

#[test]
fn the_price_field_takes_digits_and_one_separator_and_nothing_else() {
    let mut cockpit = cockpit(RUNNING);
    press(&mut cockpit, "tp");
    // The field starts with the daemon's price; clear it to type a new one.
    for _ in 0..4 {
        cockpit.handle_key(key(KeyCode::Backspace));
    }
    // Letters, signs and the pop-up's own keys are not text here; none of them acts.
    for letter in "abqmS-+e€ ".chars() {
        assert_eq!(cockpit.handle_key(ch(letter)), Effect::None);
    }
    assert_eq!(cockpit.settings.price_edit.as_ref().unwrap().text, "");
    assert_eq!(cockpit.overlay, Overlay::Settings);
    press(&mut cockpit, "1.2,3");
    assert_eq!(
        cockpit.settings.price_edit.as_ref().unwrap().text,
        "1.23",
        "one separator"
    );
    // A chord is not text either.
    cockpit.handle_key(KeyEvent::new(KeyCode::Char('5'), KeyModifiers::CONTROL));
    assert_eq!(cockpit.settings.price_edit.as_ref().unwrap().text, "1.23");
    // The field is short.
    press(&mut cockpit, "4444444444444");
    assert_eq!(cockpit.settings.price_edit.as_ref().unwrap().text.len(), 10);
}

#[test]
fn a_price_that_is_not_one_keeps_the_field_open_and_says_so() {
    let mut cockpit = cockpit(RUNNING);
    press(&mut cockpit, "tp");
    for _ in 0..4 {
        cockpit.handle_key(key(KeyCode::Backspace));
    }
    press(&mut cockpit, ",");
    assert_eq!(enter(&mut cockpit), Effect::None);
    assert!(cockpit.settings.price_edit.as_ref().unwrap().invalid);
    let screen = render(&cockpit, 105, 40);
    assert!(screen.contains("not a price"), "{screen}");
    // Typing again clears the complaint.
    press(&mut cockpit, "5");
    assert!(!cockpit.settings.price_edit.as_ref().unwrap().invalid);
    assert_eq!(
        enter(&mut cockpit),
        Effect::Start(PendingAction::SetTariff {
            per_kwh: 0.5,
            currency: "EUR".to_string()
        })
    );
}

#[test]
fn the_footer_names_the_keys_of_the_field_being_typed_in() {
    let footer = |cockpit: &Cockpit| render_rows(cockpit, 105, 40)[39].clone();
    let mut cockpit = cockpit(RUNNING);
    press(&mut cockpit, "t");
    assert!(footer(&cockpit).contains("p price"));
    press(&mut cockpit, "p");
    let hints = footer(&cockpit);
    assert!(
        hints.contains("⏎ save price") && hints.contains("Esc keep the old one"),
        "{hints}"
    );
    assert!(!hints.contains("1-4 mode"), "{hints}");
    escape(&mut cockpit);
    escape(&mut cockpit);
    press(&mut cockpit, "m/");
    let hints = footer(&cockpit);
    assert!(
        hints.contains("⏎ keep filter") && hints.contains("Esc clear it"),
        "{hints}"
    );
}

#[test]
fn the_tune_footer_offers_the_modes_only_with_a_model_loaded() {
    let hints = |body: &str| {
        let mut cockpit = cockpit(body);
        press(&mut cockpit, "t");
        render_rows(&cockpit, 105, 40)[39].clone()
    };
    for body in [RUNNING, RUNNING_READY] {
        let running = hints(body);
        assert!(
            running.contains("1-4 mode") && running.contains("v preserve"),
            "{running}"
        );
    }
    for (name, body) in [
        ("idle", IDLE),
        ("lent", LENT),
        ("loading", LOADING),
        ("crashed", CRASHED),
    ] {
        let none = hints(body);
        assert!(
            !none.contains("1-4") && !none.contains("v preserve"),
            "{name}: {none}"
        );
        assert!(
            none.contains("p price") && none.contains("Esc close"),
            "{name}: {none}"
        );
    }
}

#[test]
fn the_price_field_is_closed_with_the_pop_up() {
    let mut cockpit = cockpit(RUNNING);
    press(&mut cockpit, "tp");
    escape(&mut cockpit);
    escape(&mut cockpit);
    assert_eq!(cockpit.overlay, Overlay::None);
    press(&mut cockpit, "t");
    assert!(cockpit.settings.price_edit.is_none());
}

// ---- tune: the context probe ------------------------------------------------------------------

pub(super) const PROBE_ACTIVE: &str = r#"{"active":{"id":8,"model":"qwen","preset":"balanced","profile":"quick","status":"running","current_context":73728,"completed_cases":1,"ok_cases":1,"failed_cases":0,"last_case_context":65536,"last_case_status":"ok","output_dir":"benchmark-results/context-probe-test"},"last_estimate":{"model":"qwen","preset":"balanced","configured_context":200000,"metadata_context":262144,"estimated_context":253952,"confidence":"measured","kv_mib_per_token":0.025,"safety_margin_mib":2048},"last_result":{"id":6,"model":"qwen","preset":"balanced","profile":"quick","status":"completed","output_dir":"benchmark-results/context-probe-old","recommended_context":245760}}"#;
pub(super) const PROBE_FINISHED: &str = r#"{"active":null,"last_estimate":{"model":"qwen","preset":"balanced","configured_context":65536,"metadata_context":262144,"estimated_context":73728,"confidence":"measured","kv_mib_per_token":0.025,"safety_margin_mib":2048},"last_result":{"id":8,"model":"qwen","preset":"balanced","profile":"quick","status":"completed","output_dir":"benchmark-results/context-probe-done","recommended_context":73728,"can_apply":true,"rows":[{"requested_context":65536,"reported_context":65536,"status":"ok","ready_model_mib":2048,"after_model_mib":2560,"decode_tps":64.0,"draft_acceptance":"0.83333 (5 accepted / 6 generated)","log":"run-65536.log"},{"requested_context":73728,"reported_context":73728,"status":"ok","ready_model_mib":2048,"after_model_mib":3072,"decode_tps":48.0,"draft_acceptance":"0.83333 (5 accepted / 6 generated)","log":"run-73728.log"}]}}"#;

pub(super) fn with_probe(probe: &str) -> String {
    let mut value: Value = serde_json::from_str(RUNNING).unwrap();
    value["context_probe"] = serde_json::from_str(probe).unwrap();
    value.to_string()
}

#[test]
fn probe_finish_opens_apply_prompt_once() {
    let mut cockpit = cockpit(RUNNING);
    press(&mut cockpit, "t");
    tab(&mut cockpit);
    ingest_fetched(&mut cockpit, &with_probe(PROBE_ACTIVE), 1_000, None, None);
    assert_eq!(
        cockpit.overlay,
        Overlay::Tune(TuneTab::Probe),
        "still running"
    );
    // The run finishes while the tab is open: the recommendation is offered.
    ingest_fetched(&mut cockpit, &with_probe(PROBE_FINISHED), 2_000, None, None);
    assert_eq!(
        cockpit.overlay,
        Overlay::Confirm(PendingAction::ContextProbeApply)
    );
    let screen = render(&cockpit, 105, 40);
    assert!(
        screen.contains("The probe finished and recommends 73.7k for qwen."),
        "{screen}"
    );
    assert!(screen.contains("needs a restart or a switch"), "{screen}");
    // Declining goes back to the probe tab, and the same result is not offered again.
    assert_eq!(press(&mut cockpit, "n"), Effect::None);
    assert_eq!(cockpit.overlay, Overlay::Tune(TuneTab::Probe));
    ingest_fetched(&mut cockpit, &with_probe(PROBE_FINISHED), 3_000, None, None);
    ingest_fetched(&mut cockpit, &with_probe(PROBE_FINISHED), 4_000, None, None);
    assert_eq!(cockpit.overlay, Overlay::Tune(TuneTab::Probe));
    ingest_fetched(&mut cockpit, &with_probe(PROBE_ACTIVE), 5_000, None, None);
    ingest_fetched(&mut cockpit, &with_probe(PROBE_FINISHED), 6_000, None, None);
    assert_eq!(
        cockpit.overlay,
        Overlay::Tune(TuneTab::Probe),
        "the owner already answered for result 8"
    );

    // A newer result is offered, and confirming applies it and stays on the tab.
    let newer = PROBE_FINISHED.replace("\"id\":8", "\"id\":9");
    let previous = PROBE_ACTIVE.replace("\"id\":8", "\"id\":9");
    ingest_fetched(&mut cockpit, &with_probe(&previous), 7_000, None, None);
    ingest_fetched(&mut cockpit, &with_probe(&newer), 8_000, None, None);
    assert_eq!(
        cockpit.overlay,
        Overlay::Confirm(PendingAction::ContextProbeApply)
    );
    assert_eq!(
        press(&mut cockpit, "y"),
        Effect::Start(PendingAction::ContextProbeApply)
    );
    assert_eq!(cockpit.overlay, Overlay::Tune(TuneTab::Probe));
}

#[test]
fn a_finished_probe_is_offered_only_while_the_probe_tab_is_open() {
    for keys in ["", "t", "m"] {
        let mut cockpit = cockpit(RUNNING);
        press(&mut cockpit, keys);
        ingest_fetched(&mut cockpit, &with_probe(PROBE_ACTIVE), 1_000, None, None);
        ingest_fetched(&mut cockpit, &with_probe(PROBE_FINISHED), 2_000, None, None);
        assert!(
            !matches!(cockpit.overlay, Overlay::Confirm(_)),
            "{keys:?}: {:?}",
            cockpit.overlay
        );
    }
    // A run that failed has nothing to apply.
    let mut cockpit = cockpit(RUNNING);
    press(&mut cockpit, "t");
    tab(&mut cockpit);
    ingest_fetched(&mut cockpit, &with_probe(PROBE_ACTIVE), 1_000, None, None);
    let failed = PROBE_FINISHED
        .replace("\"can_apply\":true", "\"can_apply\":false")
        .replace("\"status\":\"completed\"", "\"status\":\"failed\"");
    ingest_fetched(&mut cockpit, &with_probe(&failed), 2_000, None, None);
    assert_eq!(cockpit.overlay, Overlay::Tune(TuneTab::Probe));
}

#[test]
fn probe_keys_estimate_start_cancel_and_apply() {
    let mut cockpit = cockpit(RUNNING);
    press(&mut cockpit, "t");
    tab(&mut cockpit);
    let model = cockpit.vm.header.model.clone().expect("a loaded model");
    // Estimating asks nothing.
    assert_eq!(
        press(&mut cockpit, "e"),
        Effect::Start(PendingAction::ContextProbeEstimate {
            model: model.clone()
        })
    );
    // The runs name the model in the question, and the answer comes back to this tab.
    for (letter, profile) in [('Q', ProbeProfile::Quick), ('D', ProbeProfile::Deep)] {
        assert_eq!(press(&mut cockpit, &letter.to_string()), Effect::None);
        let action = PendingAction::ContextProbeStart {
            model: model.clone(),
            profile,
        };
        assert_eq!(cockpit.overlay, Overlay::Confirm(action.clone()));
        let screen = render(&cockpit, 105, 40);
        assert!(
            screen.contains(&format!("Run a {profile} context probe on Example 27B AWQ")),
            "{screen}"
        );
        assert!(
            screen.contains("It stops the loaded model while it runs"),
            "{screen}"
        );
        assert_eq!(press(&mut cockpit, "n"), Effect::None);
        assert_eq!(cockpit.overlay, Overlay::Tune(TuneTab::Probe));
        press(&mut cockpit, &letter.to_string());
        assert_eq!(press(&mut cockpit, "y"), Effect::Start(action));
        assert_eq!(
            cockpit.overlay,
            Overlay::Tune(TuneTab::Probe),
            "watch it run here"
        );
    }
    // Cancel and apply need something to act on.
    assert_eq!(press(&mut cockpit, "c"), Effect::None);
    assert_eq!(
        cockpit.toast.as_ref().unwrap().text,
        "no context probe is running"
    );
    assert_eq!(press(&mut cockpit, "A"), Effect::None);
    assert!(
        cockpit
            .toast
            .as_ref()
            .unwrap()
            .text
            .starts_with("no finished context probe")
    );
    assert_eq!(cockpit.overlay, Overlay::Tune(TuneTab::Probe));

    ingest_fetched(&mut cockpit, &with_probe(PROBE_ACTIVE), 1_000, None, None);
    press(&mut cockpit, "c");
    assert_eq!(
        cockpit.overlay,
        Overlay::Confirm(PendingAction::ContextProbeCancel)
    );
    assert!(render(&cockpit, 105, 40).contains("Cancel the running context probe?"));
    assert_eq!(
        press(&mut cockpit, "y"),
        Effect::Start(PendingAction::ContextProbeCancel)
    );
    ingest_fetched(&mut cockpit, &with_probe(PROBE_FINISHED), 2_000, None, None);
    // The auto prompt is open; decline, then ask for it by hand.
    press(&mut cockpit, "n");
    press(&mut cockpit, "A");
    assert_eq!(
        cockpit.overlay,
        Overlay::Confirm(PendingAction::ContextProbeApply)
    );
    let screen = render(&cockpit, 105, 40);
    assert!(screen.contains("Apply 73.7k for qwen?"), "{screen}");
    assert!(
        !screen.contains("The probe finished"),
        "a saved result, not a fresh run"
    );
}

#[test]
fn the_probe_acts_on_the_loaded_model_or_the_pickers_selection_when_idle() {
    let mut cockpit = idle_with_flash_last();
    // The picker's cursor chooses; the question names the model.
    press(&mut cockpit, "mkk");
    let chosen = cockpit.picker_rows()[2].clone();
    assert_ne!(
        Some(chosen.key.as_str()),
        cockpit.vm.last_model.as_ref().map(|row| row.key.as_str())
    );
    escape(&mut cockpit);
    press(&mut cockpit, "t");
    tab(&mut cockpit);
    press(&mut cockpit, "Q");
    assert_eq!(
        cockpit.overlay,
        Overlay::Confirm(PendingAction::ContextProbeStart {
            model: chosen.key.clone(),
            profile: ProbeProfile::Quick,
        })
    );
    let screen = render(&cockpit, 105, 40);
    assert!(
        screen.contains("Run a quick context probe on Example 27B"),
        "{screen}"
    );
    assert!(screen.contains("128k?"), "{screen}");
    press(&mut cockpit, "n");
    assert_eq!(
        press(&mut cockpit, "e"),
        Effect::Start(PendingAction::ContextProbeEstimate { model: chosen.key })
    );
    // Nothing to probe at all.
    let mut empty = fresh();
    press(&mut empty, "t");
    tab(&mut empty);
    assert_eq!(press(&mut empty, "Q"), Effect::None);
    assert_eq!(empty.toast.as_ref().unwrap().text, "no model to probe");
}

#[test]
fn the_probe_tab_shows_the_estimate_the_running_probe_and_the_last_result() {
    let mut cockpit = cockpit(RUNNING);
    press(&mut cockpit, "t");
    tab(&mut cockpit);
    let screen = render(&cockpit, 105, 40);
    assert!(
        screen.contains("not calculated: e estimates the context"),
        "{screen}"
    );
    assert!(
        screen.contains("none: Q runs a quick one, D a deep one"),
        "{screen}"
    );
    assert!(screen.contains("none yet"), "{screen}");
    assert!(screen.contains("▸ Context probe") && screen.contains("· Modes"));

    ingest_fetched(&mut cockpit, &with_probe(PROBE_ACTIVE), 1_000, None, None);
    let rows = render_rows(&cockpit, 105, 40);
    let estimate = popup_row(&rows, "target 254.0k");
    assert!(
        estimate.contains("confidence measured") && estimate.contains("model qwen"),
        "{estimate}"
    );
    let limits = popup_row(&rows, "configured 200.0k");
    assert!(
        limits.contains("metadata 262.1k") && limits.contains("safety margin 2048 MiB"),
        "{limits}"
    );
    let active = popup_row(&rows, "#8 quick running");
    assert!(
        active.contains("model qwen") && active.contains("at 73.7k"),
        "{active}"
    );
    let cases = popup_row(&rows, "cases 1 done");
    assert!(
        cases.contains("1 ok") && cases.contains("0 failed") && cases.contains("last 65.5k ok"),
        "{cases}"
    );
    let last = popup_row(&rows, "#6 completed");
    assert!(last.contains("recommended 245.8k"), "{last}");
    assert!(!last.contains("A applies it"), "a probe is still running");
    assert!(row_with(&rows, "benchmark-results/context-probe-test").contains("output"));

    ingest_fetched(&mut cockpit, &with_probe(PROBE_FINISHED), 2_000, None, None);
    // The auto prompt is open; put it away and read the tab.
    press(&mut cockpit, "n");
    let rows = render_rows(&cockpit, 105, 40);
    let last = row_with(&rows, "#8 completed");
    assert!(
        last.contains("recommended 73.7k") && last.contains("A applies it"),
        "{last}"
    );
    let table = row_with(&rows, "VRAM MiB");
    for head in ["ctx", "reported", "status", "tok/s", "MTP"] {
        assert!(table.contains(head), "{head} in {table}");
    }
    let first = row_with(&rows, "2048→2560");
    assert!(
        first.contains("65.5k") && first.contains("64.0") && first.contains("83% 5/6"),
        "{first}"
    );
    assert!(row_with(&rows, "2048→3072").contains("48.0"));
}

// ---- debug ------------------------------------------------------------------------------------

#[test]
fn debug_logs_tab_sets_logs_interest_only_while_open() {
    let mut cockpit = cockpit(RUNNING);
    let interest = |cockpit: &Cockpit| {
        let interest = cockpit.refresh_interest();
        (interest.logs, interest.requests)
    };
    assert_eq!(interest(&cockpit), (false, false));
    press(&mut cockpit, "d");
    assert_eq!(cockpit.overlay, Overlay::Debug(DebugTab::Events));
    assert_eq!(
        interest(&cockpit),
        (false, false),
        "events are in the dashboard"
    );
    tab(&mut cockpit);
    assert_eq!(cockpit.overlay, Overlay::Debug(DebugTab::Logs));
    assert_eq!(interest(&cockpit), (true, false));
    tab(&mut cockpit);
    assert_eq!(cockpit.overlay, Overlay::Debug(DebugTab::Calls));
    assert_eq!(interest(&cockpit), (false, true));
    tab(&mut cockpit);
    assert_eq!(interest(&cockpit), (false, false));
    cockpit.handle_key(key(KeyCode::BackTab));
    assert_eq!(interest(&cockpit), (false, true), "Calls again");
    // Closing the pop-up, or opening another, stops the fetch.
    escape(&mut cockpit);
    assert_eq!(interest(&cockpit), (false, false));
    press(&mut cockpit, "dj");
    tab(&mut cockpit);
    assert_eq!(interest(&cockpit), (true, false));
    press(&mut cockpit, "m");
    assert_eq!(interest(&cockpit), (false, false));
    // The list revision the daemon left out of the payload stays part of it.
    assert_eq!(
        cockpit.refresh_interest().models_rev,
        cockpit.core.data.models_revision
    );
    assert!(cockpit.refresh_interest().models_rev.is_some());
}

#[test]
fn the_loop_tells_the_worker_what_the_open_tab_needs() {
    // The loop's step (`sync_interest`) asks the cockpit, not the old core: the Logs tab wants
    // the logs, and the worker hears of it once, and again only when that changes.
    let mut cockpit = cockpit(RUNNING);
    press(&mut cockpit, "d");
    tab(&mut cockpit);
    let (wake, woken) = mpsc::sync_channel::<RefreshInterest>(4);
    let mut sent = RefreshInterest::default();
    sync_interest(&cockpit, &wake, &mut sent);
    let heard = woken.try_recv().expect("the worker is told");
    assert!(heard.logs && !heard.requests, "{heard:?}");
    assert_eq!(sent, heard);
    sync_interest(&cockpit, &wake, &mut sent);
    assert!(woken.try_recv().is_err(), "nothing changed, nothing sent");
    tab(&mut cockpit);
    sync_interest(&cockpit, &wake, &mut sent);
    let heard = woken.try_recv().expect("the Calls tab wants the calls");
    assert!(!heard.logs && heard.requests, "{heard:?}");
    escape(&mut cockpit);
    sync_interest(&cockpit, &wake, &mut sent);
    let heard = woken.try_recv().expect("closing stops the fetches");
    assert!(!heard.logs && !heard.requests);
}

#[test]
fn a_finished_action_wakes_the_worker_with_what_the_open_tab_needs() {
    let mut cockpit = cockpit(RUNNING);
    press(&mut cockpit, "d");
    tab(&mut cockpit);
    let mut actions = ActionWorker::new(PathBuf::from("/nonexistent/inference.sock"));
    apply(
        &mut cockpit,
        Effect::Start(PendingAction::Restart),
        &mut actions,
    );
    let (wake, woken) = mpsc::sync_channel::<RefreshInterest>(1);
    let started = Instant::now();
    while !collect_action(&mut cockpit, &mut actions, &wake, now_at(0)) {
        assert!(started.elapsed() < Duration::from_secs(5), "never finished");
        std::thread::sleep(Duration::from_millis(5));
    }
    let heard = woken.try_recv().expect("the worker is woken");
    assert!(
        heard.logs && !heard.requests,
        "the Logs tab is open: {heard:?}"
    );
    let toast = cockpit.toast.clone().expect("the outcome");
    assert_eq!(toast.kind, ToastKind::Error, "nothing listens there");
    // With nothing finished the step does nothing.
    assert!(!collect_action(
        &mut cockpit,
        &mut actions,
        &wake,
        now_at(0)
    ));
    assert!(woken.try_recv().is_err());
}

#[test]
fn d_from_the_crashed_state_opens_the_logs() {
    let mut crashed = cockpit(CRASHED);
    press(&mut crashed, "d");
    assert_eq!(crashed.overlay, Overlay::Debug(DebugTab::Logs));
    assert!(crashed.refresh_interest().logs);
    let mut running = cockpit(RUNNING);
    press(&mut running, "d");
    assert_eq!(running.overlay, Overlay::Debug(DebugTab::Events));
    let mut idle = cockpit(IDLE);
    press(&mut idle, "d");
    assert_eq!(idle.overlay, Overlay::Debug(DebugTab::Events));
}

#[test]
fn debug_events_tab_lists_events_and_shows_the_selected_one_in_full() {
    let long = "started model=example-27b-awq preset=balanced port=8081 pid=4242 with a message that is a good deal longer than one row of the pop-up, so it wraps under the list instead of being cut off at the edge of it";
    let mut cockpit = tweaked(RUNNING, |value| {
        let events = value["events"]["events"].as_array_mut().unwrap();
        events.push(json!({
            "id": 9, "timestamp_ms": 1_893_499_120_000_u64, "kind": "switched",
            "severity": "warn", "message": long, "model": "example-27b-awq",
            "pid": 4242, "duration_ms": 5_400
        }));
    });
    press(&mut cockpit, "d");
    let rows = render_rows(&cockpit, 105, 40);
    // Newest first: the warning heads the list, and is the one in detail.
    let listed = row_with(&rows, "▲");
    assert!(
        listed.contains("switched") && listed.contains("started model=example-27b-awq"),
        "{listed}"
    );
    assert!(cockpit.vm.events.len() >= 5);
    let screen = rows.join("\n");
    assert!(
        screen.contains("model example-27b-awq  pid 4242  took 5.4 s"),
        "{screen}"
    );
    // The whole message, wrapped under the list.
    assert!(
        screen.contains("pop-up, so it wraps under the list instead of being cut off at"),
        "{screen}"
    );
    assert!(screen.contains("the edge of it"), "{screen}");
    assert!(!screen.contains("cut off at the edge of it…"));

    // Moving down selects the next event and shows that one.
    press(&mut cockpit, "j");
    assert_eq!(cockpit.debug.event, 1);
    let screen = render(&cockpit, 105, 40);
    assert!(!screen.contains("the edge of it"), "{screen}");
    // The ends, and paging, stay on the list.
    press(&mut cockpit, "G");
    assert_eq!(cockpit.debug.event, cockpit.vm.events.len() - 1);
    cockpit.handle_key(key(KeyCode::PageUp));
    assert_eq!(cockpit.debug.event, 0);
    press(&mut cockpit, "g");
    assert_eq!(cockpit.debug.event, 0);
    // No events at all say so.
    let mut none = tweaked(RUNNING, |value| value["events"]["events"] = json!([]));
    press(&mut none, "d");
    assert!(render(&none, 105, 40).contains("no events yet"));
}

#[test]
fn a_kind_longer_than_the_column_does_not_take_its_message_with_it() {
    let kind = "a_very_long_kind_of_event_that_is_wider_than_the_column";
    assert!(kind.chars().count() > 30);
    let mut cockpit = tweaked(RUNNING, |value| {
        value["events"]["events"] = json!([{
            "id": 1, "timestamp_ms": 1_893_499_120_000_u64, "kind": kind,
            "severity": "info", "message": "a short message", "model": null,
            "pid": null, "duration_ms": null
        }, {
            "id": 2, "timestamp_ms": 1_893_499_130_000_u64, "kind": "switched",
            "severity": "info", "message": "another short message", "model": null,
            "pid": null, "duration_ms": null
        }]);
    });
    press(&mut cockpit, "d");
    let rows = render_rows(&cockpit, 105, 40);
    // The message is shortened to what is left, and never dropped whole.
    let row = popup_row(&rows, "a short message");
    assert!(row.contains(kind), "{row}");
    let other = popup_row(&rows, "another short message");
    assert!(other.contains("switched"), "{other}");
    // Squeezed in a narrow pop-up the message is cut at a word (here, to a word and the
    // ellipsis), and the kind still is not.
    let narrow = render_rows(&cockpit, 80, 24);
    let row = popup_row(&narrow, "a_very_long_kind");
    assert!(row.contains(&format!("{kind} a…")), "{row}");
}

#[test]
fn a_long_event_message_uses_the_free_rows_and_marks_what_still_does_not_fit() {
    let words: Vec<String> = (0..400).map(|n| format!("word{n:03}")).collect();
    let long = words.join(" ");
    let mut cockpit =
        tweaked(RUNNING, |value| {
            value["events"]["events"].as_array_mut().unwrap().push(json!({
            "id": 9, "timestamp_ms": 1_893_499_120_000_u64, "kind": "switched",
            "severity": "info", "message": long, "model": null, "pid": null, "duration_ms": null
        }));
        });
    press(&mut cockpit, "d");
    // 105 columns: about a dozen rows of the message fit under five events, more than the old
    // cap of six, and the row that ends them says the message goes on.
    let rows = render_rows(&cockpit, 105, 40);
    // The rows under the rule are the detail; the list row above it is cut to one line.
    let rule = rows
        .iter()
        .position(|row| row.contains('│') && row.contains("────────────"))
        .expect("the rule between the list and the detail");
    let shown = rows[rule..]
        .iter()
        .filter(|row| row.contains('│') && row.contains("word"))
        .count();
    assert!(shown > 6, "{shown} rows of the message");
    let last = rows
        .iter()
        .rev()
        .find(|row| row.contains("word") && row.contains('│'))
        .unwrap();
    assert!(
        cells(last).last().is_some_and(|word| word.ends_with('…')),
        "{last}"
    );
    assert!(!rows.join("\n").contains("word399"));
    // A message that fits in the free rows has no marker.
    let short: Vec<String> = (0..40).map(|n| format!("word{n:03}")).collect();
    let mut fits = tweaked(RUNNING, |value| {
        value["events"]["events"]
            .as_array_mut()
            .unwrap()
            .push(json!({
                "id": 9, "timestamp_ms": 1_893_499_120_000_u64, "kind": "switched",
                "severity": "info", "message": short.join(" "), "model": null, "pid": null,
                "duration_ms": null
            }));
    });
    press(&mut fits, "d");
    let rows = render_rows(&fits, 105, 40);
    let last = popup_row(&rows, "word039");
    assert!(!last.contains('…'), "{last}");
}

fn log_line(at_ms: u64, text: &str) -> Value {
    json!({"timestamp_ms": at_ms, "role": "model", "stream": "stderr", "text": text})
}

fn logs_answer(model_stderr: &[Value]) -> Value {
    json!({
        "streams": [
            {"role": "model", "stream": "stderr", "lines": model_stderr},
            {"role": "model", "stream": "stdout", "lines": [log_line(1_893_499_190_000, "listening on 127.0.0.1:8081")]},
            {"role": "approval", "stream": "stderr", "lines": []},
            {"role": "approval", "stream": "stdout", "lines": []},
        ],
        "persistence": {"status": "ok"},
        "truncated": false,
        "dropped_lines": 0
    })
}

#[test]
fn debug_logs_tab_shows_the_streams_one_at_a_time_and_scrolls_back() {
    let mut cockpit = cockpit(RUNNING);
    press(&mut cockpit, "d");
    tab(&mut cockpit);
    // Before the first answer arrives.
    assert!(render(&cockpit, 105, 40).contains("loading the logs…"));
    let lines: Vec<Value> = (0..60)
        .map(|n| {
            log_line(
                1_893_499_020_000 + n * 1_000,
                &format!("srv update_slots: line number {n:02}"),
            )
        })
        .collect();
    let answer = logs_answer(&lines);
    ingest_fetched(&mut cockpit, RUNNING, 1_000, Some(&answer), None);
    assert!(matches!(cockpit.vm.logs, Logs::Loaded(_)));
    let rows = render_rows(&cockpit, 105, 40);
    let heads = row_with(&rows, "model stderr");
    for stream in ["model stdout", "approval stderr", "approval stdout"] {
        assert!(heads.contains(stream), "{heads}");
    }
    assert!(heads.contains("live"), "{heads}");
    // The newest lines are at the bottom, the oldest are out of view.
    let screen = rows.join("\n");
    assert!(screen.contains("line number 59"), "{screen}");
    assert!(!screen.contains("line number 00"), "{screen}");
    let newest = row_with(&rows, "line number 59");
    assert!(
        newest.contains(":"),
        "a time of day leads the line: {newest}"
    );

    // Up goes back in time, one line at a time; Home goes to the oldest, End to the newest.
    press(&mut cockpit, "kk");
    assert_eq!(cockpit.debug.log_back, 2);
    let rows = render_rows(&cockpit, 105, 40);
    assert!(row_with(&rows, "model stderr").contains("2 lines back"));
    assert!(!rows.join("\n").contains("line number 59"));
    assert!(rows.join("\n").contains("line number 57"));
    press(&mut cockpit, "g");
    assert_eq!(cockpit.debug.log_back, 59);
    assert!(render(&cockpit, 105, 40).contains("line number 00"));
    press(&mut cockpit, "G");
    assert_eq!(cockpit.debug.log_back, 0);
    press(&mut cockpit, "k");
    cockpit.handle_key(key(KeyCode::PageDown));
    assert_eq!(cockpit.debug.log_back, 0, "PgDn is towards the newest");

    // `s` shows the next stream, and back to the start of it.
    press(&mut cockpit, "s");
    assert_eq!(cockpit.debug.stream, 1);
    let screen = render(&cockpit, 105, 40);
    assert!(screen.contains("listening on 127.0.0.1:8081"), "{screen}");
    assert!(!screen.contains("line number"), "{screen}");
    press(&mut cockpit, "s");
    assert!(render(&cockpit, 105, 40).contains("no lines in this stream"));
    press(&mut cockpit, "ss");
    assert_eq!(cockpit.debug.stream, 0, "four streams, then round");
    // The other tabs' letters are not bound here.
    let mut events = self::cockpit(RUNNING);
    press(&mut events, "ds");
    assert_eq!(events.debug.stream, 0);
}

#[test]
fn a_long_log_line_wraps_and_a_failed_fetch_says_so() {
    let mut cockpit = cockpit(RUNNING);
    press(&mut cockpit, "d");
    tab(&mut cockpit);
    let word = "x".repeat(150);
    let answer = logs_answer(&[
        log_line(1_893_499_120_000, &format!("first {word} last words here")),
        log_line(1_893_499_121_000, "a second line"),
    ]);
    ingest_fetched(&mut cockpit, RUNNING, 1_000, Some(&answer), None);
    let rows = render_rows(&cockpit, 105, 40);
    let screen = rows.join("\n");
    // The whole line is there, in pieces, and the indent keeps the time column clear.
    assert!(screen.contains("last words here"), "{screen}");
    assert!(screen.contains("a second line"));
    assert_eq!(
        rows.iter().filter(|row| row.contains("xxxxxxxxxx")).count(),
        2
    );
    // A dropped-lines note.
    let mut truncated = logs_answer(&[log_line(1_893_499_120_000, "kept")]);
    truncated["truncated"] = json!(true);
    truncated["dropped_lines"] = json!(1_500);
    ingest_fetched(&mut cockpit, RUNNING, 2_000, Some(&truncated), None);
    assert!(render(&cockpit, 105, 40).contains("1,500 older omitted"));

    let mut failed = self::cockpit(RUNNING);
    press(&mut failed, "d");
    tab(&mut failed);
    let mut data = DashboardData::from_dashboard(RUNNING);
    data.raw_logs = Fetch::Failed("HTTP 404: not found".to_string());
    failed.ingest(data, now_at(1_000));
    assert_eq!(
        failed.vm.logs,
        Logs::Failed("HTTP 404: not found".to_string())
    );
    assert!(render(&failed, 105, 40).contains("cannot read the logs: HTTP 404: not found"));
}

#[test]
fn debug_calls_tab_lists_the_control_calls() {
    let mut cockpit = cockpit(RUNNING);
    press(&mut cockpit, "d");
    cockpit.handle_key(key(KeyCode::Left));
    assert_eq!(cockpit.overlay, Overlay::Debug(DebugTab::Calls));
    assert!(render(&cockpit, 105, 40).contains("no control calls yet"));
    let calls = json!({"requests": [
        {"id": 1, "timestamp_ms": 1_893_499_190_000_u64, "method": "GET", "path": "/status", "status": 200, "duration_ms": 3},
        {"id": 2, "timestamp_ms": 1_893_499_195_000_u64, "method": "POST", "path": "/switch", "status": 409, "duration_ms": 1_840},
        {"id": 3, "method": "POST", "path": "/restart"},
    ]});
    ingest_fetched(&mut cockpit, RUNNING, 1_000, None, Some(&calls));
    let rows = render_rows(&cockpit, 105, 40);
    let head = row_with(&rows, "method");
    assert!(
        head.contains("time")
            && head.contains("path")
            && head.contains("status")
            && head.contains("took"),
        "{head}"
    );
    // Newest first, whatever the daemon's order.
    let restart = row_with(&rows, "/restart");
    assert!(
        restart.contains("POST") && restart.contains('—'),
        "{restart}"
    );
    let switch = row_with(&rows, "/switch");
    assert!(
        switch.contains("409") && switch.contains("1.8 s"),
        "{switch}"
    );
    let status = row_with(&rows, "/status");
    assert!(
        status.contains("200") && status.contains("3 ms"),
        "{status}"
    );
    let order: Vec<usize> = ["/restart", "/switch", "/status"]
        .iter()
        .map(|path| rows.iter().position(|row| row.contains(path)).unwrap())
        .collect();
    assert!(order.windows(2).all(|pair| pair[0] < pair[1]), "{order:?}");
    press(&mut cockpit, "G");
    assert_eq!(cockpit.debug.call, 2);
    press(&mut cockpit, "g");
    assert_eq!(cockpit.debug.call, 0);
}

#[test]
fn the_debug_pop_up_is_sized_to_its_tab_and_the_event_detail_follows_the_list() {
    let mut cockpit = cockpit(RUNNING);
    press(&mut cockpit, "d");
    // The pop-up's height in rows on a tall terminal.
    let height = |cockpit: &Cockpit| {
        let rows = render_rows(cockpit, 105, 80);
        let top = rows.iter().position(|row| row.contains("╭ Debug")).unwrap();
        let bottom = rows.iter().position(|row| row.contains('╰')).unwrap();
        bottom - top + 1
    };
    // Borders, the tabs and the row under them, and the content: the four events and the
    // eight rows the selected one's detail keeps.
    assert_eq!(height(&cockpit), 2 + 2 + 4 + 8);
    // Nothing fetched yet: the floor of eight content rows, not the most.
    tab(&mut cockpit);
    assert_eq!(height(&cockpit), 2 + 2 + 8);
    tab(&mut cockpit);
    assert_eq!(height(&cockpit), 2 + 2 + 8);
    // A few calls still fit the floor; many fill the pop-up up to its most (24 content rows).
    let calls = |count: u64| {
        let requests: Vec<Value> = (0..count)
            .map(|id| json!({"id": id, "method": "GET", "path": "/status", "status": 200}))
            .collect();
        json!({ "requests": requests })
    };
    ingest_fetched(&mut cockpit, RUNNING, 1_000, None, Some(&calls(3)));
    assert_eq!(height(&cockpit), 2 + 2 + 8);
    ingest_fetched(&mut cockpit, RUNNING, 2_000, None, Some(&calls(12)));
    assert_eq!(height(&cockpit), 2 + 2 + 13);
    ingest_fetched(&mut cockpit, RUNNING, 3_000, None, Some(&calls(60)));
    assert_eq!(height(&cockpit), 2 + 2 + 24);
    // Logs: a row for the streams and one for each line.
    cockpit.handle_key(key(KeyCode::Tab));
    assert_eq!(cockpit.overlay, Overlay::Debug(DebugTab::Events));
    cockpit.handle_key(key(KeyCode::Tab));
    let lines: Vec<Value> = (0..14)
        .map(|n| log_line(1_893_499_020_000 + n * 1_000, "line"))
        .collect();
    ingest_fetched(
        &mut cockpit,
        RUNNING,
        4_000,
        Some(&logs_answer(&lines)),
        None,
    );
    assert_eq!(height(&cockpit), 2 + 2 + 15);
    // The detail of the selected event sits right under the four events.
    cockpit.handle_key(key(KeyCode::Tab));
    cockpit.handle_key(key(KeyCode::Tab));
    assert_eq!(cockpit.overlay, Overlay::Debug(DebugTab::Events));
    let rows = render_rows(&cockpit, 105, 60);
    let last_event = rows
        .iter()
        .position(|row| row.contains("daemon_started_idle"))
        .unwrap();
    assert!(
        rows[last_event + 1].contains('─'),
        "{}",
        rows[last_event + 1]
    );
}

#[test]
fn the_debug_pop_up_keeps_its_height_while_the_event_cursor_moves() {
    // Four events, one of them with a message that wraps to many rows: the detail area is sized
    // for the longest, so the frame does not resize and re-centre with every arrow.
    let long = "stopped pid=3178 ".to_string() + &"status=signal: 15 (SIGTERM) ".repeat(40);
    let mut cockpit = tweaked(RUNNING, |value| {
        value["events"]["events"][2]["message"] = json!(long);
    });
    press(&mut cockpit, "d");
    let frame = |cockpit: &Cockpit| {
        let rows = render_rows(cockpit, 105, 80);
        let top = rows.iter().position(|row| row.contains("╭ Debug")).unwrap();
        let bottom = rows.iter().position(|row| row.contains('╰')).unwrap();
        (top, bottom - top + 1)
    };
    let (top, height) = frame(&cockpit);
    assert!(
        height > 2 + 2 + 4 + 8,
        "room for the long message: {height}"
    );
    for _ in 0..6 {
        down(&mut cockpit);
        assert_eq!(frame(&cockpit), (top, height), "after a step down");
    }
    for _ in 0..6 {
        up(&mut cockpit);
        assert_eq!(frame(&cockpit), (top, height), "after a step up");
    }
    // The long message is still shown in full under the list when it is selected.
    cockpit.handle_key(key(KeyCode::End));
    cockpit.handle_key(key(KeyCode::Home));
    press(&mut cockpit, "jjk");
    let rows = render_rows(&cockpit, 105, 80);
    assert!(
        rows.iter()
            .filter(|row| row.contains("status=signal"))
            .count()
            >= 4,
        "{}",
        rows.join("\n")
    );
}

// ---- every pop-up, every size -------------------------------------------------------------------

#[test]
fn every_pop_up_draws_inside_the_terminal_at_every_size_for_every_state() {
    let stop = || Overlay::Confirm(PendingAction::Stop);
    let switch = || {
        Overlay::Confirm(PendingAction::Switch {
            model: "example-27b-mtp".to_string(),
        })
    };
    // The "Start anyway?" question a memory preflight block opens.
    let start_anyway = || {
        Overlay::Confirm(PendingAction::SwitchAnyway {
            model: "example-27b-mtp".to_string(),
        })
    };
    let overlays = [
        Overlay::Models,
        Overlay::Tune(TuneTab::Modes),
        Overlay::Tune(TuneTab::Probe),
        Overlay::Debug(DebugTab::Events),
        Overlay::Debug(DebugTab::Logs),
        Overlay::Debug(DebugTab::Calls),
        Overlay::Help,
        stop(),
        switch(),
        start_anyway(),
    ];
    let sizes = [
        (60, 16),
        (80, 24),
        (105, 40),
        (160, 50),
        (220, 60),
        (300, 12),
    ];
    let lines: Vec<Value> = (0..80)
        .map(|n| {
            log_line(
                1_893_499_020_000 + n * 1_000,
                &format!("a log line of some length {n}"),
            )
        })
        .collect();
    let logs = logs_answer(&lines);
    let calls = json!({"requests": [
        {"id": 1, "timestamp_ms": 1_893_499_190_000_u64, "method": "GET", "path": "/status", "status": 200, "duration_ms": 3},
    ]});
    let cases = FIXTURES.into_iter().flat_map(|(name, body)| {
        overlays.iter().flat_map(move |overlay| {
            sizes
                .into_iter()
                .map(move |size| (name, body, overlay, size))
        })
    });
    for (name, body, overlay, (width, height)) in cases {
        let mut cockpit = cockpit(body);
        ingest_fetched(&mut cockpit, body, 1_000, Some(&logs), Some(&calls));
        cockpit.overlay = overlay.clone();
        cockpit.picker.show_all = true;
        cockpit.settings.price_edit = Some(super::state::PriceEdit {
            text: "0,32".to_string(),
            invalid: true,
        });
        let rows = render_rows(&cockpit, width, height);
        let context = format!("{name} {overlay:?} at {width}x{height}");
        assert_eq!(rows.len(), usize::from(height), "{context}");
        assert!(
            rows.iter()
                .all(|row| row.chars().count() == usize::from(width))
        );
        // A pop-up is on screen: its rounded corners are, top and bottom. A terminal
        // below the least size only says so.
        let screen = rows.join("\n");
        if is_too_small(width, height) {
            assert!(screen.contains("terminal too small"), "{context}");
        } else if *overlay != Overlay::Help {
            assert!(
                screen.contains('╭') && screen.contains('╰'),
                "{context}\n{screen}"
            );
        }
    }
}

#[test]
fn wrapping_breaks_at_spaces_and_cuts_only_a_word_longer_than_a_row() {
    assert_eq!(
        wrap_words("one two three four", 9),
        ["one two", "three", "four"]
    );
    assert_eq!(wrap_words("one two", 7), ["one two"]);
    assert!(wrap_words("", 10).is_empty(), "no text, no rows");
    assert!(wrap_words("anything", 0).is_empty());
    // Line breaks stay, and an empty line is an empty row.
    assert_eq!(wrap_words("a b\n\nc", 10), ["a b", "", "c"]);
    // A word longer than a row is cut where the row ends, and the words after it go on.
    assert_eq!(
        wrap_words("ab abcdefghij cd", 4),
        ["ab", "abcd", "efgh", "ij", "cd"]
    );
    // Wide characters count their columns.
    assert_eq!(wrap_words("日本語 日本語", 6), ["日本語", "日本語"]);
    for row in wrap_words("the quick brown fox jumps over the lazy dog", 11) {
        assert!(row.chars().count() <= 11, "{row}");
        assert!(!row.starts_with(' ') && !row.ends_with(' '), "{row:?}");
    }
}

#[test]
fn only_the_selected_row_of_a_pop_up_has_a_background() {
    // The background is never painted (the terminal's own shows through), except under the
    // row the cursor is on, and behind a chart's stroke where it crosses a bar (so the bar stays
    // whole under the line).
    let painted_rows = |cockpit: &Cockpit| -> Vec<u16> {
        let mut terminal = Terminal::new(TestBackend::new(105, 40)).unwrap();
        terminal
            .draw(|frame| super::view::draw(frame, cockpit))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let painted = |x: u16, y: u16| {
            let cell = &buffer[(x, y)];
            cell.bg != Color::Reset && !matches!(cell.symbol(), "▁" | "─" | "▔")
        };
        (0..40)
            .filter(|&y| (0..105).any(|x| painted(x, y)))
            .collect()
    };
    let mut picker = cockpit(IDLE);
    press(&mut picker, "mj");
    let rows = render_rows(&picker, 105, 40);
    let pointed = rows
        .iter()
        .position(|row| row.contains("▸ ") && row.contains('│'))
        .unwrap();
    assert_eq!(painted_rows(&picker), [saturating_u16_from_usize(pointed)]);

    let mut events = cockpit(RUNNING);
    press(&mut events, "dj");
    assert_eq!(painted_rows(&events).len(), 1);
    let calls = json!({"requests": [
        {"id": 1, "method": "GET", "path": "/status", "status": 200, "duration_ms": 3},
        {"id": 2, "method": "GET", "path": "/gpu", "status": 200, "duration_ms": 2},
    ]});
    let mut listed = cockpit(RUNNING);
    press(&mut listed, "d");
    tab(&mut listed);
    tab(&mut listed);
    ingest_fetched(&mut listed, RUNNING, 1_000, None, Some(&calls));
    assert_eq!(painted_rows(&listed).len(), 1);
    // The other pop-ups paint none.
    for keys in ["t", "S"] {
        let mut cockpit = cockpit(RUNNING);
        press(&mut cockpit, keys);
        assert!(painted_rows(&cockpit).is_empty(), "{keys}");
    }
}

// ---- the confirmation -------------------------------------------------------------------------

#[test]
fn every_confirmation_says_what_will_happen() {
    let confirm = |body: &str, keys: &str| {
        let mut cockpit = cockpit(body);
        press(&mut cockpit, keys);
        assert!(matches!(cockpit.overlay, Overlay::Confirm(_)), "{keys}");
        render(&cockpit, 105, 40)
    };
    let screen = confirm(RUNNING, "S");
    assert!(screen.contains("Stop Example 27B AWQ · 262k?"), "{screen}");
    assert!(
        screen.contains("The fallback model Example 35B-A3B · APEX-MTP · 128k"),
        "{screen}"
    );
    assert!(screen.contains("The running request will be cut."));
    let screen = confirm(RUNNING, "R");
    assert!(
        screen.contains("Restart Example 27B AWQ · 262k?"),
        "{screen}"
    );
    assert!(screen.contains("The running request will be cut."));
    let screen = confirm(RUNNING_READY, "R");
    assert!(
        screen.contains("It reloads with the same settings."),
        "{screen}"
    );
    assert!(!screen.contains("will be cut"));
    let screen = confirm(RUNNING, "F");
    assert!(
        screen.contains("Switch to the fallback model Example 35B-A3B"),
        "{screen}"
    );
    let screen = confirm(RUNNING_READY, "F");
    assert!(screen.contains("is stopped first."), "{screen}");
    let screen = confirm(LENT, "G");
    assert!(screen.contains("Take the GPU back?"), "{screen}");
    assert!(
        screen.contains("Every lease ends (1 client: render-job)"),
        "{screen}"
    );
    // Every box has the same answers, and the keys named in them work.
    for body in [RUNNING, LENT] {
        let keys = if body == LENT { "G" } else { "S" };
        let screen = confirm(body, keys);
        assert!(screen.contains("y / ⏎ yes     n / Esc no"), "{screen}");
        assert!(screen.contains("╭ Confirm") && screen.contains('╰'));
    }
}

#[test]
fn the_confirmation_wraps_inside_a_small_terminal() {
    let mut cockpit = cockpit(RUNNING);
    press(&mut cockpit, "S");
    let rows = render_rows(&cockpit, 60, 16);
    let top = rows
        .iter()
        .position(|row| row.contains("╭ Confirm"))
        .expect("the box");
    let bottom = rows
        .iter()
        .position(|row| row.contains('╰'))
        .expect("its foot");
    assert!(bottom - top >= 5);
    let screen = rows[top..=bottom].join("\n");
    assert!(screen.contains("y / ⏎ yes"), "{screen}");
    for row in &rows[top..=bottom] {
        assert!(row.chars().count() <= 60);
    }
    // No word is cut: every word of the text is one of the whole words.
    for word in ["cut.", "fallback", "starts", "place."] {
        assert!(screen.contains(word), "{word} in\n{screen}");
    }
}

// ---- taking the GPU back ------------------------------------------------------------------------

#[test]
fn g_takes_the_gpu_back_only_while_a_client_holds_it() {
    let hints = |cockpit: &Cockpit| render_rows(cockpit, 105, 40)[39].clone();
    let mut lent = cockpit(LENT);
    assert!(hints(&lent).contains("G take back"));
    assert!(render(&lent, 105, 40).contains("G take back"));
    assert_eq!(press(&mut lent, "G"), Effect::None);
    assert_eq!(lent.overlay, Overlay::Confirm(PendingAction::LeaseRevoke));

    // The lease has ended and the model waits for the card: `y` would skip exactly that wait.
    let mut waiting = waiting_for_the_card();
    let Phase::Lent(state) = &waiting.vm.phase else {
        panic!("{:?}", waiting.vm.phase);
    };
    assert!(state.holders.is_empty() && state.reload.is_some());
    assert!(
        !hints(&waiting).contains("take back"),
        "{}",
        hints(&waiting)
    );
    assert!(!render(&waiting, 105, 40).contains("take back"));
    waiting.dirty = false;
    assert_eq!(press(&mut waiting, "G"), Effect::None);
    assert_eq!(waiting.overlay, Overlay::None);
    assert!(
        !waiting.dirty && waiting.toast.is_none(),
        "G does nothing at all"
    );

    // Not lent at all: nothing either.
    let mut running = cockpit(RUNNING);
    assert_eq!(press(&mut running, "G"), Effect::None);
    assert_eq!(running.overlay, Overlay::None);
}

#[test]
fn the_take_back_box_says_what_the_daemon_does_and_names_the_clients() {
    let mut one = cockpit(LENT);
    press(&mut one, "G");
    let text = box_text(&one);
    // What revoke does: every lease ends and the model stopped for the lend, if there was one,
    // starts at once, with no wait for the card. The daemon does not say which model that is,
    // and a lease taken while idle restores nothing, so none is named.
    assert!(
        text.contains(
            "Take the GPU back? Every lease ends (1 client: render-job) and the model stopped for the lend, if there was one, starts at once, without waiting for the card to settle."
        ),
        "{text}"
    );
    assert!(!text.contains("Example"), "{text}");

    let mut two = with_holders(&["render-job", "batch-eval"]);
    press(&mut two, "G");
    let text = box_text(&two);
    assert!(
        text.contains("(2 clients: render-job, batch-eval)"),
        "{text}"
    );

    // Past three the list gives way to an ellipsis, and a holder that gave no name is a client.
    let mut many = with_holders(&["a", "b", "c", "d", "e"]);
    press(&mut many, "G");
    assert!(
        box_text(&many).contains("(5 clients: a, b, c, …)"),
        "{}",
        box_text(&many)
    );
    let mut nameless = tweaked(LENT, |value| {
        value["status"]["lease"]["holders"][0]["holder"] = Value::Null;
    });
    press(&mut nameless, "G");
    assert!(box_text(&nameless).contains("(1 client: a client)"));
}

#[test]
fn a_take_back_box_that_went_stale_does_not_post() {
    // The last lease ends while the question is open: the model is already waiting for the
    // card, and `y` would skip that wait.
    let mut cockpit = cockpit(LENT);
    press(&mut cockpit, "G");
    assert_eq!(
        cockpit.overlay,
        Overlay::Confirm(PendingAction::LeaseRevoke)
    );
    let mut value: Value = serde_json::from_str(LENT).unwrap();
    value["status"]["lease"] = json!({
        "holders": [],
        "resume": {"model": "example-27b-awq", "need_mib": 30_000, "free_mib": 900}
    });
    ingest_fetched(&mut cockpit, &value.to_string(), 1_000, None, None);
    assert_eq!(
        cockpit.overlay,
        Overlay::Confirm(PendingAction::LeaseRevoke)
    );
    assert_eq!(press(&mut cockpit, "y"), Effect::None, "nothing is posted");
    assert_eq!(cockpit.overlay, Overlay::None);
    let toast = cockpit.toast.clone().expect("a notice");
    assert_eq!(toast.kind, ToastKind::Info);
    assert_eq!(
        toast.text,
        "the lease has ended: the model reloads once the card has settled"
    );

    // The GPU came back altogether: the notice says so, and Enter cannot post it either.
    let mut cockpit = self::cockpit(LENT);
    press(&mut cockpit, "G");
    ingest_fetched(&mut cockpit, RUNNING, 1_000, None, None);
    assert_eq!(enter(&mut cockpit), Effect::None);
    assert_eq!(
        cockpit.toast.as_ref().unwrap().text,
        "the GPU is no longer lent"
    );

    // While it is still held, yes posts as before.
    let mut held = self::cockpit(LENT);
    press(&mut held, "G");
    ingest_fetched(&mut held, LENT, 1_000, None, None);
    assert_eq!(
        press(&mut held, "y"),
        Effect::Start(PendingAction::LeaseRevoke)
    );
}

#[test]
fn the_view_model_lists_every_lease_holder() {
    let two = with_holders(&["render-job", "batch-eval"]);
    let Phase::Lent(lent) = &two.vm.phase else {
        panic!("{:?}", two.vm.phase);
    };
    assert_eq!(lent.holders, ["render-job", "batch-eval"]);
    assert_eq!(lent.more_holders, 1);
    let waiting = waiting_for_the_card();
    let Phase::Lent(lent) = &waiting.vm.phase else {
        panic!("{:?}", waiting.vm.phase);
    };
    assert!(
        lent.holders.is_empty(),
        "nobody holds the GPU while the reload waits"
    );
}

// ---- what the boxes say in the edge phases ---------------------------------------------------------

#[test]
fn a_switch_says_what_the_daemon_will_do_while_the_gpu_is_lent() {
    let switch = |mut cockpit: Cockpit| {
        press(&mut cockpit, "m");
        // Any model that is not loaded.
        while cockpit.picker_rows()[cockpit.picker.selected].running {
            press(&mut cockpit, "j");
        }
        assert_eq!(enter(&mut cockpit), Effect::None);
        assert!(matches!(
            cockpit.overlay,
            Overlay::Confirm(PendingAction::Switch { .. })
        ));
        box_text(&cockpit)
    };
    let held = switch(cockpit(LENT));
    assert!(
        held.contains("The daemon refuses while the GPU is lent to render-job."),
        "{held}"
    );
    let two = switch(with_holders(&["render-job", "batch-eval"]));
    assert!(two.contains("lent to render-job, batch-eval."), "{two}");
    // After the last lease the model waits for the card; a switch replaces that reload.
    let waiting = switch(waiting_for_the_card());
    assert!(
        waiting.contains(
            "It replaces the reload of Example 27B AWQ · 262k that is waiting for the card, and starts at once, without waiting for the card to settle."
        ),
        "{waiting}"
    );
}

#[test]
fn stop_and_restart_are_not_offered_when_there_is_nothing_to_act_on() {
    let refused = |make: &dyn Fn() -> Cockpit, keys: &str| {
        let mut cockpit = make();
        press(&mut cockpit, keys);
        assert_eq!(cockpit.overlay, Overlay::None, "{keys}");
        cockpit
            .toast
            .as_ref()
            .map(|toast| toast.text.clone())
            .unwrap_or_default()
    };
    let idle = || cockpit(IDLE);
    assert_eq!(refused(&idle, "S"), "no model is loaded to stop");
    assert_eq!(refused(&idle, "R"), "no model is loaded to restart");
    let crashed = || cockpit(CRASHED);
    assert_eq!(
        refused(&crashed, "S"),
        "the model is not running: nothing to stop"
    );
    let lent = || cockpit(LENT);
    for keys in ["S", "R", "F"] {
        assert_eq!(
            refused(&lent, keys),
            "the GPU is lent to render-job: G takes it back first",
            "{keys}"
        );
    }
    for keys in ["S", "R", "F"] {
        assert!(
            refused(&waiting_for_the_card, keys).starts_with("the lease has ended"),
            "{keys}"
        );
    }
    let gone = || cockpit("not json");
    for keys in ["S", "R", "F"] {
        assert_eq!(
            refused(&gone, keys),
            "the daemon is not reachable",
            "{keys}"
        );
    }
    // Before the first answer there is no daemon to have lost.
    for keys in ["S", "R", "F"] {
        assert_eq!(
            refused(&fresh, keys),
            "not connected to the daemon yet",
            "{keys}"
        );
    }
}

#[test]
fn restart_and_fallback_say_something_true_in_every_phase_they_are_offered_in() {
    let text = |body: &str, keys: &str| {
        let mut cockpit = cockpit(body);
        press(&mut cockpit, keys);
        assert!(matches!(cockpit.overlay, Overlay::Confirm(_)), "{keys}");
        box_text(&cockpit)
    };
    // Nothing is loaded: falling back only starts the fallback model.
    let idle = text(IDLE, "F");
    assert!(
        idle.contains("Switch to the fallback model Example 35B-A3B · APEX-MTP · 128k? Nothing is loaded, so it only starts."),
        "{idle}"
    );
    // A model that crashed stays stopped and the daemon has forgotten it, so `/restart` would
    // start the fallback: `R` starts the crashed model again by name.
    let mut crashed = cockpit(CRASHED);
    press(&mut crashed, "R");
    let action = PendingAction::Switch {
        model: "example-27b-awq".to_string(),
    };
    assert_eq!(crashed.overlay, Overlay::Confirm(action.clone()));
    let restart = box_text(&crashed);
    assert!(
        restart.contains(
            "Start Example 27B AWQ · 262k again? It stopped after an unexpected exit and stays stopped until started."
        ),
        "{restart}"
    );
    assert!(
        !restart.contains("fallback") && !restart.contains("stopped first"),
        "{restart}"
    );
    assert_eq!(press(&mut crashed, "y"), Effect::Start(action));
    // A crash whose model is not known has nothing to start by name.
    let mut unknown = tweaked(CRASHED, |value| {
        value["status"]["recovery"]["failed_model"] = Value::Null;
        value["events"]["events"] = json!([]);
    });
    assert!(matches!(unknown.vm.phase, Phase::Crashed(_)));
    assert_eq!(press(&mut unknown, "R"), Effect::None);
    assert_eq!(unknown.overlay, Overlay::None);
    assert!(unknown.toast.as_ref().unwrap().text.contains("not known"));
    // The daemon's own sentinel for "no model was current" is not a name either: no
    // `/switch {"model":"unknown"}`.
    let mut sentinel = tweaked(CRASHED, |value| {
        value["status"]["recovery"]["failed_model"] = json!("unknown");
        value["events"]["events"] = json!([]);
    });
    assert!(matches!(sentinel.vm.phase, Phase::Crashed(_)));
    assert_eq!(press(&mut sentinel, "R"), Effect::None);
    assert_eq!(sentinel.overlay, Overlay::None);
    assert!(sentinel.toast.as_ref().unwrap().text.contains("not known"));
    let fallback = text(CRASHED, "F");
    assert!(
        fallback.contains("The model that stopped stays stopped."),
        "{fallback}"
    );
    // A load in progress starts over.
    let loading = text(LOADING, "R");
    assert!(loading.contains("The load starts over."), "{loading}");
    assert!(!loading.contains("reloads"), "{loading}");
}

#[test]
fn a_probe_does_not_claim_to_stop_a_model_that_is_not_loaded() {
    let text = |body: &str| {
        let mut cockpit = cockpit(body);
        press(&mut cockpit, "t");
        tab(&mut cockpit);
        press(&mut cockpit, "Q");
        box_text(&cockpit)
    };
    let idle = text(IDLE);
    assert!(
        idle.contains("Nothing is loaded, so nothing is stopped and nothing is started again."),
        "{idle}"
    );
    assert!(!idle.contains("stops the loaded model"), "{idle}");
    let running = text(RUNNING);
    assert!(
        running.contains("It stops the loaded model while it runs and starts it again afterwards. The running request will be cut."),
        "{running}"
    );
    let ready = text(RUNNING_READY);
    assert!(ready.contains("starts it again afterwards."), "{ready}");
    assert!(!ready.contains("will be cut"), "{ready}");
    let mut lent = cockpit(LENT);
    press(&mut lent, "t");
    tab(&mut lent);
    press(&mut lent, "Q");
    assert!(box_text(&lent).contains("The daemon refuses while the GPU is lent to render-job."));
    // After the last lease a reload waits, and the probe does not cancel it.
    let mut waiting = waiting_for_the_card();
    press(&mut waiting, "t");
    tab(&mut waiting);
    press(&mut waiting, "Q");
    let text = box_text(&waiting);
    assert!(
        text.contains(
            "Nothing is loaded, so nothing is stopped. The reload of Example 27B AWQ · 262k that is waiting for the card stays armed."
        ),
        "{text}"
    );
    assert!(!text.contains("started again"), "{text}");
}

// ---- the idle probe target ---------------------------------------------------------------------------

#[test]
fn an_idle_probe_aims_at_the_model_idle_would_load_until_the_owner_picks_another() {
    let mut cockpit = idle_with_flash_last();
    let last = "example-flash-262k";
    assert_eq!(
        cockpit.vm.last_model.as_ref().map(|row| row.key.as_str()),
        Some(last)
    );
    // The screen's own pointer and the first row of the picker are different models.
    assert!(row_with(&render_rows(&cockpit, 105, 40), "▸ ").contains("Example Flash"));
    assert_ne!(cockpit.picker_rows()[0].key, last);

    press(&mut cockpit, "t");
    tab(&mut cockpit);
    press(&mut cockpit, "Q");
    assert_eq!(
        cockpit.overlay,
        Overlay::Confirm(PendingAction::ContextProbeStart {
            model: last.to_string(),
            profile: ProbeProfile::Quick,
        })
    );
    assert!(box_text(&cockpit).contains("Run a quick context probe on Example Flash"));
    press(&mut cockpit, "n");
    assert_eq!(
        press(&mut cockpit, "e"),
        Effect::Start(PendingAction::ContextProbeEstimate {
            model: last.to_string()
        })
    );

    // The picker opens on the same model, so looking at it changes nothing ...
    escape(&mut cockpit);
    press(&mut cockpit, "m");
    assert_eq!(cockpit.picker_rows()[cockpit.picker.selected].key, last);
    escape(&mut cockpit);
    assert_eq!(cockpit.probe_target().as_deref(), Some(last));
    // ... and a cursor the owner moved is their choice.
    press(&mut cockpit, "mk");
    let picked = cockpit.picker_rows()[cockpit.picker.selected].key.clone();
    assert_ne!(picked, last);
    escape(&mut cockpit);
    press(&mut cockpit, "t");
    tab(&mut cockpit);
    assert_eq!(
        press(&mut cockpit, "e"),
        Effect::Start(PendingAction::ContextProbeEstimate { model: picked })
    );
    // Once a model has been loaded and stopped again, that choice is stale.
    escape(&mut cockpit);
    ingest_fetched(&mut cockpit, RUNNING, 1_000, None, None);
    ingest_fetched(&mut cockpit, &idle_flash_body(), 2_000, None, None);
    assert_eq!(cockpit.probe_target().as_deref(), Some(last));
}

// ---- messages ---------------------------------------------------------------------------------

#[test]
fn an_information_message_clears_itself_after_8s_and_an_error_waits_for_esc() {
    let mut cockpit = cockpit(IDLE);
    press(&mut cockpit, "ma");
    while cockpit.picker_rows()[cockpit.picker.selected].available {
        press(&mut cockpit, "j");
    }
    enter(&mut cockpit);
    let expires = cockpit
        .toast
        .as_ref()
        .and_then(|toast| toast.expires)
        .expect("it expires");
    let now = now_at(0);
    assert!(expires > now.at + Duration::from_secs(7));
    assert!(expires <= now.at + Duration::from_secs(9));
    // Not yet at 7 s.
    let mut early = now_at(7_000);
    early.at = now.at + Duration::from_secs(7);
    cockpit.on_tick(early);
    assert!(cockpit.toast.is_some());
    let mut late = now_at(9_000);
    late.at = now.at + Duration::from_secs(9);
    cockpit.dirty = false;
    cockpit.on_tick(late);
    assert!(cockpit.toast.is_none() && cockpit.dirty);
}

// ---- keys that cannot be answered -------------------------------------------------------------

#[test]
fn pop_up_keys_are_inactive_while_the_terminal_is_too_small() {
    let mut cockpit = cockpit(RUNNING);
    cockpit.resize(59, 40);
    assert!(cockpit.too_small);
    // Nothing that opens a pop-up (that could not be seen) or acts on the model.
    for letter in "mtsd?SRFGwp".chars() {
        assert_eq!(cockpit.handle_key(ch(letter)), Effect::None, "{letter}");
        assert_eq!(cockpit.overlay, Overlay::None, "{letter}");
    }
    assert_eq!(enter(&mut cockpit), Effect::None);
    // A pop-up that was open stays inert, and Esc backs out of it.
    let mut open = self::cockpit(RUNNING);
    press(&mut open, "S");
    open.resize(105, 15);
    assert_eq!(press(&mut open, "y"), Effect::None);
    assert_eq!(enter(&mut open), Effect::None);
    assert!(
        matches!(open.overlay, Overlay::Confirm(_)),
        "not answered blind"
    );
    assert_eq!(escape(&mut open), Effect::None);
    assert_eq!(open.overlay, Overlay::None);
    // The picker's Enter, a filter and the price field too.
    let mut picker = self::cockpit(IDLE);
    press(&mut picker, "m/");
    picker.resize(50, 10);
    assert_eq!(enter(&mut picker), Effect::None);
    assert_eq!(picker.overlay, Overlay::Models);
    escape(&mut picker);
    assert!(!picker.picker.filtering && picker.overlay == Overlay::None);
    let mut price = self::cockpit(RUNNING);
    press(&mut price, "tp");
    price.resize(50, 10);
    escape(&mut price);
    assert!(price.settings.price_edit.is_none() && price.overlay == Overlay::None);
    // Only q leaves; a chord does nothing.
    cockpit.handle_key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL));
    assert_eq!(press(&mut cockpit, "q"), Effect::Quit);
    // Big enough again: everything works.
    cockpit.resize(105, 40);
    assert!(!cockpit.too_small);
    press(&mut cockpit, "m");
    assert_eq!(cockpit.overlay, Overlay::Models);
    // A resize event says the same.
    cockpit.handle_event(&Event::Resize(40, 12));
    assert!(cockpit.too_small);
    assert!(cockpit.dirty);
}

#[test]
fn a_late_palette_answer_never_reaches_the_keys() {
    let start = Instant::now();
    let mut guard = LateReply::after_query(start);
    let alt = |c: char| Event::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::ALT));
    let plain = |c: char| Event::Key(key(KeyCode::Char(c)));
    let ctrl_g = Event::Key(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL));
    let soon = start + Duration::from_millis(400);
    // Ordinary keys pass, and so does an Alt+\ that closes nothing.
    assert!(!guard.drops(&plain('q'), soon));
    assert!(!guard.drops(&alt('\\'), soon));
    // ESC ] 11;rgb:DDDD/EEEE/FFFF ESC \ : the letters in it are keys of the cockpit.
    assert!(guard.drops(&alt(']'), soon));
    for letter in "11;rgb:DDDD/EEEE/FFFF".chars() {
        assert!(guard.drops(&plain(letter), soon), "{letter}");
    }
    assert!(guard.drops(&alt('\\'), soon), "the terminator goes too");
    assert!(
        !guard.drops(&plain('D'), soon),
        "and then keys are keys again"
    );
    // BEL ends an answer as well.
    assert!(guard.drops(&alt(']'), soon));
    assert!(guard.drops(&plain('F'), soon));
    assert!(guard.drops(&ctrl_g, soon));
    assert!(!guard.drops(&plain('F'), soon));
    // A release inside the answer goes with it; other events are not keys.
    assert!(guard.drops(&alt(']'), soon));
    let mut release = KeyEvent::new(KeyCode::Char('D'), KeyModifiers::NONE);
    release.kind = KeyEventKind::Release;
    assert!(guard.drops(&Event::Key(release), soon));
    assert!(!guard.drops(&Event::Resize(80, 24), soon));
    assert!(guard.drops(&ctrl_g, soon));
    // After the window nothing is dropped, not even the middle of an answer.
    assert!(guard.drops(&alt(']'), soon));
    let later = start + Duration::from_millis(1_100);
    assert!(!guard.drops(&plain('D'), later));
    assert!(!guard.drops(&alt(']'), later), "an Alt+] is a key by then");
}

static RESTORES: AtomicUsize = AtomicUsize::new(0);

fn count_a_restore() {
    RESTORES.fetch_add(1, Ordering::SeqCst);
}

type Hook = Box<dyn Fn(&std::panic::PanicHookInfo<'_>) + Send + Sync + 'static>;

/// Installs a hook that hands every panic to `hook`.
fn forward_panics_to(hook: &Arc<Hook>) {
    let hook = Arc::clone(hook);
    std::panic::set_hook(Box::new(move |info| hook(info)));
}

#[test]
fn only_a_panic_on_the_ui_thread_restores_the_terminal() {
    // The real hook, with a counter where it puts the terminal back. Nothing may panic
    // between installing it and putting the harness's hook back (`set_hook` refuses to run
    // on a panicking thread), so the checks come after.
    let harness: Arc<Hook> = Arc::new(std::panic::take_hook());
    forward_panics_to(&harness);
    install_panic_hook_with(count_a_restore);
    let before = RESTORES.load(Ordering::SeqCst);
    let worker_panicked = std::thread::spawn(|| panic!("a worker fails"))
        .join()
        .is_err();
    let after_worker = RESTORES.load(Ordering::SeqCst);
    let ui_panicked = std::panic::catch_unwind(|| panic!("the UI fails")).is_err();
    let after_ui = RESTORES.load(Ordering::SeqCst);
    forward_panics_to(&harness);

    assert!(worker_panicked && ui_panicked);
    assert_eq!(
        after_worker, before,
        "a worker's panic leaves the UI's terminal alone"
    );
    assert_eq!(after_ui, before + 1, "the UI thread's panic puts it back");
}

// ---- the view model the pop-ups read ----------------------------------------------------------

fn view(body: &str) -> ViewModel {
    cockpit(body).vm
}

/// Loads `key` in the fixture's runtime and status and publishes `word` as its row's mode
/// profile, as a daemon does with the model list (the fixtures carry no profile word).
fn load_with_profile(value: &mut Value, key: &str, word: &str) {
    value["runtime"]["primary"]["model"] = json!(key);
    value["status"]["model"] = json!(key);
    for row in value["models"]["models"].as_array_mut().expect("rows") {
        if row["key"] == key {
            row["runtime_mode_profile"] = json!(word);
        }
    }
}

#[test]
fn the_view_model_previews_what_each_mode_sets_for_the_models_family() {
    let preset = view(RUNNING).tuning;
    assert_eq!(preset.mode_profile, None);
    let modes: Vec<&str> = preset.modes.iter().map(|preview| preview.mode).collect();
    assert_eq!(modes, ["fast", "coding", "thinking", "deep"]);
    let value = |mode: usize, name: &str| {
        preset.modes[mode]
            .params
            .iter()
            .find(|(param, _)| *param == name)
            .map(|(_, value)| value.as_str())
    };
    assert_eq!(value(0, "temperature"), Some("0.7"));
    assert_eq!(value(0, "reasoning"), Some("off"));
    assert_eq!(value(1, "temperature"), Some("0.6"));
    assert_eq!(value(2, "presence_penalty"), Some("1.5"));
    assert_eq!(value(0, "reasoning_budget"), Some("0"));
    assert_eq!(preset.preserve_thinking, Some(true));

    let qwen = tweaked(RUNNING, |value| {
        load_with_profile(value, "example-35b-a3b", "qwen38");
    })
    .vm
    .tuning;
    assert_eq!(qwen.mode_profile, Some(RuntimeModeProfile::Qwen38));
    let presence = |mode: usize| {
        qwen.modes[mode]
            .params
            .iter()
            .find(|(param, _)| *param == "presence_penalty")
            .map(|(_, value)| value.as_str())
    };
    assert_eq!((presence(0), presence(2)), (Some("0.0"), Some("0.0")));
    // No runtime, no preview.
    assert!(view(IDLE).tuning.modes.is_empty());
    assert_eq!(view(IDLE).tuning.preserve_thinking, None);
}

#[test]
fn the_view_model_types_the_logs_per_stream() {
    let mut cockpit = cockpit(RUNNING);
    assert_eq!(cockpit.vm.logs, Logs::NotLoaded);
    let lines: Vec<Value> = (0..500)
        .map(|n| log_line(n, &format!("line {n}")))
        .collect();
    let answer = logs_answer(&lines);
    ingest_fetched(&mut cockpit, RUNNING, 1_000, Some(&answer), None);
    let Logs::Loaded(view) = &cockpit.vm.logs else {
        panic!("{:?}", cockpit.vm.logs);
    };
    // The newest 400 lines of a stream are kept, oldest first.
    assert_eq!(view.streams[0].len(), 400);
    assert_eq!(view.streams[0][0].text, "line 100");
    assert_eq!(view.streams[0][399].text, "line 499");
    assert_eq!(view.streams[0][399].timestamp_ms, Some(499));
    assert_eq!(view.streams[1][0].text, "listening on 127.0.0.1:8081");
    assert!(view.streams[2].is_empty() && view.streams[3].is_empty());
    assert_eq!(view.dropped_lines, 0);
    // A component that is not the logs is no logs.
    let mut data = DashboardData::from_dashboard(RUNNING);
    data.raw_logs = Fetch::NotFetched;
    cockpit.ingest(data, now_at(2_000));
    assert_eq!(cockpit.vm.logs, Logs::NotLoaded);
    assert!(matches!(cockpit.vm.phase, Phase::Running(_)));
}

// ---- settings: colours and the price ----------------------------------------------------------

fn left(cockpit: &mut Cockpit) -> Effect {
    cockpit.handle_key(key(KeyCode::Left))
}

fn right(cockpit: &mut Cockpit) -> Effect {
    cockpit.handle_key(key(KeyCode::Right))
}

/// A cockpit with the Settings pop-up open on the row `down` rows below the mode.
fn settings_at(down: usize) -> Cockpit {
    let mut cockpit = cockpit(RUNNING);
    assert_eq!(press(&mut cockpit, "s"), Effect::None);
    for _ in 0..down {
        press(&mut cockpit, "j");
    }
    cockpit
}

fn accent_fg(cockpit: &Cockpit) -> Option<Color> {
    cockpit.theme.accent.fg
}

#[test]
fn s_opens_the_settings_and_esc_closes_them_without_a_save_when_nothing_changed() {
    let mut cockpit = cockpit(RUNNING);
    assert_eq!(press(&mut cockpit, "s"), Effect::None);
    assert_eq!(cockpit.overlay, Overlay::Settings);
    assert_eq!(cockpit.settings_row(), SettingsRow::Mode);
    let screen = render(&cockpit, 105, 40);
    for row in [
        "Settings",
        "Colour mode",
        "Accent",
        "Speed",
        "Time",
        "Cache",
        "Tokens",
        "Energy",
        "GPU",
        "Electricity price",
    ] {
        assert!(screen.contains(row), "{row} not in\n{screen}");
    }
    assert_eq!(escape(&mut cockpit), Effect::None);
    assert_eq!(cockpit.overlay, Overlay::None);
    // The main screen's `s` is the debug pop-up's stream key only inside the debug pop-up.
    press(&mut cockpit, "d");
    assert_eq!(press(&mut cockpit, "s"), Effect::None);
    assert!(matches!(cockpit.overlay, Overlay::Debug(_)));
}

#[test]
fn the_cursor_moves_with_the_arrows_and_j_k_and_stops_at_the_ends() {
    let mut cockpit = settings_at(0);
    let row = |cockpit: &Cockpit| cockpit.settings_row();
    press(&mut cockpit, "k");
    assert_eq!(row(&cockpit), SettingsRow::Mode, "no row above the first");
    cockpit.handle_key(key(KeyCode::Down));
    assert_eq!(row(&cockpit), SettingsRow::Colour(Slot::Accent));
    press(&mut cockpit, "j");
    assert_eq!(row(&cockpit), SettingsRow::Colour(Slot::Prompt));
    press(&mut cockpit, "jj");
    assert_eq!(
        row(&cockpit),
        SettingsRow::Colour(Slot::Family(Family::Time))
    );
    cockpit.handle_key(key(KeyCode::Up));
    assert_eq!(
        row(&cockpit),
        SettingsRow::Colour(Slot::Family(Family::Speed))
    );
    press(&mut cockpit, "G");
    assert_eq!(row(&cockpit), SettingsRow::Price);
    press(&mut cockpit, "j");
    assert_eq!(row(&cockpit), SettingsRow::Price, "no row below the last");
    press(&mut cockpit, "g");
    assert_eq!(row(&cockpit), SettingsRow::Mode);
    cockpit.handle_key(key(KeyCode::End));
    assert_eq!(row(&cockpit), SettingsRow::Price);
}

#[test]
fn the_mode_row_cycles_and_the_cockpit_behind_it_follows() {
    let mut cockpit = settings_at(0);
    assert_eq!(cockpit.theme.mode, Mode::Accent);
    right(&mut cockpit);
    assert_eq!(cockpit.settings.colors.mode, ModeChoice::Semantic);
    assert_eq!(cockpit.theme.mode, Mode::Semantic, "live preview");
    right(&mut cockpit);
    assert_eq!(cockpit.theme.mode, Mode::Accent);
    // Enter steps forward too, and the screen says what is chosen.
    enter(&mut cockpit);
    assert_eq!(cockpit.theme.mode, Mode::Mono);
    assert!(render(&cockpit, 105, 40).contains("mono"));
    left(&mut cockpit);
    left(&mut cockpit);
    assert_eq!(cockpit.settings.colors.mode, ModeChoice::Semantic);
    // x puts it back to automatic.
    press(&mut cockpit, "x");
    assert_eq!(cockpit.settings.colors.mode, ModeChoice::Auto);
    assert!(render(&cockpit, 105, 40).contains("auto: accent"));
}

#[test]
fn an_environment_that_decides_the_mode_is_said_on_the_row() {
    let mut cockpit = settings_at(0);
    cockpit.theme_inputs.forced = Some("accent".to_string());
    right(&mut cockpit);
    assert_eq!(cockpit.settings.colors.mode, ModeChoice::Semantic);
    assert_eq!(
        cockpit.theme.mode,
        Mode::Accent,
        "INFERENCE_BRAIN_TUI_COLORS wins"
    );
    let screen = render(&cockpit, 105, 40);
    assert!(
        screen.contains("INFERENCE_BRAIN_TUI_COLORS=accent wins over this"),
        "{screen}"
    );
    cockpit.theme_inputs.forced = None;
    cockpit.theme_inputs.no_color = true;
    cockpit.rebuild_theme();
    // NO_COLOR is only the default: the mode chosen here (semantic) overrides it, and says so.
    assert_eq!(cockpit.theme.mode, Mode::Semantic);
    assert!(render(&cockpit, 105, 40).contains("overrides NO_COLOR"));
    cockpit.settings.colors.mode = ModeChoice::Auto;
    cockpit.rebuild_theme();
    assert_eq!(cockpit.theme.mode, Mode::Mono);
    assert!(render(&cockpit, 105, 40).contains("NO_COLOR is set: pick a mode to override it"));
    cockpit.theme_inputs.colourless = true;
    cockpit.settings.colors.mode = ModeChoice::Semantic;
    cockpit.rebuild_theme();
    assert_eq!(
        cockpit.theme.mode,
        Mode::Mono,
        "a terminal without colours wins"
    );
    assert!(render(&cockpit, 105, 40).contains("a terminal without colours wins over this"));
}

#[test]
fn left_and_right_step_the_presets_and_the_accent_follows_at_once() {
    let mut cockpit = settings_at(1);
    assert_eq!(cockpit.settings_row(), SettingsRow::Colour(Slot::Accent));
    let base = accent_fg(&cockpit);
    assert_eq!(base, Some(Color::Indexed(4)), "the palette's blue");
    right(&mut cockpit);
    assert_eq!(accent_fg(&cockpit), Some(Color::Indexed(0)), "black first");
    right(&mut cockpit);
    assert_eq!(accent_fg(&cockpit), Some(Color::Indexed(1)));
    assert!(render(&cockpit, 105, 40).contains("red"));
    // Back to automatic, and one more step back is the last preset: violet.
    left(&mut cockpit);
    left(&mut cockpit);
    assert_eq!(accent_fg(&cockpit), base);
    left(&mut cockpit);
    assert_eq!(
        cockpit.settings.colors.choice(Slot::Accent),
        ColorChoice::Rgb((0xaf, 0x87, 0xff))
    );
    assert!(render(&cockpit, 105, 40).contains("violet #af87ff"));
    // l and h do the same as the arrows.
    press(&mut cockpit, "l");
    assert_eq!(
        cockpit.settings.colors.choice(Slot::Accent),
        ColorChoice::Auto
    );
    press(&mut cockpit, "h");
    assert_eq!(
        cockpit.settings.colors.choice(Slot::Accent),
        ColorChoice::Rgb((0xaf, 0x87, 0xff))
    );
}

#[test]
fn x_and_backspace_put_a_colour_back_to_auto() {
    let mut cockpit = settings_at(4);
    assert_eq!(
        cockpit.settings_row(),
        SettingsRow::Colour(Slot::Family(Family::Time))
    );
    let slot = Slot::Family(Family::Time);
    right(&mut cockpit);
    assert_ne!(cockpit.settings.colors.choice(slot), ColorChoice::Auto);
    press(&mut cockpit, "x");
    assert_eq!(cockpit.settings.colors.choice(slot), ColorChoice::Auto);
    right(&mut cockpit);
    cockpit.handle_key(key(KeyCode::Backspace));
    assert_eq!(cockpit.settings.colors.choice(slot), ColorChoice::Auto);
    assert_eq!(
        cockpit.theme.family(Family::Time),
        cockpit.theme.value,
        "no palette to give it a colour: the bold foreground again"
    );
}

#[test]
fn a_family_override_paints_its_numbers_and_the_sample_in_the_row() {
    let mut cockpit = settings_at(3);
    assert_eq!(
        cockpit.settings_row(),
        SettingsRow::Colour(Slot::Family(Family::Speed))
    );
    // Hot pink is the 17th step from auto, so go one back instead.
    left(&mut cockpit);
    left(&mut cockpit);
    left(&mut cockpit);
    left(&mut cockpit);
    left(&mut cockpit);
    left(&mut cockpit);
    assert_eq!(
        cockpit.settings.colors.choice(Slot::Family(Family::Speed)),
        ColorChoice::Rgb((0xff, 0x5f, 0xd7))
    );
    // No true colour in this terminal: the nearest xterm-256 entry.
    assert_eq!(
        cockpit.theme.family(Family::Speed).fg,
        Some(Color::Indexed(206))
    );
    cockpit.theme_inputs.truecolor = true;
    cockpit.rebuild_theme();
    assert_eq!(
        cockpit.theme.family(Family::Speed).fg,
        Some(Color::Rgb(0xff, 0x5f, 0xd7))
    );
    // The row shows a swatch and a sample number.
    let screen = render(&cockpit, 105, 40);
    let row = screen
        .lines()
        .find(|row| row.contains("295 t/s") && row.contains("███"))
        .unwrap_or_else(|| panic!("no swatch row in\n{screen}"));
    assert!(
        row.contains("Speed") && row.contains("hot pink #ff5fd7"),
        "{row}"
    );
}

#[test]
fn enter_opens_a_hex_field_that_validates_and_sets_the_colour() {
    let mut cockpit = settings_at(1);
    assert_eq!(enter(&mut cockpit), Effect::None);
    assert_eq!(cockpit.settings.hex_edit.as_ref().unwrap().text, "#");
    // Only hex digits go in, after the one #; everything else (the pop-up's own keys too) is
    // not text here and does nothing.
    for letter in "xyzm?jg#".chars() {
        assert_eq!(cockpit.handle_key(ch(letter)), Effect::None, "{letter}");
    }
    assert_eq!(cockpit.settings.hex_edit.as_ref().unwrap().text, "#");
    assert_eq!(cockpit.overlay, Overlay::Settings);
    press(&mut cockpit, "FF5fD7a");
    assert_eq!(
        cockpit.settings.hex_edit.as_ref().unwrap().text,
        "#ff5fd7",
        "lower case, and no more than six digits"
    );
    let screen = render(&cockpit, 105, 40);
    assert!(screen.contains("#ff5fd7▏"), "{screen}");
    assert!(screen.contains("⏎ sets · Esc cancels"), "{screen}");
    // A chord is not text.
    cockpit.handle_key(KeyEvent::new(KeyCode::Char('1'), KeyModifiers::CONTROL));
    assert_eq!(cockpit.settings.hex_edit.as_ref().unwrap().text, "#ff5fd7");
    assert_eq!(enter(&mut cockpit), Effect::None);
    assert!(cockpit.settings.hex_edit.is_none());
    assert_eq!(
        cockpit.settings.colors.choice(Slot::Accent),
        ColorChoice::Rgb((0xff, 0x5f, 0xd7))
    );
    assert_eq!(accent_fg(&cockpit), Some(Color::Indexed(206)));
    // Reopened, the field starts with the colour that is set.
    enter(&mut cockpit);
    assert_eq!(cockpit.settings.hex_edit.as_ref().unwrap().text, "#ff5fd7");
}

#[test]
fn a_hex_that_is_not_a_colour_keeps_the_field_open_and_says_so() {
    let mut cockpit = settings_at(1);
    enter(&mut cockpit);
    press(&mut cockpit, "12");
    assert_eq!(enter(&mut cockpit), Effect::None);
    assert!(cockpit.settings.hex_edit.as_ref().unwrap().invalid);
    assert_eq!(
        cockpit.settings.colors.choice(Slot::Accent),
        ColorChoice::Auto
    );
    let screen = render(&cockpit, 105, 40);
    assert!(screen.contains("not a colour"), "{screen}");
    // Typing or deleting clears the complaint; a digit with no hash is fine.
    cockpit.handle_key(key(KeyCode::Backspace));
    assert!(!cockpit.settings.hex_edit.as_ref().unwrap().invalid);
    cockpit.handle_key(key(KeyCode::Backspace));
    cockpit.handle_key(key(KeyCode::Backspace));
    assert_eq!(cockpit.settings.hex_edit.as_ref().unwrap().text, "");
    press(&mut cockpit, "00d7af");
    enter(&mut cockpit);
    assert_eq!(
        cockpit.settings.colors.choice(Slot::Accent),
        ColorChoice::Rgb((0, 0xd7, 0xaf))
    );
}

#[test]
fn escape_in_the_hex_field_keeps_the_old_colour_and_the_pop_up() {
    let mut cockpit = settings_at(1);
    right(&mut cockpit);
    let before = cockpit.settings.colors.clone();
    enter(&mut cockpit);
    press(&mut cockpit, "ff");
    assert_eq!(escape(&mut cockpit), Effect::None);
    assert!(cockpit.settings.hex_edit.is_none());
    assert_eq!(cockpit.settings.colors, before);
    assert_eq!(cockpit.overlay, Overlay::Settings);
}

#[test]
fn closing_saves_the_colours_once_and_a_failed_save_is_tried_again() {
    let mut cockpit = settings_at(1);
    right(&mut cockpit);
    let colors = cockpit.settings.colors.clone();
    // Esc closes and asks the loop to write them.
    assert_eq!(escape(&mut cockpit), Effect::SaveColors(colors.clone()));
    assert_eq!(cockpit.overlay, Overlay::None);
    // The write fails: one line, and it stays until dismissed.
    cockpit.colors_saved(
        &colors,
        Err(failure_with_text(
            "write /x/tui.toml: permission denied\nmore",
        )),
    );
    let toast = cockpit.toast.clone().expect("a toast");
    assert_eq!(toast.kind, ToastKind::Error);
    assert!(
        toast
            .text
            .starts_with("✕ colours not saved: write /x/tui.toml: permission denied"),
        "{}",
        toast.text
    );
    assert!(!toast.text.contains('\n'), "one line: {}", toast.text);
    assert_eq!(toast.expires, None);
    // The colours still count for the session, and closing again tries once more.
    assert_eq!(accent_fg(&cockpit), Some(Color::Indexed(0)));
    press(&mut cockpit, "s");
    assert_eq!(escape(&mut cockpit), Effect::SaveColors(colors.clone()));
    cockpit.colors_saved(&colors, Ok(()));
    let toast = cockpit.toast.clone().expect("a toast");
    assert_eq!(
        (toast.text.as_str(), toast.kind),
        ("✓ colours saved", ToastKind::Success)
    );
    assert!(toast.expires.is_some());
    // Now they are on disk: closing without a change writes nothing.
    press(&mut cockpit, "s");
    assert_eq!(escape(&mut cockpit), Effect::None);
}

#[test]
fn a_change_that_is_undone_needs_no_save() {
    let mut cockpit = settings_at(2);
    right(&mut cockpit);
    left(&mut cockpit);
    assert_eq!(escape(&mut cockpit), Effect::None);
}

#[test]
fn m_and_the_help_key_leave_the_settings_saving_on_the_way() {
    for (letter, expected) in [('m', Overlay::Models), ('?', Overlay::Help)] {
        let mut cockpit = settings_at(1);
        right(&mut cockpit);
        let colors = cockpit.settings.colors.clone();
        assert_eq!(
            cockpit.handle_key(ch(letter)),
            Effect::SaveColors(colors),
            "{letter}"
        );
        assert_eq!(cockpit.overlay, expected, "{letter}");
    }
    // Nothing changed: nothing to save.
    let mut cockpit = settings_at(1);
    assert_eq!(cockpit.handle_key(ch('m')), Effect::None);
    assert_eq!(cockpit.overlay, Overlay::Models);
}

#[test]
fn the_price_row_opens_its_field_and_tune_p_is_the_shortcut_into_it() {
    let mut cockpit = settings_at(9);
    assert_eq!(cockpit.settings_row(), SettingsRow::Price);
    // The field starts with the daemon's tariff from the fixture.
    assert_eq!(enter(&mut cockpit), Effect::None);
    assert_eq!(cockpit.settings.price_edit.as_ref().unwrap().text, "0.32");
    // The arrows and x do nothing on the price row.
    escape(&mut cockpit);
    for event in [KeyCode::Left, KeyCode::Right, KeyCode::Backspace] {
        assert_eq!(cockpit.handle_key(key(event)), Effect::None);
    }
    assert_eq!(press(&mut cockpit, "x"), Effect::None);
    assert!(
        cockpit.settings.price_edit.is_none(),
        "x does not open the field"
    );
    // From Tune, p lands on this row with the field open.
    let mut tune = self::cockpit(RUNNING);
    press(&mut tune, "tp");
    assert_eq!(tune.overlay, Overlay::Settings);
    assert_eq!(tune.settings_row(), SettingsRow::Price);
    assert!(tune.settings.price_edit.is_some());
}

#[test]
fn the_settings_say_their_keys_in_the_footer_and_the_help() {
    let footer = |cockpit: &Cockpit| render_rows(cockpit, 140, 40)[39].clone();
    let mut cockpit = settings_at(0);
    let mode = footer(&cockpit);
    for hint in ["↑↓ move", "Esc save & close", "←→ mode", "x auto"] {
        assert!(mode.contains(hint), "{hint} not in {mode:?}");
    }
    press(&mut cockpit, "j");
    let colour = footer(&cockpit);
    for hint in ["←→ preset", "⏎ hex", "x auto"] {
        assert!(colour.contains(hint), "{hint} not in {colour:?}");
    }
    enter(&mut cockpit);
    let field = footer(&cockpit);
    assert!(
        field.contains("⏎ set colour") && field.contains("Esc cancel"),
        "{field:?}"
    );
    escape(&mut cockpit);
    press(&mut cockpit, "G");
    assert!(footer(&cockpit).contains("⏎ type price"));
    // The main screen lists `s`, and so does the help screen (with `p` for the price).
    let main = self::cockpit(RUNNING);
    assert!(footer(&main).contains("s settings"));
    let mut help = self::cockpit(RUNNING);
    press(&mut help, "?");
    let tall = render(&help, 160, 70);
    assert!(
        tall.contains("settings: colour mode, colours and the electricity price"),
        "{tall}"
    );
    assert!(
        tall.contains("settings, on the electricity price"),
        "{tall}"
    );
    assert!(tall.contains("put the colour back to auto"), "{tall}");
}

#[test]
fn the_settings_pop_up_fits_the_smallest_screens_and_is_inert_when_too_small() {
    for (width, height) in [(60, 16), (80, 24), (105, 40), (228, 62)] {
        let mut cockpit = settings_at(1);
        let rows = render_rows(&cockpit, width, height);
        assert!(
            rows.iter().any(|row| row.contains("Settings")),
            "{width}x{height}"
        );
        // The footer (with the way out) is not covered.
        assert!(
            rows[usize::from(height) - 1].contains("Esc"),
            "{width}x{height}"
        );
        // Every row of every kind draws without a panic, editing included.
        enter(&mut cockpit);
        let _ = render_rows(&cockpit, width, height);
    }
    let mut cockpit = settings_at(1);
    right(&mut cockpit);
    cockpit.resize(50, 10);
    assert_eq!(press(&mut cockpit, "x"), Effect::None);
    assert!(cockpit.settings.colors.choice(Slot::Accent) != ColorChoice::Auto);
    // Esc backs out and still saves what was changed.
    assert!(matches!(escape(&mut cockpit), Effect::SaveColors(_)));
    assert_eq!(cockpit.overlay, Overlay::None);
}

#[test]
fn mono_shows_the_settings_without_colour_and_overrides_do_nothing_there() {
    let mut cockpit = settings_at(0);
    right(&mut cockpit);
    right(&mut cockpit);
    right(&mut cockpit);
    assert_eq!(cockpit.theme.mode, Mode::Mono);
    press(&mut cockpit, "j");
    right(&mut cockpit);
    assert_eq!(cockpit.theme.accent.fg, Some(Color::Reset));
    assert!(render(&cockpit, 105, 40).contains("███"));
}

#[test]
fn the_session_hint_p_to_price_opens_settings_on_the_price_row_and_s_always_on_the_first() {
    // The SESSION line says `p → price` while no tariff is set and the run has energy...
    let mut value: Value = serde_json::from_str(RUNNING).unwrap();
    value["energy"]["tariff"] = Value::Null;
    let mut cockpit = cockpit(&value.to_string());
    assert!(
        render(&cockpit, 160, 40).contains("p → price"),
        "the hint is on screen"
    );
    press(&mut cockpit, "p");
    assert_eq!(cockpit.overlay, Overlay::Settings);
    // ...and `p` goes where it says: the price row, with the field not yet open.
    assert_eq!(cockpit.settings_row(), SettingsRow::Price);
    assert!(cockpit.settings.price_edit.is_none());
    assert!(render(&cockpit, 160, 40).contains("Electricity price"));
    escape(&mut cockpit);
    // `s` is the colour mode whatever the tariff state, hint or not.
    press(&mut cockpit, "s");
    assert_eq!(cockpit.settings_row(), SettingsRow::Mode);
    escape(&mut cockpit);
    // With a tariff the numbers are on screen instead of the hint.
    let mut priced = self::cockpit(RUNNING);
    assert!(!render(&priced, 160, 40).contains("p → price"));
    press(&mut priced, "s");
    assert_eq!(priced.settings_row(), SettingsRow::Mode);
    // `p` still reaches the price when one is set, and from an idle daemon.
    escape(&mut priced);
    press(&mut priced, "p");
    assert_eq!(priced.settings_row(), SettingsRow::Price);
    let mut idle = self::cockpit(IDLE);
    press(&mut idle, "p");
    assert_eq!(idle.overlay, Overlay::Settings);
    assert_eq!(idle.settings_row(), SettingsRow::Price);
    // In Tune `p` is still the price with its field open, and in a pop-up `p` is no main key.
    let mut tune = self::cockpit(RUNNING);
    press(&mut tune, "t");
    press(&mut tune, "p");
    assert_eq!(tune.overlay, Overlay::Settings);
    assert!(tune.settings.price_edit.is_some());
}

// ---- the idle model list -----------------------------------------------------------------------

/// The key of the model the idle screen's `▸` is on, read off the screen.
fn pointed_on_screen(cockpit: &Cockpit) -> String {
    let rows = render_rows(cockpit, 160, 40);
    let row = rows
        .iter()
        .find(|row| row.contains("▸ "))
        .unwrap_or_else(|| panic!("no ▸ in\n{}", rows.join("\n")));
    cockpit
        .vm
        .models
        .iter()
        .find(|model| row.contains(&model.name))
        .unwrap_or_else(|| panic!("no model in {row}"))
        .key
        .clone()
}

fn down(cockpit: &mut Cockpit) -> Effect {
    cockpit.handle_key(key(KeyCode::Down))
}

fn up(cockpit: &mut Cockpit) -> Effect {
    cockpit.handle_key(key(KeyCode::Up))
}

#[test]
fn enter_loads_the_last_model_until_the_arrow_is_moved() {
    let mut cockpit = cockpit(IDLE);
    let last = cockpit.vm.last_model.clone().expect("a last model").key;
    assert_eq!(pointed_on_screen(&cockpit), last);
    assert!(cockpit.picker.choice.is_none());
    assert_eq!(
        enter(&mut cockpit),
        Effect::Start(PendingAction::Switch { model: last })
    );
}

#[test]
fn the_idle_arrow_moves_with_the_arrows_and_j_k_and_enter_loads_the_selected_model() {
    let mut cockpit = cockpit(IDLE);
    let order: Vec<String> = cockpit.vm.models.iter().map(|m| m.key.clone()).collect();
    assert_eq!(order.len(), 5);
    assert_eq!(down(&mut cockpit), Effect::None);
    assert_eq!(pointed_on_screen(&cockpit), order[1]);
    assert!(cockpit.picker.choice.is_some());
    press(&mut cockpit, "j");
    assert_eq!(pointed_on_screen(&cockpit), order[2]);
    press(&mut cockpit, "k");
    assert_eq!(pointed_on_screen(&cockpit), order[1]);
    up(&mut cockpit);
    assert_eq!(pointed_on_screen(&cockpit), order[0]);
    // The ends hold.
    up(&mut cockpit);
    press(&mut cockpit, "k");
    assert_eq!(pointed_on_screen(&cockpit), order[0]);
    cockpit.handle_key(key(KeyCode::End));
    assert_eq!(pointed_on_screen(&cockpit), order[4]);
    down(&mut cockpit);
    assert_eq!(pointed_on_screen(&cockpit), order[4]);
    cockpit.handle_key(key(KeyCode::Home));
    assert_eq!(pointed_on_screen(&cockpit), order[0]);
    cockpit.handle_key(key(KeyCode::PageDown));
    assert_eq!(
        pointed_on_screen(&cockpit),
        order[4],
        "ten rows is the whole list"
    );
    cockpit.handle_key(key(KeyCode::PageUp));
    assert_eq!(pointed_on_screen(&cockpit), order[0]);
    press(&mut cockpit, "G");
    assert_eq!(
        pointed_on_screen(&cockpit),
        order[0],
        "G is not a list key on the main screen"
    );
    press(&mut cockpit, "jjg");
    assert_eq!(
        pointed_on_screen(&cockpit),
        order[0],
        "g is the first model"
    );
    // Enter loads the model the ▸ is on, with no question, as the picker does when idle.
    press(&mut cockpit, "jj");
    assert_eq!(
        enter(&mut cockpit),
        Effect::Start(PendingAction::Switch {
            model: order[2].clone()
        })
    );
    assert_eq!(cockpit.overlay, Overlay::None);
}

#[test]
fn the_idle_screen_says_what_enter_loads_and_the_keys_that_move_the_arrow() {
    let mut cockpit = cockpit(IDLE);
    let footer = |cockpit: &Cockpit| render_rows(cockpit, 140, 40)[39].clone();
    let before = footer(&cockpit);
    assert!(before.contains("↑↓ select"), "{before}");
    assert!(before.contains("⏎ load Example 27B AWQ · 262k"), "{before}");
    let now = render(&cockpit, 140, 40);
    assert!(now.contains("⏎ load last model Example 27B AWQ"), "{now}");
    down(&mut cockpit);
    let after = footer(&cockpit);
    assert!(after.contains("⏎ load Example 27B MTP5 · 200k"), "{after}");
    let now = render(&cockpit, 140, 40);
    assert!(now.contains("⏎ load Example 27B MTP5"), "{now}");
    assert!(!now.contains("load last model"), "{now}");
    // Narrow: the Enter hint, help and the way out survive, the others go first.
    for (width, height) in [(80, 24), (105, 40)] {
        let narrow = render_rows(&cockpit, width, height)[usize::from(height) - 1].clone();
        for hint in ["⏎ load", "? help", "q quit"] {
            assert!(narrow.contains(hint), "{width}: {hint} not in {narrow}");
        }
    }
    // With a pop-up open the list is not the focus: its own hints show.
    press(&mut cockpit, "m");
    let popup = footer(&cockpit);
    assert!(
        popup.contains("⏎ load") && !popup.contains("select"),
        "{popup}"
    );
}

#[test]
fn a_model_that_is_not_on_disk_is_not_in_the_idle_list_and_the_keys_do_nothing_with_a_model_loaded()
{
    let mut running = cockpit(RUNNING);
    for event in [
        KeyCode::Up,
        KeyCode::Down,
        KeyCode::PageUp,
        KeyCode::PageDown,
        KeyCode::Home,
        KeyCode::End,
    ] {
        assert_eq!(running.handle_key(key(event)), Effect::None);
    }
    for letter in "jkg".chars() {
        assert_eq!(running.handle_key(ch(letter)), Effect::None);
    }
    assert!(running.picker.choice.is_none());
    assert!(!running.dirty || running.overlay == Overlay::None);
    // The footer of a running model has no list hints.
    let footer = render_rows(&running, 140, 40)[39].clone();
    assert!(!footer.contains("select"), "{footer}");
    // An idle daemon with no model on disk has nothing to select.
    let mut empty = tweaked(IDLE, |value| {
        for model in value["models"]["models"].as_array_mut().unwrap() {
            model["available"] = json!(false);
            model["availability"] = json!("missing");
        }
    });
    down(&mut empty);
    assert!(empty.picker.choice.is_none());
    assert_eq!(enter(&mut empty), Effect::None);
    assert!(!render_rows(&empty, 140, 40)[39].contains("select"));
}

#[test]
fn the_idle_choice_follows_into_the_picker_the_probe_and_a_loading_model_forgets_it() {
    let mut cockpit = cockpit(IDLE);
    press(&mut cockpit, "jj");
    let chosen = cockpit.vm.models[2].key.clone();
    assert_eq!(cockpit.probe_target().as_deref(), Some(chosen.as_str()));
    // The picker opens with its cursor on the choice, and Enter there loads it too.
    press(&mut cockpit, "m");
    let rows = cockpit.picker_rows();
    assert_eq!(rows[cockpit.picker.selected].key, chosen);
    assert_eq!(
        enter(&mut cockpit),
        Effect::Start(PendingAction::Switch {
            model: chosen.clone()
        })
    );
    // Closed again without a choice, the idle arrow is where it was left.
    let mut again = self::cockpit(IDLE);
    press(&mut again, "jj");
    press(&mut again, "m");
    escape(&mut again);
    assert_eq!(pointed_on_screen(&again), chosen);
    // A model that starts loading wipes the choice: the next idle screen starts from the last.
    again.ingest(DashboardData::from_dashboard(LOADING), now_at(1_000));
    assert!(again.picker.choice.is_none());
}

#[test]
fn the_idle_choice_is_a_model_not_a_row_so_sorting_and_show_all_do_not_change_it() {
    let mut cockpit = cockpit(IDLE);
    press(&mut cockpit, "jj");
    let chosen = cockpit.vm.models[2].key.clone();
    let name = cockpit.vm.models[2].name.clone();
    // Look at the sort orders and at every model in the pop-up, without moving the cursor.
    press(&mut cockpit, "m");
    for letters in ["o", "o", "o", "o", "a", "a"] {
        press(&mut cockpit, letters);
    }
    escape(&mut cockpit);
    assert_eq!(cockpit.overlay, Overlay::None);
    assert_eq!(pointed_on_screen(&cockpit), chosen);
    assert!(
        render(&cockpit, 140, 40).contains(&format!("⏎ load {name}")),
        "NOW still names the chosen model"
    );
    assert_eq!(
        enter(&mut cockpit),
        Effect::Start(PendingAction::Switch {
            model: chosen.clone()
        })
    );
    // The same with the sort left on a different order and every model listed.
    let mut sorted = self::cockpit(IDLE);
    press(&mut sorted, "jjm");
    press(&mut sorted, "oaa");
    press(&mut sorted, "o");
    escape(&mut sorted);
    assert_eq!(
        enter(&mut sorted),
        Effect::Start(PendingAction::Switch {
            model: chosen.clone()
        })
    );
    // Without a choice, sorting does not make one: Enter still loads the last model.
    let mut untouched = self::cockpit(IDLE);
    let last = untouched.vm.last_model.clone().unwrap().key;
    press(&mut untouched, "moo");
    escape(&mut untouched);
    assert_eq!(
        enter(&mut untouched),
        Effect::Start(PendingAction::Switch { model: last })
    );
    // A model list that comes back in another order (a model used meanwhile, one removed
    // before it) keeps the arrow on the same model.
    let mut reordered = self::cockpit(IDLE);
    press(&mut reordered, "jj");
    let mut value: Value = serde_json::from_str(IDLE).unwrap();
    value["models"]["models"].as_array_mut().unwrap().reverse();
    reordered.ingest(
        DashboardData::from_dashboard(&value.to_string()),
        now_at(1_000),
    );
    assert_eq!(pointed_on_screen(&reordered), chosen);
    assert_eq!(
        enter(&mut reordered),
        Effect::Start(PendingAction::Switch {
            model: chosen.clone()
        })
    );
    // A choice that is no longer on disk is no choice: the last model is loaded instead, and
    // the line says so.
    let mut gone = self::cockpit(IDLE);
    press(&mut gone, "jj");
    let mut value: Value = serde_json::from_str(IDLE).unwrap();
    for model in value["models"]["models"].as_array_mut().unwrap() {
        if model["key"] == chosen.as_str() {
            model["available"] = json!(false);
            model["availability"] = json!("missing");
        }
    }
    gone.ingest(
        DashboardData::from_dashboard(&value.to_string()),
        now_at(1_000),
    );
    let last = gone.vm.last_model.clone().unwrap();
    assert!(render(&gone, 140, 40).contains("⏎ load last model"));
    assert_eq!(
        enter(&mut gone),
        Effect::Start(PendingAction::Switch { model: last.key })
    );
}

#[test]
fn moving_the_cursor_in_the_picker_is_a_choice_and_a_filter_alone_is_not() {
    let mut cockpit = cockpit(IDLE);
    let last = cockpit.vm.last_model.clone().unwrap().key;
    press(&mut cockpit, "m/MTP");
    enter(&mut cockpit);
    escape(&mut cockpit);
    assert_eq!(
        pointed_on_screen(&cockpit),
        last,
        "a filter chooses nothing"
    );
    // Moving the cursor does.
    press(&mut cockpit, "mj");
    let under_cursor = cockpit.picker_rows()[cockpit.picker.selected].key.clone();
    escape(&mut cockpit);
    assert_eq!(pointed_on_screen(&cockpit), under_cursor);
}

#[test]
fn a_filter_left_in_the_picker_does_not_hide_the_idle_list() {
    let mut cockpit = cockpit(IDLE);
    press(&mut cockpit, "m/MTP");
    enter(&mut cockpit);
    // The cursor of the filtered list is the owner's choice once they move it.
    down(&mut cockpit);
    escape(&mut cockpit);
    assert_eq!(cockpit.overlay, Overlay::None);
    // The idle list still shows every model; the ▸ is on the one the cursor was left on, and
    // moving through the list works on all of them.
    let order: Vec<String> = cockpit.vm.models.iter().map(|m| m.key.clone()).collect();
    let at = order
        .iter()
        .position(|key| *key == pointed_on_screen(&cockpit))
        .expect("the arrow is on a listed model");
    assert!(
        at > 0,
        "the second match of the filter is not the first model"
    );
    for _ in at..2 {
        down(&mut cockpit);
    }
    for _ in 2..at {
        up(&mut cockpit);
    }
    assert_eq!(pointed_on_screen(&cockpit), order[2]);
    up(&mut cockpit);
    assert_eq!(pointed_on_screen(&cockpit), order[1]);
    down(&mut cockpit);
    assert_eq!(pointed_on_screen(&cockpit), order[2]);
    press(&mut cockpit, "jj");
    assert_eq!(pointed_on_screen(&cockpit), order[4]);
    press(&mut cockpit, "kkkk");
    assert_eq!(pointed_on_screen(&cockpit), order[0]);
    press(&mut cockpit, "G");
    press(&mut cockpit, "jjjj");
    assert_eq!(
        enter(&mut cockpit),
        Effect::Start(PendingAction::Switch {
            model: order[4].clone()
        })
    );
}

// ---- the model table: long names and estimates ------------------------------------------------

const LONG_NAME: &str = "Qwen 3.8 27B · OBLITERATED · NInfer NVFP4 · 200K · MTP5 · Vision";

/// The end column (exclusive, in characters) of `word` on `row`.
fn end_of(row: &str, word: &str) -> usize {
    let at = row
        .find(word)
        .unwrap_or_else(|| panic!("no {word:?} in {row:?}"));
    row[..at].chars().count() + word.chars().count()
}

/// Every model row of `screen` ends its `decode` cell (and its `ctx` cell, when the width
/// keeps the column) where the head's labels end.
fn assert_columns_aligned(screen: &[String], context: &str) {
    let head = screen
        .iter()
        .find(|row| row.contains("ctx") && row.contains("decode") && row.contains("model"))
        .unwrap_or_else(|| panic!("{context}: no head in\n{}", screen.join("\n")));
    let (ctx_end, decode_end) = (end_of(head, "ctx"), end_of(head, "decode"));
    let rows: Vec<&String> = screen
        .iter()
        .skip_while(|row| !(row.contains("ctx") && row.contains("decode") && row.contains("model")))
        .skip(1)
        .take_while(|row| row.contains("Example") || row.contains("Qwen 3.8"))
        .collect();
    assert!(rows.len() >= 5, "{context}: {} rows", rows.len());
    for row in rows {
        let chars: Vec<char> = row.chars().collect();
        for (end, name) in [(ctx_end, "ctx"), (decode_end, "decode")] {
            assert!(
                chars.get(end - 1).is_some_and(|c| !c.is_whitespace())
                    && chars.get(end).is_none_or(|c| c.is_whitespace()),
                "{context}: {name} cell ends at {end} in {row:?}"
            );
        }
    }
}

#[test]
fn one_long_name_is_cut_and_every_column_of_every_row_stays_aligned() {
    let cockpit = tweaked(IDLE, |value| {
        value["models"]["models"][1]["display_name"] = json!(LONG_NAME);
        // Without a price the table has no cost column, as in `the_estimate_is_also_in_the_idle_list…`.
        value["energy"]["tariff"] = Value::Null;
    });
    // The idle screen's table at the widths it is used at, and the pop-up.
    for width in [105, 116, 160, 228] {
        let rows = render_rows(&cockpit, width, 50);
        let long: &String = rows
            .iter()
            .find(|row| row.contains("Qwen 3.8"))
            .expect("the long row");
        assert!(long.contains('…'), "{width}: cut: {long}");
        assert!(!long.contains("MTP5 · Vision"), "{width}: {long}");
        assert_columns_aligned(&rows, &format!("idle at {width}"));
    }
    let mut popup = cockpit;
    press(&mut popup, "m");
    for width in [105, 160, 228] {
        let rows = render_rows(&popup, width, 50);
        assert_columns_aligned(&rows, &format!("pop-up at {width}"));
        assert!(
            rows.iter()
                .any(|row| row.contains("Qwen 3.8") && row.contains('…'))
        );
    }
    // A name that fits is not touched, and the column is no wider than the longest name needs.
    let plain = render_rows(&self::cockpit(IDLE), 160, 40);
    assert!(
        plain
            .iter()
            .any(|row| row.contains("Example 27B MTP5 · 200k"))
    );
    // (The footer's message may be cut; the table's names are not.)
    assert!(
        !plain[..39]
            .iter()
            .any(|row| row.contains("Example") && row.contains('…'))
    );
}

#[test]
fn the_idle_list_keeps_its_context_column_with_a_tariff_and_no_rates() {
    // The IDLE fixture: the tariff is set, no model has a rate, so the cost column is a column
    // of dashes. When the width runs short, the context the model needs outranks a dash, so the
    // dash column is what goes; with room, it stays alongside the context column.
    for (width, cost) in [
        (80, false),
        (85, false),
        (90, true),
        (105, true),
        (160, true),
        (228, true),
    ] {
        let rows = render_rows(&self::cockpit(IDLE), width, 50);
        let head = rows
            .iter()
            .find(|row| row.contains("ctx") && row.contains("decode"))
            .unwrap_or_else(|| panic!("{width}: no head in\n{}", rows.join("\n")));
        assert_eq!(
            head.contains("avg €/1M out"),
            cost,
            "{width}: the dash column keeps its rank: {head}"
        );
    }
}

/// A never-run model: `example-35b-a3b` with its peak removed, the weights on disk given and the
/// estimate the daemon sends for them (`None`: it sends none).
fn unmeasured(weights_gib: f64, estimate_mib: Option<u64>) -> Cockpit {
    tweaked(IDLE, |value| {
        let model = &mut value["models"]["models"][3];
        model["performance_history"]["peak_vram_mib"] = Value::Null;
        model["artifact_bytes"] = json!(crate::units::f64_to_u64_saturating(
            weights_gib * 1_073_741_824.0
        ));
        model["vram_estimate_mib"] = json!(estimate_mib);
    })
}

#[test]
fn a_model_that_never_ran_shows_an_estimate_from_its_weights() {
    // 20 GiB of weights, 131072 tokens of context: the daemon says 20 + 2 + 2 = 24 GiB, against
    // 30.9 free.
    let mut cockpit = unmeasured(20.0, Some(24 * 1024));
    press(&mut cockpit, "m");
    let rows = render_rows(&cockpit, 160, 40);
    let row = popup_row(&rows, "Example 35B-A3B");
    assert!(row.contains("≈ 24.0 GiB"), "{row}");
    assert!(row.contains("≈ fits"), "{row}");
    // A measured one is unchanged: no ≈.
    assert!(!popup_row(&rows, "Example 27B AWQ").contains('≈'));
    // The note says what it is made of.
    while cockpit.picker_rows()[cockpit.picker.selected].key != "example-35b-a3b" {
        press(&mut cockpit, "j");
    }
    let note = render(&cockpit, 160, 40);
    assert!(
        note.contains("≈ 24.0 GiB (estimate: 20.0 GiB weights + 4.0 GiB context and runtime)"),
        "{note}"
    );
    // The columns stay aligned with the estimate on screen.
    assert_columns_aligned(&rows, "estimate");
    // An estimate that does not fit says so with the same mark: 30 + 2 + 2 = 34 GiB.
    let mut big = unmeasured(30.0, Some(34 * 1024));
    press(&mut big, "m");
    let rows = render_rows(&big, 160, 40);
    assert!(
        popup_row(&rows, "Example 35B-A3B").contains("≈ 3.0 GiB SHORT"),
        "{}",
        popup_row(&rows, "Example 35B-A3B")
    );
}

#[test]
fn the_estimate_is_also_in_the_idle_list_and_sorts_with_the_measured_needs() {
    // No tariff in force: the idle list keeps the columns the estimate is judged on.
    let cockpit = tweaked(IDLE, |value| {
        let model = &mut value["models"]["models"][3];
        model["performance_history"]["peak_vram_mib"] = Value::Null;
        model["artifact_bytes"] = json!(crate::units::f64_to_u64_saturating(8.0 * 1_073_741_824.0));
        model["vram_estimate_mib"] = json!(Some(12 * 1024));
        value["energy"]["tariff"] = Value::Null;
    });
    let rows = render_rows(&cockpit, 160, 40);
    let idle = rows
        .iter()
        .find(|row| row.contains("Example 35B-A3B"))
        .expect("the row");
    assert!(idle.contains("≈ 12.0 GiB"), "{idle}");
    // Sorted by need, the smallest first: 12.0 (estimated) before 14.0, 16.0 ...
    let mut popup = cockpit;
    press(&mut popup, "moo");
    assert_eq!(popup.picker.sort, PickerSort::Vram);
    assert_eq!(popup.picker_rows()[0].key, "example-35b-a3b");
}

#[test]
fn a_launch_that_offloads_weights_shows_no_estimate_and_no_shortfall() {
    // 69 GiB of weights would "not fit" a 32 GiB card: 70 + 2 + 2. With the experts in system
    // RAM (or auto-fit spilling them) the daemon sends no estimate, whatever the file's size.
    let offloading = |estimate_mib: Option<u64>| unmeasured(69.0, estimate_mib);
    let mut full = offloading(Some(73 * 1024));
    press(&mut full, "m");
    let rows = render_rows(&full, 160, 40);
    assert!(popup_row(&rows, "Example 35B-A3B").contains("SHORT"));

    let mut spilling = offloading(None);
    press(&mut spilling, "m");
    let rows = render_rows(&spilling, 160, 40);
    let row = popup_row(&rows, "Example 35B-A3B");
    assert!(
        !row.contains('≈') && !row.contains("SHORT") && !row.contains("fits"),
        "{row}"
    );
    assert!(row.contains('—'), "{row}");
    assert_columns_aligned(&rows, "offloading");
    // Sorted by need it is as unknown as a model without a size: after the measured ones.
    press(&mut spilling, "oo");
    assert_eq!(spilling.picker.sort, PickerSort::Vram);
    assert_ne!(spilling.picker_rows()[0].key, "example-35b-a3b");
    // An old daemon has no such field: the cockpit works no estimate out of the weights itself.
    let old = tweaked(IDLE, |value| {
        let model = &mut value["models"]["models"][3];
        model["performance_history"]["peak_vram_mib"] = Value::Null;
        model["artifact_bytes"] = json!(crate::units::f64_to_u64_saturating(
            20.0_f64 * 1_073_741_824.0
        ));
        model.as_object_mut().unwrap().remove("vram_estimate_mib");
    });
    assert!(
        old.picker_rows()
            .iter()
            .all(|row| row.estimate_mib.is_none())
    );
}

#[test]
fn no_estimate_without_weights_and_none_for_a_backend_that_streams_its_weights() {
    // The daemon reports no size (an old daemon, or a model that is not there).
    let mut none = tweaked(IDLE, |value| {
        value["models"]["models"][3]["performance_history"]["peak_vram_mib"] = Value::Null;
    });
    press(&mut none, "m");
    let rows = render_rows(&none, 160, 40);
    let row = popup_row(&rows, "Example 35B-A3B");
    assert!(!row.contains('≈') && row.contains('—'), "{row}");
    // FreeToken keeps its experts outside VRAM, so the daemon sends it no estimate: the size of
    // its directory says nothing of the need.
    let mut stream = unmeasured(121.0, None);
    press(&mut stream, "m");
    let rows = render_rows(&stream, 160, 40);
    let row = popup_row(&rows, "Example 35B-A3B");
    assert!(!row.contains('≈') && !row.contains("SHORT"), "{row}");
}
