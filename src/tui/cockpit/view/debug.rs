//! The debug pop-up: the daemon's events with the selected one in full, its raw logs one
//! stream at a time, and the control calls it has served.

use super::{
    At, Segment, first_visible, fit_words, frame, popup_rect, priority_below, put, put_sides,
    tab_row, text, width_of, wrap_words,
};
use crate::telemetry::EventSeverity;
use crate::tui::cockpit::derive;
use crate::tui::cockpit::model::{CallRow, EventRow, LOG_STREAMS, LogLine, Logs, LogsView};
use crate::tui::cockpit::state::{Cockpit, DebugTab};
use crate::units::saturating_u16_from_usize;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Modifier;

/// What the pop-up would like: the same width on every tab; the height follows what the tab
/// has to show, between a floor (so a nearly empty tab is not a sliver) and the most it takes.
const WIDTH: usize = 110;
const CONTENT_ROWS: (usize, usize) = (8, 24);
/// Rows the pop-up spends on the tabs and the row under them.
const CHROME_ROWS: usize = 2;
/// The rows kept for a rule and the selected event's full text under a list that fills the
/// pop-up (a shorter list leaves it more), when the pop-up is tall enough for at least
/// [`MIN_LIST_ROWS`] of the list as well.
const DETAIL_ROWS: usize = 8;
const MIN_LIST_ROWS: usize = 3;
/// The time column of an event row: `HH:MM:SS`, or the word or date of an earlier day.
const TIME_WIDTH: usize = 10;
/// The longest kind column; a longer kind pushes the message instead of being cut.
const KIND_MAX: usize = 30;
/// The columns of a log line's time, and its gap to the text.
const LOG_TIME: usize = 9;

/// The rows the tab's content would like in a pop-up `width` columns wide, before the floor and
/// the most: a list takes a row per item (the events leave the rows the selected one's whole
/// longest message needs under them, at least [`DETAIL_ROWS`]), a log the rows its newest lines wrap
/// to, and a tab with nothing to list one row.
fn wanted_rows(cockpit: &Cockpit, tab: DebugTab, width: usize) -> usize {
    let vm = &cockpit.vm;
    let most = CONTENT_ROWS.1;
    match tab {
        DebugTab::Events if vm.events.is_empty() => 1,
        DebugTab::Events => {
            // The rule, the row of facts and the message as `event_detail` wraps it. Sized for
            // the longest message, not the selected one's: the frame must not resize and
            // re-centre with every arrow (the longest by length wraps to the most rows, give
            // or take a word).
            let longest = vm
                .events
                .iter()
                .max_by_key(|event| event.message.chars().count());
            let detail = longest.map_or(0, |event| {
                2 + wrap_words(&event.message, width.saturating_sub(4)).len()
            });
            vm.events.len().min(most - DETAIL_ROWS)
                + detail.clamp(DETAIL_ROWS, most - MIN_LIST_ROWS)
        }
        // The stream names, then the lines as `logs` wraps them.
        DebugTab::Logs => match &vm.logs {
            Logs::Loaded(view) => {
                let stream = cockpit.debug.stream.min(LOG_STREAMS.len() - 1);
                let room = width.saturating_sub(4 + LOG_TIME).max(1);
                let mut rows = 1;
                for line in view.streams[stream].iter().rev() {
                    rows += wrap_words(&line.text, room).len().max(1);
                    if rows >= most {
                        break;
                    }
                }
                rows
            }
            _ => 2,
        },
        // The column heads, then a row a call.
        DebugTab::Calls => 1 + vm.calls.len().max(1),
    }
}

pub(super) fn render(buffer: &mut Buffer, area: Rect, cockpit: &Cockpit, tab: DebugTab) {
    let theme = &cockpit.theme;
    // Borders, the tabs and the row under them, and the content.
    let width = WIDTH.min(usize::from(area.width).saturating_sub(2));
    let content =
        wanted_rows(cockpit, tab, width.saturating_sub(2)).clamp(CONTENT_ROWS.0, CONTENT_ROWS.1);
    let rect = popup_rect(area, WIDTH, content + CHROME_ROWS + 2);
    let inner = frame(buffer, rect, theme, "Debug");
    if inner.height < 3 || inner.width < 20 {
        return;
    }
    let bounds = (inner.x + 2, inner.right() - 2);
    tab_row(
        buffer,
        At {
            x: bounds.0,
            y: inner.y,
            right: inner.right(),
        },
        &[
            ("Events", tab == DebugTab::Events),
            ("Logs", tab == DebugTab::Logs),
            ("Calls", tab == DebugTab::Calls),
        ],
        theme,
    );
    let body = Rect::new(
        inner.x,
        inner.y + saturating_u16_from_usize(CHROME_ROWS),
        inner.width,
        inner.height - saturating_u16_from_usize(CHROME_ROWS),
    );
    match tab {
        DebugTab::Events => events(buffer, body, bounds, cockpit),
        DebugTab::Logs => logs(buffer, body, bounds, cockpit),
        DebugTab::Calls => calls(buffer, body, bounds, cockpit),
    }
}

