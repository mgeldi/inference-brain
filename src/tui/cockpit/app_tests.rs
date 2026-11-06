//! The loop's pieces: what is drawn for each state, when it is drawn, and what the clock and
//! the action worker do to the screen.

use super::app::{Savers, apply, apply_saving, colourless_terminal};
use super::colors::ColorSettings;
use super::keys::BINDINGS;
use super::state::{Cockpit, DebugTab, Effect, Now, Overlay, Toast, ToastKind, TuneTab};
use super::theme::{Mode, Theme};
use super::view;
use crate::testkit::{PATIENCE, TempDir, wait_until};
use crate::tui::error::failure_with_text;
use crate::tui::{ActionOutcome, ActionWorker, DashboardData, PendingAction};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use serde_json::Value;
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub(super) const RUNNING: &str = include_str!("../../../tests/fixtures/tui/running.json");
pub(super) const RUNNING_READY: &str =
    include_str!("../../../tests/fixtures/tui/running-ready.json");
pub(super) const RUNNING_NINFER: &str =
    include_str!("../../../tests/fixtures/tui/running-ninfer.json");
pub(super) const RUNNING_GATEWAY_ONLY: &str =
    include_str!("../../../tests/fixtures/tui/running-gateway-only.json");
pub(super) const LOADING: &str = include_str!("../../../tests/fixtures/tui/loading.json");
pub(super) const LOADING_NOPROGRESS: &str =
    include_str!("../../../tests/fixtures/tui/loading-noprogress.json");
pub(super) const LOADING_NOPEAK: &str =
    include_str!("../../../tests/fixtures/tui/loading-nopeak.json");
pub(super) const LENT: &str = include_str!("../../../tests/fixtures/tui/lent.json");
pub(super) const CRASHED: &str = include_str!("../../../tests/fixtures/tui/crashed.json");
pub(super) const IDLE: &str = include_str!("../../../tests/fixtures/tui/idle.json");
pub(super) const OLD_DAEMON: &str = include_str!("../../../tests/fixtures/tui/old-daemon.json");
pub(super) const HISTORY: &str = include_str!("../../../tests/fixtures/tui/telemetry-history.json");

pub(super) const FIXTURES: [(&str, &str); 11] = [
    ("running", RUNNING),
    ("running-ready", RUNNING_READY),
    ("running-ninfer", RUNNING_NINFER),
    ("running-gateway-only", RUNNING_GATEWAY_ONLY),
    ("loading", LOADING),
    ("loading-noprogress", LOADING_NOPROGRESS),
    ("loading-nopeak", LOADING_NOPEAK),
    ("lent", LENT),
    ("crashed", CRASHED),
    ("idle", IDLE),
    ("old-daemon", OLD_DAEMON),
];

/// The moment the running fixtures describe, on a minute boundary.
pub(super) const WALL_MS: u64 = 1_893_499_200_000;

pub(super) fn now_at(offset_ms: u64) -> Now {
    Now {
        at: Instant::now(),
        wall_ms: WALL_MS + offset_ms,
    }
}

pub(super) fn theme() -> Theme {
    Theme::new(Mode::Accent, false)
}

pub(super) fn fresh() -> Cockpit {
    Cockpit::new(theme(), now_at(0))
}

pub(super) fn cockpit(body: &str) -> Cockpit {
    let mut cockpit = fresh();
    cockpit.ingest(DashboardData::from_dashboard(body), now_at(0));
    cockpit.dirty = false;
    cockpit
}

/// The screen as text, one string per row.
pub(super) fn render_rows(cockpit: &Cockpit, width: u16, height: u16) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("a test terminal");
    terminal
        .draw(|frame| view::draw(frame, cockpit))
        .expect("draws");
    let buffer = terminal.backend().buffer();
    (0..height)
        .map(|y| {
            (0..width)
                .map(|x| buffer[(x, y)].symbol().to_string())
                .collect::<String>()
        })
        .collect()
}

pub(super) fn render(cockpit: &Cockpit, width: u16, height: u16) -> String {
    render_rows(cockpit, width, height).join("\n")
}

// ---- the header and the footer ----------------------------------------------------------------

#[test]
fn the_header_chip_says_glyph_and_word_for_every_state() {
    let with_resume = {
        let mut value: Value = serde_json::from_str(LENT).unwrap();
        value["status"]["lease"] = serde_json::json!({
            "holders": [],
            "resume": {"model": "example-27b-awq", "need_mib": 30_000, "free_mib": 900}
        });
        value.to_string()
    };
    let table: [(&str, &str); 11] = [
        (RUNNING, "● RUNNING"),
        (RUNNING_READY, "● RUNNING"),
        (RUNNING_NINFER, "● RUNNING"),
        (LOADING, "LOADING"),
        (LENT, "◌ GPU LENT"),
        (&with_resume, "◌ GPU LENT"),
        (CRASHED, "✕ CRASHED"),
        (IDLE, "○ IDLE"),
        ("not json", "✕ NO DAEMON"),
        (OLD_DAEMON, "● RUNNING"),
        (LOADING_NOPEAK, "LOADING"),
    ];
    for (body, chip) in table {
        let rows = render_rows(&cockpit(body), 105, 40);
        assert!(rows[0].contains("◆ INFERENCE BRAIN"), "{}", rows[0]);
        assert!(rows[0].contains(chip), "{chip} not in {:?}", rows[0]);
    }
    let connecting = render_rows(&fresh(), 105, 40);
    assert!(connecting[0].contains("◌ CONNECTING"), "{}", connecting[0]);
}

#[test]
fn a_loading_chip_spins_through_four_glyphs() {
    let mut cockpit = cockpit(LOADING);
    let mut seen = Vec::new();
    for frame in 0..4 {
        cockpit.spinner = 1_000 + frame;
        let header = render_rows(&cockpit, 105, 40)[0].clone();
        let glyph = ['◐', '◓', '◑', '◒']
            .into_iter()
            .find(|glyph| header.contains(&format!("{glyph} LOADING")))
            .expect("a spinner glyph");
        seen.push(glyph);
    }
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen.len(), 4, "{seen:?}");
}

