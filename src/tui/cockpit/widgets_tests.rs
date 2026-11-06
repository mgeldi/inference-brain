//! The five small widgets, rendered into buffers and compared cell by cell.

use super::widgets::{BigDigits, Chip, Gauge8, Rule, StackedBar};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::Widget;

const FILL: Style = Style::new().fg(Color::Indexed(4));
const TRACK: Style = Style::new().fg(Color::Indexed(0));

fn render(widget: impl Widget, width: u16, height: u16) -> Buffer {
    let area = Rect::new(0, 0, width, height);
    let mut buffer = Buffer::empty(area);
    widget.render(area, &mut buffer);
    buffer
}

fn row(buffer: &Buffer, y: u16) -> String {
    (buffer.area.left()..buffer.area.right())
        .map(|x| buffer[(x, y)].symbol())
        .collect()
}

/// One letter per cell for the foreground colour it carries: `F` fill, `T` track, `.` an
/// untouched cell (the terminal's default colour).
fn fills(buffer: &Buffer, y: u16) -> String {
    (buffer.area.left()..buffer.area.right())
        .map(|x| match buffer[(x, y)].style().fg {
            Some(Color::Indexed(4)) => 'F',
            Some(Color::Indexed(0)) => 'T',
            None | Some(Color::Reset) => '.',
            Some(_) => '?',
        })
        .collect()
}

// ---- BigDigits --------------------------------------------------------------------------------

fn digits(text: &str, width: u16, height: u16) -> Buffer {
    render(BigDigits { text, style: FILL }, width, height)
}

/// The font's "291". It follows the spec mockup's 2 and 1 cell for cell; the mockup draws its
/// 9 four columns wide, which no three-column font can do, so the 9 is this font's own.
#[test]
fn big_digits_render_291_in_three_rows() {
    let buffer = digits("291", 11, 3);
    assert_eq!(row(&buffer, 0), "▀▀█ █▀█ ▄█ ");
    assert_eq!(row(&buffer, 1), "▄▀  ▀▀█  █ ");
    assert_eq!(row(&buffer, 2), "█▄▄ ▄▄▀ ▄█▄");
    assert_eq!(
        fills(&buffer, 1),
        "FFFFFFFFFFF",
        "every cell carries the style"
    );
}

#[test]
fn big_digits_font_snapshot() {
    let buffer = digits("0123456789", 39, 3);
    assert_eq!(row(&buffer, 0), "█▀█ ▄█  ▀▀█ ▀▀█ █ █ █▀▀ ▄▀▀ ▀▀█ █▀█ █▀█");
    assert_eq!(row(&buffer, 1), "█ █  █  ▄▀   ▀█ ▀▀█ ▀▀▄ █▄▄  ▄▀ █▀█ ▀▀█");
    assert_eq!(row(&buffer, 2), "█▄█ ▄█▄ █▄▄ ▄▄█   █ ▄▄▀ █▄█  █  █▄█ ▄▄▀");
    let kilo = digits("7.3k", 13, 3);
    assert_eq!(row(&kilo, 0), "▀▀█   ▀▀█ █  ");
    assert_eq!(row(&kilo, 1), " ▄▀    ▀█ █▄▀");
    assert_eq!(row(&kilo, 2), " █  ▄ ▄▄█ █▀▄");
    let mega = digits("1.2M", 13, 3);
    assert_eq!(row(&mega, 0), "▄█    ▀▀█ █▄█");
    assert_eq!(row(&mega, 1), " █    ▄▀  █▀█");
    assert_eq!(row(&mega, 2), "▄█▄ ▄ █▄▄ █ █");
}

#[test]
fn big_digits_font_uses_only_block_glyphs_and_is_consistent() {
    let mut seen: Vec<[String; 3]> = Vec::new();
    for symbol in "0123456789.kM".chars() {
        let text = symbol.to_string();
        let width = BigDigits::width_for(&text);
        assert!(
            width == 3 || (symbol == '.' && width == 1),
            "{symbol}: {width}"
        );
        let buffer = digits(&text, width, 3);
        let rows = [row(&buffer, 0), row(&buffer, 1), row(&buffer, 2)];
        for line in &rows {
            assert_eq!(
                line.chars().count(),
                usize::from(width),
                "{symbol}: {line:?}"
            );
            assert!(
                line.chars().all(|c| matches!(c, '▀' | '▄' | '█' | ' ')),
                "{symbol}: {line:?}"
            );
        }
        assert!(
            rows.iter().any(|line| line.trim() != ""),
            "{symbol} is not blank"
        );
        assert!(!seen.contains(&rows), "{symbol} looks like another glyph");
        seen.push(rows);
    }
    assert_eq!(seen.len(), 13);
}

