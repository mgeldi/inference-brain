//! The Settings pop-up: the colour mode, the accent and one colour per family of numbers, and
//! the electricity price. Every colour row shows a swatch and a sample number in the colour
//! now in force, so the preset under the cursor can be judged on the spot; the cockpit behind
//! the pop-up changes with it.

use super::{
    At, Segment, frame, natural_width, popup_rect, price_readout, put, put_sides, reading, text,
};
use crate::tui::cockpit::colors::{ColorChoice, ModeChoice, Slot};
use crate::tui::cockpit::state::{Cockpit, SettingsRow};
use crate::tui::cockpit::theme::Family;
use crate::units::saturating_u16_from_usize;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};

/// The columns of a row's label, of its value and of the sample after the swatch.
const LABEL_WIDTH: usize = 20;
const VALUE_WIDTH: usize = 26;
const SAMPLE_WIDTH: usize = 14;
/// The pop-up is at least this wide.
const MIN_WIDTH: usize = 72;
/// Rows the pop-up spends besides the settings: a blank row and the note.
const CHROME_ROWS: usize = 2;

struct Row {
    left: Vec<Segment>,
}

/// A sample number for a slot: what that colour paints on the main screen.
fn sample(cockpit: &Cockpit, slot: Slot) -> Vec<(String, Style)> {
    let theme = &cockpit.theme;
    match slot {
        Slot::Accent => vec![
            ("246".to_string(), theme.accent.add_modifier(Modifier::BOLD)),
            (" tok/s".to_string(), theme.label),
        ],
        Slot::Prompt => vec![
            (
                "─▔─".to_string(),
                theme.prompt_line.add_modifier(Modifier::BOLD),
            ),
            (" 7.3k tok/s".to_string(), theme.label),
        ],
        Slot::Family(family) => reading(
            theme,
            family,
            match family {
                Family::Speed => "295 t/s",
                Family::Time => "1.1 s",
                Family::Cache => "97 %",
                Family::Tokens => "79.4k tok",
                Family::Energy => "560 Wh",
                Family::Gpu => "29.7 GiB",
            },
        ),
    }
}

/// The colour a slot is painted in now, as a swatch of blocks; the default foreground when the
/// slot has no colour of its own (Mono, or a palette with nothing to give).
fn swatch(cockpit: &Cockpit, slot: Slot) -> Style {
    let style = match slot {
        Slot::Accent => cockpit.theme.accent,
        Slot::Prompt => cockpit.theme.prompt_line,
        Slot::Family(family) => cockpit.theme.family(family),
    };
    Style::new().fg(style.fg.unwrap_or(Color::Reset))
}

fn cell(priority: u8, width: usize, words: impl Into<String>, style: Style) -> Segment {
    let words = words.into();
    text(priority, "", format!("{words:<width$}"), style).at_least(width)
}

fn mode_row(cockpit: &Cockpit, selected: bool) -> Row {
    let (theme, inputs) = (&cockpit.theme, &cockpit.theme_inputs);
    let chosen = cockpit.settings.colors.mode;
    let value = match (chosen, inputs.locked_by()) {
        (ModeChoice::Auto, _) | (_, Some(_)) => {
            let in_force = match inputs.mode(chosen) {
                crate::tui::cockpit::theme::Mode::Semantic => "semantic",
                crate::tui::cockpit::theme::Mode::Accent => "accent",
                crate::tui::cockpit::theme::Mode::Mono => "mono",
            };
            if chosen == ModeChoice::Auto {
                format!("auto: {in_force}")
            } else {
                format!("{}: {in_force} in force", chosen.name())
            }
        }
        (chosen, None) => chosen.name().to_string(),
    };
    let mut left = vec![
        text(100, "", if selected { "▸ " } else { "  " }, theme.accent).at_least(2),
        cell(100, LABEL_WIDTH, "Colour mode", theme.label),
        cell(100, VALUE_WIDTH, value, theme.value),
    ];
    let note = match (inputs.locked_by(), inputs.no_color, chosen) {
        (Some(reason), _, _) => (90, format!("{reason} wins over this")),
        (None, true, ModeChoice::Auto) => {
            (90, "NO_COLOR is set: pick a mode to override it".into())
        }
        (None, true, _) => (90, "overrides NO_COLOR".into()),
        (None, false, _) => (60, "auto, semantic, accent or mono".into()),
    };
    left.push(text(note.0, "  ", note.1, theme.label));
    Row { left }
}