#[test]
fn the_header_names_the_model_and_the_right_hand_details_give_way_first() {
    let cockpit = cockpit(RUNNING);
    let wide = render_rows(&cockpit, 130, 40)[0].clone();
    for want in ["Example 27B AWQ", "deep · think", "up ", ":8081"] {
        assert!(wide.contains(want), "{want} not in {wide:?}");
    }
    // Squeezed, whole details drop, port first, and the chip stays.
    let narrow = render_rows(&cockpit, 60, 40)[0].clone();
    assert!(
        narrow.contains("● RUNNING") && narrow.contains("◆ INFERENCE BRAIN"),
        "{narrow}"
    );
    assert!(!narrow.contains(":8081"), "{narrow}");
    // Never a cut word: every width from the minimum keeps what shows whole.
    for width in 60..=140 {
        let header = render_rows(&cockpit, width, 40)[0].clone();
        assert!(header.contains("● RUNNING"), "{width}: {header}");
        if header.contains("up ") {
            assert!(header.contains("deep"), "{width}: {header}");
        }
        if header.contains(":80") {
            assert!(header.contains(":8081"), "{width}: {header}");
        }
    }
}

#[test]
fn a_switch_names_what_the_daemon_is_doing_not_the_stale_startup_state() {
    let mut value: Value = serde_json::from_str(LOADING).unwrap();
    value["transition"]["phase"] = "saving_cache".into();
    let cockpit = cockpit(&value.to_string());
    let header = render_rows(&cockpit, 130, 40)[0].clone();
    assert!(header.contains("saving the cache"), "{header}");
}

#[test]
fn the_footer_shows_the_last_event_and_the_hints_for_the_screen() {
    let cockpit = cockpit(RUNNING);
    let footer = render_rows(&cockpit, 140, 40)[39].clone();
    assert!(footer.contains("● "), "{footer}");
    assert!(footer.contains("started model=example-27b-awq"), "{footer}");
    for hint in [
        "m models",
        "b pin models",
        "t tune",
        "s settings",
        "d debug",
        "? help",
    ] {
        assert!(footer.contains(hint), "{hint} not in {footer:?}");
    }
    // Today's synthetic event uses only a time of day, without a "today" prefix.
    assert!(!footer.contains("today"), "{footer}");
}

#[test]
fn the_hints_follow_the_state_and_the_open_pop_up() {
    let footer = |body: &str, overlay: Overlay| {
        let mut cockpit = cockpit(body);
        cockpit.overlay = overlay;
        render_rows(&cockpit, 105, 40)[39].clone()
    };
    // Idle: the keys that move the ▸ and what Enter loads (the model used last until it moves).
    let idle = footer(IDLE, Overlay::None);
    assert!(idle.contains("↑↓ select"), "{idle}");
    assert!(idle.contains("⏎ load Example 27B AWQ"), "{idle}");
    assert!(footer(LENT, Overlay::None).contains("G take back"));
    assert!(footer(CRASHED, Overlay::None).contains("R restart"));
    assert!(!footer(RUNNING, Overlay::None).contains("G take back"));
    assert!(footer(RUNNING, Overlay::Models).contains("/ filter"));
    assert!(footer(RUNNING, Overlay::Tune(TuneTab::Modes)).contains("p price"));
    assert!(footer(RUNNING, Overlay::Tune(TuneTab::Probe)).contains("Q quick"));
    assert!(footer(RUNNING, Overlay::Settings).contains("Esc save & close"));
    assert!(footer(RUNNING, Overlay::Debug(DebugTab::Logs)).contains("s stream"));
    assert!(footer(RUNNING, Overlay::Debug(DebugTab::Events)).contains("Tab tab"));
    assert!(footer(RUNNING, Overlay::Confirm(PendingAction::Stop)).contains("y yes"));
    assert!(footer(RUNNING, Overlay::Help).contains("Esc close"));
}

#[test]
fn a_toast_takes_the_footer_over_from_the_event() {
    let mut cockpit = cockpit(RUNNING);
    for (kind, text) in [
        (ToastKind::Info, "restart…"),
        (ToastKind::Success, "✓ restart"),
        (ToastKind::Error, "✕ restart: HTTP 409"),
    ] {
        cockpit.toast = Some(Toast {
            text: text.to_string(),
            kind,
            expires: None,
        });
        let footer = render_rows(&cockpit, 105, 40)[39].clone();
        assert!(footer.contains(text), "{footer}");
        assert!(!footer.contains("started model"), "{footer}");
    }
}

#[test]
fn hints_are_dropped_whole_and_the_message_is_cut_at_a_word() {
    let cockpit = cockpit(RUNNING);
    let hints = [
        "m models", "t tune", "d debug", "w window", "? help", "q quit",
    ];
    let mut last_count = usize::MAX;
    for width in 60..=200 {
        let footer = render_rows(&cockpit, width, 40)[39].clone();
        let trimmed = footer.trim_end();
        // The message keeps a floor of columns: at least its first word shows.
        assert!(
            trimmed.contains("● ") && trimmed.contains("started"),
            "{width}: {trimmed:?}"
        );
        // The row ends with a whole hint, never a piece of one.
        assert!(
            hints.iter().any(|hint| trimmed.ends_with(hint)),
            "{width}: {trimmed:?}"
        );
        // Hints only come back as the terminal widens.
        let count = hints.iter().filter(|hint| trimmed.contains(*hint)).count();
        assert!(count >= 1);
        if width > 60 {
            assert!(
                count >= last_count,
                "{width}: {count} hints after {last_count} in a narrower footer"
            );
        }
        last_count = count;
        // A shortened message ends in `…` after a whole word of the event's text.
        if let Some(cut) = trimmed.find('…') {
            let before = &trimmed[..cut];
            let word = before.rsplit(' ').next().unwrap_or_default();
            assert!(
                "started model=example-27b-awq preset=balanced port=8081 pid=4242"
                    .split(' ')
                    .any(|whole| whole == word),
                "{width}: cut a word: {trimmed:?}"
            );
        }
    }
}