#[test]
fn big_digits_width_counts_glyphs_and_single_gaps() {
    assert_eq!(BigDigits::width_for(""), 0);
    assert_eq!(BigDigits::width_for("1"), 3);
    assert_eq!(BigDigits::width_for("291"), 11);
    assert_eq!(
        BigDigits::width_for("80.9k"),
        3 + 1 + 3 + 1 + 1 + 1 + 3 + 1 + 3
    );
    assert_eq!(BigDigits::width_for("1.2M"), 3 + 1 + 1 + 1 + 3 + 1 + 3);
    // An unsupported character is a blank cell of digit width, and counts as one.
    assert_eq!(BigDigits::width_for("1x2"), 11);
    let buffer = digits("1x2", 11, 3);
    assert_eq!(row(&buffer, 2), "▄█▄     █▄▄");
}

#[test]
fn big_digits_clip_to_the_area_and_never_leave_it() {
    let narrow = digits("291", 5, 3);
    assert_eq!(row(&narrow, 0), "▀▀█ █");
    assert_eq!(row(&narrow, 2), "█▄▄ ▄");
    let short = digits("291", 11, 2);
    assert_eq!(row(&short, 1), "▄▀  ▀▀█  █ ");
    // Inside a bigger buffer, at an offset: only the widget's own cells change.
    let mut buffer = Buffer::filled(Rect::new(0, 0, 14, 5), ratatui::buffer::Cell::new("·"));
    BigDigits {
        text: "291",
        style: FILL,
    }
    .render(Rect::new(2, 1, 6, 2), &mut buffer);
    assert_eq!(row(&buffer, 0), "··············");
    assert_eq!(row(&buffer, 1), "··▀▀█ █▀······");
    assert_eq!(row(&buffer, 2), "··▄▀  ▀▀······");
    assert_eq!(row(&buffer, 3), "··············");
    // Empty and oversized areas are fine.
    digits("291", 0, 0);
    let mut small = Buffer::empty(Rect::new(0, 0, 4, 2));
    BigDigits {
        text: "291",
        style: FILL,
    }
    .render(Rect::new(0, 0, 40, 40), &mut small);
    assert_eq!(row(&small, 0), "▀▀█ ");
}

// ---- Gauge8 -----------------------------------------------------------------------------------

fn gauge(ratio: f64, width: u16) -> Buffer {
    render(
        Gauge8 {
            ratio,
            fill: FILL,
            track: TRACK,
        },
        width,
        1,
    )
}

#[test]
fn gauge8_fills_left_to_right_with_eighth_precision() {
    let cases = [
        (0.0, "██████████", "TTTTTTTTTT"),
        (0.05, "▌█████████", "FTTTTTTTTT"),
        (0.5, "██████████", "FFFFFTTTTT"),
        (0.55, "█████▌████", "FFFFFFTTTT"),
        (0.99, "█████████▉", "FFFFFFFFFF"),
        (1.0, "██████████", "FFFFFFFFFF"),
        (1.7, "██████████", "FFFFFFFFFF"),
    ];
    for (ratio, text, colours) in cases {
        let buffer = gauge(ratio, 10);
        assert_eq!(row(&buffer, 0), text, "ratio {ratio}");
        assert_eq!(fills(&buffer, 0), colours, "ratio {ratio}");
    }
}

#[test]
fn gauge8_uses_every_partial_block_once() {
    let partial = ['▏', '▎', '▍', '▌', '▋', '▊', '▉'];
    for (index, glyph) in partial.into_iter().enumerate() {
        let buffer = gauge((index + 1) as f64 / 8.0, 1);
        assert_eq!(row(&buffer, 0), glyph.to_string(), "{} eighths", index + 1);
        assert_eq!(fills(&buffer, 0), "F");
    }
    assert_eq!(row(&gauge(0.0, 1), 0), "█");
    assert_eq!(fills(&gauge(0.0, 1), 0), "T");
    assert_eq!(fills(&gauge(1.0, 1), 0), "F");
    // Rounds to the nearest eighth: a sixteenth up, a sixteenth down.
    assert_eq!(row(&gauge(0.07, 1), 0), "▏");
    assert_eq!(fills(&gauge(0.05, 1), 0), "T");
}

