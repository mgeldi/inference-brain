//! EVENTS: the latest events of the daemon, newest first, one row each: the time of day, what
//! kind of event, and its message shortened to the room there is.

use super::{INDENT, fit_words, put_sides, right_edge, text, width_of};
use crate::telemetry::EventSeverity;
use crate::tui::cockpit::derive;
use crate::tui::cockpit::state::Cockpit;
use crate::units::saturating_u16_from_usize;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Modifier;

/// The time column: `HH:MM:SS`, or the word or date of an earlier day.
const TIME_WIDTH: usize = 10;
/// The longest kind column; a longer kind is not cut, it just pushes the message.
const KIND_MAX: usize = 30;

pub(super) fn render(buffer: &mut Buffer, area: Rect, cockpit: &Cockpit) {
    if area.is_empty() || area.width < 20 {
        return;
    }
    let (theme, vm) = (&cockpit.theme, &cockpit.vm);
    let bounds = (area.x + INDENT, right_edge(area));
    put_sides(
        buffer,
        area.y,
        bounds,
        (
            vec![text(
                100,
                "",
                "EVENTS",
                theme.accent.add_modifier(Modifier::BOLD),
            )],
            Vec::new(),
        ),
        theme.label,
    );
    let shown = vm.events.iter().take(usize::from(area.height - 1));
    let kind_width = shown
        .clone()
        .map(|event| width_of(&event.kind))
        .max()
        .unwrap_or(0)
        .min(KIND_MAX);
    for (index, event) in shown.enumerate() {
        let (glyph, style) = match event.severity {
            EventSeverity::Info => ("●", theme.label),
            EventSeverity::Warn => ("▲", theme.warn),
            EventSeverity::Error => ("✕", theme.danger),
        };
        let when = event
            .timestamp_ms
            .map_or_else(String::new, |at| derive::time_of_day(at, vm.now_ms));
        // What the message may take: the row less the columns before it: the time, the glyph
        // and its lead, the kind and its lead, and the message's own lead.
        let before = TIME_WIDTH + 2 + 1 + kind_width.max(width_of(&event.kind)) + 1;
        let room = usize::from(bounds.1.saturating_sub(bounds.0)).saturating_sub(before);
        let message = fit_words(&event.message, room);
        let mut row = vec![
            text(100, "", format!("{when:<TIME_WIDTH$}"), theme.label),
            text(95, " ", glyph, style),
            text(80, " ", format!("{:<kind_width$}", event.kind), theme.label),
        ];
        if !message.is_empty() {
            let message_style = match event.severity {
                EventSeverity::Info => theme.value,
                EventSeverity::Warn => theme.warn,
                EventSeverity::Error => theme.danger,
            };
            row.push(text(70, " ", message, message_style));
        }
        put_sides(
            buffer,
            area.y + 1 + saturating_u16_from_usize(index),
            bounds,
            (row, Vec::new()),
            theme.label,
        );
    }
}