// ---- the help ---------------------------------------------------------------------------------

#[test]
fn help_lists_every_binding() {
    let mut cockpit = cockpit(RUNNING);
    cockpit.overlay = Overlay::Help;
    let screen = render(&cockpit, 120, 90);
    for binding in BINDINGS {
        assert!(
            screen.contains(binding.help),
            "{:?} {:?} is missing from the help",
            binding.scope,
            binding.help
        );
    }
    for heading in [
        "Main screen",
        "In every pop-up",
        "Model picker",
        "Tune",
        "Debug",
        "Confirmation",
    ] {
        assert!(screen.contains(heading), "{heading}");
    }
    // Keys are drawn the way a person reads them.
    assert!(screen.contains("⏎") && screen.contains("↑ k"));
}

#[test]
fn help_scrolls_when_the_terminal_is_short() {
    let mut cockpit = cockpit(RUNNING);
    cockpit.overlay = Overlay::Help;
    let top = render(&cockpit, 100, 24);
    assert!(top.contains("Main screen"));
    assert!(!top.contains("Confirmation"));
    cockpit.help_scroll = usize::MAX;
    let bottom = render(&cockpit, 100, 24);
    assert!(bottom.contains("Confirmation"), "{bottom}");
    assert!(bottom.contains("cancel"), "{bottom}");
}

// ---- sizes ------------------------------------------------------------------------------------

#[test]
fn tiny_terminals_never_panic() {
    let overlays = [
        Overlay::None,
        Overlay::Models,
        Overlay::Tune(super::state::TuneTab::Modes),
        Overlay::Debug(super::state::DebugTab::Events),
        Overlay::Help,
        Overlay::Confirm(PendingAction::Stop),
    ];
    for (width, height) in [
        (60, 15),
        (40, 10),
        (1, 1),
        (59, 60),
        (200, 15),
        (60, 16),
        (61, 17),
    ] {
        for (name, body) in FIXTURES {
            for overlay in &overlays {
                let mut cockpit = cockpit(body);
                cockpit.overlay = overlay.clone();
                let rows = render_rows(&cockpit, width, height);
                assert_eq!(rows.len(), usize::from(height), "{name}");
            }
        }
        let empty = render_rows(&fresh(), width, height);
        assert_eq!(empty.len(), usize::from(height));
    }
    let small = render_rows(&cockpit(RUNNING), 60, 15);
    assert!(small[0].contains("too small"), "{}", small[0]);
    assert!(small[0].contains("60x16"), "{}", small[0]);
}

#[test]
fn every_state_draws_at_every_size() {
    for (width, height) in [(80, 24), (105, 40), (160, 50), (220, 60)] {
        for (name, body) in FIXTURES {
            let rows = render_rows(&cockpit(body), width, height);
            assert!(
                rows[0].contains("INFERENCE BRAIN"),
                "{name} {width}x{height}"
            );
            assert!(
                rows[usize::from(height) - 1].contains("help"),
                "{name} {width}x{height}"
            );
        }
    }
}

// ---- when to draw -----------------------------------------------------------------------------

#[test]
fn redraw_only_when_dirty() {
    let mut cockpit = cockpit(RUNNING);
    let mut frames = 0;
    let mut now = now_at(5_000);
    for _ in 0..5 {
        now.wall_ms += crate::clock::saturating_ms(cockpit.next_deadline(now).as_millis());
        now.at += cockpit.next_deadline(now);
        cockpit.on_tick(now);
        let drew = cockpit
            .draw_if_dirty(|_| {
                frames += 1;
                Ok::<(), ()>(())
            })
            .unwrap();
        assert!(!drew);
    }
    assert_eq!(frames, 0, "nothing changed, so nothing was drawn");

    // New data draws exactly once.
    cockpit.ingest(DashboardData::from_dashboard(RUNNING), now);
    for expected in [true, false, false] {
        let drew = cockpit
            .draw_if_dirty(|_| {
                frames += 1;
                Ok::<(), ()>(())
            })
            .unwrap();
        assert_eq!(drew, expected);
    }
    assert_eq!(frames, 1);
}

#[test]
fn a_failed_draw_stays_dirty() {
    let mut cockpit = cockpit(RUNNING);
    cockpit.dirty = true;
    assert_eq!(
        cockpit.draw_if_dirty(|_| Err::<(), _>("no tty")),
        Err("no tty")
    );
    assert!(cockpit.dirty);
}

#[test]
fn the_spinner_redraws_every_125_ms_while_loading_and_never_otherwise() {
    let mut loading = cockpit(LOADING);
    for step in 1..=8u64 {
        let now = now_at(step * 125);
        loading.on_tick(now);
        assert!(loading.dirty, "frame {step}");
        loading.dirty = false;
        // The same frame again is not a new frame.
        loading.on_tick(now_at(step * 125 + 10));
        assert!(!loading.dirty, "frame {step} repeated");
    }
    let mut running = cockpit(RUNNING);
    for step in 1..=8u64 {
        running.on_tick(now_at(step * 125));
        assert!(!running.dirty);
    }
}

#[test]
fn the_next_deadline_is_the_soonest_thing_that_is_due() {
    // Nothing due: the mailbox check.
    let running = cockpit(RUNNING_READY);
    assert_eq!(
        running.next_deadline(now_at(5_000)),
        Duration::from_millis(250)
    );
    // Loading: the next 125 ms frame, aligned to the wall clock.
    let loading = cockpit(LOADING);
    assert_eq!(
        loading.next_deadline(now_at(5_000)),
        Duration::from_millis(125)
    );
    assert_eq!(
        loading.next_deadline(now_at(5_100)),
        Duration::from_millis(25)
    );
    // The minute boundary comes before the mailbox check.
    assert_eq!(
        running.next_deadline(now_at(59_900)),
        Duration::from_millis(100)
    );
    // A toast that expires sooner.
    let mut toasted = cockpit(RUNNING);
    let now = now_at(5_000);
    toasted.toast = Some(Toast {
        text: "✓ restart".into(),
        kind: ToastKind::Success,
        expires: Some(now.at + Duration::from_millis(40)),
    });
    assert_eq!(toasted.next_deadline(now), Duration::from_millis(40));
    // One that is already over asks for no wait at all.
    let later = Now {
        at: now.at + Duration::from_secs(1),
        ..now
    };
    assert_eq!(toasted.next_deadline(later), Duration::ZERO);
}

