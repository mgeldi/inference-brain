//! What the cockpit says when the engine gives no request figures (T-094): the declared reason
//! and the public port's live counts, where it used to say "telemetry unavailable" and "no
//! requests". A model that is busy serving is never shown as idle because its engine is silent.
use super::app_tests::{
    IDLE, LOADING, LOADING_NOPEAK, LOADING_NOPROGRESS, OLD_DAEMON, RUNNING, RUNNING_GATEWAY_ONLY,
    RUNNING_READY, cockpit, render, render_rows,
};
use super::state::{Cockpit, SpeedWindow};
use ratatui::layout::Rect;
use serde_json::{Value, json};

const SIZES: [(u16, u16); 4] = [(80, 24), (105, 40), (160, 50), (220, 60)];

fn tweaked(body: &str, edit: impl FnOnce(&mut Value)) -> Cockpit {
    let mut value: Value = serde_json::from_str(body).expect("a fixture is valid JSON");
    edit(&mut value);
    cockpit(&value.to_string())
}

/// The gateway-only fixture with `gateway` counts instead of its own.
fn gateway_only(counts: &Value) -> Cockpit {
    tweaked(RUNNING_GATEWAY_ONLY, |value| {
        let gateway = &mut value["status"]["request_telemetry"]["gateway"];
        for (key, count) in counts.as_object().unwrap() {
            gateway[key] = count.clone();
        }
    })
}

fn rows_with<'a>(rows: &'a [String], needle: &str) -> Vec<&'a String> {
    rows.iter().filter(|row| row.contains(needle)).collect()
}

#[test]
fn the_view_model_carries_the_declaration_and_the_counts_the_status_published() {
    let cockpit = cockpit(RUNNING_GATEWAY_ONLY);
    let published = &cockpit.vm.request_telemetry;
    assert_eq!(published.source, None);
    assert_eq!(
        published.gap.as_ref().map(|gap| gap.code.as_str()),
        Some("not_read")
    );
    assert_eq!(published.gateway.in_flight, 2);
    assert_eq!(published.gateway.started_10m, 7);

    let engine = super::app_tests::cockpit(RUNNING);
    assert_eq!(
        engine.vm.request_telemetry.source.as_deref(),
        Some("llama-cpp-metrics")
    );
    assert_eq!(engine.vm.request_telemetry.gap, None);
}

/// The test that stands for the predecessor's bug: a model whose GPU is busy serving, behind an
/// engine that reports nothing, must not read as idle, at any size.
#[test]
fn a_busy_model_with_a_silent_engine_never_reads_no_requests_or_telemetry_unavailable() {
    for (width, height) in SIZES {
        let screen = render(&cockpit(RUNNING_GATEWAY_ONLY), width, height);
        let context = format!("{width}x{height}\n{screen}");
        for banned in [
            "no requests",
            "telemetry unavailable",
            "waiting for requests",
        ] {
            assert!(!screen.contains(banned), "{banned:?} at {context}");
        }
        assert!(screen.contains("2 in flight"), "{context}");
    }
}

/// U1 changed this line's shape: the reason is the declaration's own words, and the live count
/// outlives the counts of the window. The code form stands only where the width forces it (the
/// 80x24 test below), and a row wide enough for everything keeps the window's count too.
#[test]
fn the_session_line_names_the_gap_the_in_flight_count_and_the_requests_of_the_window() {
    let line = rows_with(
        &render_rows(&cockpit(RUNNING_GATEWAY_ONLY), 160, 50),
        "SESSION",
    )[0]
    .clone();
    for wanted in [CLAUSE, "2 in flight"] {
        assert!(line.contains(wanted), "{wanted:?} in {line}");
    }
    let wide = rows_with(
        &render_rows(&cockpit(RUNNING_GATEWAY_ONLY), 220, 60),
        "SESSION",
    )[0]
    .clone();
    for wanted in [
        SENTENCE,
        "2 in flight",
        "7 requests in the last 10 min",
        "4.1k",
    ] {
        assert!(wide.contains(wanted), "{wanted:?} in {wide}");
    }
}

