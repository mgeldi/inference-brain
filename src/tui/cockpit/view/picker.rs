//! The model picker: the models on disk as a table with what each needs and whether it fits
//! the card as it is now. The idle screen shows the same table inline in NOW.

use super::{
    At, Segment, centered, first_visible, fit_words, frame, natural_width, put, put_sides, reading,
    right_cell, text, width_of,
};
use crate::protocol::energy::RateBasis;
use crate::tui::cockpit::derive::{self, Fit};
use crate::tui::cockpit::model::{Phase, PickerRow};
use crate::tui::cockpit::state::{Cockpit, PickerSort};
use crate::tui::cockpit::theme::{Family, Theme};
use crate::units::saturating_u16_from_usize;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};

/// The VRAM need and fit columns, and the same when a row has an estimate: `≈ 128.0 GiB`, and
/// `≈ 12.3 GiB SHORT` in a chip. The wider columns only appear with an estimate on screen, so
/// a list of measured models is as wide as it ever was.
const NEED_WIDTH: usize = 10;
const FIT_WIDTH: usize = 16;
const NEED_WIDTH_ESTIMATED: usize = 11;
const FIT_WIDTH_ESTIMATED: usize = 18;
/// The longest a model's name column gets; a longer name is cut with `…`.
const NAME_CAP: usize = 40;
/// The pop-up is at least this wide, for its filter line.
const MIN_WIDTH: usize = 52;
/// Rows the pop-up spends besides the models: the filter line, the column heads, a blank row
/// and the note.
const CHROME_ROWS: usize = 4;

/// The models as a table, one row of segments each after the head row. Every cell keeps its
/// column (`min_width`) and every row gives its cells the same priorities, so a narrow
/// terminal drops the same columns from all rows. `pointer` is the key of the row marked
/// with `▸`; a model that is not on disk is dimmed.
pub(super) fn table(
    cockpit: &Cockpit,
    rows: &[&PickerRow],
    pointer: Option<&str>,
) -> Vec<Vec<Segment>> {
    let electricity_words: Vec<String> = rows
        .iter()
        .map(|row| electricity_cost(row).unwrap_or_else(|| "—".to_string()))
        .collect();
    let layout = Layout::of(cockpit, rows, &electricity_words);
    let mut lines = vec![head_cells(&cockpit.theme, &layout)];
    for (row, electricity) in rows.iter().zip(electricity_words) {
        let pointed = pointer == Some(row.key.as_str());
        lines.push(model_cells(cockpit, row, &layout, (pointed, electricity)));
    }
    lines
}

/// Which columns the table has and how wide they are.
struct Layout {
    name_width: usize,
    /// The loaded model gets its own column, but only when there is one.
    running: bool,
    need_width: usize,
    fit_width: usize,
    /// The cost column appears when a tariff or raw evidence is available. A legacy daemon
    /// with neither keeps its existing table; unknown rates in a comparison are explicit dashes.
    electricity: bool,
    electricity_width: usize,
    /// The card's memory, which the fit is judged against.
    gpu_total: Option<u64>,
}

impl Layout {
    fn of(cockpit: &Cockpit, rows: &[&PickerRow], electricity_words: &[String]) -> Layout {
        let estimated = rows
            .iter()
            .any(|row| row.need_mib().is_some_and(|(_, estimate)| estimate));
        let (need_width, fit_width) = if estimated {
            (NEED_WIDTH_ESTIMATED, FIT_WIDTH_ESTIMATED)
        } else {
            (NEED_WIDTH, FIT_WIDTH)
        };
        Layout {
            name_width: rows
                .iter()
                .map(|row| width_of(&row.name))
                .max()
                .unwrap_or(0)
                .clamp(10, NAME_CAP),
            running: rows.iter().any(|row| row.running),
            need_width,
            fit_width,
            electricity: cockpit
                .vm
                .energy
                .as_ref()
                .is_some_and(|energy| energy.tariff.is_some())
                || rows.iter().any(|row| row.rate.is_some()),
            electricity_width: electricity_words
                .iter()
                .map(|words| width_of(words))
                .chain([width_of("avg €/1M out")])
                .max()
                .unwrap_or(0),
            gpu_total: cockpit.vm.gpu.as_ref().and_then(|gpu| gpu.total_mib),
        }
    }
}