#[test]
fn a_toast_clears_itself_when_it_expires_but_an_error_stays() {
    let mut cockpit = cockpit(RUNNING);
    let now = now_at(5_000);
    cockpit.toast = Some(Toast {
        text: "✓ restart".into(),
        kind: ToastKind::Success,
        expires: Some(now.at + Duration::from_secs(8)),
    });
    cockpit.on_tick(now);
    assert!(cockpit.toast.is_some() && !cockpit.dirty);
    let after = Now {
        at: now.at + Duration::from_secs(9),
        ..now
    };
    cockpit.on_tick(after);
    assert!(cockpit.toast.is_none() && cockpit.dirty);

    cockpit.dirty = false;
    cockpit.toast = Some(Toast {
        text: "✕ restart: HTTP 409".into(),
        kind: ToastKind::Error,
        expires: None,
    });
    let much_later = Now {
        at: now.at + Duration::from_secs(3_600),
        ..now
    };
    cockpit.on_tick(much_later);
    assert!(cockpit.toast.is_some() && !cockpit.dirty);
}

#[test]
fn a_new_minute_rebuilds_the_view_model_so_relative_times_move() {
    let mut cockpit = cockpit(RUNNING);
    let built = cockpit.vm.now_ms;
    cockpit.on_tick(now_at(30_000));
    assert_eq!(cockpit.vm.now_ms, built);
    assert!(!cockpit.dirty);
    cockpit.on_tick(now_at(60_000));
    assert_eq!(cockpit.vm.now_ms, WALL_MS + 60_000);
    assert!(cockpit.dirty);
}

// ---- data -------------------------------------------------------------------------------------

/// `body` without its finished requests: the speed history paints those into the samples (see
/// `SpeedHistory::paint`), which tests that count the live samples one by one do not want.
pub(super) fn quiet(body: &str) -> String {
    let mut value: Value = serde_json::from_str(body).expect("a fixture is valid JSON");
    value["telemetry"]["recent_requests"] = Value::Array(Vec::new());
    // The public port saw no request either (T-094): its count would say the model is not idle.
    for key in ["in_flight", "started_1m", "started_10m", "started_1h"] {
        value["status"]["request_telemetry"]["gateway"][key] = serde_json::json!(0);
    }
    value.to_string()
}

#[test]
fn a_snapshot_marks_the_screen_stale_and_adds_a_speed_sample() {
    let mut cockpit = fresh();
    assert!(cockpit.dirty, "the first frame is always due");
    cockpit.dirty = false;
    cockpit.ingest(DashboardData::from_dashboard(&quiet(RUNNING)), now_at(0));
    assert!(cockpit.dirty);
    let samples = cockpit.speed.window(cockpit.window);
    assert_eq!(samples.len(), 1);
    assert_eq!(samples[0].t_ms, WALL_MS);
    assert_eq!(samples[0].gpu_util, Some(80.0));
    assert_eq!(samples[0].power_w, Some(180.0));
}

#[test]
fn between_requests_the_rates_are_zero_and_without_a_model_they_are_unknown() {
    let ready = cockpit(&quiet(RUNNING_READY));
    let sample = ready.speed.window(ready.window)[0];
    assert_eq!(
        (sample.decode_tps, sample.prompt_tps),
        (Some(0.0), Some(0.0))
    );
    let idle = cockpit(IDLE);
    let sample = idle.speed.window(idle.window)[0];
    assert_eq!((sample.decode_tps, sample.prompt_tps), (None, None));
    assert!(
        sample.gpu_util.is_some(),
        "the card is observed whatever the model does"
    );
}

#[test]
fn a_different_model_process_starts_a_fresh_speed_history() {
    let mut cockpit = fresh();
    let running = quiet(RUNNING);
    for second in 0..5u64 {
        cockpit.ingest(
            DashboardData::from_dashboard(&running),
            now_at(second * 1_000),
        );
    }
    assert_eq!(cockpit.speed.window(cockpit.window).len(), 5);

    // The same model, restarted under another pid.
    let restarted = {
        let mut value: Value = serde_json::from_str(&running).unwrap();
        value["status"]["pid"] = 9_999.into();
        value["runtime"]["primary"]["pid"] = 9_999.into();
        value["telemetry"]["pid"] = 9_999.into();
        value.to_string()
    };
    cockpit.ingest(DashboardData::from_dashboard(&restarted), now_at(5_000));
    assert_eq!(
        cockpit.speed.window(cockpit.window).len(),
        1,
        "history restarted"
    );

    // The same process again keeps growing it.
    cockpit.ingest(DashboardData::from_dashboard(&restarted), now_at(6_000));
    assert_eq!(cockpit.speed.window(cockpit.window).len(), 2);
}

#[test]
fn the_daemons_history_seeds_the_chart_once_a_snapshot_names_its_lifecycle() {
    // The history arrives before any snapshot: it waits.
    let mut cockpit = fresh();
    cockpit.offer_history(HISTORY.to_string());
    assert!(cockpit.speed.window(cockpit.window).is_empty());
    cockpit.dirty = false;
    let running = quiet(RUNNING);
    cockpit.ingest(DashboardData::from_dashboard(&running), now_at(1_000));
    let ten_minutes = cockpit.speed.window(cockpit.window).len();
    assert!(ten_minutes >= 600, "{ten_minutes}");
    assert!(cockpit.dirty);

    // The snapshot first, the history after.
    let mut cockpit = self::cockpit(RUNNING);
    cockpit.offer_history(HISTORY.to_string());
    assert!(cockpit.speed.window(cockpit.window).len() > 500);

    // A history of another lifecycle is dropped, and not kept for later.
    let mut other = self::cockpit(&running);
    other.offer_history(HISTORY.replace("\"generation\": 3", "\"generation\": 2"));
    assert_eq!(other.speed.window(other.window).len(), 1);
    other.ingest(DashboardData::from_dashboard(&running), now_at(2_000));
    assert_eq!(other.speed.window(other.window).len(), 2);
}