#[test]
fn a_wide_terminal_adds_the_declared_sentence_and_the_tokens_the_port_read() {
    let rows = render_rows(&cockpit(RUNNING_GATEWAY_ONLY), 300, 60);
    let line = rows_with(&rows, "SESSION")[0].clone();
    assert!(
        line.contains("Inference Brain does not read this engine's request figures yet"),
        "{line}"
    );
    assert!(line.contains("4.1k") && line.contains("640"), "{line}");
}

#[test]
fn a_narrow_terminal_drops_the_sentence_first_and_keeps_the_live_count() {
    let rows = render_rows(&cockpit(RUNNING_GATEWAY_ONLY), 80, 24);
    let line = rows_with(&rows, "SESSION")[0].clone();
    assert!(line.contains("2 in flight"), "{line}");
    assert!(!line.contains("Inference Brain does not read"), "{line}");
}

#[test]
fn the_speed_chart_counts_the_requests_of_its_own_window() {
    let mut cockpit = cockpit(RUNNING_GATEWAY_ONLY);
    for (window, label, count) in [
        (SpeedWindow::OneMin, "last min", 2),
        (SpeedWindow::TenMin, "last 10 min", 7),
        (SpeedWindow::OneHour, "last hour", 7),
    ] {
        cockpit.window = window;
        let screen = render(&cockpit, 160, 50);
        assert!(
            screen.contains(&format!("gateway: {count} requests in the {label}")),
            "{label}\n{screen}"
        );
    }
}

/// U1: the panel says *why* in the declaration's words; the code form is what a row that has no
/// room for them falls back to.
#[test]
fn the_speed_chart_says_why_the_engine_draws_nothing() {
    let wide = render(&cockpit(RUNNING_GATEWAY_ONLY), 160, 50);
    assert!(
        wide.contains(CLAUSE),
        "the reason in words at 160x50:\n{wide}"
    );
    let narrow = render(&cockpit(RUNNING_GATEWAY_ONLY), 80, 24);
    assert!(
        narrow.contains("no engine telemetry (not read)"),
        "the code form where the width forces it:\n{narrow}"
    );
}

#[test]
fn a_silent_engine_with_nothing_counted_says_so_by_the_gateway_not_by_no_samples() {
    let quiet = gateway_only(&json!({
        "started": 0, "finished": 0, "in_flight": 0,
        "started_1m": 0, "started_10m": 0, "started_1h": 0,
        "usage_answers": 0, "prompt_tokens": 0, "completion_tokens": 0
    }));
    let screen = render(&quiet, 160, 50);
    assert!(
        screen.contains("gateway: 0 requests in the last 10 min"),
        "{screen}"
    );
    assert!(!screen.contains("no samples yet"), "{screen}");
    assert!(!screen.contains("telemetry unavailable"), "{screen}");
}

#[test]
fn one_request_is_not_requests() {
    let one = gateway_only(&json!({"in_flight": 1, "started_10m": 1, "started_1h": 1}));
    let screen = render(&one, 160, 50);
    assert!(screen.contains("1 in flight"), "{screen}");
    assert!(
        screen.contains("gateway: 1 request in the last 10 min"),
        "{screen}"
    );
}

/// The rule also holds for an engine that does report: when its own chart is empty but the port
/// counted a request, the chart says so instead of "no requests".
#[test]
fn the_gateway_counts_beat_the_engines_idle_claim() {
    let busy = tweaked(RUNNING_READY, |value| {
        value["telemetry"]["recent_requests"] = json!([]);
        let gateway = &mut value["status"]["request_telemetry"]["gateway"];
        gateway["in_flight"] = json!(1);
        gateway["started_10m"] = json!(2);
    });
    let screen = render(&busy, 160, 50);
    assert!(!screen.contains("no requests"), "{screen}");
    assert!(!screen.contains("waiting for requests"), "{screen}");
    assert!(screen.contains("1 in flight"), "{screen}");

    let idle = tweaked(RUNNING_READY, |value| {
        value["telemetry"]["recent_requests"] = json!([]);
    });
    let screen = render(&idle, 160, 50);
    assert!(screen.contains("ready · waiting for requests"), "{screen}");
}

