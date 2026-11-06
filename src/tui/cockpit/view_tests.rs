//! The main screen's sections, rendered from every fixture at four sizes: what each state
//! shows, that nothing is cut in the middle of a word, that an old daemon's payload leaves
//! the new metrics out, and that the SPEED history follows the model.

use super::app_tests::{
    CRASHED, FIXTURES, HISTORY, IDLE, LENT, LOADING, LOADING_NOPEAK, LOADING_NOPROGRESS,
    OLD_DAEMON, RUNNING, RUNNING_NINFER, RUNNING_READY, cockpit, now_at, render, render_rows,
};
use super::derive;
use super::layout::MainRects;
use super::model::{LivePhase, NowLive, Phase};
use super::speed_history::{ChartData, Sample};
use super::state::{Cockpit, Effect, SpeedWindow};
use super::theme::{Mode, Theme};
use super::view::{
    self, Segment, fit_segments, natural_width, put_sides, rects_for, take_fit_log, text,
    total_width,
};
use super::widgets::BigDigits;
use crate::tui::DashboardData;
use crate::units::saturating_u16_from_usize;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::widgets::Widget;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const SIZES: [(u16, u16); 4] = [(80, 24), (105, 40), (160, 50), (220, 60)];

#[test]
fn pinned_comparison_shows_the_published_rates_without_changing_model_state() {
    let mut value: Value = serde_json::from_str(RUNNING).unwrap();
    value["models"]["models"][0]["performance_history"]["electricity_rate"] = json!({
        "basis": "cpu_and_gpu",
        "wh_per_million_output": 585.593,
        "cost_per_million_output": 0.32,
        "currency": "EUR",
        "approximate": false,
        "requests": 10,
        "output_tokens": 1_000_000,
        "few": false
    });
    let mut cockpit = of_value(&value);
    cockpit.offer_history(HISTORY.to_string());
    cockpit.comparison_pinned = true;
    let area = Rect::new(0, 0, 228, 62);
    let comparison = rects_for(&cockpit, area).comparison.unwrap();
    let phase = cockpit.vm.phase.clone();
    let rows = render_rows(&cockpit, 228, 62);
    has_all(
        &text_of(&cells_of(&rows, comparison)),
        &["€0.32", "decode", "prompt"],
        "historical rate",
    );
    assert_eq!(cockpit.vm.phase, phase);
    assert!(cockpit.comparison_pinned);
    // Optional QA export uses the actual terminal renderer, never a separate mock layout.
    if let Ok(directory) = std::env::var("INFERENCE_BRAIN_COMPARISON_PREVIEW") {
        for (width, height) in [(160, 50), (228, 62), (105, 40)] {
            let rows = render_rows(&cockpit, width, height);
            std::fs::write(
                format!("{directory}/comparison-{width}x{height}.txt"),
                rows.join("\n"),
            )
            .unwrap();
        }
    }
}

#[test]
fn pinned_comparison_remains_visible_while_models_load_and_run() {
    for body in [RUNNING, RUNNING_READY, LOADING] {
        let mut cockpit = seeded(body);
        cockpit.comparison_pinned = true;
        for (width, height) in [(160, 50), (228, 62)] {
            let area = Rect::new(0, 0, width, height);
            let rects = rects_for(&cockpit, area);
            let comparison = rects
                .comparison
                .expect("comparison stays pinned through lifecycle changes");
            let rows = render_rows(&cockpit, width, height);
            let text = text_of(&cells_of(&rows, comparison));
            has_all(
                &text,
                &["MODELS", "historical averages", "decode", "avg €/1M out"],
                "pinned comparison",
            );
            assert!(rows[usize::from(rects.speed.y)].contains("SPEED"));
            assert!(cockpit.comparison_pinned && cockpit.overlay == super::state::Overlay::None);
        }
        for (width, height) in [(105, 40), (160, 24)] {
            let rects = rects_for(&cockpit, Rect::new(0, 0, width, height));
            assert!(rects.comparison.is_none());
            assert!(
                cockpit.comparison_pinned,
                "resize cannot erase the preference"
            );
        }
    }
    let mut idle = seeded(IDLE);
    idle.comparison_pinned = true;
    assert!(
        rects_for(&idle, Rect::new(0, 0, 228, 62))
            .comparison
            .is_none(),
        "idle already has the inline table"
    );
}

/// A running cockpit with the daemon's hour of history seeded, as it is a few seconds after
/// start.
fn seeded(body: &str) -> Cockpit {
    let mut cockpit = cockpit(body);
    cockpit.offer_history(HISTORY.to_string());
    cockpit
}

fn of_value(value: &Value) -> Cockpit {
    cockpit(&value.to_string())
}

fn tweaked(body: &str, edit: impl FnOnce(&mut Value)) -> Cockpit {
    let mut value: Value = serde_json::from_str(body).expect("a fixture is valid JSON");
    edit(&mut value);
    of_value(&value)
}

/// The rows of a render and the pieces the fitting kept while drawing it.
fn logged(cockpit: &Cockpit, width: u16, height: u16) -> (Vec<String>, Vec<String>) {
    take_fit_log();
    let rows = render_rows(cockpit, width, height);
    (rows, take_fit_log())
}

fn digit_rows(text: &str) -> Vec<Vec<char>> {
    let area = Rect::new(0, 0, BigDigits::width_for(text), BigDigits::ROWS);
    let mut buffer = Buffer::empty(area);
    BigDigits {
        text,
        style: Style::default(),
    }
    .render(area, &mut buffer);
    (0..area.height)
        .map(|y| {
            (0..area.width)
                .map(|x| buffer[(x, y)].symbol().chars().next().unwrap_or(' '))
                .collect()
        })
        .collect()
}

/// Whether the three rows of the big digits for `text` appear on screen one under the other.
fn shows_big_digits(rows: &[String], text: &str) -> bool {
    let glyphs = digit_rows(text);
    let screen: Vec<Vec<char>> = rows.iter().map(|row| row.chars().collect()).collect();
    let at = |row: &[char], column: usize, glyph: &[char]| {
        row.get(column..column + glyph.len()) == Some(glyph)
    };
    screen.windows(3).any(|three| {
        (0..three[0].len()).any(|column| {
            at(&three[0], column, &glyphs[0])
                && at(&three[1], column, &glyphs[1])
                && at(&three[2], column, &glyphs[2])
        })
    })
}

/// The number as the state shows it: block digits when there is room, else bold text.
fn shows_number(rows: &[String], width: u16, text: &str) -> bool {
    if width > 90 {
        shows_big_digits(rows, text)
    } else {
        rows.iter().any(|row| row.contains(text))
    }
}

/// `text` does not end in a letter or a digit that is not the end of a piece the fitting kept.
fn assert_ends_whole(text: &str, log: &[String], context: &str) {
    let trimmed = text.trim_end();
    let Some(last) = trimmed.chars().last() else {
        return;
    };
    if !(last.is_alphanumeric() || matches!(last, '%' | ')' | '.')) {
        return;
    }
    assert!(
        log.iter()
            .any(|kept| !kept.trim_end().is_empty() && trimmed.ends_with(kept.trim_end())),
        "{context}: ends in the middle of something: {trimmed:?}"
    );
}

/// No row ends in a letter or a digit that is not the end of a piece the fitting kept.
fn assert_no_cut_words(rows: &[String], log: &[String], context: &str) {
    for (y, row) in rows.iter().enumerate() {
        assert_ends_whole(row, log, &format!("{context}: row {y}"));
    }
}

/// The named rects of a layout, each section that has one.
fn named(rects: &MainRects) -> Vec<(&'static str, Rect)> {
    let mut all = vec![
        ("header", rects.header),
        ("now", rects.now),
        ("speed", rects.speed),
        ("gpu", rects.gpu),
        ("session", rects.session),
        ("footer", rects.footer),
    ];
    all.extend(rects.recent.map(|rect| ("recent", rect)));
    all.extend(rects.events.map(|rect| ("events", rect)));
    all.extend(rects.hour.map(|rect| ("hour", rect)));
    all.extend(rects.power.map(|rect| ("power", rect)));
    all.extend(rects.util.map(|rect| ("util", rect)));
    all
}

/// The whole screen is whole: no row is cut, no section's text is cut at its own rect's edge,
/// and nothing is drawn outside the rects (bar the rules), gaps between sections included.
fn assert_whole(cockpit: &Cockpit, rows: &[String], log: &[String], context: &str) {
    assert_no_cut_words(rows, log, context);
    let width = rows.first().map_or(0, |row| row.chars().count());
    let area = Rect::new(
        0,
        0,
        u16::try_from(width).unwrap(),
        u16::try_from(rows.len()).unwrap(),
    );
    let rects = rects_for(cockpit, area);
    if rects.too_small {
        return;
    }
    let sections = named(&rects);
    for (name, rect) in &sections {
        for y in rect.y..rect.bottom() {
            let inside: String = rows[usize::from(y)]
                .chars()
                .skip(usize::from(rect.x))
                .take(usize::from(rect.width))
                .collect();
            assert_ends_whole(&inside, log, &format!("{context}: {name} row {y}"));
        }
    }
    for (y, row) in rows.iter().enumerate() {
        if rects.rules.contains(&Some(saturating_u16_from_usize(y))) {
            continue;
        }
        for (x, glyph) in row.chars().enumerate().filter(|(_, glyph)| *glyph != ' ') {
            assert!(
                sections.iter().any(|(_, rect)| rect
                    .contains((saturating_u16_from_usize(x), saturating_u16_from_usize(y)).into())),
                "{context}: {glyph:?} at column {x} of row {y} lies outside every section"
            );
        }
    }
}

/// Presses a key through the real key path.
fn press(cockpit: &mut Cockpit, key: char) {
    let effect = cockpit.handle_key(KeyEvent::new(KeyCode::Char(key), KeyModifiers::NONE));
    assert_eq!(effect, Effect::None);
}

fn has_all(screen: &str, wanted: &[&str], context: &str) {
    for text in wanted {
        assert!(screen.contains(text), "{context}: no {text:?} in\n{screen}");
    }
}

fn has_none(screen: &str, unwanted: &[&str], context: &str) {
    for text in unwanted {
        assert!(!screen.contains(text), "{context}: {text:?} in\n{screen}");
    }
}

// ---- every state at every size ----------------------------------------------------------------

#[test]
fn every_fixture_renders_at_every_size_and_says_what_its_state_shows() {
    for (name, body) in FIXTURES {
        for (width, height) in SIZES {
            let context = format!("{name} at {width}x{height}");
            let cockpit = seeded(body);
            let (rows, log) = logged(&cockpit, width, height);
            assert_eq!(rows.len(), usize::from(height));
            let screen = rows.join("\n");
            assert_whole(&cockpit, &rows, &log, &context);
            has_all(&screen, &["◆ INFERENCE BRAIN", "SESSION"], &context);
            match name {
                "running" => {
                    has_all(
                        &screen,
                        &[
                            "tok/s",
                            "context",
                            "VRAM",
                            "POWER-CAPPED",
                            "8,192 tok",
                            "64 / 8,192",
                            "8.3k / 262.1k",
                            "75 % cached",
                            "draft accept 50 %",
                        ],
                        &context,
                    );
                    // The llama daemon has no live rate: the number is the session average.
                    assert!(shows_number(&rows, width, "128"), "{context}\n{screen}");
                    has_all(&screen, &["avg decode"], &context);
                }
                "old-daemon" => {
                    has_all(&screen, &["tok/s", "context", "VRAM"], &context);
                    assert!(shows_number(&rows, width, "128"), "{context}\n{screen}");
                }
                "running-ninfer" => {
                    has_all(
                        &screen,
                        &[
                            "tok/s",
                            "decoding",
                            "draft accept 50 %",
                            "last request",
                            "first token",
                            "VRAM",
                            "POWER-CAPPED",
                        ],
                        &context,
                    );
                    // The scheduler's live rate, and no slot means no bars.
                    assert!(shows_number(&rows, width, "128"), "{context}\n{screen}");
                    has_none(&screen, &["context", "output"], &context);
                }
                "running-ready" => {
                    has_all(
                        &screen,
                        &[
                            "ready · waiting for requests",
                            "tok/s",
                            "last decode",
                            "VRAM",
                        ],
                        &context,
                    );
                    assert!(shows_number(&rows, width, "128"), "{context}\n{screen}");
                }
                "loading" => has_all(
                    &screen,
                    &[
                        "✓ started",
                        "▸ loading weights",
                        "8.0 / 16.0 GiB",
                        "ETA",
                        "8.0 s",
                    ],
                    &context,
                ),
                "loading-noprogress" | "loading-nopeak" => {
                    has_all(&screen, &["✓ started", "▸ loading weights"], &context);
                    has_none(&screen, &["ETA"], &context);
                }
                "lent" => has_all(
                    &screen,
                    &["GPU LENT", "render-job", "GPU lent to", "G take back"],
                    &context,
                ),
                "crashed" => has_all(
                    &screen,
                    &[
                        "CRASHED",
                        "R restart",
                        "unexpected_exit",
                        "signal: 9 (SIGKILL)",
                    ],
                    &context,
                ),
                "idle" => has_all(
                    &screen,
                    &["IDLE", "load last model", "Example 27B AWQ"],
                    &context,
                ),
                "running-gateway-only" => {
                    // T-094: the engine reports nothing; the declared reason and the port's
                    // live count stand where "telemetry unavailable" and "no requests" were.
                    // U1: where a row has room the reason is the sentence's own words; the code
                    // form is what a row too short for them falls back to.
                    has_all(&screen, gateway_only_reason(width), &context);
                    has_all(&screen, &["2 in flight"], &context);
                    has_none(
                        &screen,
                        &["telemetry unavailable", "no requests", "no samples yet"],
                        &context,
                    );
                }
                other => panic!("no expectations for {other}"),
            }
            if name.starts_with("loading") {
                assert!(!screen.to_lowercase().contains("stall"), "{context}");
            }
        }
    }
}

