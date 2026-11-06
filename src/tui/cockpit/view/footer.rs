//! The footer line: the toast if there is one, else the latest event, and on the right the
//! key hints for what is on screen.

use super::{
    At, INDENT, Segment, fit_segments, fit_words, put, put_segments, right_edge, total_width,
    width_of,
};
use crate::telemetry::EventSeverity;
use crate::tui::PendingAction;
use crate::tui::cockpit::derive;
use crate::tui::cockpit::model::{EventRow, Phase};
use crate::tui::cockpit::state::{
    Cockpit, DebugTab, Overlay, SettingsRow, Toast, ToastKind, TuneTab,
};
use crate::units::saturating_u16_from_usize;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;

/// The message keeps at least this many columns before hints are dropped for it.
const MESSAGE_FLOOR: usize = 24;
/// ... and at least this many while a preflight warning is on the screen: the line with both
/// of its figures (`cockpit::preflight`) is about 70 columns, and it is what the owner must read.
/// On a terminal of 80 columns that leaves no room for a hint at all; `Esc` dismisses the
/// warning there as everywhere, and the help screen lists it.
const WARNING_FLOOR: usize = 76;

/// One key hint: the key, what it does, and how long it survives a narrow terminal.
struct Hint {
    priority: u8,
    key: &'static str,
    label: String,
}

fn hint(priority: u8, key: &'static str, label: impl Into<String>) -> Hint {
    Hint {
        priority,
        key,
        label: label.into(),
    }
}

/// The longest the loaded model's name gets in the Enter hint.
const SHORT_NAME: usize = 34;

fn hints(cockpit: &Cockpit) -> Vec<Hint> {
    match &cockpit.overlay {
        Overlay::None => main_hints(cockpit),
        Overlay::Models if cockpit.picker.filtering => {
            vec![hint(95, "⏎", "keep filter"), hint(90, "Esc", "clear it")]
        }
        Overlay::Models => vec![
            hint(90, "⏎", "load"),
            hint(75, "b", comparison_hint(cockpit)),
            hint(50, "/", "filter"),
            hint(40, "o", "sort"),
            hint(30, "a", "all"),
            hint(60, "↑↓", "move"),
            hint(95, "Esc", "close"),
        ],
        Overlay::Settings => settings_hints(cockpit),
        Overlay::Tune(TuneTab::Modes) => tune_modes_hints(cockpit),
        Overlay::Tune(TuneTab::Probe) => vec![
            hint(60, "e", "estimate"),
            hint(55, "Q", "quick"),
            hint(50, "D", "deep"),
            hint(40, "c", "cancel"),
            hint(45, "A", "apply"),
            hint(30, "Tab", "modes"),
            hint(95, "Esc", "close"),
        ],
        Overlay::Debug(DebugTab::Logs) => vec![
            hint(60, "s", "stream"),
            hint(50, "↑↓", "scroll"),
            hint(40, "Tab", "tab"),
            hint(95, "Esc", "close"),
        ],
        Overlay::Debug(_) => vec![
            hint(60, "Tab", "tab"),
            hint(50, "↑↓", "move"),
            hint(95, "Esc", "close"),
        ],
        Overlay::Energy(_) => {
            // Without a tariff the price key is a hint toward the settings, not a reading.
            let price = cockpit
                .vm
                .energy
                .as_ref()
                .is_some_and(|energy| energy.tariff.is_some());
            let price_label = if price { "price" } else { "→ price" };
            vec![
                hint(70, "Tab", "period"),
                hint(50, "↑↓", "scroll"),
                hint(40, "p", price_label),
                hint(95, "Esc", "close"),
            ]
        }
        Overlay::Help => vec![hint(50, "↑↓", "scroll"), hint(95, "Esc", "close")],
        Overlay::Confirm(PendingAction::SwitchAnyway { .. }) => {
            vec![hint(95, "y", "start anyway"), hint(95, "n ⏎ Esc", "no")]
        }
        Overlay::Confirm(_) => vec![hint(95, "y", "yes"), hint(95, "n", "no")],
    }
}

/// The main screen's hints: the one for what Enter or another key does in the phase, then the
/// pop-ups' keys.
fn main_hints(cockpit: &Cockpit) -> Vec<Hint> {
    let mut hints = match &cockpit.vm.phase {
        // With the model list in focus: the keys that move its ▸, and what Enter loads.
        Phase::Idle if cockpit.idle_list_focused() => {
            let name = cockpit
                .idle_pointer()
                .and_then(|key| cockpit.vm.models.iter().find(|row| row.key == key))
                .map(|row| derive::short_model_name(&row.name, SHORT_NAME));
            vec![
                hint(85, "↑↓", "select"),
                hint(
                    95,
                    "⏎",
                    name.map_or_else(|| "load".to_string(), |name| format!("load {name}")),
                ),
            ]
        }
        Phase::Idle => vec![hint(95, "⏎", "load last model")],
        // G only while a client holds the GPU; after the last lease the model is
        // already on its way back.
        Phase::Lent(lent) if !lent.holders.is_empty() => {
            vec![hint(95, "G", "take back")]
        }
        Phase::Crashed(_) => vec![hint(95, "R", "restart")],
        _ => Vec::new(),
    };
    hints.extend([
        hint(80, "m", "models"),
        hint(75, "b", comparison_hint(cockpit)),
        hint(70, "t", "tune"),
        hint(65, "s", "settings"),
        hint(60, "d", "debug"),
        hint(40, "w", "window"),
        hint(90, "?", "help"),
        hint(86, "q", "quit"),
    ]);
    if warns(cockpit) {
        hints.push(hint(99, "Esc", "dismiss"));
    }
    hints
}