#[test]
fn an_engine_with_a_source_and_no_telemetry_yet_is_not_blamed_on_a_gap() {
    let unobserved = tweaked(RUNNING_READY, |value| {
        value["telemetry"]["available"] = json!(false);
        value["status"]["request_telemetry"]["gateway"]["in_flight"] = json!(1);
    });
    let screen = render(&unobserved, 160, 50);
    assert!(screen.contains("engine telemetry unavailable"), "{screen}");
    assert!(screen.contains("1 in flight"), "{screen}");
    assert!(!screen.contains("not read"), "{screen}");
}

#[test]
fn a_status_without_the_key_is_an_older_daemon_and_reads_as_it_always_did() {
    let old = tweaked(RUNNING_READY, |value| {
        value["telemetry"]["available"] = json!(false);
        value["status"]
            .as_object_mut()
            .unwrap()
            .remove("request_telemetry");
    });
    let screen = render(&old, 160, 50);
    assert!(screen.contains("telemetry unavailable"), "{screen}");
    assert!(!screen.contains("gateway"), "{screen}");
}

#[test]
fn an_idle_daemon_has_nothing_to_say_about_requests() {
    let screen = render(&cockpit(IDLE), 160, 50);
    assert!(!screen.contains("gateway"), "{screen}");
    assert!(!screen.contains("engine telemetry"), "{screen}");
}

// ---- the fix round's pins (U1, U2, U3) ---------------------------------------------------------

/// The sentence the declaration carries, and the clause a row of moderate width has room for.
const SENTENCE: &str = "Inference Brain does not read this engine's request figures yet; only the public port's own request counts exist.";
const CLAUSE: &str = "Inference Brain does not read this engine's request figures yet";

/// U1: the point of T-094 is to say *why* the engine shows nothing. At the width the owner's
/// cockpit runs at, the reason is in words on the screen; the humanized code is only what a row
/// too short for the words falls back to.
#[test]
fn the_declared_reason_is_in_words_at_105_columns() {
    let rows = render_rows(&cockpit(RUNNING_GATEWAY_ONLY), 105, 40);
    let screen = rows.join("\n");
    assert!(
        screen.contains(CLAUSE),
        "the sentence's words are on screen:\n{screen}"
    );
    let session = rows_with(&rows, "SESSION")[0].clone();
    assert!(
        session.contains(CLAUSE) && session.contains("2 in flight"),
        "the SESSION line says why and counts what the port saw: {session}"
    );
}

#[test]
fn a_wide_terminal_shows_the_whole_sentence() {
    for row in render_rows(&cockpit(RUNNING_GATEWAY_ONLY), 220, 60) {
        if row.contains("SESSION") {
            assert!(row.contains(SENTENCE), "the whole sentence at 220: {row}");
        }
    }
}

/// U2: the panel has no tok/s to scale when the engine reported no sample at all, so it draws no
/// axis and keeps the gateway's words centred in the panel's whole width.
#[test]
fn a_gateway_only_speed_panel_draws_no_tok_s_axis() {
    for (width, height) in [(105, 40), (160, 50), (220, 60)] {
        let cockpit = cockpit(RUNNING_GATEWAY_ONLY);
        let rows = render_rows(&cockpit, width, height);
        let speed =
            super::view::rects_for(&cockpit, ratatui::layout::Rect::new(0, 0, width, height)).speed;
        // Side by side the GPU history sits to the right of SPEED and has axes of its own: look
        // at the panel's own columns.
        let right = usize::from(speed.right());
        let panel: Vec<String> = rows[usize::from(speed.y)..usize::from(speed.bottom())]
            .iter()
            .map(|row| row.chars().take(right).collect())
            .collect();
        let context = format!("{width}x{height}\n{}", panel.join("\n"));
        for glyph in ['\u{2524}', '\u{251c}', '\u{253c}'] {
            assert!(
                !panel.iter().any(|row| row.contains(glyph)),
                "no axis ticks over an empty panel: {context}"
            );
        }
        assert!(
            !panel.iter().any(|row| row.contains("tok/s")),
            "no tok/s label over an empty panel: {context}"
        );
        assert!(
            panel.iter().any(|row| row.contains("gateway:")),
            "the panel keeps the port's counts: {context}"
        );
    }
}