// ---- actions ----------------------------------------------------------------------------------

fn wait_for_completion(actions: &mut ActionWorker) {
    wait_until("the action to finish", PATIENCE, || actions.poll());
}

#[test]
fn an_action_shows_progress_and_then_an_error_toast_that_stays() {
    let mut cockpit = cockpit(RUNNING);
    // Nothing listens there, so the action fails.
    let mut actions = ActionWorker::new(PathBuf::from("/nonexistent/inference.sock"));
    assert!(!apply(
        &mut cockpit,
        Effect::Start(PendingAction::Restart),
        &mut actions
    ));
    let toast = cockpit.toast.clone().expect("progress");
    assert_eq!(
        (toast.text.as_str(), toast.kind),
        ("restart…", ToastKind::Info)
    );
    assert!(cockpit.dirty);

    wait_for_completion(&mut actions);
    cockpit.action_finished(actions.take_outcome(), now_at(0));
    let toast = cockpit.toast.clone().expect("outcome");
    assert_eq!(toast.kind, ToastKind::Error);
    assert!(toast.text.starts_with("✕ restart: "), "{}", toast.text);
    assert_eq!(toast.expires, None);
    assert!(render_rows(&cockpit, 105, 40)[39].contains("✕ restart: "));
}

#[test]
fn a_second_action_while_one_runs_is_refused_in_the_footer() {
    let mut cockpit = cockpit(RUNNING);
    let mut actions = ActionWorker::new(PathBuf::from("/nonexistent/inference.sock"));
    apply(
        &mut cockpit,
        Effect::Start(PendingAction::Stop),
        &mut actions,
    );
    apply(
        &mut cockpit,
        Effect::Start(PendingAction::Restart),
        &mut actions,
    );
    let toast = cockpit.toast.clone().expect("a message");
    assert_eq!(toast.text, "wait for the running action to finish");
    wait_for_completion(&mut actions);
}

#[test]
fn quit_leaves_the_loop_and_nothing_else_does() {
    let mut cockpit = cockpit(RUNNING);
    let mut actions = ActionWorker::new(PathBuf::from("/nonexistent/inference.sock"));
    assert!(apply(&mut cockpit, Effect::Quit, &mut actions));
    assert!(!apply(&mut cockpit, Effect::None, &mut actions));
    assert!(cockpit.toast.is_none());
}

#[test]
fn saving_comparison_pin_keeps_session_choice_on_error_and_starts_no_model_action() {
    let mut cockpit = cockpit(RUNNING);
    let mut actions = ActionWorker::new(PathBuf::from("/nonexistent/inference.sock"));
    let pins = std::cell::RefCell::new(Vec::new());
    let save_pin = |pinned| {
        pins.borrow_mut().push(pinned);
        Ok(())
    };
    let no_colors = |_: &ColorSettings| panic!("pin changed colors");
    assert!(!apply_saving(
        &mut cockpit,
        Effect::SaveComparisonPin(true),
        &mut actions,
        &Savers {
            colors: &no_colors,
            comparison_pin: &save_pin
        }
    ));
    assert!(cockpit.comparison_pinned);
    assert_eq!(*pins.borrow(), [true]);
    assert_eq!(cockpit.toast.as_ref().unwrap().kind, ToastKind::Success);
    assert!(actions.is_idle());
    let broken = |_: bool| Err(failure_with_text("permission denied"));
    assert!(!apply_saving(
        &mut cockpit,
        Effect::SaveComparisonPin(false),
        &mut actions,
        &Savers {
            colors: &no_colors,
            comparison_pin: &broken
        }
    ));
    assert!(!cockpit.comparison_pinned);
    assert!(actions.is_idle());
    let toast = cockpit.toast.as_ref().unwrap();
    assert_eq!(toast.kind, ToastKind::Error);
    assert!(
        toast.text.contains("comparison")
            && toast.text.contains("not saved")
            && toast.text.contains("permission denied"),
        "{}",
        toast.text
    );
    assert!(toast.expires.is_none());
}

#[test]
fn comparison_pin_is_discoverable_in_main_picker_footers_and_help() {
    let mut cockpit = cockpit(RUNNING);
    for pinned in [false, true] {
        cockpit.comparison_pinned = pinned;
        let hint = if pinned {
            "b unpin models"
        } else {
            "b pin models"
        };
        for overlay in [Overlay::None, Overlay::Models] {
            cockpit.overlay = overlay;
            let footer = render_rows(&cockpit, 200, 50)[49].clone();
            assert!(footer.contains(hint), "{footer}");
        }
    }
    assert!(
        BINDINGS
            .iter()
            .filter(|binding| binding.keys.contains(&"b"))
            .all(|binding| binding.help.contains("comparison"))
    );
}

/// The daemon's reply to the hand-over: the tariff it holds, and whether it took ours.
fn applied_reply(applied: bool) -> String {
    serde_json::json!({
        "currency": "EUR",
        "steps": [],
        "current": { "per_kwh": 0.32, "since_ms": WALL_MS },
        "revision": 1,
        "applied": applied
    })
    .to_string()
}