/// A column of the table: how long it survives a narrow terminal, its width, and whether its
/// cells start at the left (else they end at the right).
#[derive(Clone, Copy)]
struct Col {
    priority: u8,
    width: usize,
    left: bool,
}

impl Col {
    fn left(priority: u8, width: usize) -> Col {
        Col {
            priority,
            width,
            left: true,
        }
    }

    fn right(priority: u8, width: usize) -> Col {
        Col {
            priority,
            width,
            left: false,
        }
    }
}

/// A cell: right-aligned unless it is the name, which is cut with `…` when it is longer than
/// its column, so that one long name cannot push the columns of its row out of line with the
/// others.
fn cell(col: Col, value: &str, style: Style) -> Segment {
    if col.left {
        text(col.priority, "", truncate(value, col.width), style).at_least(col.width)
    } else {
        right_cell(col.priority, col.width, value, style)
    }
}

/// A reading of a family, right-aligned in its column: the number in the family's colour and
/// its unit dim; a model that is not on disk (`dim`) is all dim. `shown` is the `prefix` (the
/// `≈ ` of an estimate), which goes before the number, dim, and the reading.
fn figure(theme: &Theme, col: Col, shown: (&str, &str), family: Family, dim: bool) -> Segment {
    let (prefix, words) = shown;
    if dim {
        return cell(col, &format!("{prefix}{words}"), theme.label);
    }
    let mut parts = reading(theme, family, words);
    if !prefix.is_empty() {
        parts.insert(0, (prefix.to_string(), theme.label));
    }
    let pad = col.width.saturating_sub(width_of(prefix) + width_of(words));
    parts[0].0.insert_str(0, &" ".repeat(pad));
    Segment::parts(col.priority, "", parts).at_least(col.width)
}

/// The head row: the column names.
fn head_cells(theme: &Theme, layout: &Layout) -> Vec<Segment> {
    let head = |col: Col, label: &str| cell(col, label, theme.label);
    let mut cells = vec![head(Col::left(100, 2), "")];
    if layout.running {
        cells.push(head(Col::left(100, 2), ""));
    }
    cells.extend([
        head(Col::left(100, layout.name_width), "model"),
        head(Col::right(90, 8), "decode"),
        head(Col::right(60, 9), "prompt"),
    ]);
    if layout.electricity {
        let mut cost_head = head(Col::right(75, layout.electricity_width), "avg €/1M out");
        cost_head.lead = "  ";
        cells.push(cost_head);
    }
    cells.extend([
        head(Col::right(80, 6), "ctx"),
        head(Col::right(70, layout.need_width), "VRAM need"),
        text(95, "  ", "fit".to_string(), theme.label).at_least(layout.fit_width),
        head(Col::right(40, 7), "vision"),
        head(Col::right(40, 6), "think"),
        head(Col::right(50, 12), "last used"),
    ]);
    cells
}

/// A speed as the table shows it, or a dash.
fn rate_words(value: Option<f64>) -> String {
    value.map_or_else(
        || "—".to_string(),
        |tps| format!("{} t/s", derive::rate(tps)),
    )
}

/// The recorded peak, or `≈` and an estimate from the weights for a model that never ran: the
/// prefix and the figure.
fn need_words(row: &PickerRow) -> (&'static str, String) {
    match row.need_mib() {
        Some((mib, estimate)) => (
            if estimate { "≈ " } else { "" },
            format!("{} GiB", derive::gib(mib)),
        ),
        None => ("", "—".to_string()),
    }
}