/// How the gateway-only fixture words its reason at this width: the code form on a narrow
/// terminal, the declaration's own words where a row has room for them (U1).
fn gateway_only_reason(width: u16) -> &'static [&'static str] {
    if width <= 90 {
        &["no engine telemetry (not read)"]
    } else {
        &["Inference Brain does not read this engine's request figures"]
    }
}

/// The columns the screen leaves blank at each edge, as the sections' own indent.
const GUTTER: usize = 2;

#[test]
fn every_row_keeps_a_two_column_gutter_at_both_edges() {
    for (name, body) in FIXTURES {
        for (width, height) in SIZES {
            let cockpit = seeded(body);
            let rows = render_rows(&cockpit, width, height);
            let rects = rects_for(&cockpit, Rect::new(0, 0, width, height));
            let context = format!("{name} at {width}x{height}");
            // The thin rules run edge to edge.
            let ruled = |y: usize| rects.rules.contains(&Some(saturating_u16_from_usize(y)));
            for (y, row) in rows.iter().enumerate().filter(|(y, _)| !ruled(*y)) {
                let glyphs: Vec<char> = row.chars().collect();
                let (left, right) = (&glyphs[..GUTTER], &glyphs[glyphs.len() - GUTTER..]);
                assert!(
                    left.iter().chain(right).all(|glyph| *glyph == ' '),
                    "{context}, row {y}: {row:?}"
                );
            }
        }
    }
}

#[test]
fn the_speed_axes_keep_a_space_between_their_labels_and_the_graph() {
    for (width, height) in SIZES {
        let cockpit = seeded(RUNNING);
        let rows = render_rows(&cockpit, width, height);
        let graph = graph_region(&rows);
        // Side by side the GPU history has axes of its own beside this one.
        let speed_right = usize::from(
            rects_for(&cockpit, Rect::new(0, 0, width, height))
                .speed
                .right(),
        );
        let mut ticks = 0;
        for row in graph {
            let glyphs: Vec<char> = row.chars().take(speed_right).collect();
            let is_tick = |glyph: &char| matches!(glyph, '┤' | '├' | '┼');
            let Some(first) = glyphs.iter().position(is_tick) else {
                continue;
            };
            // The decode axis: its label, a space, the tick.
            assert_eq!(glyphs[first - 1], ' ', "{width}: {row:?}");
            assert!(
                glyphs[first - 2].is_ascii_alphanumeric(),
                "{width}: {row:?}"
            );
            // The prompt axis: the tick, a space, its label.
            let last = glyphs.iter().rposition(is_tick).unwrap();
            assert_ne!(first, last, "{width}: {row:?}");
            assert_eq!(glyphs[last + 1], ' ', "{width}: {row:?}");
            assert!(glyphs[last + 2].is_ascii_alphanumeric(), "{width}: {row:?}");
            ticks += 2;
        }
        // The maximum, the middle and zero on each axis; two rows have no middle.
        assert_eq!(ticks, 2 * graph.len().min(3), "{width}x{height}");
    }
}

#[test]
fn no_line_ends_in_the_middle_of_a_word_at_any_width() {
    for (name, body) in FIXTURES {
        let cockpit = seeded(body);
        for height in [24, 40, 60] {
            for width in (60..=230).step_by(3).chain([89, 90, 91, 149, 150, 151]) {
                let (rows, log) = logged(&cockpit, width, height);
                assert_whole(
                    &cockpit,
                    &rows,
                    &log,
                    &format!("{name} at {width}x{height}"),
                );
            }
        }
    }
}

#[test]
fn disconnected_says_where_the_socket_is_and_how_to_start_the_app() {
    let mut cockpit = cockpit("not json");
    cockpit.socket = "/run/user/1000/inference-brain/control.sock".to_string();
    for (width, height) in SIZES {
        let context = format!("disconnected at {width}x{height}");
        let (rows, log) = logged(&cockpit, width, height);
        let screen = rows.join("\n");
        has_all(
            &screen,
            &[
                "NO DAEMON",
                "not reachable",
                "/run/user/1000/inference-brain/control.sock",
                "ib app",
            ],
            &context,
        );
        assert_whole(&cockpit, &rows, &log, &context);
    }
}

#[test]
fn connecting_says_so() {
    let screen = render(&super::app_tests::fresh(), 105, 40);
    has_all(
        &screen,
        &["CONNECTING", "connecting to the daemon"],
        "connecting",
    );
}

// ---- NOW --------------------------------------------------------------------------------------

#[test]
fn the_big_number_is_the_live_rate_or_the_average_or_the_last_requests() {
    // NInfer knows its live rate.
    let live = render_rows(&seeded(RUNNING_NINFER), 105, 40);
    assert!(shows_big_digits(&live, "128"));
    // llama.cpp does not: the session average, labelled as one.
    let average = render_rows(&seeded(RUNNING), 105, 40);
    assert!(shows_big_digits(&average, "128"));
    assert!(average.join("\n").contains("avg decode"));
    // Nothing in flight: the last request's rate, labelled as the last one's.
    let last = render_rows(&seeded(RUNNING_READY), 105, 40);
    assert!(shows_big_digits(&last, "128"));
    assert!(last.join("\n").contains("last decode"));
    // Narrow: a bold number.
    let narrow = render(&seeded(RUNNING), 80, 24);
    assert!(narrow.contains("128"));
}

#[test]
fn the_big_number_shows_the_eased_value_while_it_is_on_its_way() {
    let mut cockpit = seeded(RUNNING_NINFER);
    assert!(shows_big_digits(&render_rows(&cockpit, 105, 40), "128"));
    let mut value: Value = serde_json::from_str(RUNNING_NINFER).unwrap();
    value["telemetry"]["current"]["decode_tps"] = json!(64.0);
    cockpit.ingest(DashboardData::from_dashboard(&value.to_string()), now_at(0));
    // The newest reading is 64; the screen is still near the old one, a frame later partway.
    assert!(shows_big_digits(&render_rows(&cockpit, 105, 40), "128"));
    let frame = Duration::from_millis(66);
    let at = now_at(0);
    cockpit.on_tick(super::state::Now {
        at: at.at + frame,
        ..at
    });
    let eased = cockpit.gauge.shown().unwrap();
    assert!(eased < 128.0 && eased > 64.0, "{eased}");
    for (width, height) in [(80, 24), (105, 40), (160, 50)] {
        let rows = render_rows(&cockpit, width, height);
        assert!(
            shows_number(&rows, width, &derive::rate(eased)),
            "{width}x{height}: {eased}"
        );
    }
    // A view model changed behind the gauge's back is drawn as it is, not as the gauge was.
    let Phase::Running(live) = &mut cockpit.vm.phase else {
        panic!("running fixture");
    };
    live.decode_tps = Some(123.0);
    assert!(shows_big_digits(&render_rows(&cockpit, 105, 40), "123"));
}

#[test]
fn ninfer_shows_its_own_details_and_labels_the_first_token_as_the_last_requests() {
    let screen = render(&seeded(RUNNING_NINFER), 105, 40);
    has_all(
        &screen,
        &[
            "1 running · 0 queued",
            "draft accept 50 %",
            "last request first token 0.1 s",
        ],
        "ninfer",
    );
    // Said once: the heading does not repeat what the row under the number says.
    for (width, height) in SIZES {
        let screen = render(&seeded(RUNNING_NINFER), width, height);
        assert_eq!(screen.matches("first token").count(), 1, "{width}x{height}");
    }
    // The llama daemon, which has gauge rows, says it once in the heading.
    let llama = render(&seeded(RUNNING), 105, 40);
    assert_eq!(llama.matches("first token").count(), 1);
}

#[test]
fn a_request_still_reading_its_prompt_shows_the_prompt_rate_and_eta() {
    let mut cockpit = seeded(RUNNING);
    let Phase::Running(live) = &mut cockpit.vm.phase else {
        panic!("running fixture");
    };
    live.phase = LivePhase::Prefill;
    live.prompt_tps = Some(8_000.0);
    live.decode_tps = None;
    live.prompt_total = Some(80_942);
    live.prompt_done = Some(40_000);
    live.output_generated = Some(0);
    live.output_remaining = Some(8_192);
    live.context_used = Some(80_942);
    for (width, height) in [(80, 24), (105, 40)] {
        let (rows, log) = logged(&cockpit, width, height);
        let screen = rows.join("\n");
        has_all(
            &screen,
            &[
                "reading the prompt",
                "40,000 / 80,942 tok",
                "ETA 5.1 s",
                "prompt",
            ],
            "prefill",
        );
        // The number is the prompt rate while the prompt is read.
        assert!(shows_number(&rows, width, "8.0k"), "{screen}");
        assert_whole(&cockpit, &rows, &log, "prefill");
    }
}

#[test]
fn a_queued_request_has_no_rate_to_show() {
    let mut cockpit = seeded(RUNNING);
    let Phase::Running(live) = &mut cockpit.vm.phase else {
        panic!("running fixture");
    };
    *live = NowLive {
        phase: LivePhase::Queued,
        slot: None,
        task: None,
        processing: Some(0),
        queued: Some(2),
        decode_tps: None,
        prompt_tps: None,
        avg_decode_tps: None,
        avg_prompt_tps: None,
        prompt_total: None,
        prompt_done: None,
        prompt_cached: None,
        prompt_evaluated: None,
        cache_pct: None,
        output_generated: None,
        output_remaining: None,
        context_used: None,
        context_max: None,
        draft_accept_pct: None,
    };
    let screen = render(&cockpit, 105, 40);
    has_all(&screen, &["queued", "0 running · 2 queued"], "queued");
    has_none(&screen, &["context"], "queued");
}

#[test]
fn ready_summarises_the_last_request() {
    let screen = render(&seeded(RUNNING_READY), 105, 40);
    let last = &seeded(RUNNING_READY).vm.recent[0];
    assert_eq!(last.prompt_tokens, 8_192);
    has_all(
        &screen,
        &[
            "ready · waiting for requests",
            "8,192 tok",
            "75 % cached",
            "65 tok",
            "first token 1.0 s",
            "2.1 s total",
        ],
        "ready",
    );
}

#[test]
fn loading_shows_the_gauge_only_when_both_amounts_are_known() {
    let full = render(&seeded(LOADING), 105, 40);
    has_all(
        &full,
        &["8.0 / 16.0 GiB", "ETA 8.0 s", "1.0 GiB/s"],
        "loading",
    );
    for (body, elapsed) in [(LOADING_NOPROGRESS, "1.0 s"), (LOADING_NOPEAK, "4.0 s")] {
        let partial = render(&seeded(body), 105, 40);
        has_all(
            &partial,
            &["▸ loading weights", elapsed],
            "loading without peak",
        );
        has_none(&partial, &["ETA", "16.0 GiB"], "loading without peak");
    }
}

#[test]
fn a_near_zero_read_rate_is_never_called_stalled() {
    for rate in [0, 1_000, 1_048_575] {
        let cockpit = tweaked(LOADING, |value| {
            value["status"]["startup"]["progress"]["read_bytes_per_s"] = json!(rate);
        });
        let screen = render(&cockpit, 105, 40).to_lowercase();
        has_none(
            &screen,
            &["stall", "stuck", "hung", "0 mib/s"],
            &format!("rate {rate}"),
        );
    }
}

#[test]
fn loading_steps_follow_the_transition_phase_before_the_startup_state() {
    let step = |phase: &str, state: &str| {
        let cockpit = tweaked(LOADING, |value| {
            value["transition"]["phase"] = json!(phase);
            value["status"]["startup"]["state"] = json!(state);
        });
        render(&cockpit, 105, 40)
    };
    has_all(
        &step("saving_cache", "starting"),
        &["▸ saving cache", "stopping", "ready"],
        "saving",
    );
    has_all(
        &step("stopping", "starting"),
        &["✓ cache saved", "▸ stopping"],
        "stopping",
    );
    has_all(
        &step("spawning", "starting"),
        &["✓ stopped", "▸ starting"],
        "spawning",
    );
    has_all(
        &step("loading", "starting"),
        &["✓ started", "▸ loading weights"],
        "loading",
    );
    has_all(
        &step("loading", "main_loop"),
        &["✓ weights loaded", "▸ warmup"],
        "warmup",
    );
    has_all(
        &step("restoring_cache", "restoring_cache"),
        &["▸ restoring cache"],
        "restoring",
    );
    let failed = step("loading", "failed");
    has_all(&failed, &["startup failed"], "failed");
}