fn colour_row(cockpit: &Cockpit, slot: Slot, selected: bool) -> Row {
    let theme = &cockpit.theme;
    let settings = &cockpit.settings;
    let label = match slot {
        Slot::Accent => "Accent",
        Slot::Prompt => "Prompt line",
        Slot::Family(Family::Speed) => "Speed",
        Slot::Family(Family::Time) => "Time",
        Slot::Family(Family::Cache) => "Cache",
        Slot::Family(Family::Tokens) => "Tokens",
        Slot::Family(Family::Energy) => "Energy",
        Slot::Family(Family::Gpu) => "GPU",
    };
    let mut left = vec![
        text(100, "", if selected { "▸ " } else { "  " }, theme.accent).at_least(2),
        cell(100, LABEL_WIDTH, label, theme.label),
    ];
    let editing = selected.then_some(settings.hex_edit.as_ref()).flatten();
    match editing {
        Some(edit) => {
            let mut field = vec![
                (edit.text.clone(), theme.value),
                ("▏".to_string(), theme.accent),
            ];
            let used: usize = edit.text.chars().count() + 1;
            field.push((" ".repeat(VALUE_WIDTH.saturating_sub(used)), theme.label));
            left.push(Segment::parts(100, "", field).at_least(VALUE_WIDTH));
        }
        None => {
            let choice = settings.colors.choice(slot);
            let name = if choice == ColorChoice::Auto {
                "auto".to_string()
            } else {
                choice.name()
            };
            left.push(cell(100, VALUE_WIDTH, name, theme.value));
        }
    }
    left.push(
        Segment::parts(100, "", vec![("███".to_string(), swatch(cockpit, slot))]).at_least(3),
    );
    let mut sample = sample(cockpit, slot);
    let used: usize = sample.iter().map(|(words, _)| words.chars().count()).sum();
    sample.insert(0, ("  ".to_string(), theme.label));
    sample.push((" ".repeat(SAMPLE_WIDTH.saturating_sub(used)), theme.label));
    left.push(Segment::parts(100, "", sample).at_least(SAMPLE_WIDTH + 2));
    match editing {
        Some(edit) if edit.invalid => left.push(Segment::chip(
            95,
            "  ",
            "not a colour".to_string(),
            theme.danger_chip,
        )),
        Some(_) => left.push(text(60, "  ", "⏎ sets · Esc cancels", theme.label)),
        None => left.push(text(40, "  ", slot.about(), theme.label)),
    }
    Row { left }
}

/// The unit of the price field: the tariff's currency, or the euro for a price that would be
/// set for the first time.
fn price_unit(cockpit: &Cockpit) -> String {
    let currency = cockpit
        .vm
        .energy
        .as_ref()
        .and_then(|energy| energy.tariff.as_ref())
        .map_or_else(|| "EUR".to_string(), |tariff| tariff.currency.clone());
    if currency == "EUR" {
        "€/kWh".to_string()
    } else {
        format!("{currency}/kWh")
    }
}

fn price_row(cockpit: &Cockpit, selected: bool) -> Row {
    let theme = &cockpit.theme;
    let mut left = vec![
        text(100, "", if selected { "▸ " } else { "  " }, theme.accent).at_least(2),
        cell(100, LABEL_WIDTH, "Electricity price", theme.label),
    ];
    match &cockpit.settings.price_edit {
        Some(edit) => {
            left.push(text(100, "", edit.text.clone(), theme.value));
            left.push(text(100, "", "▏", theme.accent));
            left.push(text(100, " ", price_unit(cockpit), theme.label));
            if edit.invalid {
                left.push(Segment::chip(
                    95,
                    "  ",
                    "not a price".to_string(),
                    theme.danger_chip,
                ));
            }
            left.push(text(
                40,
                "   ",
                "⏎ saves · Esc keeps the old one",
                theme.label,
            ));
        }
        None => left.extend(price_readout(
            cockpit,
            ("⏎ edits it", "⏎ sets it: cost then shows in SESSION"),
        )),
    }
    Row { left }
}

pub(super) fn render(buffer: &mut Buffer, area: Rect, cockpit: &Cockpit) {
    let theme = &cockpit.theme;
    let selected = cockpit.settings_row();
    // The colours, then the price after a gap, so the two kinds read apart.
    let mut rows: Vec<(Option<SettingsRow>, Row)> = Vec::new();
    for row in SettingsRow::ALL {
        let is_selected = row == selected;
        if row == SettingsRow::Price {
            rows.push((None, Row { left: Vec::new() }));
        }
        rows.push((
            Some(row),
            match row {
                SettingsRow::Mode => mode_row(cockpit, is_selected),
                SettingsRow::Colour(slot) => colour_row(cockpit, slot, is_selected),
                SettingsRow::Price => price_row(cockpit, is_selected),
            },
        ));
    }
    let wide = rows
        .iter()
        .map(|(_, row)| natural_width(&row.left))
        .max()
        .unwrap_or(0)
        .max(MIN_WIDTH);
    let rect = popup_rect(area, wide + 4, rows.len() + CHROME_ROWS + 2);
    let inner = frame(buffer, rect, theme, "Settings");
    if inner.height < 2 || inner.width < 12 {
        return;
    }
    let bounds = (inner.x + 1, inner.right() - 1);
    let visible = usize::from(inner.height).saturating_sub(CHROME_ROWS);
    for (offset, (which, row)) in rows.into_iter().take(visible).enumerate() {
        let y = inner.y + saturating_u16_from_usize(offset);
        put_sides(buffer, y, bounds, (row.left, Vec::new()), theme.label);
        if which == Some(selected) {
            buffer.set_style(Rect::new(inner.x, y, inner.width, 1), theme.selection);
        }
    }
    let note = "Changes show at once; Esc closes and saves the colours to tui.toml.";
    put(
        buffer,
        At::row(bounds, inner.bottom() - 1),
        note,
        theme.label.add_modifier(Modifier::ITALIC),
    );
}