/// The glyph and the style an event's severity has.
fn severity(cockpit: &Cockpit, severity: EventSeverity) -> (&'static str, ratatui::style::Style) {
    let theme = &cockpit.theme;
    match severity {
        EventSeverity::Info => ("●", theme.label),
        EventSeverity::Warn => ("▲", theme.warn),
        EventSeverity::Error => ("✕", theme.danger),
    }
}

/// A rule the width of the text.
fn rule(buffer: &mut Buffer, bounds: (u16, u16), y: u16, cockpit: &Cockpit) {
    for x in bounds.0..bounds.1 {
        put(
            buffer,
            At {
                x,
                y,
                right: bounds.1,
            },
            "─",
            cockpit.theme.rule,
        );
    }
}

// ---- events -----------------------------------------------------------------------------------

fn events(buffer: &mut Buffer, body: Rect, bounds: (u16, u16), cockpit: &Cockpit) {
    let (theme, vm) = (&cockpit.theme, &cockpit.vm);
    if vm.events.is_empty() {
        put(
            buffer,
            At::row(bounds, body.y),
            "no events yet",
            theme.label,
        );
        return;
    }
    // The list, then a rule and the selected event in full when there is room for both.
    let height = usize::from(body.height);
    let with_detail = height >= DETAIL_ROWS + MIN_LIST_ROWS;
    let reserved = if with_detail { DETAIL_ROWS } else { 0 };
    // The list takes the rows it needs, and the selected event follows it, with every row
    // that is left.
    let visible = vm.events.len().min(height - reserved).max(1);
    let selected = cockpit.debug.event.min(vm.events.len() - 1);
    let first = first_visible(selected, vm.events.len(), visible);
    // The kind column is at most this wide; a longer kind is not cut, it takes the room of
    // the message, which is then shortened to what is left.
    let kind_width = vm
        .events
        .iter()
        .map(|event| width_of(&event.kind))
        .max()
        .unwrap_or(0)
        .min(KIND_MAX);
    for (offset, event) in vm.events.iter().skip(first).take(visible).enumerate() {
        let y = body.y + saturating_u16_from_usize(offset);
        let segments = event_segments(cockpit, event, kind_width, bounds);
        put_sides(buffer, y, bounds, (segments, Vec::new()), theme.label);
        if first + offset == selected {
            buffer.set_style(Rect::new(body.x, y, body.width, 1), theme.selection);
        }
    }
    if with_detail {
        let y = body.y + saturating_u16_from_usize(visible);
        rule(buffer, bounds, y, cockpit);
        event_detail(
            buffer,
            &vm.events[selected],
            (bounds, y + 1, height - visible - 1),
            cockpit,
        );
    }
}

/// The row of one event in the list: its time, glyph, kind and as much of its message as fits.
fn event_segments(
    cockpit: &Cockpit,
    event: &EventRow,
    kind_width: usize,
    bounds: (u16, u16),
) -> Vec<Segment> {
    let (theme, vm) = (&cockpit.theme, &cockpit.vm);
    let (glyph, style) = severity(cockpit, event.severity);
    let when = event
        .timestamp_ms
        .map_or_else(String::new, |at| derive::time_of_day(at, vm.now_ms));
    let message_style = match event.severity {
        EventSeverity::Info => theme.value,
        EventSeverity::Warn => theme.warn,
        EventSeverity::Error => theme.danger,
    };
    // The columns before the message: the time, the glyph, the kind, and their leads.
    let before = TIME_WIDTH + 2 + 1 + kind_width.max(width_of(&event.kind)) + 1;
    vec![
        text(100, "", format!("{when:<TIME_WIDTH$}"), theme.label).at_least(TIME_WIDTH),
        text(95, " ", glyph, style),
        text(90, " ", format!("{:<kind_width$}", event.kind), theme.label),
        text(
            70,
            " ",
            fit_words(
                &event.message,
                usize::from(bounds.1 - bounds.0).saturating_sub(before),
            ),
            message_style,
        ),
    ]
}