/// N-4: only a panel that carries the port's words loses its axes. A model still loading, and an
/// older daemon's status, have no words from the port to put in the panel, so their empty chart
/// keeps the scale it always drew.
#[test]
fn a_speed_panel_with_no_gateway_words_keeps_its_axes() {
    for (name, body) in [
        ("loading", LOADING),
        ("loading-noprogress", LOADING_NOPROGRESS),
        ("loading-nopeak", LOADING_NOPEAK),
        ("old-daemon", OLD_DAEMON),
    ] {
        let panel = cockpit(body);
        let rows = render_rows(&panel, 105, 40);
        let speed = super::view::rects_for(&panel, Rect::new(0, 0, 105, 40)).speed;
        let right = usize::from(speed.right());
        let own: Vec<String> = rows[usize::from(speed.y)..usize::from(speed.bottom())]
            .iter()
            .map(|row| row.chars().take(right).collect())
            .collect();
        assert!(
            own.iter().any(|row| row.contains('\u{2524}')),
            "{name} keeps the decode axis of an empty chart:\n{}",
            own.join("\n")
        );
    }
}

/// U3, P1, P3: the rows NOW has empty while the engine reports no request of its own carry the
/// port's figures, and they are the same figures, in the same place, at every size: in flight
/// with the count of the chart's window, the totals since the model loaded, and the tokens the
/// port read. They are left-aligned with the section's heading (P1), and the narrowest section
/// that shows any of them (three rows under the heading) shows all of them (P3).
#[test]
fn the_now_section_fills_its_rows_with_the_ports_figures() {
    for (width, height) in SIZES {
        let panel = cockpit(RUNNING_GATEWAY_ONLY);
        let section = now_section(&panel, width, height);
        let lines: Vec<&str> = section.lines().collect();
        let context = format!("{width}x{height}\n{section}");
        let heading = lines[0].find("NOW").expect("the section's heading");
        for wanted in [
            "in flight 2",
            "7 requests in the last 10 min",
            "5 finished",
            "0 failed",
            "4.1k in, 640 out",
        ] {
            assert!(section.contains(wanted), "{wanted} in NOW at {context}");
        }
        for first in ["in flight 2", "since load 5 finished", "tokens 4.1k in"] {
            let row = lines
                .iter()
                .find(|row| row.contains(first))
                .unwrap_or_else(|| panic!("a row with {first:?} at {context}"));
            assert_eq!(
                row.find(first),
                Some(heading),
                "the figure row starts under the heading, not at a column of its own: {context}"
            );
        }
        let filled = lines.iter().filter(|row| !row.trim().is_empty()).count();
        assert!(
            filled >= 4,
            "the rows the engine leaves empty are used:\n{context}"
        );
    }
}

/// P2: with no engine series to draw, the SPEED heading carries no legend for one. An engine
/// that draws bars keeps its legend, and so does a chart that is only waiting for its first rate.
#[test]
fn the_speed_legend_is_for_a_panel_that_draws_a_series() {
    for (width, height) in [(105, 40), (80, 24), (160, 50)] {
        let gateway = cockpit(RUNNING_GATEWAY_ONLY);
        let heading = speed_heading(&gateway, width, height);
        assert!(heading.contains("SPEED"), "{heading}");
        assert!(
            !heading.contains("decode") && !heading.contains("prompt"),
            "a legend for a series nobody draws at {width}x{height}: {heading}"
        );
        let engine = speed_heading(&cockpit(RUNNING), width, height);
        assert!(
            engine.contains("decode") && engine.contains("prompt"),
            "the engine's own chart keeps its legend at {width}x{height}: {engine}"
        );
    }
    let loading = speed_heading(&cockpit(LOADING), 105, 40);
    assert!(loading.contains("decode"), "{loading}");
}