#[test]
fn a_lease_that_still_holds_the_gpu_and_one_that_has_ended_read_differently() {
    let held = render(&seeded(LENT), 105, 40);
    has_all(
        &held,
        &[
            "GPU lent to render-job since",
            "synthetic render",
            "G take back",
        ],
        "held",
    );
    has_none(&held, &["model reloads when"], "held");

    let waiting = tweaked(LENT, |value| {
        value["status"]["lease"] = json!({
            "holders": [],
            "resume": {"model": "example-27b-awq", "need_mib": 30_000, "free_mib": 900}
        });
    });
    let rows = render_rows(&waiting, 105, 40);
    let screen = rows.join("\n");
    has_all(
        &screen,
        &["model reloads when 29.3 GiB are free", "0.9 GiB free now"],
        "waiting",
    );
    // The footer's latest event may still name the holder; NOW does not.
    has_none(
        &rows[2..8].join("\n"),
        &["GPU lent to render-job"],
        "waiting",
    );
}

#[test]
fn crashed_names_the_reason_the_exit_and_the_keys() {
    let screen = render(&seeded(CRASHED), 105, 40);
    has_all(
        &screen,
        &[
            "Example 27B AWQ",
            "unexpected_exit",
            "signal: 9 (SIGKILL)",
            "R restart",
            "d logs",
        ],
        "crashed",
    );
}

#[test]
fn idle_lists_the_models_on_disk_with_their_fit() {
    let screen = render(&seeded(IDLE), 105, 40);
    has_all(
        &screen,
        &[
            "⏎ load last model Example 27B AWQ",
            "Example 27B AWQ · 262k",
            "Example 27B MTP5 · 200k",
            "Example 27B · AWQ · vLLM · 128k",
            "262k",
            "16.0 GiB",
            "fits",
        ],
        "idle",
    );
    // The model that is not on disk is not offered.
    has_none(&screen, &["NVFP4", "40B"], "idle");
    // A synthetic 32 GiB requirement cannot fit beside the 1 GiB of other tenants.
    let short = tweaked(IDLE, |value| {
        value["models"]["models"][2]["performance_history"]["peak_vram_mib"] = json!(32_768);
    });
    has_all(&render(&short, 105, 40), &["SHORT"], "idle");
}

#[test]
fn idle_says_a_dash_for_a_model_that_has_never_been_used() {
    let cockpit = tweaked(IDLE, |value| {
        let models = value["models"]["models"].as_array_mut().unwrap();
        let history = &mut models[1]["performance_history"]["history"];
        history["last_used_ms"] = Value::Null;
    });
    let screen = render(&cockpit, 220, 40);
    has_none(&screen, &["never"], "idle");
    let row = screen
        .lines()
        .find(|row| row.contains("Example 27B MTP5"))
        .expect("the row");
    assert!(row.trim_end().ends_with('—'), "{row}");
}

#[test]
fn a_screen_without_samples_has_a_speed_heading_and_one_message_row() {
    for body in [IDLE, LENT, CRASHED] {
        let rows = render_rows(&cockpit(body), 105, 40);
        let head = rows.iter().position(|row| row.contains("SPEED")).unwrap();
        assert!(
            rows[head + 1].contains("no requests in the last 10 min"),
            "{}",
            rows[head + 1]
        );
        // The graph does not take the spare rows: the next row is blank, then EVENTS.
        assert!(rows[head + 2].trim().is_empty(), "{}", rows[head + 2]);
        assert!(rows[head + 3].contains("EVENTS"), "{}", rows[head + 3]);
    }
}

#[test]
fn an_idle_loaded_model_keeps_its_chart_with_axes_and_a_centered_note() {
    let ready = super::app_tests::quiet(RUNNING_READY);
    let mut cockpit = cockpit(&ready);
    for second in 1..30 {
        cockpit.ingest(
            DashboardData::from_dashboard(&ready),
            now_at(second * 1_000),
        );
    }
    // Every second of the window has a known rate, and every one of them is zero.
    assert!(cockpit.chart.samples >= 30);
    assert_eq!(cockpit.chart.peak_decode, Some(0.0));
    let area = Rect::new(0, 0, 105, 40);
    let rows = render_rows(&cockpit, 105, 40);
    let speed = rects_for(&cockpit, area).speed;
    // A model is loaded: SPEED keeps its normal axes and zero-rate history, with the note
    // centered horizontally and vertically between the axes.
    assert!(speed.height > 4, "{speed:?}");
    let inside: Vec<&String> = rows[usize::from(speed.y)..usize::from(speed.bottom())]
        .iter()
        .collect();
    assert!(
        inside
            .iter()
            .any(|row| row.contains("no requests in the last 10 min"))
    );
    assert!(inside.iter().any(|row| row.contains("0 ┼")));
    let plot_x = usize::from(speed.x + 2 + 6);
    let plot_right = usize::from(speed.right() - 2 - 7);
    let graph_y = speed.y + 1;
    let graph_height = speed.height - 1 - u16::from(cockpit.vm.window_1h.is_some());
    let message_y = usize::from(graph_y + (graph_height - 1) / 2);
    let message = "no requests in the last 10 min";
    let message_x = plot_x + (plot_right - plot_x - message.len()) / 2;
    let expected = format!("{}{}", " ".repeat(message_x - plot_x), message);
    let message_row: String = rows[message_y]
        .chars()
        .skip(plot_x)
        .take(plot_right - plot_x)
        .collect();
    assert!(message_row.starts_with(&expected), "{message_row:?}");
    let top = &rows[usize::from(graph_y)];
    let unit = derive::rate(1.0);
    assert!(
        top.contains(&format!("{unit} ┤")) && top.contains(&format!("├ {unit}")),
        "{top}"
    );
    let baseline = &rows[usize::from(graph_y + graph_height - 1)];
    assert!(baseline.contains('▁'), "{baseline}");
}

#[test]
fn idle_table_shrinks_column_by_column_on_a_narrow_terminal() {
    let screen = render(&seeded(IDLE), 80, 40);
    has_all(&screen, &["load last model", "Example 27B AWQ"], "idle 80");
}

// ---- SPEED ------------------------------------------------------------------------------------

fn braille(rows: &[String]) -> usize {
    rows.iter()
        .flat_map(|row| row.chars())
        .filter(|glyph| ('\u{2581}'..='\u{2588}').contains(glyph))
        .count()
}

#[test]
fn the_speed_chart_draws_the_seeded_history() {
    let cockpit = seeded(RUNNING);
    for (width, height) in SIZES {
        let rows = render_rows(&cockpit, width, height);
        let screen = rows.join("\n");
        assert!(braille(&rows) > 40, "{width}x{height}: {}", braille(&rows));
        has_all(
            &screen,
            &["SPEED", "last 10 min", "decode", "prompt"],
            "speed",
        );
    }
    // The axes carry round maxima above the window's highest rate: a 150 tok/s axis for the
    // synthetic decode's 128 peak, and the prompt's own.
    let screen = render(&cockpit, 105, 40);
    assert_eq!(cockpit.chart.decode_max, 150.0);
    let (decode_top, prompt_top) = (
        derive::rate(cockpit.chart.decode_max),
        derive::rate(cockpit.chart.prompt_max),
    );
    has_all(&screen, &[&decode_top, &prompt_top], "axes");
    // The peak label keeps the true maximum.
    has_all(&screen, &["peak 128 tok/s"], "peak");
}

/// The daemon's history answer for `count` five-second samples of steady decode at `rate`.
fn flat_history(count: u64, rate: f64) -> String {
    let newest = super::app_tests::WALL_MS;
    let samples: Vec<Value> = (0..count)
        .map(|index| {
            json!({
                "t_ms": newest - (count - 1 - index) * 5_000,
                "prompt_tps": 0.0, "decode_tps": rate, "prompt_s": 0.0, "decode_s": 0.0,
                "gpu_util": 50, "power_w": 300.0,
                "energy_mj": 1_000_000 + index * 1_500_000, "generated": index * 900,
            })
        })
        .collect();
    json!({"interval_ms": 5_000, "generation": 3, "samples": samples}).to_string()
}

/// The rows of the graph itself: between SPEED's heading and the busy bar under it.
fn graph_region(rows: &[String]) -> &[String] {
    let head = rows.iter().position(|row| row.contains("SPEED")).unwrap();
    let bar = rows
        .iter()
        .position(|row| row.contains("busy (1 h)"))
        .unwrap();
    &rows[head + 1..bar]
}

/// A running cockpit whose history is exactly `samples` (the chart built from them).
fn with_history(samples: &[Sample]) -> Cockpit {
    let mut cockpit = cockpit(RUNNING);
    cockpit.speed.reset();
    for sample in samples {
        cockpit.speed.push(*sample, None);
    }
    cockpit.chart = ChartData::build(cockpit.speed.samples(), cockpit.window);
    cockpit
}

/// The graph's cells between its axes at 105x40, one string per row.
fn plot_cells(cockpit: &Cockpit) -> Vec<Vec<char>> {
    // The gutter and the decode axis; the prompt axis and the gutter at the right.
    let (from, to) = (2 + 6, 105 - 2 - 7);
    graph_region(&render_rows(cockpit, 105, 40))
        .iter()
        .map(|row| row.chars().skip(from).take(to - from).collect())
        .collect()
}

/// A second of decode and prompt that depends on the absolute second only, so the same second
/// has the same values in whichever history it appears. Decode stays between 20 and 200
/// (a 200 axis), prompt between 100 and 1,000 (a 1,000 one).
fn sample_of(second: u64) -> Sample {
    Sample {
        t_ms: 1_700_000_000_000 + second * 1_000 + 137,
        decode_tps: Some(20.0 + (second * 37 % 181) as f64),
        prompt_tps: Some(100.0 + (second * 91 % 10) as f64 * 100.0),
        gpu_util: Some(50.0),
        power_w: Some(300.0),
    }
}

fn history_to(second: u64) -> Cockpit {
    let samples: Vec<Sample> = (0..=second).map(sample_of).collect();
    let mut cockpit = cockpit(RUNNING);
    cockpit.speed.reset();
    for sample in &samples {
        cockpit.speed.push(*sample, None);
        cockpit.chart = ChartData::build_held(
            cockpit.speed.samples(),
            cockpit.window,
            Some(&cockpit.chart),
        );
    }
    cockpit
}

/// The bucket length of ten minutes over the 88 plot columns, a bar a column.
const BUCKET_MS: u64 = 6_819;

#[test]
fn the_chart_does_not_breathe_while_time_passes_inside_a_bucket() {
    // Walk time forward a second at a time: while the newest bucket is the same, nothing but
    // the last cell column of the graph may change, whatever the rest of the history is.
    let start = 1_200;
    let mut previous = plot_cells(&history_to(start));
    let mut checked = 0;
    for second in start + 1..start + 40 {
        let now = history_to(second);
        let cells = plot_cells(&now);
        let same_bucket =
            sample_of(second).t_ms / BUCKET_MS == sample_of(second - 1).t_ms / BUCKET_MS;
        if same_bucket {
            for (before, after) in previous.iter().zip(&cells) {
                assert_eq!(
                    before[..before.len() - 1],
                    after[..after.len() - 1],
                    "second {second}"
                );
            }
            checked += 1;
        }
        previous = cells;
    }
    assert!(checked > 20, "{checked}");
}

#[test]
fn k_buckets_later_the_finished_columns_are_k_columns_to_the_left() {
    // A bucket is a column: after the chart has moved on by exactly k buckets every finished
    // column is the one that was k columns to its right.
    let before_second = 1_200;
    let first = sample_of(before_second).t_ms / BUCKET_MS;
    for k in 1..=3_u64 {
        let second = (before_second..)
            .find(|second| sample_of(*second).t_ms / BUCKET_MS == first + k)
            .unwrap();
        let (a, b) = (
            plot_cells(&history_to(before_second)),
            plot_cells(&history_to(second)),
        );
        let k = crate::units::saturating_usize(k);
        for (a, b) in a.iter().zip(&b) {
            let width = a.len();
            // a's newest column was still filling; the finished ones are a[..width - 1].
            assert_eq!(a[k..width - 1], b[..width - 1 - k], "k = {k}");
        }
    }
}

#[test]
fn a_bar_has_no_gap_between_the_baseline_and_its_top() {
    // Decode alone: a prompt dot may sit above a bar, it is not part of it.
    let samples: Vec<Sample> = (0..1_300)
        .map(|second| Sample {
            prompt_tps: Some(0.0),
            ..sample_of(second)
        })
        .collect();
    let rows = plot_cells(&with_history(&samples));
    let columns = rows[0].len();
    assert!(rows.len() >= 8);
    for column in 0..columns {
        // From the top down: blank cells, then no blank cell any more.
        let cells: Vec<char> = rows.iter().map(|row| row[column]).collect();
        let first = cells.iter().position(|cell| *cell != ' ');
        if let Some(first) = first {
            assert!(
                cells[first..].iter().all(|cell| *cell != ' '),
                "column {column}: {cells:?}"
            );
        }
    }
}