#[test]
fn gauge8_clamps_junk_ratios() {
    for ratio in [f64::NAN, -0.3, f64::NEG_INFINITY] {
        assert_eq!(fills(&gauge(ratio, 6), 0), "TTTTTT", "{ratio}");
    }
    assert_eq!(fills(&gauge(f64::INFINITY, 6), 0), "FFFFFF");
    assert_eq!(fills(&gauge(2.5, 6), 0), "FFFFFF");
}

#[test]
fn gauge8_stays_on_the_first_row_of_its_area() {
    let mut buffer = Buffer::filled(Rect::new(0, 0, 12, 3), ratatui::buffer::Cell::new("·"));
    Gauge8 {
        ratio: 0.5,
        fill: FILL,
        track: TRACK,
    }
    .render(Rect::new(1, 1, 8, 2), &mut buffer);
    assert_eq!(row(&buffer, 0), "············");
    assert_eq!(row(&buffer, 1), "·████████···");
    assert_eq!(fills(&buffer, 1), ".FFFFTTTT...");
    assert_eq!(row(&buffer, 2), "············");
    // No width, no area, an area past the buffer: nothing to draw, nothing to panic about.
    gauge(0.5, 0);
    Gauge8 {
        ratio: 0.5,
        fill: FILL,
        track: TRACK,
    }
    .render(Rect::new(10, 2, 30, 30), &mut buffer);
}

// ---- Chip -------------------------------------------------------------------------------------

const CHIP: Style = Style::new()
    .fg(Color::Indexed(1))
    .add_modifier(Modifier::REVERSED.union(Modifier::BOLD));

fn chip(text: &str, width: u16) -> Buffer {
    render(Chip { text, style: CHIP }, width, 1)
}

#[test]
fn chip_pads_the_text_and_carries_its_style() {
    let buffer = chip("POWER-CAPPED", 20);
    assert_eq!(row(&buffer, 0), format!("{:<20}", " POWER-CAPPED"));
    for x in 0..14 {
        let style = buffer[(x, 0)].style();
        assert_eq!(style.fg, Some(Color::Indexed(1)));
        assert!(style.add_modifier.contains(Modifier::REVERSED), "cell {x}");
    }
    assert_eq!(buffer[(14, 0)].style().add_modifier, Modifier::empty());
    assert_eq!(
        Chip {
            text: "POWER-CAPPED",
            style: CHIP
        }
        .width(),
        14
    );
    assert_eq!(
        Chip {
            text: "",
            style: CHIP
        }
        .width(),
        2
    );
    assert_eq!(chip("OK", 4).area.width, 4);
    assert_eq!(row(&chip("OK", 4), 0), " OK ");
}

#[test]
fn chip_truncates_in_a_narrow_area_without_panicking() {
    assert_eq!(row(&chip("POWER-CAPPED", 5), 0), " POWE");
    assert_eq!(row(&chip("POWER-CAPPED", 2), 0), " P");
    assert_eq!(row(&chip("POWER-CAPPED", 1), 0), " ");
    // The closing space appears only when the whole text fits.
    assert_eq!(row(&chip("OK", 3), 0), " OK");
    assert_eq!(row(&chip("OK", 4), 0), " OK ");
    // A wide character is never cut in half. (Its second cell holds a blank in the buffer.)
    assert_eq!(row(&chip("日本", 4), 0), " 日  ");
    assert_eq!(row(&chip("日本", 6), 0), " 日 本  ");
    assert_eq!(
        chip("日本", 4)[(3, 0)].symbol(),
        " ",
        "the second wide glyph is dropped whole"
    );
    // No width and no room at all.
    chip("POWER-CAPPED", 0);
    let mut buffer = Buffer::empty(Rect::new(0, 0, 5, 1));
    Chip {
        text: "POWER-CAPPED",
        style: CHIP,
    }
    .render(Rect::new(3, 0, 20, 4), &mut buffer);
    assert_eq!(row(&buffer, 0), "    P", "clipped to the buffer");
}

// ---- Rule -------------------------------------------------------------------------------------

#[test]
fn rule_fills_the_width_in_its_style() {
    let buffer = render(Rule { style: FILL }, 9, 1);
    assert_eq!(row(&buffer, 0), "─────────");
    assert_eq!(fills(&buffer, 0), "FFFFFFFFF");
    let tall = render(Rule { style: FILL }, 4, 3);
    assert_eq!(row(&tall, 0), "────");
    assert_eq!(row(&tall, 1), "    ", "one row only");
    render(Rule { style: FILL }, 0, 1);
    render(Rule { style: FILL }, 5, 0);
}

// ---- StackedBar -------------------------------------------------------------------------------