/// A yes-or-no column's cell text.
fn mark(present: bool) -> &'static str {
    if present { "●" } else { "·" }
}

/// The cells of one model's row. `pointed` marks the row under the cursor and `electricity` is
/// its cost cell's words.
fn model_cells(
    cockpit: &Cockpit,
    row: &PickerRow,
    layout: &Layout,
    (pointed, electricity): (bool, String),
) -> Vec<Segment> {
    let (theme, vm) = (&cockpit.theme, &cockpit.vm);
    // What is not on disk cannot be loaded: its row is dimmed.
    let dim = !(row.available || row.running);
    let value = if dim { theme.label } else { theme.value };
    let (need_prefix, need) = need_words(row);
    let last_used = row
        .last_used_ms
        .map_or_else(|| "—".to_string(), |ms| derive::relative_day(ms, vm.now_ms));
    let pointer = if pointed { "▸ " } else { "  " };
    let mut cells = vec![text(100, "", pointer.to_string(), theme.accent).at_least(2)];
    if layout.running {
        let running = if row.running { "● " } else { "  " };
        cells.push(text(100, "", running.to_string(), theme.accent).at_least(2));
    }
    cells.extend([
        cell(Col::left(100, layout.name_width), &row.name, value),
        figure(
            theme,
            Col::right(90, 8),
            ("", &rate_words(row.decode_tps)),
            Family::Speed,
            dim,
        ),
        figure(
            theme,
            Col::right(60, 9),
            ("", &rate_words(row.prompt_tps)),
            Family::Speed,
            dim,
        ),
    ]);
    if layout.electricity {
        let col = Col::right(75, layout.electricity_width);
        let mut cost_cell = figure(theme, col, ("", &electricity), Family::Energy, dim);
        cost_cell.lead = "  ";
        cells.push(cost_cell);
    }
    let context = row
        .context
        .map_or_else(|| "—".to_string(), derive::context_k);
    cells.extend([
        cell(Col::right(80, 6), &context, value),
        figure(
            theme,
            Col::right(70, layout.need_width),
            (need_prefix, &need),
            Family::Gpu,
            dim,
        ),
        fit_cell(cockpit, row, layout.gpu_total, layout.fit_width),
        cell(Col::right(40, 7), mark(row.vision), theme.label),
        cell(Col::right(40, 6), mark(row.think), theme.label),
        cell(Col::right(50, 12), &last_used, theme.label),
    ]);
    cells
}

/// The historical rate cell, as the daemon publishes it: the cost of a million output tokens
/// at the tariff in force (absent without a tariff), with its qualifiers. Every qualifier
/// belongs to the cell so narrowing the table never leaves a partial or misleading rate behind.
fn electricity_cost(row: &PickerRow) -> Option<String> {
    let rate = row.rate.as_ref()?;
    let cost = rate.cost_per_million_output?;
    let currency = rate.currency.as_deref().unwrap_or("EUR");
    let mut words = derive::money(cost, currency);
    if rate.basis == RateBasis::Gpu {
        words.push_str(" GPU only");
    }
    if let Some(measured) = rate.measured_pct {
        words.push_str(&format!(" · {measured}% measured"));
    }
    if rate.approximate {
        words.push_str(" · approx");
    }
    if rate.few {
        words.push_str(" · few");
    }
    Some(words)
}