#[test]
fn a_prompt_stroke_inside_the_decode_bars_leaves_the_bars_whole() {
    // Steady decode at 150 on a 200 axis; the prompt at 500 with one 1,000 (a 1,000 axis), so
    // its strokes lie in the middle of the bars.
    let history = |prompt: f64, spike: f64| {
        let samples: Vec<Sample> = (0..900_u64)
            .map(|second| Sample {
                decode_tps: Some(150.0 + if second == 0 { 50.0 } else { 0.0 }),
                prompt_tps: Some(if second == 100 { spike } else { prompt }),
                ..sample_of(second)
            })
            .collect();
        with_history(&samples)
    };
    let (with, without) = (
        plot_cells(&history(500.0, 1_000.0)),
        plot_cells(&history(0.0, 0.0)),
    );
    // Every full cell of the bars without the prompt is a full cell or a stroke with it (the
    // stroke keeps the bar's colour behind it, see `plot_tests`): nothing punches a hole.
    let (mut checked, mut strokes) = (0, 0);
    for (with, without) in with.iter().zip(&without) {
        for (a, b) in with.iter().zip(without) {
            if *b == '█' {
                assert!(matches!(*a, '█' | '▁' | '─' | '▔'), "{a:?}");
                checked += 1;
                strokes += usize::from(*a != '█');
            }
        }
    }
    assert!(checked > 300, "{checked}");
    assert!(strokes > 20, "{strokes}");
}

#[test]
fn decode_is_a_solid_area_under_its_height() {
    let mut cockpit = cockpit(RUNNING);
    cockpit.offer_history(flat_history(720, 160.0));
    // Steady 160 tok/s: replace the fixture's live 128 tok/s sample too, so look at the
    // history alone.
    let samples: Vec<Sample> = cockpit.speed.samples().to_vec();
    let flat: Vec<Sample> = samples
        .iter()
        .map(|sample| Sample {
            decode_tps: Some(160.0),
            prompt_tps: Some(0.0),
            ..*sample
        })
        .collect();
    let cockpit = with_history(&flat);
    assert_eq!(cockpit.chart.decode_max, 200.0);
    let rows = render_rows(&cockpit, 105, 40);
    let graph = graph_region(&rows);
    let plot_columns = 105 - 2 - 6 - 7 - 2;
    let full = |row: &String| row.matches('█').count();
    assert!(graph.len() >= 8, "{} graph rows", graph.len());
    // A fifth of the height is above the bars, the rest is full cells.
    assert_eq!(full(&graph[0]), 0, "{}", graph[0]);
    for row in &graph[graph.len() / 2..] {
        assert!(full(row) > plot_columns * 9 / 10, "{row}");
    }
}

#[test]
fn a_burst_shows_only_where_it_happened_when_the_window_is_much_longer_than_a_column() {
    // An hour with one minute of 280 tok/s in the middle, and nothing else.
    let mut cockpit = super::app_tests::fresh();
    let newest = super::app_tests::WALL_MS;
    let samples: Vec<Value> = (0..720)
        .map(|index| {
            let busy = (350..362).contains(&index);
            json!({
                "t_ms": newest - (719 - index) * 5_000,
                "prompt_tps": 0.0, "decode_tps": if busy { 280.0 } else { 0.0 },
                "prompt_s": 0.0, "decode_s": 0.0, "gpu_util": 50, "power_w": 300.0,
                "energy_mj": index, "generated": index,
            })
        })
        .collect();
    let history = json!({"interval_ms": 5_000, "generation": 3, "samples": samples});
    cockpit.ingest(
        DashboardData::from_dashboard(&super::app_tests::quiet(RUNNING)),
        now_at(0),
    );
    // This scenario contains only the supplied burst, without a live or finished request.
    cockpit.speed.reset();
    cockpit.offer_history(history.to_string());
    press(&mut cockpit, 'w');
    let rows = render_rows(&cockpit, 105, 40);
    // The burst's columns hold bars above the floor of zeros, and only a few of them do.
    let graph = graph_region(&rows);
    let above_floor = &graph[..graph.len() - 1];
    let columns: std::collections::BTreeSet<usize> = above_floor
        .iter()
        .flat_map(|row| {
            row.chars()
                .enumerate()
                .filter(|(_, glyph)| ('\u{2581}'..='\u{2588}').contains(glyph))
                .map(|(column, _)| column)
        })
        .collect();
    assert!((1..=12).contains(&columns.len()), "{columns:?}");
}

#[test]
fn the_graph_gets_the_first_spare_rows_and_the_axis_ignores_a_stray_spike() {
    // 105x40: at least eight graph rows, and RECENT exactly eight.
    let cockpit = seeded(RUNNING);
    let rows = render_rows(&cockpit, 105, 40);
    assert!(
        graph_region(&rows).len() >= 8,
        "{}",
        graph_region(&rows).len()
    );
    assert_eq!(recent_rows_shown(&rows), Some(8));
    // 160x50: the graph beside RECENT is at least 30 % of the body, fourteen rows.
    let wide = render_rows(&cockpit, 160, 50);
    assert!(
        graph_region(&wide).len() >= 14,
        "{}",
        graph_region(&wide).len()
    );
}

#[test]
fn the_speed_chart_needs_no_history_to_say_so() {
    let empty = super::app_tests::fresh();
    let screen = render(&empty, 105, 40);
    has_all(&screen, &["SPEED", "no samples yet"], "empty");
}

#[test]
fn w_changes_the_window_label_and_the_chart() {
    let mut cockpit = seeded(RUNNING);
    // The SPEED heading names the window, and the chart holds that window's samples.
    let heading = |cockpit: &Cockpit| {
        render_rows(cockpit, 105, 40)
            .into_iter()
            .find(|row| row.contains("SPEED"))
            .expect("a SPEED heading")
    };
    assert!(heading(&cockpit).contains("last 10 min"));
    let ten = cockpit.chart.clone();
    assert_eq!(ten.samples, 600);

    press(&mut cockpit, 'w');
    assert_eq!(cockpit.window, SpeedWindow::OneHour);
    assert!(heading(&cockpit).contains("last hour"));
    assert!(heading(&cockpit).find("last 10 min").is_none());
    assert!(cockpit.chart.samples >= 3_590, "{}", cockpit.chart.samples);
    assert_ne!(cockpit.chart, ten, "the chart was rebuilt for the hour");
    assert_eq!(cockpit.chart.window_s, 3_600.0);

    press(&mut cockpit, 'w');
    assert_eq!(cockpit.window, SpeedWindow::OneMin);
    assert!(heading(&cockpit).contains("last min"));
    assert_eq!(cockpit.chart.samples, 60);
    press(&mut cockpit, 'w');
    assert_eq!(cockpit.chart, ten, "back to ten minutes, the same chart");
}

#[test]
fn the_last_hour_bar_shows_the_busy_split() {
    let screen = render(&seeded(RUNNING), 105, 40);
    has_all(
        &screen,
        &[
            "busy (1 h)",
            "decode 33 %",
            "prefill 17 %",
            "idle 50 %",
            "█",
            "▓",
            "░",
        ],
        "busy split",
    );
    // With the window at an hour the heading says so once; the bar is not "last hour" too.
    let mut cockpit = seeded(RUNNING);
    press(&mut cockpit, 'w');
    let screen = render(&cockpit, 105, 40);
    assert_eq!(screen.matches("last hour").count(), 1, "{screen}");
    assert!(screen.contains("busy (1 h)"));
}

// ---- HOUR and the GPU history -----------------------------------------------------------------

/// The cells of `rect` on the rendered screen, one row of characters each.
fn cells_of(rows: &[String], rect: Rect) -> Vec<Vec<char>> {
    (rect.y..rect.bottom())
        .map(|y| {
            rows[usize::from(y)]
                .chars()
                .skip(usize::from(rect.x))
                .take(usize::from(rect.width))
                .collect()
        })
        .collect()
}