#[test]
fn a_legacy_price_moves_to_the_daemon_once_and_the_key_goes_with_it() {
    let temp = TempDir::new("tui-migrate-price");
    let path = temp.path().join("tui.toml");
    std::fs::write(&path, "[cost]\nkwh_price_eur = 0.32\n").unwrap();

    let mut body: Value = serde_json::from_str(RUNNING).unwrap();
    body["energy"]["tariff"] = Value::Null;
    let body = body.to_string();

    // The daemon holds no tariff and its ledger is writable: the price tui.toml still
    // holds goes there, for the whole history.
    let mut cockpit = fresh();
    cockpit.handover.settings(Some(path.clone()));
    cockpit.ingest(DashboardData::from_dashboard(&body), now_at(0));
    assert_eq!(
        cockpit.pending_effect.take(),
        Some(Effect::Start(PendingAction::MigrateTariff {
            per_kwh: 0.32
        })),
        "the move is queued"
    );
    // Once per run: a snapshot that says the same thing does not re-send it.
    cockpit.ingest(DashboardData::from_dashboard(&body), now_at(1_000));
    assert!(cockpit.pending_effect.is_none());

    // The move lands and the daemon took the price: the key goes, and the footer says so.
    cockpit.action_finished(
        Some(ActionOutcome {
            action: PendingAction::MigrateTariff { per_kwh: 0.32 },
            result: Ok(applied_reply(true)),
        }),
        now_at(2_000),
    );
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains("kwh_price_eur"), "{text}");
    let toast = cockpit.toast.as_ref().unwrap();
    assert_eq!(toast.kind, ToastKind::Success);
    assert_eq!(
        toast.text,
        "✓ electricity price moved to the background service"
    );
}

#[test]
fn a_reply_that_kept_its_price_does_not_say_moved() {
    let temp = TempDir::new("tui-migrate-applied-false");
    let path = temp.path().join("tui.toml");
    std::fs::write(&path, "[cost]\nkwh_price_eur = 0.32\n").unwrap();

    let mut body: Value = serde_json::from_str(RUNNING).unwrap();
    body["energy"]["tariff"] = Value::Null;
    let mut cockpit = fresh();
    cockpit.handover.settings(Some(path.clone()));
    cockpit.ingest(DashboardData::from_dashboard(&body.to_string()), now_at(0));
    assert!(
        cockpit.pending_effect.take().is_some(),
        "the move is queued"
    );

    // The daemon answered that it kept its own price: a first-wins reply. The key still
    // goes out of the file, and the footer does not call the price a move.
    cockpit.action_finished(
        Some(ActionOutcome {
            action: PendingAction::MigrateTariff { per_kwh: 0.32 },
            result: Ok(applied_reply(false)),
        }),
        now_at(2_000),
    );
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains("kwh_price_eur"), "{text}");
    let toast = cockpit.toast.as_ref().unwrap();
    assert_eq!(toast.kind, ToastKind::Info);
    assert_eq!(
        toast.text,
        "the older price €0.32 in tui.toml was not handed over: the background service already has a price"
    );
}

#[test]
fn a_failed_handover_says_so_and_keeps_the_key_for_the_next_run() {
    let temp = TempDir::new("tui-migrate-failed");
    let path = temp.path().join("tui.toml");
    std::fs::write(&path, "[cost]\nkwh_price_eur = 0.32\n").unwrap();

    let mut body: Value = serde_json::from_str(RUNNING).unwrap();
    body["energy"]["tariff"] = Value::Null;
    let body = body.to_string();
    let mut cockpit = fresh();
    cockpit.handover.settings(Some(path.clone()));
    cockpit.ingest(DashboardData::from_dashboard(&body), now_at(0));
    let effect = cockpit.pending_effect.take().unwrap();

    // The running message of the move, from the effect.
    let mut actions = ActionWorker::new(PathBuf::from("/nonexistent/inference.sock"));
    apply(&mut cockpit, effect, &mut actions);
    assert_eq!(
        cockpit.toast.as_ref().unwrap().text,
        "move the electricity price to the background service…"
    );

    // The daemon did not take it: the running message is replaced, and the key stays for
    // the next run.
    wait_for_completion(&mut actions);
    cockpit.action_finished(actions.take_outcome(), now_at(2_000));
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("kwh_price_eur = 0.32"), "{text}");
    let toast = cockpit.toast.as_ref().unwrap();
    assert_eq!(toast.kind, ToastKind::Error);
    assert_eq!(toast.expires, None);
    assert!(
        toast
            .text
            .starts_with("✕ move the electricity price to the background service: "),
        "{}",
        toast.text
    );
}

#[test]
fn a_daemon_with_a_tariff_needs_no_migration() {
    let temp = TempDir::new("tui-migrate-notariff");
    let path = temp.path().join("tui.toml");
    std::fs::write(&path, "[cost]\nkwh_price_eur = 0.32\n").unwrap();
    // The RUNNING fixture's daemon already holds the price: the first client that hands
    // over a price wins, so nothing is sent and the older one goes out of the file, with
    // the footer's words.
    let mut cockpit = fresh();
    cockpit.handover.settings(Some(path.clone()));
    cockpit.ingest(DashboardData::from_dashboard(RUNNING), now_at(0));
    assert!(cockpit.pending_effect.is_none());
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains("kwh_price_eur"), "{text}");
    let toast = cockpit.toast.as_ref().unwrap();
    assert_eq!(toast.kind, ToastKind::Info);
    assert_eq!(
        toast.text,
        "the older price €0.32 in tui.toml was not handed over: the background service already has a price"
    );
}

#[test]
fn a_ledger_that_cannot_keep_a_price_is_asked_again() {
    let temp = TempDir::new("tui-migrate-wait");
    let path = temp.path().join("tui.toml");
    std::fs::write(&path, "[cost]\nkwh_price_eur = 0.32\n").unwrap();

    let mut body: Value = serde_json::from_str(RUNNING).unwrap();
    body["energy"]["tariff"] = Value::Null;
    body["energy"]["persistence"]["status"] = Value::String("memory_only".into());
    let memory = body.to_string();

    let mut cockpit = fresh();
    cockpit.handover.settings(Some(path.clone()));
    // A price handed to a ledger that cannot keep it would be lost with the daemon: wait,
    // and try again at the next snapshot.
    cockpit.ingest(DashboardData::from_dashboard(&memory), now_at(0));
    assert!(cockpit.pending_effect.is_none(), "a wait is not a decision");
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("kwh_price_eur = 0.32"), "{text}");

    // The ledger is writable now: the decision is made.
    body["energy"]["persistence"]["status"] = Value::String("writable".into());
    cockpit.ingest(
        DashboardData::from_dashboard(&body.to_string()),
        now_at(1_000),
    );
    assert_eq!(
        cockpit.pending_effect.take(),
        Some(Effect::Start(PendingAction::MigrateTariff {
            per_kwh: 0.32
        }))
    );
}