const DECODE: Style = Style::new().fg(Color::Indexed(4));
const PREFILL: Style = Style::new().fg(Color::Indexed(6));
const IDLE: Style = Style::new().fg(Color::Indexed(0));

fn stacked(parts: &[(f64, char, Style)], width: u16) -> Buffer {
    render(StackedBar { parts }, width, 1)
}

#[test]
fn stacked_bar_splits_34_12_54_into_10_4_16() {
    for scale in [1.0, 0.01, 100.0] {
        let parts = [
            (34.0 * scale, '█', DECODE),
            (12.0 * scale, '▓', PREFILL),
            (54.0 * scale, '░', IDLE),
        ];
        let buffer = stacked(&parts, 30);
        assert_eq!(
            row(&buffer, 0),
            "██████████▓▓▓▓░░░░░░░░░░░░░░░░",
            "scale {scale}"
        );
        assert_eq!(buffer[(0, 0)].style().fg, Some(Color::Indexed(4)));
        assert_eq!(buffer[(10, 0)].style().fg, Some(Color::Indexed(6)));
        assert_eq!(buffer[(13, 0)].style().fg, Some(Color::Indexed(6)));
        assert_eq!(buffer[(14, 0)].style().fg, Some(Color::Indexed(0)));
        assert_eq!(buffer[(29, 0)].style().fg, Some(Color::Indexed(0)));
    }
}

#[test]
fn stacked_bar_hands_the_leftover_to_the_largest_remainders_first() {
    let thirds = [(1.0, 'a', DECODE), (1.0, 'b', DECODE), (1.0, 'c', DECODE)];
    assert_eq!(
        row(&stacked(&thirds, 10), 0),
        "aaaabbbccc",
        "ties go to the earlier part"
    );
    let lopsided = [(0.05, 'a', DECODE), (0.9, 'b', DECODE), (0.05, 'c', DECODE)];
    assert_eq!(
        row(&stacked(&lopsided, 10), 0),
        "abbbbbbbbb",
        "0.5 and 0.5 tie, the earlier wins"
    );
    let tiny = [(0.001, 'a', DECODE), (0.999, 'b', DECODE)];
    assert_eq!(
        row(&stacked(&tiny, 10), 0),
        "bbbbbbbbbb",
        "a sliver can vanish"
    );
    let single = [(0.2, 'a', DECODE)];
    assert_eq!(
        row(&stacked(&single, 7), 0),
        "aaaaaaa",
        "ratios are shares, not fractions of the width"
    );
}

#[test]
fn stacked_bar_always_fills_the_width_exactly() {
    let sets: [&[f64]; 7] = [
        &[34.0, 12.0, 54.0],
        &[1.0, 1.0, 1.0],
        &[0.001, 0.999],
        &[5.0, 0.0, 5.0],
        &[0.2, 0.2, 0.2, 0.2, 0.2],
        &[0.05, 0.9, 0.05],
        &[7.0],
    ];
    for ratios in sets {
        let parts: Vec<(f64, char, Style)> = ratios
            .iter()
            .zip("abcde".chars())
            .map(|(ratio, glyph)| (*ratio, glyph, DECODE))
            .collect();
        for width in 0..=64 {
            let painted = row(&stacked(&parts, width), 0);
            assert_eq!(
                painted.chars().filter(|c| *c != ' ').count(),
                usize::from(width),
                "{ratios:?} at {width}: {painted:?}"
            );
        }
    }
}

#[test]
fn stacked_bar_ignores_junk_parts_and_draws_nothing_without_any() {
    let junk = [
        (f64::NAN, 'x', DECODE),
        (-4.0, 'y', DECODE),
        (f64::INFINITY, 'z', DECODE),
        (3.0, 'a', DECODE),
        (1.0, 'b', DECODE),
    ];
    assert_eq!(row(&stacked(&junk, 8), 0), "aaaaaabb");
    assert_eq!(row(&stacked(&[], 5), 0), "     ");
    let none = [(0.0, 'a', DECODE), (f64::NAN, 'b', DECODE)];
    assert_eq!(row(&stacked(&none, 5), 0), "     ");
    let mut buffer = Buffer::filled(Rect::new(0, 0, 9, 2), ratatui::buffer::Cell::new("·"));
    let parts = [(1.0, 'a', DECODE), (1.0, 'b', DECODE)];
    StackedBar { parts: &parts }.render(Rect::new(2, 1, 4, 3), &mut buffer);
    assert_eq!(row(&buffer, 0), "·········");
    assert_eq!(row(&buffer, 1), "··aabb···");
}
