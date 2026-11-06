//! The help pop-up, generated from the key table so it can never disagree with it.
//!
//! Keys that mean the same in every pop-up (move, page, close) are listed once, under one
//! heading; each scope's own keys follow under its title.

use super::{At, popup_rect, put, width_of};
use crate::tui::cockpit::keys::{BINDINGS, Binding, Scope, key_label};
use crate::tui::cockpit::state::Cockpit;
use crate::units::saturating_u16_from_usize;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::Span;
use ratatui::widgets::{Block, BorderType, Clear, Widget};

/// The scopes that are pop-ups over the main screen.
const POPUPS: [Scope; 6] = [
    Scope::Picker,
    Scope::Tune,
    Scope::Settings,
    Scope::Energy,
    Scope::Debug,
    Scope::Help,
];
/// The widest a key column gets.
const KEY_COLUMN: usize = 12;

enum Line {
    Blank,
    Heading(&'static str),
    Row { keys: String, help: &'static str },
}

fn same_key(a: &Binding, b: &Binding) -> bool {
    a.keys == b.keys && a.help == b.help
}

/// A pop-up key that at least two other pop-ups bind identically: moving, paging, closing.
fn shared(binding: &Binding) -> bool {
    POPUPS.contains(&binding.scope)
        && BINDINGS
            .iter()
            .filter(|other| {
                other.scope != binding.scope
                    && POPUPS.contains(&other.scope)
                    && same_key(binding, other)
            })
            .count()
            >= 2
}

fn row(binding: &Binding) -> Line {
    let keys: Vec<&str> = binding.keys.iter().map(|key| key_label(key)).collect();
    Line::Row {
        keys: keys.join(" "),
        help: binding.help,
    }
}

fn lines() -> Vec<Line> {
    let mut lines = Vec::new();
    let mut section = |title: &'static str, rows: Vec<&Binding>| {
        if rows.is_empty() {
            return;
        }
        if !lines.is_empty() {
            lines.push(Line::Blank);
        }
        lines.push(Line::Heading(title));
        lines.extend(rows.into_iter().map(row));
    };
    let of_scope = |scope: Scope| -> Vec<&Binding> {
        BINDINGS
            .iter()
            .filter(|binding| binding.scope == scope && !shared(binding))
            .collect()
    };
    section(Scope::Main.title(), of_scope(Scope::Main));
    // The shared rows once each, in table order.
    let mut everywhere: Vec<&Binding> = Vec::new();
    for binding in BINDINGS.iter().filter(|binding| shared(binding)) {
        if !everywhere.iter().any(|seen| same_key(seen, binding)) {
            everywhere.push(binding);
        }
    }
    section("In every pop-up", everywhere);
    for scope in [
        Scope::Picker,
        Scope::Tune,
        Scope::Settings,
        Scope::Energy,
        Scope::Debug,
        Scope::Help,
        Scope::Confirm,
        Scope::ConfirmAnyway,
    ] {
        section(scope.title(), of_scope(scope));
    }
    lines
}

/// How many rows the help text has, for scrolling.
pub(in crate::tui::cockpit) fn line_count() -> usize {
    lines().len()
}

pub(in crate::tui::cockpit) fn render(buffer: &mut Buffer, area: Rect, cockpit: &Cockpit) {
    let theme = &cockpit.theme;
    let lines = lines();
    let wide = lines
        .iter()
        .map(|line| match line {
            Line::Row { help, .. } => KEY_COLUMN + width_of(help),
            Line::Heading(title) => width_of(title),
            Line::Blank => 0,
        })
        .max()
        .unwrap_or(0);
    // A row and a column to spare on every side: the header and the footer (with the hint that
    // closes the pop-up) stay in view, and what does not fit scrolls.
    let rect = popup_rect(area, wide + 6, lines.len() + 2);
    Clear.render(rect, buffer);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(theme.accent)
        .title(Span::styled(" Help ", theme.accent));
    let inner = block.inner(rect);
    block.render(rect, buffer);
    if inner.is_empty() {
        return;
    }

    // Scrolled so the last row can still reach the bottom.
    let visible = usize::from(inner.height);
    let first = cockpit.help_scroll.min(lines.len().saturating_sub(visible));
    for (offset, line) in lines.iter().skip(first).take(visible).enumerate() {
        let y = inner.y + saturating_u16_from_usize(offset);
        let x = inner.x + 1;
        let at = |x: u16| At {
            x,
            y,
            right: inner.right(),
        };
        match line {
            Line::Blank => {}
            Line::Heading(title) => {
                put(
                    buffer,
                    at(x),
                    title,
                    theme.accent.add_modifier(Modifier::BOLD),
                );
            }
            Line::Row { keys, help } => {
                let after = put(buffer, at(x), keys, theme.accent);
                let column = x + saturating_u16_from_usize(KEY_COLUMN);
                put(buffer, at((after + 2).max(column)), help, theme.value);
            }
        }
    }
}