#[test]
fn a_snapshot_without_energy_is_no_decision_for_the_handover() {
    let temp = TempDir::new("tui-migrate-noenergy");
    let path = temp.path().join("tui.toml");
    std::fs::write(&path, "[cost]\nkwh_price_eur = 0.32\n").unwrap();

    let mut body: Value = serde_json::from_str(RUNNING).unwrap();
    body["energy"] = Value::Null;
    let no_energy = body.to_string();

    let mut cockpit = fresh();
    cockpit.handover.settings(Some(path.clone()));
    // A daemon without the energy component says nothing the hand-over can decide from.
    cockpit.ingest(DashboardData::from_dashboard(&no_energy), now_at(0));
    assert!(cockpit.pending_effect.is_none());
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("kwh_price_eur = 0.32"), "{text}");

    // The daemon now has the component and no price: the decision is made.
    body["energy"] = serde_json::json!({
        "tariff": null,
        "sources": { "cpu": "hwmon", "gpu": "counter" },
        "persistence": { "status": "writable", "error": null },
        "recorded_since_ms": null
    });
    cockpit.ingest(
        DashboardData::from_dashboard(&body.to_string()),
        now_at(1_000),
    );
    assert_eq!(
        cockpit.pending_effect.take(),
        Some(Effect::Start(PendingAction::MigrateTariff {
            per_kwh: 0.32
        }))
    );
}

#[cfg(unix)]
#[test]
fn the_handover_posts_the_settings_price_for_the_whole_history() {
    use crate::platform::ipc::UnixListener;
    use std::io::{Read, Write};
    use std::sync::mpsc;
    use std::thread;

    // A daemon that records what the hand-over posts and answers as if it had no price.
    let dir = TempDir::new("tui-handover-daemon");
    let socket = dir.path().join("s");
    let listener = UnixListener::bind(&socket).unwrap();
    let (sent, got) = mpsc::channel();
    let worker = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = String::new();
        stream.read_to_string(&mut request).unwrap();
        sent.send(request).unwrap();
        let reply = serde_json::json!({
            "currency": "EUR",
            "steps": [],
            "current": { "per_kwh": 0.3285, "since_ms": WALL_MS },
            "revision": 1,
            "applied": true
        })
        .to_string();
        write!(
            stream,
            "HTTP/1.1 200 response\r\nContent-Length: {}\r\n\r\n{reply}",
            reply.len()
        )
        .unwrap();
    });

    let temp = TempDir::new("tui-handover-file");
    let path = temp.path().join("tui.toml");
    std::fs::write(&path, "[cost]\nkwh_price_eur = 0.3285\n").unwrap();

    let mut body: Value = serde_json::from_str(RUNNING).unwrap();
    body["energy"]["tariff"] = Value::Null;
    let mut cockpit = fresh();
    cockpit.handover.settings(Some(path));
    cockpit.ingest(DashboardData::from_dashboard(&body.to_string()), now_at(0));
    let effect = cockpit.pending_effect.take().unwrap();

    let mut actions = ActionWorker::new(socket);
    apply(&mut cockpit, effect, &mut actions);
    wait_for_completion(&mut actions);
    cockpit.action_finished(actions.take_outcome(), now_at(2_000));
    worker.join().unwrap();

    let request = got.recv().unwrap();
    let (head, posted) = request.split_once("\r\n\r\n").unwrap();
    assert!(head.starts_with("POST /energy/tariff"), "{request}");
    let body: Value = serde_json::from_str(posted).unwrap();
    assert_eq!(body["per_kwh"], 0.3285);
    assert_eq!(body["currency"], "EUR");
    assert_eq!(body["applies"], "whole_history");
    assert_eq!(body["if_absent"], true);
    assert_eq!(body["clear"], false);
    let toast = cockpit.toast.as_ref().unwrap();
    assert_eq!(
        toast.text,
        "✓ electricity price moved to the background service"
    );
}

#[test]
fn a_finished_action_becomes_a_one_line_toast() {
    let finish = |action: PendingAction, result: Result<&str, &str>| {
        let mut cockpit = cockpit(RUNNING);
        let now = now_at(0);
        cockpit.action_finished(
            Some(ActionOutcome {
                action,
                result: result.map(str::to_string).map_err(failure_with_text),
            }),
            now,
        );
        (cockpit.toast.clone().expect("a toast"), now)
    };
    let (toast, now) = finish(PendingAction::Restart, Ok("{\"ok\":true,\"pid\":4242}"));
    assert_eq!(toast.text, "✓ restart");
    assert_eq!(toast.kind, ToastKind::Success);
    assert_eq!(toast.expires, Some(now.at + Duration::from_secs(8)));

    let (toast, _) = finish(
        PendingAction::Restart,
        Err("HTTP 409: transition already running"),
    );
    assert_eq!(
        toast.text,
        "✕ restart: HTTP 409: transition already running"
    );
    assert_eq!(toast.kind, ToastKind::Error);
    assert_eq!(toast.expires, None);

    // Only the first line of a long reason, cut at a word.
    let long = format!("{} {}\nsecond line", "word".repeat(12), "tail ".repeat(20));
    let (toast, _) = finish(PendingAction::Stop, Err(&long));
    assert!(
        toast.text.starts_with("✕ stop to fallback: wordword"),
        "{}",
        toast.text
    );
    assert!(toast.text.ends_with('…'), "{}", toast.text);
    assert!(!toast.text.contains("second line"));
    assert!(toast.text.chars().count() <= "✕ stop to fallback: ".chars().count() + 81);

    // No outcome leaves the footer as it was.
    let mut untouched = cockpit(RUNNING);
    untouched.action_finished(None, now_at(0));
    assert_eq!(untouched.toast, None);
}