/// The selected event: what and when on the first row, its whole message under it.
fn event_detail(
    buffer: &mut Buffer,
    event: &EventRow,
    (bounds, y, rows): ((u16, u16), u16, usize),
    cockpit: &Cockpit,
) {
    let (theme, vm) = (&cockpit.theme, &cockpit.vm);
    let (glyph, style) = severity(cockpit, event.severity);
    let mut facts = vec![text(100, "", glyph, style)];
    if let Some(at) = event.timestamp_ms {
        facts.push(text(
            100,
            " ",
            derive::time_of_day(at, vm.now_ms),
            theme.value,
        ));
    }
    facts.push(text(95, "  ", event.kind.clone(), theme.value));
    if let Some(model) = &event.model {
        facts.push(text(80, "  ", format!("model {model}"), theme.label));
    }
    if let Some(pid) = event.pid {
        facts.push(text(70, "  ", format!("pid {pid}"), theme.label));
    }
    if let Some(ms) = event.duration_ms {
        facts.push(text(
            60,
            "  ",
            format!("took {}", derive::secs(ms as f64 / 1_000.0)),
            theme.label,
        ));
    }
    put_sides(buffer, y, bounds, (facts, Vec::new()), theme.label);
    let width = usize::from(bounds.1 - bounds.0);
    let room = rows.saturating_sub(1);
    let wrapped = wrap_words(&event.message, width);
    let cut = wrapped.len() > room;
    for (offset, row) in wrapped.iter().take(room).enumerate() {
        // A message longer than the rows there are says so on its last row.
        let shown = if cut && offset + 1 == room {
            let marked = fit_words(&format!("{row} …"), width);
            if marked.is_empty() {
                "…".to_string()
            } else {
                marked
            }
        } else {
            row.clone()
        };
        put(
            buffer,
            At::row(bounds, y + 1 + saturating_u16_from_usize(offset)),
            &shown,
            theme.value,
        );
    }
}

// ---- logs -------------------------------------------------------------------------------------

fn logs(buffer: &mut Buffer, body: Rect, bounds: (u16, u16), cockpit: &Cockpit) {
    let (theme, vm) = (&cockpit.theme, &cockpit.vm);
    let stream = cockpit.debug.stream.min(LOG_STREAMS.len() - 1);
    let names = log_stream_names(cockpit, stream);
    let right = match &vm.logs {
        Logs::Loaded(view) => log_position(cockpit, view),
        _ => Vec::new(),
    };
    put_sides(buffer, body.y, bounds, (names, right), theme.label);

    let rows = usize::from(body.height).saturating_sub(1);
    let first_y = body.y + 1;
    let mut message = |text: &str, style| {
        put(buffer, At::row(bounds, first_y), text, style);
    };
    let lines = match &vm.logs {
        Logs::NotLoaded => {
            message("loading the logs…", theme.label);
            return;
        }
        Logs::Failed(error) => {
            let text = format!("cannot read the logs: {error}");
            message(
                &fit_words(&text, usize::from(bounds.1 - bounds.0)),
                theme.danger,
            );
            return;
        }
        Logs::Loaded(view) => &view.streams[stream],
    };
    if lines.is_empty() {
        message("no lines in this stream", theme.label);
        return;
    }
    // The newest line at the bottom; older ones above it as far as the rows go.
    let end = lines.len() - cockpit.debug.log_back.min(lines.len() - 1);
    let width = usize::from(bounds.1 - bounds.0)
        .saturating_sub(LOG_TIME)
        .max(1);
    let shown = newest_rows(&lines[..end], (width, rows), vm.now_ms);
    for (offset, (when, row)) in shown.iter().rev().enumerate() {
        let y = first_y + saturating_u16_from_usize(offset);
        if let Some(when) = when {
            put(buffer, At::row(bounds, y), when, theme.label);
        }
        put(
            buffer,
            At {
                x: bounds.0 + saturating_u16_from_usize(LOG_TIME),
                y,
                right: bounds.1,
            },
            row,
            theme.value,
        );
    }
}

/// The names of the log streams, the open one in bold accent.
fn log_stream_names(cockpit: &Cockpit, open: usize) -> Vec<Segment> {
    let theme = &cockpit.theme;
    LOG_STREAMS
        .iter()
        .enumerate()
        .map(|(index, (role, name))| {
            let style = if index == open {
                theme.accent.add_modifier(Modifier::BOLD)
            } else {
                theme.label
            };
            text(
                priority_below(90, index),
                if index == 0 { "" } else { "   " },
                format!("{role} {name}"),
                style,
            )
        })
        .collect()
}