/// `fits`, a chip saying by how much it falls short, or nothing when the card or the model's
/// need is not known. An estimated need says `≈`: its `fits` is not green, and its chip says
/// `≈ 3.1 GiB SHORT`.
fn fit_cell(cockpit: &Cockpit, row: &PickerRow, total: Option<u64>, width: usize) -> Segment {
    let theme = &cockpit.theme;
    let need = row.need_mib();
    let estimate = need.is_some_and(|(_, estimate)| estimate);
    let approx = if estimate { "≈ " } else { "" };
    match total.map(|total| {
        derive::fits_now(
            need.map(|(mib, _)| mib),
            total,
            cockpit.vm.other_holders_mib,
        )
    }) {
        Some(Fit::Fits { .. }) => text(
            95,
            "  ",
            format!("{approx}fits"),
            if estimate { theme.label } else { theme.ok },
        )
        .at_least(width),
        Some(Fit::Short { missing_mib }) => Segment::chip(
            95,
            "  ",
            format!("{approx}{} GiB SHORT", derive::gib(missing_mib)),
            theme.warn_chip,
        )
        .at_least(width),
        Some(Fit::Unknown) | None => text(95, "  ", String::new(), theme.label).at_least(width),
    }
}

/// `text` cut with `…` to at most `width` columns.
fn truncate(text: &str, width: usize) -> String {
    if width_of(text) <= width {
        return text.to_string();
    }
    let mut cut = String::new();
    for ch in text.chars() {
        if width_of(&cut) + width_of(ch.encode_utf8(&mut [0; 4])) + 1 > width {
            break;
        }
        cut.push(ch);
    }
    format!("{cut}…")
}

/// What the row under the cursor comes to, in a sentence.
fn note(cockpit: &Cockpit, row: &PickerRow) -> String {
    let vm = &cockpit.vm;
    if !row.available && !row.running {
        return "not on disk: it cannot be loaded".to_string();
    }
    if row.running {
        return "the loaded model".to_string();
    }
    let Some(total) = vm.gpu.as_ref().and_then(|gpu| gpu.total_mib) else {
        return "the GPU is not observed: fit unknown".to_string();
    };
    let usable = total.saturating_sub(vm.other_holders_mib);
    let basis = format!(
        "{} GiB free once the loaded model is gone",
        derive::gib(usable)
    );
    let need = row.need_mib();
    let needs = match (need, row.weights_mib) {
        (Some((mib, true)), Some(weights)) => format!(
            "≈ {} GiB (estimate: {} GiB weights + {} GiB context and runtime)",
            derive::gib(mib),
            derive::gib(weights),
            derive::gib(mib.saturating_sub(weights)),
        ),
        (Some((mib, _)), _) => format!("{} GiB", derive::gib(mib)),
        (None, _) => String::new(),
    };
    match derive::fits_now(need.map(|(mib, _)| mib), total, vm.other_holders_mib) {
        Fit::Unknown => "no VRAM peak recorded yet: fit unknown until it has run".to_string(),
        Fit::Fits { spare_mib } => format!(
            "needs {needs} of {basis}: {} GiB to spare",
            derive::gib(spare_mib)
        ),
        Fit::Short { missing_mib } => format!(
            "needs {needs} of {basis}: short by {} GiB",
            derive::gib(missing_mib)
        ),
    }
}

fn sort_label(sort: PickerSort) -> &'static str {
    match sort {
        PickerSort::Name => "name",
        PickerSort::Decode => "decode speed",
        PickerSort::Vram => "VRAM need",
        PickerSort::LastUsed => "last used",
    }
}

/// The filter being typed or kept, on the left; the position in the list and the sort, on the
/// right. `counted` is the 1-based position of the cursor and the length of the list.
fn filter_line(cockpit: &Cockpit, counted: (usize, usize)) -> (Vec<Segment>, Vec<Segment>) {
    let (theme, picker) = (&cockpit.theme, &cockpit.picker);
    let mut left = Vec::new();
    if picker.filtering {
        left.push(text(100, "", "/ ", theme.accent));
        left.push(text(100, "", picker.filter.clone(), theme.value));
        left.push(text(100, "", "▏", theme.accent));
    } else if picker.filter.is_empty() {
        left.push(text(100, "", "/ to filter", theme.label));
    } else {
        left.push(text(100, "", "/ ", theme.accent));
        left.push(text(100, "", picker.filter.clone(), theme.value));
    }
    let right = vec![
        text(
            90,
            "   ",
            format!("{}/{}", counted.0, counted.1),
            theme.label,
        ),
        text(
            80,
            "   ",
            format!("sort: {}", sort_label(picker.sort)),
            theme.label,
        ),
    ];
    (left, right)
}

