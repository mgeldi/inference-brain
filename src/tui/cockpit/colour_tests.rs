//! The colour of the numbers on screen: which family paints which reading, and what stays dim.

use super::app_tests::{RUNNING, cockpit};
use super::state::Cockpit;
use super::theme::{Family, Mode, PaletteReply, Theme, parse_replies};
use super::view;
use crate::units::saturating_u16_from_usize;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::{Buffer, Cell};
use ratatui::style::{Color, Modifier};

/// Breeze, as a terminal answers it: saturated, so Semantic mode.
fn breeze() -> PaletteReply {
    let spec = |hex: &str| {
        let byte = |at: usize| u8::from_str_radix(&hex[at..at + 2], 16).expect("hex");
        let (r, g, b) = (byte(0), byte(2), byte(4));
        format!("rgb:{r:02x}{r:02x}/{g:02x}{g:02x}/{b:02x}{b:02x}")
    };
    let mut wire = format!(
        "\x1b]10;{}\x1b\\\x1b]11;{}\x1b\\",
        spec("fcfcfc"),
        spec("232627")
    );
    let colors = [
        "232627", "ed1515", "11d116", "f67400", "1d99f3", "9b59b6", "1abc9c", "fcfcfc",
    ];
    for (index, hex) in colors.iter().enumerate() {
        wire += &format!("\x1b]4;{index};{}\x07", spec(hex));
    }
    parse_replies(wire.as_bytes())
}

fn semantic(body: &str) -> Cockpit {
    let mut cockpit = cockpit(body);
    cockpit.theme = Theme::with_palette(Mode::Semantic, &breeze());
    cockpit
}

fn painted(cockpit: &Cockpit, width: u16, height: u16) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("a test terminal");
    terminal
        .draw(|frame| view::draw(frame, cockpit))
        .expect("draws");
    terminal.backend().buffer().clone()
}

/// The text of every row.
fn rows_of(buffer: &Buffer) -> Vec<String> {
    (0..buffer.area.height)
        .map(|y| {
            (0..buffer.area.width)
                .map(|x| buffer[(x, y)].symbol())
                .collect()
        })
        .collect()
}

/// The cell holding the first character of `word` on row `y`.
fn cell_on(buffer: &Buffer, y: u16, word: &str) -> Cell {
    let text = rows_of(buffer)[usize::from(y)].clone();
    let at = text
        .find(word)
        .unwrap_or_else(|| panic!("no {word:?} in {text:?}"));
    buffer[(saturating_u16_from_usize(text[..at].chars().count()), y)].clone()
}

/// The first row with `marker` in it.
fn row_with(buffer: &Buffer, marker: &str) -> u16 {
    saturating_u16_from_usize(
        rows_of(buffer)
            .iter()
            .position(|row| row.contains(marker))
            .unwrap_or_else(|| panic!("no row with {marker:?}")),
    )
}

/// The cell holding `word`, looked for on the first row that has `marker`.
fn cell_of(buffer: &Buffer, marker: &str, word: &str) -> Cell {
    cell_on(buffer, row_with(buffer, marker), word)
}