/// The heading row of the SPEED panel on a `width` by `height` screen.
fn speed_heading(cockpit: &Cockpit, width: u16, height: u16) -> String {
    let rows = render_rows(cockpit, width, height);
    let speed = super::view::rects_for(cockpit, Rect::new(0, 0, width, height)).speed;
    let right = usize::from(speed.right());
    rows[usize::from(speed.y)].chars().take(right).collect()
}

/// N-5: a ready model whose engine reported requests of its own, with the port counting too.
/// The rows NOW has are the engine's (the last request); the port's figures fill only rows the
/// engine leaves empty. Taking the guard away from `ready` makes this fail, at every size that
/// has a row to spare after the two the engine fills.
#[test]
fn the_gateway_figures_stay_out_of_now_when_the_engine_has_reported_a_request() {
    let ready = cockpit(RUNNING_READY);
    assert!(
        ready.vm.request_telemetry.gateway.is_active() && !ready.vm.recent.is_empty(),
        "the premise: the port counted requests and the engine reported its own"
    );
    for (width, height) in SIZES {
        let section = now_section(&ready, width, height);
        assert!(
            section.contains("prompt ") && section.contains("output "),
            "the engine's own rows are on show at {width}x{height}:\n{section}"
        );
        for figure in ["in flight", "since load", "finished", "requests in the"] {
            assert!(
                !section.contains(figure),
                "{figure:?} is the port's figure and the engine has rows of its own at {width}x{height}:\n{section}"
            );
        }
    }
}

/// N-3: the sentence is on the SESSION line once. The tail after its `;` is appended only when the
/// row has room for the clause alone, not when the line already carries the whole sentence, and
/// no stray space is left before it.
#[test]
fn the_session_line_never_says_the_sentence_twice() {
    let idle_port = gateway_only(&json!({
        "in_flight": 0, "usage_answers": 0, "prompt_tokens": 0, "completion_tokens": 0
    }));
    for (name, panel) in [
        ("the fixture", cockpit(RUNNING_GATEWAY_ONLY)),
        ("no in flight, no tokens", idle_port),
    ] {
        for width in [160, 200, 220, 240, 300, 400] {
            let rows = render_rows(&panel, width, 60);
            let line = rows_with(&rows, "SESSION")[0].clone();
            assert!(
                line.matches("only the public port").count() <= 1,
                "the tail of the sentence once at most ({name}, {width} cols): {line}"
            );
            assert!(
                !line.contains(" ;")
                    && !line.contains("yet; only the public port's own request counts exist.; "),
                "no stray space or repeat ({name}, {width} cols): {line}"
            );
        }
    }
}

/// The text of the NOW section of `cockpit` on a `width` by `height` screen.
fn now_section(cockpit: &Cockpit, width: u16, height: u16) -> String {
    let rows = render_rows(cockpit, width, height);
    let now = super::view::rects_for(cockpit, Rect::new(0, 0, width, height)).now;
    rows[usize::from(now.y)..usize::from(now.bottom())].join("\n")
}

/// The rows of the gateway-only fixture, printed for the orchestrator's eye at the two reviewed
/// sizes. Run with `-- --ignored --nocapture`.
#[test]
#[ignore = "prints the fixture's rows at 105x40 and 80x24 for a human to check by eye"]
fn print_the_gateway_only_fixture_at_the_reviewed_sizes() {
    for (width, height) in [(105, 40), (80, 24)] {
        println!("=== running-gateway-only at {width}x{height} ===");
        for (index, row) in render_rows(&cockpit(RUNNING_GATEWAY_ONLY), width, height)
            .iter()
            .enumerate()
        {
            println!("{index:>2} |{row}|");
        }
    }
}