/// Why the list has no rows.
fn empty_message(cockpit: &Cockpit) -> &'static str {
    match (&cockpit.vm.phase, cockpit.picker.filter.is_empty()) {
        (Phase::Connecting, _) => "waiting for the daemon…",
        (Phase::Disconnected(_), _) => "the daemon is not reachable",
        (_, true) => "no model on disk (a shows the others)",
        (_, false) => "no model matches",
    }
}

/// The pop-up for a table `wide` columns wide with `row_count` rows. Borders and a column of
/// padding on each side. The table may use the terminal's whole width, so that it drops as few
/// columns as the idle screen's own copy of it does.
fn popup(area: Rect, wide: usize, row_count: usize) -> Rect {
    let height =
        (row_count.max(1) + CHROME_ROWS + 2).min(usize::from(area.height.saturating_sub(2)));
    centered(
        area,
        saturating_u16_from_usize(wide + 4),
        saturating_u16_from_usize(height),
    )
}

pub(super) fn render(buffer: &mut Buffer, area: Rect, cockpit: &Cockpit) {
    let theme = &cockpit.theme;
    let rows = cockpit.picker_rows();
    let selected = cockpit.picker.selected.min(rows.len().saturating_sub(1));
    let mut table = table(
        cockpit,
        &rows,
        rows.get(selected).map(|row| row.key.as_str()),
    )
    .into_iter();
    let head = table.next().unwrap_or_default();
    let body: Vec<Vec<Segment>> = table.collect();
    let wide = body
        .iter()
        .map(|row| natural_width(row))
        .chain([natural_width(&head), MIN_WIDTH])
        .max()
        .unwrap_or(MIN_WIDTH);
    let inner = frame(buffer, popup(area, wide, rows.len()), theme, "Models");
    if inner.height < 3 || inner.width < 12 {
        return;
    }
    let bounds = (inner.x + 1, inner.right() - 1);

    // The filter (and the sort) on the first row.
    let counted = (selected + usize::from(!rows.is_empty()), rows.len());
    put_sides(
        buffer,
        inner.y,
        bounds,
        filter_line(cockpit, counted),
        theme.label,
    );
    put_sides(buffer, inner.y + 1, bounds, (head, Vec::new()), theme.label);

    let visible = usize::from(inner.height).saturating_sub(CHROME_ROWS);
    if rows.is_empty() {
        let message = empty_message(cockpit);
        put(buffer, At::row(bounds, inner.y + 2), message, theme.label);
    }
    // The cursor stays in view, in the middle of the rows once they scroll.
    let first = first_visible(selected, body.len(), visible);
    for (offset, row) in body.into_iter().skip(first).take(visible).enumerate() {
        let y = inner.y + 2 + saturating_u16_from_usize(offset);
        put_sides(buffer, y, bounds, (row, Vec::new()), theme.label);
        if first + offset == selected {
            buffer.set_style(Rect::new(inner.x, y, inner.width, 1), theme.selection);
        }
    }

    if let Some(row) = rows.get(selected) {
        put_note(buffer, cockpit, row, At::row(bounds, inner.bottom() - 1));
    }
}

/// The sentence about the row under the cursor, in italics on the pop-up's last row.
fn put_note(buffer: &mut Buffer, cockpit: &Cockpit, row: &PickerRow, at: At) {
    let room = usize::from(at.right.saturating_sub(at.x));
    let shown = fit_words(&note(cockpit, row), room);
    put(
        buffer,
        at,
        &shown,
        cockpit.theme.label.add_modifier(Modifier::ITALIC),
    );
}