#[test]
fn recent_columns_take_their_families_and_keep_the_units_dim() {
    let cockpit = semantic(RUNNING);
    let buffer = painted(&cockpit, 116, 60);
    let theme = &cockpit.theme;
    // Synthetic newest request: 2.0k prompt, 75 % cached, 64 out, 0.1 s first token, 128 t/s.
    let newest = row_with(&buffer, "RECENT") + 1;
    let number = |word: &str| cell_on(&buffer, newest, word);
    assert_eq!(number("2.0k").fg, theme.family(Family::Tokens).fg.unwrap());
    assert_eq!(number("75").fg, theme.family(Family::Cache).fg.unwrap());
    assert_eq!(number("64").fg, theme.family(Family::Tokens).fg.unwrap());
    assert_eq!(number("0.1").fg, theme.family(Family::Time).fg.unwrap());
    assert_eq!(number("128").fg, theme.family(Family::Speed).fg.unwrap());
    assert_eq!(number("~0.7").fg, theme.family(Family::Time).fg.unwrap());
    // The units, and the time of day, are not coloured as numbers.
    for unit in ["t/s", "%"] {
        assert_eq!(number(unit).fg, theme.label.fg.unwrap(), "{unit}");
    }
    assert_eq!(number(":").fg, theme.label.fg.unwrap(), "the time of day");
    assert!(number("128").modifier.contains(Modifier::BOLD));
    // A reading the request does not have is a dim dash.
    let missing = cockpit
        .vm
        .recent
        .iter()
        .find(|request| request.ttft_ms.is_none())
        .expect("synthetic request without first-token timing");
    let clock = super::derive::time_of_day(missing.ended_ms, cockpit.vm.now_ms);
    let dashed = row_with(&buffer, &clock);
    assert_eq!(cell_on(&buffer, dashed, "—").fg, theme.label.fg.unwrap());
}

#[test]
fn the_families_reach_the_session_line_and_the_gpu_readings() {
    let cockpit = semantic(RUNNING);
    for (width, height) in [(116, 60), (228, 62)] {
        let buffer = painted(&cockpit, width, height);
        let family = |family: Family| cockpit.theme.family(family).fg.unwrap();
        let session = |word: &str| cell_of(&buffer, "SESSION", word);
        assert_eq!(session("153.2k").fg, family(Family::Tokens), "tokens out");
        assert_eq!(session("94.8").fg, family(Family::Energy), "GPU energy");
        // The run's cost and its per-million average are the daemon's, coloured like energy.
        assert_eq!(session("€0.04").fg, family(Family::Energy), "run cost");
        assert_eq!(session("€0.19").fg, family(Family::Energy), "average cost");
        assert_eq!(session("tok out").fg, cockpit.theme.label.fg.unwrap());
        if width == 228 {
            // At 116 the average speed is what the line drops; at 228 it is back.
            assert_eq!(session("128").fg, family(Family::Speed), "average speed");
        }
        // The GPU section's rows: VRAM, then POWER and UTIL under it (the POWER and UTIL
        // charts have rows of their own, with the same headings, elsewhere on the screen).
        let vram = row_with(&buffer, "VRAM");
        let gpu = |row: u16, word: &str| cell_on(&buffer, row, word).fg;
        assert_eq!(gpu(vram, "17.0"), family(Family::Gpu));
        assert_eq!(gpu(vram + 1, "180"), family(Family::Gpu));
        assert_eq!(gpu(vram + 2, "80"), family(Family::Gpu));
    }
}

#[test]
fn headings_and_the_big_number_keep_the_accent() {
    let cockpit = semantic(RUNNING);
    let buffer = painted(&cockpit, 105, 40);
    assert_eq!(
        cell_of(&buffer, "SPEED", "SPEED").fg,
        cockpit.theme.accent.fg.unwrap()
    );
    assert_eq!(
        cell_of(&buffer, "NOW", "NOW").fg,
        cockpit.theme.accent.fg.unwrap()
    );
}

#[test]
fn mono_paints_no_family_colour_and_a_family_never_borrows_a_meaning_colour() {
    let mut mono = cockpit(RUNNING);
    mono.theme = Theme::with_palette(Mode::Mono, &breeze());
    let cell = cell_of(&painted(&mono, 105, 40), "SESSION", "153.2k");
    assert_eq!(cell.fg, Color::Reset, "Mono has no colour");
    assert!(cell.modifier.contains(Modifier::BOLD));

    let theme = Theme::with_palette(Mode::Semantic, &breeze());
    for family in Family::ALL {
        for meaning in [theme.danger, theme.ok, theme.warn] {
            assert_ne!(theme.family(family).fg, meaning.fg, "{family:?}");
        }
    }
}