fn text_of(cells: &[Vec<char>]) -> String {
    cells
        .iter()
        .map(|row| row.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

fn braille_in(cells: &[Vec<char>]) -> usize {
    cells
        .iter()
        .flatten()
        .filter(|glyph| ('\u{2581}'..='\u{2588}').contains(*glyph))
        .count()
}

#[test]
fn a_tall_side_by_side_screen_gets_hour_the_gpu_history_and_every_row_of_the_lists() {
    let cockpit = seeded(RUNNING);
    let area = Rect::new(0, 0, 228, 62);
    let rows = render_rows(&cockpit, 228, 62);
    let rects = rects_for(&cockpit, area);
    let (hour, power, util) = (
        cells_of(&rows, rects.hour.expect("HOUR")),
        cells_of(&rows, rects.power.expect("POWER")),
        cells_of(&rows, rects.util.expect("UTIL")),
    );
    // HOUR: its heading, bars, and the time labels under them.
    let hour_text = text_of(&hour);
    has_all(
        &hour_text,
        &["HOUR", "last 60 min", "peak 128 tok/s"],
        "hour",
    );
    has_all(&hour_text, &["-60 m", "-30 m", "now"], "hour labels");
    assert!(braille_in(&hour) > 200, "{}", braille_in(&hour));
    // POWER carries the limit as a line and in the heading; UTIL has its own bars.
    let power_text = text_of(&power);
    has_all(
        &power_text,
        &["POWER", "last 10 min", "limit 200 W", "200", "┤"],
        "power",
    );
    assert!(braille_in(&power) > 200, "{}", braille_in(&power));
    let util_text = text_of(&util);
    has_all(&util_text, &["UTIL", "100", "50", "┤"], "util");
    assert!(braille_in(&util) > 100, "{}", braille_in(&util));
    // The lists take what is left of their columns: the whole ring of requests, every event.
    assert_eq!(recent_rows_shown(&rows), Some(32));
    assert_eq!(
        rects.events.expect("EVENTS").height,
        1 + saturating_u16_from_usize(cockpit.vm.events.len())
    );
    // A stacked 80x24 has no room for them.
    let short = render(&cockpit, 80, 24);
    has_none(&short, &["HOUR", "POWER  last"], "short");
}

#[test]
fn hour_and_the_gpu_history_are_gone_without_data() {
    // An idle hour (zero decode, no GPU readings): neither section takes rows.
    let samples: Vec<Sample> = (0..3_600)
        .map(|second| Sample {
            t_ms: 1_700_000_000_000 + second * 1_000,
            decode_tps: Some(0.0),
            prompt_tps: Some(0.0),
            gpu_util: None,
            power_w: None,
        })
        .collect();
    let mut idle = with_history(&samples);
    // The graph needs something to draw, or the screen has no SPEED data at all.
    idle.speed.push(
        Sample {
            t_ms: 1_700_000_000_000 + 3_600_000,
            decode_tps: Some(0.0),
            prompt_tps: Some(500.0),
            gpu_util: None,
            power_w: None,
        },
        None,
    );
    idle.chart = ChartData::build(idle.speed.samples(), idle.window);
    assert!(idle.chart.has_data() && idle.chart.hour_peak.is_none() && !idle.chart.gpu_known);
    let rects = rects_for(&idle, Rect::new(0, 0, 228, 62));
    assert!(rects.hour.is_none() && rects.power.is_none() && rects.util.is_none());
    let screen = render(&idle, 228, 62);
    has_none(&screen, &["HOUR", "POWER  last", "UTIL  last"], "idle hour");
}

#[test]
fn the_hour_chart_does_not_breathe_while_a_minute_fills() {
    let area = Rect::new(0, 0, 228, 62);
    let hour_of = |second: u64| {
        let cockpit = history_to(second);
        let rects = rects_for(&cockpit, area);
        cells_of(&render_rows(&cockpit, 228, 62), rects.hour.expect("HOUR"))
    };
    // Find a stretch of seconds inside one minute.
    let start = (1_150..)
        .find(|second| (sample_of(*second).t_ms / 60_000) == (sample_of(second + 12).t_ms / 60_000))
        .unwrap();
    let mut previous = hour_of(start);
    for second in start + 1..start + 12 {
        let cells = hour_of(second);
        // Only the newest minute's cells (a minute is a cell and a half) move: the plot ends
        // before the gutter and the room SPEED's prompt axis takes.
        for (before, after) in previous.iter().zip(&cells).skip(1) {
            let keep = before.len() - (2 + 7) - 2;
            let differs = (0..keep).find(|at| before[*at] != after[*at]);
            assert_eq!(differs, None, "second {second}: {before:?} {after:?}");
        }
        previous = cells;
    }
}

#[test]
fn the_power_limit_is_a_dotted_line_across_the_power_chart() {
    let cockpit = seeded(RUNNING);
    let rows = render_rows(&cockpit, 228, 62);
    let rects = rects_for(&cockpit, Rect::new(0, 0, 228, 62));
    let power = cells_of(&rows, rects.power.expect("POWER"));
    // 200 W on a round 200 W axis: the line runs through the top row of cells as a dotted
    // stroke (or a bar's top where the board is at the limit).
    let top = &power[1];
    let dotted = top.iter().filter(|glyph| **glyph == '╌').count();
    assert!(dotted > 20, "{dotted}: {top:?}");
    assert!(text_of(&power).contains("200"), "{}", text_of(&power));
}

/// A cockpit whose speed history is `count` seconds of board power from `watts(second)`.
fn powered(count: u64, watts: impl Fn(u64) -> f64) -> Cockpit {
    let mut cockpit = cockpit(RUNNING);
    cockpit.speed.reset();
    for second in 0..count {
        cockpit.speed.push(
            Sample {
                t_ms: 1_892_819_420_000 + second * 1_000,
                decode_tps: Some(100.0),
                prompt_tps: Some(0.0),
                gpu_util: Some(50.0),
                power_w: Some(watts(second)),
            },
            None,
        );
    }
    cockpit.chart = ChartData::build(cockpit.speed.samples(), cockpit.window);
    cockpit
}

fn power_text(cockpit: &Cockpit) -> String {
    let rows = render_rows(cockpit, 228, 62);
    let rects = rects_for(cockpit, Rect::new(0, 0, 228, 62));
    text_of(&cells_of(&rows, rects.power.expect("POWER")))
}

#[test]
fn full_history_starts_at_the_axis_in_every_time_window() {
    let mut cockpit = powered(3_600, |_| 300.0);
    for window in [
        SpeedWindow::OneMin,
        SpeedWindow::TenMin,
        SpeedWindow::OneHour,
    ] {
        cockpit.window = window;
        cockpit.chart = ChartData::build(cockpit.speed.samples(), window);
        for width in [105, 160, 220, 228, 260] {
            let rows = render_rows(&cockpit, width, 62);
            let rects = rects_for(&cockpit, Rect::new(0, 0, width, 62));
            for (name, area) in [("POWER", rects.power), ("UTIL", rects.util)] {
                let area = area.expect("GPU history has room");
                let cells = cells_of(&rows, area);
                let baseline = cells.last().unwrap();
                let plot = &baseline[8..usize::from(area.width - 2)];
                assert!(
                    plot.iter()
                        .all(|glyph| ('\u{2581}'..='\u{2588}').contains(glyph)),
                    "{name} in {window:?} at {width} columns: {baseline:?}"
                );
            }
        }
    }
}

#[test]
fn the_power_axis_is_a_round_number_and_does_not_breathe() {
    // No reported limit, a board that peaks at 487 W: the axis says 500, not 487.
    let mut cockpit = powered(300, |second| 300.0 + (second * 31 % 188) as f64);
    cockpit.vm.gpu.as_mut().expect("a gpu").power_limit_w = None;
    let screen = power_text(&cockpit);
    has_all(&screen, &["POWER", "500"], "round axis");
    has_none(&screen, &["487", "limit"], "round axis");
    // The peak moves inside the held axis as the window slides: the end stays put.
    for shift in [11, 23, 47] {
        let moving = |cockpit: &mut Cockpit| {
            cockpit.speed.reset();
            for second in 0..300_u64 {
                let watts = 330.0 + ((second + shift) * 17 % 150) as f64;
                cockpit.speed.push(
                    Sample {
                        t_ms: 1_892_819_420_000 + second * 1_000,
                        decode_tps: Some(100.0),
                        prompt_tps: Some(0.0),
                        gpu_util: Some(50.0),
                        power_w: Some(watts),
                    },
                    None,
                );
            }
            cockpit.chart = ChartData::build_held(
                cockpit.speed.samples(),
                cockpit.window,
                Some(&cockpit.chart),
            );
        };
        moving(&mut cockpit);
        has_all(
            &power_text(&cockpit),
            &["500"],
            &format!("held at shift {shift}"),
        );
    }
    // The axis follows the board, not the limit: a 300 W board under a 480 W limit reads a 300
    // axis, and the heading still quotes the limit; near the limit the axis reaches it.
    let mut limited = powered(300, |_| 300.0);
    limited.vm.gpu.as_mut().expect("a gpu").power_limit_w = Some(480.0);
    let screen = power_text(&limited);
    has_all(&screen, &["limit 480 W", "300"], "axis over the data");
    has_none(&screen, &["500"], "axis over the data");
    let mut busy = powered(300, |_| 470.0);
    busy.vm.gpu.as_mut().expect("a gpu").power_limit_w = Some(480.0);
    has_all(
        &power_text(&busy),
        &["limit 480 W", "500"],
        "near the limit",
    );
}

// ---- RECENT -----------------------------------------------------------------------------------

#[test]
fn recent_rows_carry_the_time_with_seconds() {
    let cockpit = seeded(RUNNING);
    let screen = render(&cockpit, 105, 60);
    has_all(
        &screen,
        &[
            "RECENT",
            "prompt",
            "cached",
            "out",
            "first tok",
            "decode",
            "total",
        ],
        "recent",
    );
    let times: Vec<String> = cockpit
        .vm
        .recent
        .iter()
        .take(4)
        .map(|request| derive::time_of_day(request.ended_ms, cockpit.vm.now_ms))
        .collect();
    for time in &times {
        assert_eq!(time.len(), 8, "{time}");
        assert!(screen.contains(time.as_str()), "{time} in\n{screen}");
    }
    let mut distinct = times.clone();
    distinct.dedup();
    assert!(
        distinct.len() > 1,
        "rows seconds apart must read differently: {times:?}"
    );
    // The approximate ones say so.
    has_all(&screen, &["~0.7 s"], "recent");
}

/// The rows under the RECENT heading that carry a time of day, wherever they sit (side by
/// side they share their rows with the graph).
fn recent_rows_shown(rows: &[String]) -> Option<usize> {
    let clock = |row: &str| {
        row.as_bytes().windows(8).any(|w| {
            w[2] == b':'
                && w[5] == b':'
                && w.iter()
                    .enumerate()
                    .all(|(i, b)| matches!(i, 2 | 5) || b.is_ascii_digit())
        })
    };
    let head = rows.iter().position(|row| row.contains("RECENT"))?;
    // Only RECENT's own columns: side by side the graph's rows carry events beside them.
    let column = rows[head][..rows[head].find("RECENT")?].chars().count();
    Some(
        rows[head + 1..]
            .iter()
            .take_while(|row| clock(&row.chars().skip(column).collect::<String>()))
            .count(),
    )
}

#[test]
fn recent_keeps_a_row_on_a_short_terminal_and_takes_the_spare_rows_on_a_tall_one() {
    let cockpit = seeded(RUNNING);
    let count = |width, height| recent_rows_shown(&render_rows(&cockpit, width, height));
    // Spec 2.3: below 32 rows it collapses to one row, and only disappears when nothing fits.
    assert_eq!(count(80, 24), Some(1));
    assert!(count(105, 24) >= Some(1));
    assert_eq!(count(60, 16), None);
    // With room it lists eight after the graph has its share, and the rest of the ring only
    // once EVENTS have theirs.
    assert_eq!(count(105, 40), Some(8));
    // Then the charts' smallest sizes, then the rest of the ring: all of it once there is room.
    assert!(count(105, 60) > Some(8) && count(105, 60) < Some(32));
    assert!(count(105, 70) > count(105, 60));
    assert_eq!(count(105, 90), Some(32));
    // Side by side RECENT is under the GPU history and takes its column's rows, the whole ring
    // once there is room for it.
    assert!(count(160, 40) > Some(8));
    assert_eq!(count(228, 70), Some(32));
}

#[test]
fn spare_rows_go_to_recent_then_events_and_gpu_stays_at_the_bottom() {
    let cockpit = seeded(RUNNING);
    // Tall enough for all 32 requests and then some events.
    let rows = render_rows(&cockpit, 105, 70);
    let recent = rows.iter().position(|row| row.contains("RECENT")).unwrap();
    let events = rows.iter().position(|row| row.contains("EVENTS")).unwrap();
    let gpu = rows.iter().position(|row| row.contains("VRAM")).unwrap();
    assert!(recent < events && events < gpu, "{recent} {events} {gpu}");
    // GPU's rows, SESSION and the footer are the last rows, whatever the height.
    assert!(
        rows[rows.len() - 1].contains("started"),
        "{:?}",
        rows.last()
    );
    assert!(rows[rows.len() - 2].contains("SESSION"));
    for height in [24, 40, 52, 70] {
        let rows = render_rows(&cockpit, 105, height);
        assert!(rows[rows.len() - 2].contains("SESSION"), "{height}");
        assert!(rows[rows.len() - 4].contains("UTIL"), "{height}");
    }
}

#[test]
fn events_list_the_latest_first_with_time_kind_and_message() {
    let cockpit = seeded(IDLE);
    let rows = render_rows(&cockpit, 105, 40);
    let head = rows.iter().position(|row| row.contains("EVENTS")).unwrap();
    let events = &cockpit.vm.events;
    assert!(events.len() >= 3);
    for (offset, event) in events.iter().take(3).enumerate() {
        let row = &rows[head + 1 + offset];
        let when = derive::time_of_day(event.timestamp_ms.unwrap(), cockpit.vm.now_ms);
        assert!(row.contains(&when), "{when} not in {row:?}");
        assert!(row.contains(&event.kind), "{} not in {row:?}", event.kind);
    }
    // Newest first: the stop is above the start.
    assert!(
        rows[head + 1].contains("model_stopped"),
        "{:?}",
        rows[head + 1]
    );
    assert!(rows[head + 2].contains("switched"));
    // A message is shortened at a word, never cut.
    for (width, height) in [(80, 40), (105, 40), (160, 50)] {
        let (rows, log) = logged(&cockpit, width, height);
        assert_whole(
            &cockpit,
            &rows,
            &log,
            &format!("events at {width}x{height}"),
        );
    }
}

#[test]
fn a_screen_with_no_data_and_no_history_keeps_gpu_at_the_bottom_with_blank_rows_above() {
    let screen = render_rows(&super::app_tests::fresh(), 105, 40);
    assert!(screen[screen.len() - 2].contains("SESSION"));
    // GPU's three rows end right above its rule and SESSION.
    assert!(screen[screen.len() - 6].contains("GPU"));
    // SPEED is a heading and a message and nothing more.
    let speed = screen.iter().position(|row| row.contains("SPEED")).unwrap();
    assert!(screen[speed + 1].contains("no samples yet"));
    assert!(screen[speed + 2].trim().is_empty());
}

// ---- GPU --------------------------------------------------------------------------------------

#[test]
fn gpu_shows_the_holders_clocks_load_and_energy_per_token() {
    let screen = render(&seeded(RUNNING), 105, 40);
    has_all(
        &screen,
        &[
            "VRAM",
            "17.0/32.0 GiB",
            "model 16.0 · compositor 0.5 · browser-gpu 0.3 · shell 0.3",
            "POWER",
            "180/200 W",
            "POWER-CAPPED",
            "50 °C",
            "core 1500 · mem 8000 MHz",
            "UTIL",
            "80 %",
            "J/tok",
        ],
        "gpu",
    );
}

#[test]
fn wide_layouts_show_at_least_what_105_by_40_shows() {
    for (width, height) in [(160, 50), (220, 60), (200, 45)] {
        let context = format!("{width}x{height}");
        let cockpit = seeded(RUNNING);
        let (rows, log) = logged(&cockpit, width, height);
        let screen = rows.join("\n");
        has_all(
            &screen,
            &[
                "17.0/32.0 GiB",
                "180/200 W",
                "POWER-CAPPED",
                "50 °C",
                "core 1500 · mem 8000 MHz",
                "J/tok",
                "model 16.0",
            ],
            &context,
        );
        assert_whole(&cockpit, &rows, &log, &context);
    }
}

#[test]
fn holders_and_clocks_never_share_an_unlabeled_line() {
    for (width, height) in SIZES.into_iter().chain([(90, 40), (149, 40), (100, 30)]) {
        let rows = render_rows(&seeded(RUNNING), width, height);
        for row in &rows {
            if row.contains("compositor") && row.contains("MHz") {
                assert!(
                    row.contains("held by") && row.contains("clocks"),
                    "{width}x{height}: {row:?}"
                );
            }
        }
    }
    // Wrapped, each group names itself.
    let narrow = render(&seeded(RUNNING), 80, 40);
    has_all(
        &narrow,
        &["held by model 16.0", "clocks core 1500 · mem 8000 MHz"],
        "80x40",
    );
}

#[test]
fn gpu_wraps_by_the_width_it_really_has_and_asks_the_layout_for_the_rows() {
    // 105 columns: everything fits beside its gauge, three rows, nothing labelled `held by`.
    let inline = render(&seeded(RUNNING), 105, 40);
    has_none(&inline, &["held by", "clocks "], "105");
    // 160 columns side by side gives GPU a 70-column column: it wraps into more rows.
    let cockpit = seeded(RUNNING);
    let rects = rects_for(&cockpit, Rect::new(0, 0, 160, 50));
    assert!(rects.gpu.height >= 4, "{:?}", rects.gpu);
    let rects = rects_for(&cockpit, Rect::new(0, 0, 105, 40));
    assert_eq!(rects.gpu.height, 3);
}

#[test]
fn a_missing_reading_leaves_its_segment_out_instead_of_a_dash() {
    // No power reading: the row keeps its chip and temperature and no dash.
    let cockpit = tweaked(RUNNING, |value| {
        let gpu = value["gpu"].as_object_mut().unwrap();
        gpu.remove("power_draw_w");
    });
    let rows = render_rows(&cockpit, 105, 40);
    let power = rows.iter().find(|row| row.contains("POWER ")).unwrap();
    assert!(!power.contains('—'), "{power:?}");
    assert!(power.contains("POWER-CAPPED"));
    // No load reading: the UTIL row keeps J/tok and no dash.
    let cockpit = tweaked(RUNNING, |value| {
        value["gpu"]
            .as_object_mut()
            .unwrap()
            .remove("gpu_utilization_pct");
    });
    let mut cockpit = cockpit;
    cockpit.offer_history(HISTORY.to_string());
    let rows = render_rows(&cockpit, 105, 40);
    let util = rows.iter().find(|row| row.contains("UTIL")).unwrap();
    assert!(!util.contains('—'), "{util:?}");
    assert!(util.contains("J/tok"), "{util:?}");
    // A row with nothing else to say keeps the dash.
    let cockpit = tweaked(RUNNING_READY, |value| {
        let gpu = value["gpu"].as_object_mut().unwrap();
        gpu.remove("gpu_utilization_pct");
    });
    let rows = render_rows(&cockpit, 105, 40);
    let util = rows.iter().find(|row| row.contains("UTIL")).unwrap();
    assert!(util.contains('—'), "{util:?}");
}

#[test]
fn energy_per_token_does_not_outlive_its_counters() {
    let mut cockpit = seeded(RUNNING);
    assert!(render(&cockpit, 105, 40).contains("J/tok"));
    // The same daemon, now without a model (the GPU is lent, then idle): no counters. The
    // figure stays only for the twenty seconds it may lag the newest sample, then it goes.
    cockpit.ingest(DashboardData::from_dashboard(LENT), now_at(1_000));
    cockpit.ingest(DashboardData::from_dashboard(IDLE), now_at(2_000));
    for second in 3..=30 {
        cockpit.ingest(DashboardData::from_dashboard(IDLE), now_at(second * 1_000));
    }
    assert_eq!(cockpit.speed.joules_per_token(), None);
    has_none(&render(&cockpit, 105, 40), &["J/tok"], "idle later");
}

#[test]
fn session_says_what_is_loading_and_the_gpu_line_drops_the_old_runs_energy_per_token() {
    let session_of = |cockpit: &Cockpit| {
        render_rows(cockpit, 105, 40)
            .into_iter()
            .find(|row| row.contains("SESSION"))
            .expect("a SESSION row")
    };
    let loading = seeded(LOADING);
    let line = session_of(&loading);
    assert!(
        line.contains("loading Example 27B AWQ") && line.contains("8.0 s"),
        "{line}"
    );
    assert!(!line.contains("no model loaded"), "{line}");
    // Before the model's own startup the daemon's elapsed time is the outgoing model's.
    let spawning = tweaked(LOADING, |value| {
        value["transition"]["phase"] = json!("spawning");
    });
    let line = session_of(&spawning);
    assert!(line.contains("loading Example 27B AWQ"), "{line}");
    assert!(!line.contains("8.0 s"), "{line}");
    // The model that ran before had energy counters; its figure must not carry over to the
    // load that replaces it, while the load shows the card's own readings.
    let mut cockpit = seeded(RUNNING);
    assert!(render(&cockpit, 105, 40).contains("J/tok"));
    cockpit.ingest(DashboardData::from_dashboard(LOADING), now_at(1_000));
    assert!(matches!(cockpit.vm.phase, Phase::Loading(_)));
    assert!(cockpit.speed.joules_per_token().is_some());
    let screen = render(&cockpit, 105, 40);
    has_none(&screen, &["J/tok"], "loading");
    has_all(&screen, &["UTIL", "POWER"], "loading");
    // The idle, lent and crashed screens still say there is no model.
    for body in [IDLE, LENT, CRASHED] {
        let line = session_of(&cockpit_of(body));
        assert!(line.contains("no model loaded"), "{line}");
    }
}

fn cockpit_of(body: &str) -> Cockpit {
    cockpit(body)
}

// ---- warnings ---------------------------------------------------------------------------------

/// `body` with the status document's warnings set: a passed readiness deadline and a lifecycle
/// worker that panicked twice.
fn warned(body: &str, deadline: bool, panics: Option<u64>) -> Cockpit {
    tweaked(body, |value| {
        value["status"]["startup"]["deadline_exceeded"] = json!(deadline);
        value["status"]["degraded"] = match panics {
            Some(panics) => json!({"lifecycle_worker_panics": panics, "last_panic": "boom"}),
            None => Value::Null,
        };
    })
}

#[test]
fn a_degraded_worker_and_a_missed_deadline_show_a_badge_and_a_now_line() {
    let degraded = "DEGRADED: lifecycle worker panicked 2×";
    let deadline = "readiness deadline exceeded (still loading)";
    // A degraded worker on a running model: the badge after the state, the reason under NOW.
    let screen = render(&warned(RUNNING, false, Some(2)), 105, 40);
    has_all(&screen, &["▲ DEGRADED", degraded, "● RUNNING"], "degraded");
    has_none(&screen, &["DEADLINE", deadline], "degraded");
    // A deadline that passed while the model still loads.
    let screen = render(&warned(LOADING, true, None), 105, 40);
    has_all(&screen, &["▲ DEADLINE", deadline, "LOADING"], "deadline");
    has_none(&screen, &["DEGRADED"], "deadline");
    // Once the model is ready the missed deadline is history; the worker stays.
    let screen = render(&warned(RUNNING, true, Some(2)), 105, 40);
    has_all(&screen, &["▲ DEGRADED", degraded], "ready late");
    has_none(&screen, &["DEADLINE", deadline], "ready late");
    // Both at once: two badges and both reasons on the one line.
    let both = render(&warned(LOADING, true, Some(3)), 228, 62);
    has_all(
        &both,
        &["▲ DEADLINE", "▲ DEGRADED", deadline, "panicked 3×"],
        "both",
    );
    // Nothing wrong: no badge, no line.
    let fine = render(&warned(RUNNING, false, None), 105, 40);
    has_none(&fine, &["▲", "DEGRADED", "DEADLINE"], "fine");
    // The badge is a chip in the warn style (yellow where colours are told apart), and the
    // line under NOW is in it too.
    let mut cockpit = warned(RUNNING, false, Some(2));
    cockpit.theme = Theme::new(Mode::Semantic, false);
    let mut terminal = Terminal::new(TestBackend::new(105, 40)).expect("a test terminal");
    terminal
        .draw(|frame| view::draw(frame, &cockpit))
        .expect("draws");
    let buffer = terminal.backend().buffer();
    let cell_of = |text: &str| {
        (0..buffer.area.height).find_map(|y| {
            let row = buffer_row(buffer, y);
            row.find(text)
                .map(|at| buffer[(saturating_u16_from_usize(row[..at].chars().count()), y)].clone())
        })
    };
    let badge = cell_of("▲ DEGRADED ").expect("the badge");
    assert_eq!(badge.fg, ratatui::style::Color::Indexed(3));
    assert!(badge.modifier.contains(ratatui::style::Modifier::REVERSED));
    let line = cell_of("▲ DEGRADED:").expect("the line");
    assert_eq!(line.fg, ratatui::style::Color::Indexed(3));
    assert!(!line.modifier.contains(ratatui::style::Modifier::REVERSED));
}

#[test]
fn the_warning_line_takes_a_row_of_its_own_and_every_screen_stays_whole() {
    // NOW is one row taller while a warning stands. Side by side the first band is already
    // five rows when GPU's details wrap, which holds the line.
    for (width, height) in [(80, 24), (105, 40)] {
        let area = Rect::new(0, 0, width, height);
        let plain = rects_for(&warned(RUNNING, false, None), area).now.height;
        let with = rects_for(&warned(RUNNING, false, Some(2)), area).now.height;
        assert_eq!(with, plain + 1, "{width}x{height}");
    }
    let wide = rects_for(&warned(RUNNING, false, Some(2)), Rect::new(0, 0, 160, 50));
    assert!(wide.now.height >= 5);
    has_all(
        &render(&warned(RUNNING, false, Some(2)), 160, 50),
        &["DEGRADED: lifecycle worker panicked 2×"],
        "side by side",
    );
    // Every state at every size, warned: nothing is cut, nothing is drawn outside a section.
    for (name, body) in FIXTURES {
        for (width, height) in [(60, 16), (80, 24), (105, 40), (160, 50), (228, 62)] {
            let context = format!("{name} at {width}x{height}, warned");
            let cockpit = {
                let mut cockpit = warned(body, true, Some(2));
                cockpit.offer_history(HISTORY.to_string());
                cockpit
            };
            let (rows, log) = logged(&cockpit, width, height);
            assert_whole(&cockpit, &rows, &log, &context);
        }
    }
}

#[test]
fn energy_per_token_survives_one_snapshot_without_counters() {
    let mut cockpit = seeded(RUNNING);
    assert!(cockpit.speed.joules_per_token().is_some());
    // One snapshot from a daemon that momentarily has no GPU counters.
    cockpit.ingest(DashboardData::from_dashboard(LENT), now_at(1_000));
    assert!(
        cockpit.speed.joules_per_token().is_some(),
        "a single snapshot says nothing about the readings before it"
    );
    cockpit.ingest(DashboardData::from_dashboard(RUNNING), now_at(2_000));
    assert!(render(&cockpit, 105, 40).contains("J/tok"));
}

#[test]
fn the_utilization_sparkline_spans_the_whole_window_at_any_gauge_width() {
    const BARS: &str = "▁▂▃▄▅▆▇█";
    let rank = |glyph: char| BARS.chars().position(|bar| bar == glyph).unwrap();
    // Ten minutes: the oldest two minutes at full load, the rest idle.
    let samples: Vec<Sample> = (0..600)
        .map(|second| Sample {
            t_ms: 100_000 + second * 1_000,
            decode_tps: Some(0.0),
            prompt_tps: Some(0.0),
            gpu_util: Some(if second < 120 { 100.0 } else { 0.0 }),
            power_w: None,
        })
        .collect();
    let mut cockpit = cockpit(RUNNING);
    cockpit.chart = ChartData::build(&samples, SpeedWindow::TenMin);
    for (width, height) in SIZES {
        let rows = render_rows(&cockpit, width, height);
        // Side by side, NOW's gauges share the row: only what follows the label counts.
        let row = rows.iter().find(|row| row.contains("UTIL")).unwrap();
        let util = &row[row.find("UTIL").unwrap()..];
        let bars: Vec<char> = util.chars().filter(|glyph| BARS.contains(*glyph)).collect();
        assert!(bars.len() >= 8, "{width}: {util:?}");
        // The first bar is the oldest part of the window, whatever the width.
        assert_eq!(bars.first(), Some(&'█'), "{width}: {util:?}");
        assert_eq!(bars.last(), Some(&'▁'), "{width}: {util:?}");
        assert!(
            bars.windows(2).all(|pair| rank(pair[0]) >= rank(pair[1])),
            "{width}: the load only falls in this window: {util:?}"
        );
    }
}

#[test]
fn an_event_message_as_wide_as_its_room_is_shortened_not_dropped() {
    let area = Rect::new(0, 0, 105, 40);
    // The events rect holds the whole row less the gutter on each side.
    let row_width = |cockpit: &Cockpit| {
        let events = rects_for(cockpit, area).events.expect("events are listed");
        usize::from(events.width) - 4
    };
    for (length, whole) in [(82, true), (83, true), (84, false), (85, false)] {
        let message: String = "abcdefgh ".repeat(20).chars().take(length).collect();
        let mut cockpit = tweaked(RUNNING, |value| {
            value["events"]["events"] = json!([{
                "id": 1, "timestamp_ms": 1_790_679_700_000_u64, "kind": "kind",
                "severity": "info", "message": message, "model": null,
                "pid": null, "duration_ms": null
            }]);
        });
        // With a graph to draw EVENTS has its rows.
        cockpit.offer_history(HISTORY.to_string());
        // time 10, glyph 2, kind 5 and the message's own lead of one column.
        assert_eq!(row_width(&cockpit) - 18, 83);
        let rows = render_rows(&cockpit, 105, 40);
        let row = rows
            .iter()
            .find(|row| row.contains(" kind "))
            .expect("the event's row");
        if whole {
            assert!(row.contains(&message), "{length}: {row:?}");
        } else {
            assert!(row.contains("abcdefgh"), "{length}: dropped whole: {row:?}");
            assert!(row.trim_end().ends_with('…'), "{length}: {row:?}");
        }
    }
}

#[test]
fn gpu_folds_the_processes_beyond_the_top_three_into_a_rest() {
    let cockpit = tweaked(RUNNING, |value| {
        let processes = value["gpu"]["processes"].as_array_mut().unwrap();
        processes.push(json!({"pid": 9001, "name": "proc-d", "used_mib": 768, "is_model": false}));
        processes.push(json!({"pid": 9002, "name": "proc-e", "used_mib": 128, "is_model": false}));
    });
    let screen = render(&cockpit, 105, 40);
    // The three largest other tenants, then the remaining shell + proc-e (384 MiB).
    has_all(
        &screen,
        &["proc-d 0.8", "compositor 0.5", "browser-gpu 0.3", "+0.4"],
        "rest",
    );
    has_none(&screen, &["shell 0.3", "proc-e"], "rest");
}

#[test]
fn a_capped_card_gets_the_chip_and_an_uncapped_one_does_not() {
    assert!(render(&seeded(RUNNING), 105, 40).contains(" POWER-CAPPED "));
    let idle_card = render(&seeded(RUNNING_READY), 105, 40);
    has_none(&idle_card, &["POWER-CAPPED"], "ready");
}

#[test]
fn a_hot_or_full_card_is_marked_by_the_danger_style_only_in_colour() {
    // The numbers stay readable; the style is the role's.
    let cockpit = tweaked(RUNNING, |value| {
        value["gpu"]["memory_used_mib"] = json!(32_400);
        value["gpu"]["temperature_c"] = json!(88);
    });
    let screen = render(&cockpit, 105, 40);
    has_all(&screen, &["31.6/32.0 GiB", "88 °C"], "hot");
}

// ---- SESSION ----------------------------------------------------------------------------------

fn session_line(cockpit: &Cockpit, width: u16) -> String {
    render_rows(cockpit, width, 40)
        .into_iter()
        .find(|row| row.contains("SESSION"))
        .expect("a SESSION line")
        .trim_end()
        .to_string()
}

#[test]
fn the_session_line_counts_tokens_and_energy() {
    let line = session_line(&seeded(RUNNING), 220);
    has_all(
        &line,
        &[
            "153.2k tok out",
            "1.2M prompt (75 % cached)",
            "128 tok/s avg",
            "GPU 94.8 Wh",
            "CPU pkg 20.0 Wh",
            "Total 115 Wh",
        ],
        "session",
    );
    // Where the reading comes from follows when there is room.
    has_all(&line, &["(hwmon · 20 W now)"], "session");
    // In less room the qualifier goes first and the figure stays.
    let cockpit = seeded(RUNNING);
    let narrower = (60..=220)
        .map(|width| session_line(&cockpit, width))
        .find(|line| line.contains("CPU pkg 20.0 Wh") && !line.contains("(hwmon"))
        .expect("a width that keeps the package's figure and drops where it comes from");
    has_all(&narrower, &["Total 115 Wh"], "narrower");
}

#[test]
fn the_total_outlives_the_board_and_the_package_on_a_narrowing_line() {
    // The cost is priced from the total, so wherever the board's or the package's energy stays,
    // the total stays with it: no width shows a part and hides the sum.
    let mut value: Value = serde_json::from_str(RUNNING).unwrap();
    value["energy"]["tariff"] = Value::Null;
    let without_tariff = of_value(&value);
    let with_tariff = seeded(RUNNING);
    for cockpit in [&with_tariff, &without_tariff] {
        for width in 60..=220 {
            let line = session_line(cockpit, width);
            if line.contains("CPU pkg") {
                assert!(line.contains("GPU "), "{width}: {line}");
            }
            if line.contains("GPU ") || line.contains("CPU pkg") {
                assert!(line.contains("Total "), "{width}: {line}");
            }
        }
    }
}

#[test]
fn the_total_is_the_board_and_the_package_and_is_what_the_cost_is_priced_from() {
    let line = session_line(&seeded(RUNNING), 220);
    // 341,100 J GPU + 72,000 J CPU = 114.75 Wh, rounded once to 115 Wh.
    // The daemon prices the total at 3.672 cents for 32 cents/kWh, shown as €0.04.
    has_all(&line, &["Total 115 Wh", "€0.04"], "total");
}

#[test]
fn a_tariff_keeps_the_cost_on_the_line_even_when_it_is_short_of_room() {
    let priced = seeded(RUNNING);
    for width in [80, 90, 105] {
        let line = session_line(&priced, width);
        // The cost outranks the average speed and the energy.
        has_all(
            &line,
            &["153.2k tok out", "€0.04", "avg €0.19/1M out"],
            &format!("{width}"),
        );
    }
    // Without a tariff the hint outranks the average speed too.
    let mut value: Value = serde_json::from_str(RUNNING).unwrap();
    value["energy"]["tariff"] = Value::Null;
    let unpriced = of_value(&value);
    for width in [80, 90, 105] {
        let line = session_line(&unpriced, width);
        has_all(&line, &["p → price"], &format!("{width}"));
    }
    // At 80 columns the average and the energy are what went.
    let line = session_line(&priced, 80);
    has_none(&line, &["tok/s avg", "GPU 94.8", "CPU pkg", "Total"], "80");
}

#[test]
fn the_line_adds_the_daemons_cost_and_the_cost_per_million_tokens() {
    let line = session_line(&seeded(RUNNING), 220);
    // The daemon publishes €0.037 since load and €0.187 per million output tokens;
    // the line rounds once to €0.04 and €0.19.
    has_all(&line, &["€0.04", "avg €0.19/1M out"], "priced");
    has_none(&line, &["p → price", "GPU only"], "priced");
}

#[test]
fn history_still_prices_when_the_new_launch_has_no_energy_reading_yet() {
    // A new launch has no energy reading yet and no run cost yet; the daemon's rate for the
    // model, priced at the tariff, still stands.
    let cockpit = tweaked(RUNNING, |value| {
        let telemetry = value["telemetry"].as_object_mut().unwrap();
        telemetry.remove("energy_since_load_j");
        telemetry.remove("energy_cost_since_load");
    });
    let line = session_line(&cockpit, 220);
    has_all(&line, &["avg €0.19/1M out"], "new launch with history");
}

#[test]
fn the_cost_per_million_tokens_leaves_the_idle_time_out() {
    // The same work after hours of rest: the machine drew ten times the energy since the load,
    // and the run cost shows it, but a token did not get dearer.
    let rested = tweaked(RUNNING, |value| {
        let telemetry = value["telemetry"].as_object_mut().unwrap();
        for key in ["energy_since_load_j", "cpu_energy_since_load_j"] {
            let joules = telemetry[key].as_f64().unwrap();
            telemetry.insert(key.to_string(), json!(joules * 10.0));
        }
        let cost = telemetry["energy_cost_since_load"].as_object_mut().unwrap();
        cost["total"] = json!(0.3672);
        cost["gpu"] = json!(0.3032);
        cost["cpu"] = json!(0.064);
    });
    let line = session_line(&rested, 220);
    has_all(
        &line,
        &["Total 1.15 kWh", "€0.37", "avg €0.19/1M out"],
        "rested",
    );
}

#[test]
fn without_a_published_rate_there_is_no_cost_per_million_tokens() {
    // A backend that does not time its requests has no rate to publish, and the line says
    // nothing rather than spreading the idle time over the tokens.
    let tweaked = tweaked(RUNNING, |value| {
        value["telemetry"]["electricity_rate"] = Value::Null;
    });
    let line = session_line(&tweaked, 220);
    has_all(&line, &["€0.04"], "unmeasured");
    has_none(&line, &["/1M out"], "unmeasured");
}

#[test]
fn a_gpu_only_rate_marks_the_average_but_not_the_total_cost() {
    let tweaked = tweaked(RUNNING, |value| {
        let rate = value["telemetry"]["electricity_rate"]
            .as_object_mut()
            .unwrap();
        rate["basis"] = json!("gpu");
        rate["cost_per_million_output"] = json!(0.17);
    });
    let line = session_line(&tweaked, 220);
    // The average is priced from the board's energy alone. The run cost, drawn from the
    // package in total, is not labelled.
    has_all(&line, &["€0.04", "avg €0.17/1M out GPU only"], "gpu only");
    assert!(!line.contains("€0.04 GPU only"), "{line}");
}

#[test]
fn without_a_tariff_the_line_hints_at_where_to_set_one() {
    let mut value: Value = serde_json::from_str(RUNNING).unwrap();
    value["energy"]["tariff"] = Value::Null;
    let line = session_line(&of_value(&value), 220);
    has_all(&line, &["p → price"], "unpriced");
    has_none(&line, &["€"], "unpriced");
}

#[test]
fn without_a_cpu_source_the_cost_says_gpu_only() {
    let cockpit = tweaked(RUNNING, |value| {
        value["host"] = json!({});
        let telemetry = value["telemetry"].as_object_mut().unwrap();
        telemetry.remove("cpu_energy_since_load_j");
        telemetry["energy_cost_since_load"] = json!({
            "total": 0.03, "gpu": 0.03, "cpu": null, "currency": "EUR", "basis": "gpu"
        });
        let rate = telemetry["electricity_rate"].as_object_mut().unwrap();
        rate["basis"] = json!("gpu");
        rate["cost_per_million_output"] = json!(0.17);
    });
    let line = session_line(&cockpit, 220);
    // 341,100 J is 94.75 Wh, priced at 3 cents. The average is from the board's energy alone.
    has_all(
        &line,
        &["GPU 94.8 Wh", "€0.03", "GPU only", "avg €0.17/1M out"],
        "gpu only",
    );
    // With no package there is nothing to add to the board: no total.
    has_none(&line, &["CPU", "Total"], "gpu only");
    // The label stays with the cost wherever the cost stays.
    for width in [80, 105] {
        let line = session_line(&cockpit, width);
        if line.contains("€0.03") {
            assert!(line.contains("€0.03 GPU only"), "{width}: {line}");
        }
    }
}

#[test]
fn the_session_line_drops_whole_details_when_the_terminal_is_narrow() {
    let cockpit = seeded(RUNNING);
    let details = [
        "tok out",
        "prompt",
        "tok/s avg",
        "GPU ",
        "CPU ",
        "Total ",
        "€0.04",
        "/1M out",
    ];
    let mut kept_before: Vec<&str> = Vec::new();
    for width in 60..=220 {
        let (rows, log) = logged(&cockpit, width, 40);
        assert_whole(&cockpit, &rows, &log, &format!("width {width}"));
        let line = rows.iter().find(|row| row.contains("SESSION")).unwrap();
        let kept: Vec<&str> = details
            .iter()
            .copied()
            .filter(|detail| line.contains(*detail))
            .collect();
        // Widening the terminal never takes a detail away: what stayed at the last width stays.
        for detail in &kept_before {
            assert!(
                kept.contains(detail),
                "{width}: {detail} went as the row grew"
            );
        }
        kept_before = kept;
    }
    assert_eq!(kept_before.len(), details.len(), "all of them fit at 220");
}

#[test]
fn the_session_rate_follows_the_latest_published_rate() {
    // The daemon re-prices on every answer the price changes; the client only re-shows.
    for (cost, expected) in [
        (0.16, "avg €0.16/1M out"),
        (0.32, "avg €0.32/1M out"),
        (0.0, "avg €0.00/1M out"),
    ] {
        let tweaked = tweaked(RUNNING, |value| {
            value["telemetry"]["electricity_rate"]["cost_per_million_output"] = json!(cost);
        });
        let line = session_line(&tweaked, 220);
        has_all(&line, &[expected], "published average");
    }
}

#[test]
fn the_measured_coverage_of_the_published_rate_is_shown_with_the_average() {
    let tweaked = tweaked(RUNNING, |value| {
        let rate = value["telemetry"]["electricity_rate"]
            .as_object_mut()
            .unwrap();
        rate["cost_per_million_output"] = json!(0.16);
        rate.insert("measured_pct".to_string(), json!(50));
    });
    let line = session_line(&tweaked, 220);
    has_all(&line, &["avg €0.16/1M out", "50% measured"], "coverage");
}

#[test]
fn a_system_rate_is_not_labelled_gpu_only() {
    let line = session_line(&seeded(RUNNING), 220);
    has_all(&line, &["avg €0.19/1M out"], "system average");
    has_none(&line, &["GPU only", "measured"], "system average");
}

#[test]
fn a_rate_with_little_evidence_says_few() {
    let tweaked = tweaked(RUNNING, |value| {
        let rate = value["telemetry"]["electricity_rate"]
            .as_object_mut()
            .unwrap();
        rate["cost_per_million_output"] = json!(0.24);
        rate["few"] = json!(true);
    });
    let line = session_line(&tweaked, 220);
    has_all(&line, &["avg €0.24/1M out", "few"], "few requests");
    has_none(&line, &["measured", "GPU only"], "few requests");
}

#[test]
fn a_gpu_only_rate_keeps_its_qualifiers_with_the_average_at_every_width() {
    let cockpit = tweaked(RUNNING, |value| {
        let rate = value["telemetry"]["electricity_rate"]
            .as_object_mut()
            .unwrap();
        rate["basis"] = json!("gpu");
        rate["cost_per_million_output"] = json!(0.12);
        rate.insert("measured_pct".to_string(), json!(50));
        rate["approximate"] = json!(true);
    });
    let line = session_line(&cockpit, 220);
    has_all(
        &line,
        &["avg €0.12/1M out GPU only", "50% measured", "approx"],
        "GPU rate",
    );
    for width in 60..=220 {
        let (rows, log) = logged(&cockpit, width, 40);
        assert_whole(&cockpit, &rows, &log, &format!("electricity width {width}"));
        let line = rows.iter().find(|row| row.contains("SESSION")).unwrap();
        if line.contains("/1M out") {
            has_all(
                line,
                &["avg €0.12/1M out GPU only", "50% measured", "approx"],
                &format!("electricity width {width}"),
            );
        }
    }
}

#[test]
fn the_rate_without_a_price_applied_shows_no_average_not_an_invented_one() {
    // No tariff in force: the evidence is there but nothing is priced, and the line hints.
    let tweaked = tweaked(RUNNING, |value| {
        value["energy"]["tariff"] = Value::Null;
        value["telemetry"]["electricity_rate"]["cost_per_million_output"] = json!(null);
        value["telemetry"]["electricity_rate"]["currency"] = json!(null);
        value["telemetry"]["energy_cost_since_load"] = Value::Null;
    });
    let line = session_line(&tweaked, 220);
    has_all(&line, &["p → price"], "unpriced");
    has_none(&line, &["/1M", "€"], "unpriced");
}

// ---- an old daemon ----------------------------------------------------------------------------

#[test]
fn old_daemon_payload_renders_without_new_metrics() {
    for (width, height) in SIZES {
        let context = format!("old-daemon at {width}x{height}");
        // An old daemon has no /telemetry/history either, so nothing seeds the chart.
        let cockpit = cockpit(OLD_DAEMON);
        let (rows, log) = logged(&cockpit, width, height);
        let screen = rows.join("\n");
        has_all(&screen, &["tok/s", "VRAM", "POWER", "UTIL"], &context);
        has_none(
            &screen,
            &[
                "J/tok",
                "MHz",
                "RECENT",
                "last hour",
                "Wh",
                "€",
                "POWER-CAPPED",
                "p → price",
            ],
            &context,
        );
        // Without a process list the holders are "the rest of the used memory".
        assert_whole(&cockpit, &rows, &log, &context);
    }
}

// ---- the history follows the model ------------------------------------------------------------

#[test]
fn speed_history_resets_on_model_change() {
    let running = super::app_tests::quiet(RUNNING);
    let mut cockpit = seeded(&running);
    assert!(cockpit.speed.window(SpeedWindow::OneHour).len() > 3_000);
    assert!(cockpit.speed.joules_per_token().is_some());
    assert!(cockpit.chart.samples > 500);

    // A different process of the same model starts a new lifecycle.
    let mut value: Value = serde_json::from_str(&running).unwrap();
    value["status"]["pid"] = json!(5555);
    value["runtime"]["primary"]["pid"] = json!(5555);
    value["telemetry"]["pid"] = json!(5555);
    value["telemetry"]["lifecycle_generation"] = json!(4);
    value["generation"] = json!(4);
    cockpit.ingest(
        DashboardData::from_dashboard(&value.to_string()),
        now_at(2_000),
    );

    assert_eq!(cockpit.speed.window(SpeedWindow::OneHour).len(), 1);
    assert_eq!(cockpit.speed.joules_per_token(), None);
    assert_eq!(cockpit.chart.samples, 1);
    // The screen draws nothing from the old process.
    let screen = render(&cockpit, 105, 40);
    has_none(&screen, &["J/tok"], "after the reset");
    // The same process again keeps what it has.
    cockpit.ingest(
        DashboardData::from_dashboard(&value.to_string()),
        now_at(3_000),
    );
    assert_eq!(cockpit.speed.window(SpeedWindow::OneHour).len(), 2);
    assert_eq!(cockpit.chart.samples, 2);
}

#[test]
fn seed_from_telemetry_history_fixture() {
    let mut cockpit = cockpit(&super::app_tests::quiet(RUNNING));
    assert_eq!(cockpit.speed.window(SpeedWindow::OneHour).len(), 1);
    assert_eq!(cockpit.chart.samples, 1);
    cockpit.offer_history(HISTORY.to_string());

    // 720 samples 5 s apart are an hour of seconds, and the chart takes the last ten minutes.
    let hour = cockpit.speed.window(SpeedWindow::OneHour);
    assert!(hour.len() >= 3_590, "{}", hour.len());
    assert_eq!(cockpit.chart.samples, 600);
    assert!(cockpit.chart.has_data());
    assert_eq!(cockpit.chart.peak_decode, Some(128.0));
    // Energy per token carries on from the seeded counters into the live ones.
    let joules = cockpit
        .speed
        .joules_per_token()
        .expect("J/tok from seeded counters");
    assert!((0.3..6.0).contains(&joules), "{joules}");

    let rows = render_rows(&cockpit, 105, 40);
    assert!(braille(&rows) > 100);
    has_all(&rows.join("\n"), &["J/tok"], "seeded");
    // The window key redraws the chart from the same history.
    press(&mut cockpit, 'w');
    assert_eq!(cockpit.chart.samples, hour_len_of(&cockpit));
    let hour = render_rows(&cockpit, 105, 40);
    assert!(braille(&hour) > 100);
}

/// How many samples the hour window holds.
fn hour_len_of(cockpit: &Cockpit) -> usize {
    cockpit.speed.window(SpeedWindow::OneHour).len()
}

// ---- the header -------------------------------------------------------------------------------

#[test]
fn the_header_names_the_target_while_a_switch_is_running() {
    let cockpit = tweaked(RUNNING, |value| {
        value["transition"]["phase"] = json!("stopping");
        value["transition"]["requested_model"] = json!("example-27b-mtp");
    });
    let header = render_rows(&cockpit, 160, 40)[0].clone();
    assert!(header.contains("Example 27B MTP5"), "{header}");
    assert!(!header.contains("Example 27B AWQ"), "{header}");
}

#[test]
fn the_header_says_nothing_of_the_outgoing_model_while_a_switch_runs() {
    let header = |phase: &str| {
        let cockpit = tweaked(RUNNING, |value| {
            value["transition"]["phase"] = json!(phase);
            value["transition"]["requested_model"] = json!("example-27b-mtp");
        });
        render_rows(&cockpit, 160, 40)[0].clone()
    };
    let steady = render_rows(&seeded(RUNNING), 160, 40)[0].clone();
    has_all(&steady, &["deep", "think on", "up 1h00"], "steady");
    for phase in [
        "saving_cache",
        "stopping",
        "releasing_gpu",
        "spawning",
        "loading",
    ] {
        let switching = header(phase);
        has_none(&switching, &["deep", "think", "up 1h00"], phase);
        // What is left is the target, the step and the port.
        has_all(&switching, &["LOADING", "Example 27B MTP5"], phase);
    }
}

#[test]
fn now_prints_no_startup_time_before_the_new_models_startup_begins() {
    let step = |phase: &str| {
        let cockpit = tweaked(LOADING, |value| {
            value["transition"]["phase"] = json!(phase);
        });
        render_rows(&cockpit, 105, 40)[2..6].join("\n")
    };
    // The fixture's startup block (8.0 s, 8.0 of 16.0 GiB) is the outgoing model's here.
    for phase in ["saving_cache", "stopping", "releasing_gpu", "spawning"] {
        let now = step(phase);
        has_none(&now, &["8.0 s", "elapsed", "8.0 / 16.0", "ETA"], phase);
    }
    for phase in ["loading", "restoring_cache"] {
        let now = step(phase);
        has_all(&now, &["8.0 s elapsed"], phase);
    }
}

// ---- the direct units -------------------------------------------------------------------------

fn segment(priority: u8, lead: &'static str, words: &str) -> Segment {
    text(priority, lead, words.to_string(), Style::default())
}

#[test]
fn fit_segments_drops_the_lowest_priority_first_and_the_later_of_equals() {
    let line = [
        segment(100, "", "first"),
        segment(50, " · ", "middle"),
        segment(70, " · ", "third"),
        segment(50, " · ", "fourth"),
    ];
    // Everything: 5 + (3 + 6) + (3 + 5) + (3 + 6) = 31 columns.
    assert_eq!(fit_segments(&line, 31), [true, true, true, true]);
    // One column short: the later of the two priority-50 details goes.
    assert_eq!(fit_segments(&line, 30), [true, true, true, false]);
    // Then the other.
    assert_eq!(fit_segments(&line, 21), [true, false, true, false]);
    // Then the 70; the 100 alone is 5 columns and nothing is ever cut.
    assert_eq!(fit_segments(&line, 12), [true, false, false, false]);
    assert_eq!(fit_segments(&line, 5), [true, false, false, false]);
    assert_eq!(fit_segments(&line, 4), [false, false, false, false]);
    assert_eq!(fit_segments(&line, 0), [false, false, false, false]);
    assert_eq!(fit_segments(&[], 10), Vec::<bool>::new());
}

#[test]
fn fit_segments_leaves_exactly_what_fits_and_counts_leads_only_between_kept_ones() {
    let line = [
        segment(10, "  ", "gone"),
        segment(90, "  ", "kept"),
        segment(80, " | ", "also"),
    ];
    let keep = fit_segments(&line, 13);
    // The 10 goes; the two that stay take 4 + 3 + 4 = 11 columns, the first one's lead unused.
    assert_eq!(keep, [false, true, true]);
    assert_eq!(total_width(&line, &keep), 11);
    assert_eq!(total_width(&line, &[true, true, true]), 4 + 2 + 4 + 3 + 4);
    assert_eq!(natural_width(&line), 4 + 2 + 4 + 3 + 4);
    // Wide characters count by columns, not by bytes or chars.
    let wide = [segment(90, "", "██"), segment(50, " ", "✓ ok")];
    assert_eq!(total_width(&wide, &[true, true]), 2 + 1 + 4);
}

#[test]
fn fit_segments_never_leaves_a_line_wider_than_asked() {
    let line = [
        segment(90, "", "alpha"),
        segment(80, " · ", "beta"),
        segment(70, " · ", "gamma"),
        segment(60, " · ", "delta"),
        segment(50, " · ", "epsilon"),
    ];
    for width in 0..=40 {
        let keep = fit_segments(&line, width);
        assert!(total_width(&line, &keep) <= width, "width {width}");
        // What stays is what has the highest priorities: a dropped one is never above a kept.
        let lowest_kept = line
            .iter()
            .zip(&keep)
            .filter(|(_, kept)| **kept)
            .map(|(segment, _)| segment.priority)
            .min();
        for (segment, kept) in line.iter().zip(&keep) {
            if !kept {
                assert!(lowest_kept.is_none_or(|lowest| segment.priority <= lowest));
            }
        }
    }
}

/// Row `y` of a buffer as text.
fn buffer_row(buffer: &Buffer, y: u16) -> String {
    (buffer.area.left()..buffer.area.right())
        .map(|x| buffer[(x, y)].symbol().to_string())
        .collect()
}

#[test]
fn put_sides_puts_the_left_at_the_left_and_the_right_flush_and_drops_across_both() {
    let draw = |width: u16, left: Vec<Segment>, right: Vec<Segment>| {
        let mut buffer = Buffer::empty(Rect::new(0, 0, width, 1));
        put_sides(
            &mut buffer,
            0,
            (2, width - 1),
            (left, right),
            Style::default(),
        );
        buffer_row(&buffer, 0)
    };
    let left = || vec![segment(100, "", "NOW"), segment(90, "  ", "decoding")];
    let right = || {
        vec![
            segment(60, "   ", "1 running"),
            segment(40, " · ", "0 queued"),
        ]
    };
    // Room for all: the left from column 2, the right ending one column short of the edge.
    let all = draw(40, left(), right());
    assert_eq!(all, "  NOW  decoding    1 running · 0 queued ");
    assert!(all.trim_end().ends_with("0 queued"));
    // Tighter: the lowest priority of either side goes (the queue), then the next.
    assert_eq!(
        draw(35, left(), right()),
        "  NOW  decoding          1 running "
    );
    assert_eq!(draw(25, left(), right()), "  NOW  decoding          ");
    // Never a piece of a piece.
    for width in 6..40 {
        let row = draw(width, left(), right());
        let shown = row.trim();
        assert!(
            [
                "",
                "NOW",
                "NOW  decoding",
                "NOW  decoding    1 running",
                "NOW  decoding    1 running · 0 queued"
            ]
            .iter()
            .any(|whole| shown.starts_with(whole)),
            "{width}: {row:?}"
        );
    }
}

#[test]
fn min_width_keeps_a_cell_in_its_column_and_counts_toward_the_fit() {
    let cells = || {
        vec![
            segment(100, "", "ab").at_least(6),
            segment(90, "", "cd").at_least(4),
            segment(80, "", "x"),
        ]
    };
    let mut buffer = Buffer::empty(Rect::new(0, 0, 20, 1));
    put_sides(
        &mut buffer,
        0,
        (0, 20),
        (cells(), Vec::new()),
        Style::default(),
    );
    // ab in six columns, cd in four, then x: it starts at column 10.
    assert_eq!(buffer_row(&buffer, 0), "ab    cd  x         ");
    assert_eq!(natural_width(&cells()), 6 + 4 + 1);
    // Fitting counts the padding: x goes when 10 columns are all there are.
    let keep = fit_segments(&cells(), 10);
    assert_eq!(keep, [true, true, false]);
    assert_eq!(total_width(&cells(), &keep), 10);
    // A chip is padded by a space each side, and a cell wider than its minimum is not cut.
    let chip = Segment::chip(90, "", "SHORT".to_string(), Style::default()).at_least(10);
    assert_eq!(total_width(&[chip], &[true]), 10);
    assert_eq!(
        natural_width(&[segment(90, "", "longer than six").at_least(6)]),
        15
    );
}

// ---- the frame budget -------------------------------------------------------------------------

#[test]
#[ignore = "timing: run with --release"]
fn frame_budget() {
    // The ten-minute window and the hour, at the largest size the design names and at a
    // fullscreen side-by-side one, which also draws HOUR and the GPU history.
    let mut cockpit = seeded(RUNNING);
    for (width, height) in [(220, 60), (228, 62)] {
        for window in [SpeedWindow::TenMin, SpeedWindow::OneHour] {
            while cockpit.window != window {
                press(&mut cockpit, 'w');
            }
            let mut terminal =
                Terminal::new(TestBackend::new(width, height)).expect("a test terminal");
            let mut draw = || {
                terminal
                    .draw(|frame| view::draw(frame, &cockpit))
                    .expect("draws");
            };
            for _ in 0..50 {
                draw();
            }
            let started = Instant::now();
            for _ in 0..1_000 {
                draw();
            }
            let mean = started.elapsed() / 1_000;
            assert!(
                mean < Duration::from_millis(2),
                "mean frame {mean:?} at {width}x{height} with the {window:?} window"
            );
            eprintln!("{width}x{height} {window:?}: {mean:?}");
        }
    }
}