/// How the open stream is positioned: lines the daemon dropped, and how far back it is read.
fn log_position(cockpit: &Cockpit, view: &LogsView) -> Vec<Segment> {
    let theme = &cockpit.theme;
    let mut right = Vec::new();
    if view.dropped_lines > 0 {
        right.push(text(
            50,
            "   ",
            format!("{} older omitted", derive::grouped(view.dropped_lines)),
            theme.warn,
        ));
    }
    right.push(text(
        95,
        "   ",
        if cockpit.debug.log_back == 0 {
            "live".to_string()
        } else {
            format!("{} lines back", cockpit.debug.log_back)
        },
        theme.label,
    ));
    right
}

/// The newest rows of `lines` (oldest first), `rows` of them at most, each line wrapped to
/// `width` columns: every row with the time of its line on the line's first row, oldest row
/// last (callers reverse it). `size` is `(width, rows)`.
fn newest_rows(
    lines: &[LogLine],
    (width, rows): (usize, usize),
    now_ms: u64,
) -> Vec<(Option<String>, String)> {
    let mut shown: Vec<(Option<String>, String)> = Vec::new();
    'lines: for line in lines.iter().rev() {
        let when = line
            .timestamp_ms
            .map_or_else(String::new, |at| derive::time_of_day(at, now_ms));
        let wrapped = wrap_words(&line.text, width);
        for (index, row) in wrapped.into_iter().enumerate().rev() {
            shown.push(((index == 0).then(|| when.clone()), row));
            if shown.len() == rows {
                break 'lines;
            }
        }
    }
    shown
}

// ---- calls ------------------------------------------------------------------------------------

/// A duration in milliseconds, as a control call took it.
fn took(ms: u64) -> String {
    if ms < 1_000 {
        format!("{ms} ms")
    } else {
        derive::secs(ms as f64 / 1_000.0)
    }
}

fn calls(buffer: &mut Buffer, body: Rect, bounds: (u16, u16), cockpit: &Cockpit) {
    let (theme, vm) = (&cockpit.theme, &cockpit.vm);
    if vm.calls.is_empty() {
        put(
            buffer,
            At::row(bounds, body.y),
            "no control calls yet",
            theme.label,
        );
        return;
    }
    let cell = |priority: u8, width: usize, value: String, style, left: bool| {
        let value = if left {
            format!("{value:<width$}")
        } else {
            format!("{value:>width$}")
        };
        text(priority, " ", value, style).at_least(width)
    };
    put_sides(
        buffer,
        body.y,
        bounds,
        (
            vec![
                cell(100, 10, "time".to_string(), theme.label, true),
                cell(95, 6, "method".to_string(), theme.label, true),
                cell(100, 30, "path".to_string(), theme.label, true),
                cell(90, 6, "status".to_string(), theme.label, false),
                cell(80, 8, "took".to_string(), theme.label, false),
            ],
            Vec::new(),
        ),
        theme.label,
    );
    let visible = usize::from(body.height).saturating_sub(1);
    let selected = cockpit.debug.call.min(vm.calls.len() - 1);
    let first = first_visible(selected, vm.calls.len(), visible);
    for (offset, call) in vm.calls.iter().skip(first).take(visible).enumerate() {
        let y = body.y + 1 + saturating_u16_from_usize(offset);
        put_sides(
            buffer,
            y,
            bounds,
            (call_cells(cockpit, call, &cell), Vec::new()),
            theme.label,
        );
        if first + offset == selected {
            buffer.set_style(Rect::new(body.x, y, body.width, 1), theme.selection);
        }
    }
}

fn call_cells(
    cockpit: &Cockpit,
    call: &CallRow,
    cell: &dyn Fn(u8, usize, String, ratatui::style::Style, bool) -> Segment,
) -> Vec<Segment> {
    let (theme, vm) = (&cockpit.theme, &cockpit.vm);
    let dash = || "—".to_string();
    let status_style = match call.status {
        Some(status) if status >= 400 => theme.danger,
        _ => theme.value,
    };
    vec![
        cell(
            100,
            10,
            call.timestamp_ms
                .map_or_else(dash, |at| derive::time_of_day(at, vm.now_ms)),
            theme.label,
            true,
        ),
        cell(
            95,
            6,
            call.method.clone().unwrap_or_else(dash),
            theme.value,
            true,
        ),
        cell(
            100,
            30,
            call.path.clone().unwrap_or_else(dash),
            theme.value,
            true,
        ),
        cell(
            90,
            6,
            call.status.map_or_else(dash, |s| s.to_string()),
            status_style,
            false,
        ),
        cell(
            80,
            8,
            call.duration_ms.map_or_else(dash, took),
            theme.label,
            false,
        ),
    ]
}

#[cfg(test)]
mod limits_tests;