fn settings_hints(cockpit: &Cockpit) -> Vec<Hint> {
    if cockpit.settings.price_edit.is_some() {
        return vec![
            hint(95, "⏎", "save price"),
            hint(90, "Esc", "keep the old one"),
        ];
    }
    if cockpit.settings.hex_edit.is_some() {
        return vec![hint(95, "⏎", "set colour"), hint(90, "Esc", "cancel")];
    }
    let mut hints = vec![hint(60, "↑↓", "move"), hint(95, "Esc", "save & close")];
    match cockpit.settings_row() {
        SettingsRow::Mode => hints.extend([hint(90, "←→", "mode"), hint(50, "x", "auto")]),
        SettingsRow::Colour(_) => hints.extend([
            hint(90, "←→", "preset"),
            hint(80, "⏎", "hex"),
            hint(50, "x", "auto"),
        ]),
        SettingsRow::Price => hints.push(hint(90, "⏎", "type price")),
    }
    hints
}

fn tune_modes_hints(cockpit: &Cockpit) -> Vec<Hint> {
    let mut hints = Vec::new();
    // The modes apply to a loaded model; with none there is nothing to press them for.
    if matches!(cockpit.vm.phase, Phase::Running(_) | Phase::Ready) {
        hints.extend([hint(60, "1-4", "mode"), hint(50, "v", "preserve")]);
    }
    hints.extend([
        hint(40, "p", "price"),
        hint(30, "Tab", "probe"),
        hint(95, "Esc", "close"),
    ]);
    hints
}

fn comparison_hint(cockpit: &Cockpit) -> &'static str {
    if cockpit.comparison_pinned {
        "unpin models"
    } else {
        "pin models"
    }
}

/// Whether the footer carries a memory preflight warning, which is read and not glanced at.
fn warns(cockpit: &Cockpit) -> bool {
    cockpit
        .toast
        .as_ref()
        .is_some_and(|toast| toast.kind == ToastKind::Warn)
}

/// The message as styled parts; the last part is the one that may be shortened.
fn message(cockpit: &Cockpit) -> Vec<(String, Style)> {
    let theme = &cockpit.theme;
    if let Some(Toast { text, kind, .. }) = &cockpit.toast {
        let style = match kind {
            ToastKind::Info => theme.value,
            ToastKind::Success => theme.ok,
            ToastKind::Warn => theme.warn,
            ToastKind::Error => theme.danger,
        };
        return vec![(text.clone(), style)];
    }
    let Some(EventRow {
        timestamp_ms,
        severity,
        message,
        ..
    }) = &cockpit.vm.last_event
    else {
        return Vec::new();
    };
    let (glyph, style) = match severity {
        EventSeverity::Info => ("●", theme.label),
        EventSeverity::Warn => ("▲", theme.warn),
        EventSeverity::Error => ("✕", theme.danger),
    };
    let mut parts = vec![(format!("{glyph} "), style)];
    if let Some(at) = timestamp_ms {
        let when = derive::relative_day(*at, cockpit.vm.now_ms);
        let when = when.strip_prefix("today ").unwrap_or(&when);
        parts.push((format!("{when} "), theme.label));
    }
    parts.push((message.clone(), theme.value));
    parts
}

/// The hints as segments: the key in the accent colour, then what it does.
fn hint_segments(cockpit: &Cockpit) -> Vec<Segment> {
    let theme = &cockpit.theme;
    hints(cockpit)
        .into_iter()
        .map(|hint| Segment {
            priority: hint.priority,
            lead: "  ",
            parts: vec![
                (hint.key.to_string(), theme.accent),
                (format!(" {}", hint.label), theme.label),
            ],
            chip: false,
            min_width: 0,
        })
        .collect()
}

pub(in crate::tui::cockpit) fn render(buffer: &mut Buffer, area: Rect, cockpit: &Cockpit) {
    if area.is_empty() {
        return;
    }
    let theme = &cockpit.theme;
    let parts = message(cockpit);

    let segments = hint_segments(cockpit);
    // The same gutter at both edges as the sections above. Hints give way to the message only
    // down to a floor, then the message is shortened.
    let (x0, edge) = (area.x + INDENT, right_edge(area));
    let inner = usize::from(edge.saturating_sub(x0));
    // A warning that stays until it is dismissed is the thing to read: the hints give way to it
    // down to its floor, and what room is left goes to the most important hints first.
    let floor = if warns(cockpit) {
        WARNING_FLOOR
    } else {
        MESSAGE_FLOOR
    };
    let room = if parts.is_empty() {
        inner
    } else {
        inner.saturating_sub(floor + 1)
    };
    let keep = fit_segments(&segments, room);
    let hint_width = total_width(&segments, &keep);
    let hint_x = edge.saturating_sub(saturating_u16_from_usize(hint_width));
    let at = |x: u16, right: u16| At {
        x,
        y: area.y,
        right,
    };
    put_segments(buffer, at(hint_x, edge), &segments, &keep, theme.label);

    // The message runs up to the hints, with two columns between.
    let right = if hint_width > 0 {
        hint_x.saturating_sub(2)
    } else {
        edge
    };
    let Some(((last, last_style), lead)) = parts.split_last() else {
        return;
    };
    let lead_width: usize = lead.iter().map(|(text, _)| width_of(text)).sum();
    let room = usize::from(right.saturating_sub(x0)).saturating_sub(lead_width);
    let shown = fit_words(last, room);
    if shown.is_empty() {
        return;
    }
    let mut x = x0;
    for (text, style) in lead {
        x = put(buffer, at(x, right), text, *style);
    }
    put(buffer, at(x, right), &shown, *last_style);
}