#[test]
fn a_stopped_worker_is_an_error_in_the_footer() {
    let mut cockpit = cockpit(RUNNING);
    cockpit.worker_stopped();
    let toast = cockpit.toast.clone().unwrap();
    assert_eq!(toast.kind, ToastKind::Error);
    assert!(toast.text.contains("refresh worker stopped"));
    assert!(cockpit.dirty);
}

// ---- the terminal -----------------------------------------------------------------------------

#[test]
fn a_terminal_with_fewer_than_eight_colours_is_colourless() {
    assert!(colourless_terminal(Some("dumb"), 256));
    assert!(colourless_terminal(Some(""), 256));
    assert!(colourless_terminal(None, 256));
    assert!(colourless_terminal(Some("xterm"), 2));
    assert!(!colourless_terminal(Some("xterm-256color"), 256));
    assert!(!colourless_terminal(Some("linux"), 8));
    assert!(!colourless_terminal(Some("foot"), u16::MAX));
}

// ---- the live gauge -----------------------------------------------------------------------------

/// The NInfer fixture with its live decode rate set to `tps`.
fn ninfer_at(tps: f64) -> DashboardData {
    let mut value: Value = serde_json::from_str(RUNNING_NINFER).unwrap();
    value["telemetry"]["current"]["decode_tps"] = serde_json::json!(tps);
    DashboardData::from_dashboard(&value.to_string())
}

#[test]
fn a_request_in_flight_asks_for_the_fast_poll_and_nothing_else_does() {
    for (name, body, live) in [
        ("running-ninfer", RUNNING_NINFER, true),
        ("running", RUNNING, true),
        ("running-ready", RUNNING_READY, false),
        ("idle", IDLE, false),
        ("loading", LOADING, false),
        ("lent", LENT, false),
        ("crashed", CRASHED, false),
    ] {
        assert_eq!(cockpit(body).refresh_interest().live, live, "{name}");
    }
    assert!(!fresh().refresh_interest().live, "nothing fetched yet");
    // The Logs and Calls tabs fetch bodies of their own, and cover the number anyway: they
    // keep the slow pace.
    let mut cockpit = cockpit(RUNNING_NINFER);
    for tab in [DebugTab::Events, DebugTab::Logs, DebugTab::Calls] {
        cockpit.overlay = Overlay::Debug(tab);
        assert_eq!(
            cockpit.refresh_interest().live,
            tab == DebugTab::Events,
            "{tab:?}"
        );
    }
}

#[test]
fn the_number_eases_to_a_new_reading_and_the_screen_is_redrawn_only_while_it_moves() {
    let mut cockpit = cockpit(RUNNING_NINFER);
    assert_eq!(
        cockpit.gauge.shown(),
        Some(128.0),
        "the first reading as it is"
    );
    let start = now_at(0);
    cockpit.ingest(ninfer_at(250.0), start);
    // A snapshot redraws, but the number is where it was.
    assert!(cockpit.dirty);
    assert_eq!(cockpit.gauge.shown(), Some(128.0));
    cockpit.dirty = false;

    // Until the next frame is due, nothing moves.
    let frame = Duration::from_millis(66);
    assert_eq!(cockpit.next_deadline(start), frame);
    cockpit.on_tick(start);
    assert!(!cockpit.dirty);

    // Then it moves a step at a time, redrawing only when its digits change.
    let mut now = start;
    let mut redraws = 0;
    for _ in 0..80 {
        let wait = cockpit.next_deadline(now);
        now = Now {
            at: now.at + wait,
            wall_ms: now.wall_ms + crate::clock::saturating_ms(wait.as_millis()),
        };
        cockpit.on_tick(now);
        redraws += usize::from(std::mem::take(&mut cockpit.dirty));
        if cockpit.gauge.wait(now.at).is_none() {
            break;
        }
    }
    assert_eq!(cockpit.gauge.shown(), Some(250.0), "arrived");
    assert!(redraws > 3, "{redraws}");

    // Arrived: the loop is back to its slow checks and nothing asks for a frame.
    let check = cockpit.next_deadline(now);
    assert!(check >= Duration::from_millis(90), "{check:?}");
    cockpit.on_tick(Now {
        at: now.at + Duration::from_secs(1),
        ..now
    });
    assert!(!cockpit.dirty);
}

#[test]
fn the_number_never_eases_across_a_change_of_phase_or_to_nothing() {
    let mut cockpit = cockpit(RUNNING_NINFER);
    // The request ends: the last request's rate is shown as it is.
    cockpit.ingest(DashboardData::from_dashboard(RUNNING_READY), now_at(1_000));
    assert_eq!(cockpit.gauge.shown(), None, "nothing is generating");
    assert_eq!(cockpit.gauge.wait(now_at(1_000).at), None);
    // A new one starts: its first reading is shown as it is, not eased up from the old one.
    cockpit.ingest(ninfer_at(120.0), now_at(2_000));
    assert_eq!(cockpit.gauge.shown(), Some(120.0));
    assert_eq!(cockpit.gauge.wait(now_at(2_000).at), None);
}

#[test]
fn an_idle_screen_keeps_its_slow_checks_and_no_gauge() {
    for body in [RUNNING_READY, IDLE, LOADING, LENT, CRASHED] {
        let cockpit = cockpit(body);
        assert_eq!(cockpit.gauge.shown(), None);
        assert_eq!(cockpit.gauge.wait(now_at(0).at), None);
    }
    // A request in flight looks at the mailbox more often, so a fast poll is not left waiting.
    let busy = cockpit(RUNNING);
    assert_eq!(
        busy.next_deadline(now_at(5_000)),
        Duration::from_millis(100)
    );
    assert_eq!(
        cockpit(RUNNING_READY).next_deadline(now_at(5_000)),
        Duration::from_millis(250)
    );
}
