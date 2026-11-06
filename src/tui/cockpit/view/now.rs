//! NOW: what the model is doing at this moment, one renderer per state.
//!
//! A request in flight, or the last one when the model is ready, gets the big number and three
//! rows beside it; every other state is a few plain lines. All text goes through the fitting
//! functions, so a narrow terminal loses whole details, never half of one.

use super::{
    At, INDENT, Segment, fit_words, gateway, heading, natural_width, pair, pair_of, picker,
    priority_below, put, put_sides, quantity, reading, right_edge, text, width_of,
};
use crate::protocol::status::{StartupState, TransitionPhase};
use crate::tui::cockpit::derive;
use crate::tui::cockpit::gauge::Gauge;
use crate::tui::cockpit::model::{
    Crash, Lent, LivePhase, Loading, NowLive, Phase, PickerRow, RecentRow, ViewModel,
};
use crate::tui::cockpit::state::Cockpit;
use crate::tui::cockpit::theme::{Family, Theme};
use crate::tui::cockpit::widgets::{BigDigits, Gauge8};
use crate::units::saturating_u16_from_usize;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::widgets::Widget;

/// The big digits start this many columns in, and their captions and the gauge rows' labels
/// sit at fixed columns to their right.
const DIGITS_X: u16 = 3;
const CAPTION_X: u16 = 17;
const LABEL_WIDTH: u16 = 7;
const LABEL_END: u16 = 38;
/// A section narrower than this (NOW beside GPU) moves the labels and the gauge two columns
/// left to leave the text after them more room.
const COMPACT_WIDTH: u16 = 100;
const COMPACT_SHIFT: u16 = 2;
/// What the details right of a gauge row would like at least, so the gauge leaves them room.
const DETAILS_RESERVE: u16 = 26;
const MIN_GAUGE: u16 = 6;
const MAX_GAUGE: u16 = 32;
/// A read rate below this is not worth showing: a reload from the page cache barely reads.
const MIN_READ_RATE: u64 = 1_048_576;

/// The rows the section's own content takes: the idle screen's model table (a heading, the
/// column heads and one row per model available), else the usual four (six on a narrow
/// terminal, where the details wrap).
fn content_rows(vm: &ViewModel, narrow: bool) -> u16 {
    match vm.phase {
        Phase::Idle => 2 + saturating_u16_from_usize(vm.models.len()),
        _ if narrow => 6,
        _ => 4,
    }
}

/// How many rows NOW would like beyond its usual four: the idle screen's model table, and a
/// row under whatever the section shows while the daemon reports a warning. 0 when the usual
/// rows do.
pub(super) fn wanted_rows(vm: &ViewModel, narrow: bool) -> u16 {
    let warned = u16::from(!vm.warnings.is_empty());
    match vm.phase {
        Phase::Idle => content_rows(vm, narrow) + warned,
        _ if warned > 0 => content_rows(vm, narrow) + warned,
        _ => 0,
    }
}

pub(super) fn render(buffer: &mut Buffer, area: Rect, cockpit: &Cockpit, narrow: bool) {
    if area.is_empty() || area.width < 8 {
        return;
    }
    // The last row says what is wrong when the section has a row to spare for it; on a screen
    // too short for that the header's badge is what remains.
    let warned = !cockpit.vm.warnings.is_empty() && area.height > content_rows(&cockpit.vm, narrow);
    let body = Rect {
        height: area.height - u16::from(warned),
        ..area
    };
    match &cockpit.vm.phase {
        Phase::Running(_) | Phase::Ready => live(buffer, body, cockpit, narrow),
        _ => lines(buffer, body, cockpit),
    }
    if warned {
        warning_line(buffer, area, cockpit);
    }
}

/// The warnings on the section's last row, in the warn style, the least important dropped
/// whole when the row is short.
fn warning_line(buffer: &mut Buffer, area: Rect, cockpit: &Cockpit) {
    let theme = &cockpit.theme;
    let segments: Vec<Segment> = cockpit
        .vm
        .warnings
        .iter()
        .enumerate()
        .map(|(index, warning)| {
            text(
                priority_below(90, index),
                if index == 0 { "" } else { "   " },
                format!("▲ {}", warning.text),
                theme.warn,
            )
        })
        .collect();
    put_sides(
        buffer,
        area.bottom() - 1,
        (area.x + INDENT, right_edge(area)),
        (segments, Vec::new()),
        theme.warn,
    );
}

/// One row of plain text: what sits at the left, and what sits flush right. A row with a
/// gauge has its label and the bar before the text.
struct Line {
    gauge: Option<(&'static str, f64)>,
    left: Vec<Segment>,
    right: Vec<Segment>,
}

fn line(left: Vec<Segment>) -> Line {
    Line {
        gauge: None,
        left,
        right: Vec::new(),
    }
}

fn lines(buffer: &mut Buffer, area: Rect, cockpit: &Cockpit) {
    let theme = &cockpit.theme;
    let bounds = (area.x + INDENT, right_edge(area));
    for (row, line) in state_lines(cockpit, bounds).into_iter().enumerate() {
        if row >= usize::from(area.height) {
            break;
        }
        let y = area.y + saturating_u16_from_usize(row);
        let mut x0 = bounds.0;
        if let Some((label, ratio)) = line.gauge {
            let gauge_x = x0 + LABEL_WIDTH + 1;
            let available = bounds.1.saturating_sub(gauge_x);
            let text = natural_width(&line.left) + natural_width(&line.right);
            let width = gauge_width(available, text, 0, 8, 40);
            let slot = GaugeSlot {
                y,
                label_end: x0 + LABEL_WIDTH,
                gauge_x,
                width,
                x1: bounds.1,
            };
            put_gauge(buffer, &slot, label, ratio, theme);
            x0 = slot.values_x();
        }
        put_sides(
            buffer,
            y,
            (x0, bounds.1),
            (line.left, line.right),
            theme.label,
        );
    }
}

/// The lines of every state that is not a request: the first one begins with the heading.
fn state_lines(cockpit: &Cockpit, bounds: (u16, u16)) -> Vec<Line> {
    let (theme, vm) = (&cockpit.theme, &cockpit.vm);
    let mut lines = match &vm.phase {
        Phase::Connecting => vec![line(vec![text(
            90,
            "  ",
            "connecting to the daemon…",
            theme.label,
        )])],
        Phase::Disconnected(why) => disconnected(cockpit, why),
        Phase::Unreadable(why) => unreadable(cockpit, why, bounds),
        Phase::Idle => idle(cockpit),
        Phase::Lent(lent) => lent_lines(vm, lent, theme),
        Phase::Crashed(crash) => crashed(vm, crash, theme),
        Phase::Loading(loading) => loading_lines(loading, bounds, theme),
        Phase::Running(_) | Phase::Ready => Vec::new(),
    };
    match lines.first_mut() {
        Some(first) => first.left.insert(0, heading(theme, "NOW")),
        None => lines.push(line(vec![heading(theme, "NOW")])),
    }
    lines
}

// ---- disconnected -----------------------------------------------------------------------------

fn disconnected(cockpit: &Cockpit, why: &str) -> Vec<Line> {
    let theme = &cockpit.theme;
    let mut first = vec![text(90, "  ", "the daemon is not reachable", theme.danger)];
    if !why.is_empty() {
        first.push(text(50, " · ", why.to_string(), theme.label));
    }
    let mut lines = vec![line(first)];
    if !cockpit.socket.is_empty() {
        lines.push(line(vec![pair(
            90,
            "",
            "socket",
            cockpit.socket.clone(),
            theme,
        )]));
    }
    lines.push(line(vec![
        text(90, "", "start the tray app: ", theme.label),
        text(90, "", "ib app", theme.value),
    ]));
    lines
}

// ---- unreadable -------------------------------------------------------------------------------

/// The daemon answered and its status could not be read: say so, why, and that the model list
/// and the keys still work (the daemon decides what a key does).
fn unreadable(cockpit: &Cockpit, why: &str, bounds: (u16, u16)) -> Vec<Line> {
    let theme = &cockpit.theme;
    let mut lines = vec![line(vec![text(
        90,
        "  ",
        "the daemon answered, but its status is unreadable",
        theme.warn,
    )])];
    let shown = fit_words(
        why.lines().next().unwrap_or_default(),
        usize::from(bounds.1.saturating_sub(bounds.0)),
    );
    if !shown.is_empty() {
        lines.push(line(vec![text(80, "", shown, theme.label)]));
    }
    lines.push(line(vec![
        key_hint(90, "", "m", "models", theme),
        text(70, "  ", "the daemon decides what a key does", theme.label),
    ]));
    lines
}

// ---- lent -------------------------------------------------------------------------------------

fn lent_lines(vm: &ViewModel, lent: &Lent, theme: &Theme) -> Vec<Line> {
    let free = |mib: Option<u64>| {
        mib.map(|mib| quantity(theme, Family::Gpu, derive::gib(mib), " GiB free now"))
    };
    // The lease has ended and the model waits for the card to settle.
    if let Some(reload) = &lent.reload {
        let mut first = vec![text(
            90,
            "  ",
            match reload.need_mib {
                Some(need) => format!("model reloads when {} GiB are free", derive::gib(need)),
                None => "the lease has ended · the model reloads when the card is free".into(),
            },
            theme.value,
        )];
        if let Some(free) = free(reload.free_mib.or(lent.free_mib)) {
            first.push(Segment::parts(70, " · ", free));
        }
        return vec![line(first)];
    }
    let holder = lent.holder.as_deref().unwrap_or("a client");
    let mut first = vec![text(90, "  ", format!("GPU lent to {holder}"), theme.value)];
    if let Some(since) = lent.since_ms {
        let since = derive::relative_day(since, vm.now_ms);
        let since = since.strip_prefix("today ").unwrap_or(&since).to_string();
        first.push(text(85, " since ", since, theme.value));
    }
    if let Some(held) = lent.held_mib {
        first.push(Segment::parts(
            80,
            " · ",
            quantity(theme, Family::Gpu, derive::gib(held), " GiB on loan"),
        ));
    }
    if let Some(reason) = &lent.reason {
        first.push(text(60, " · ", reason.clone(), theme.label));
    }
    if lent.more_holders > 0 {
        first.push(text(
            50,
            " · ",
            format!("+{} more", lent.more_holders),
            theme.label,
        ));
    }
    let mut second = vec![Segment::parts(
        95,
        "",
        vec![
            ("G".to_string(), theme.accent),
            (" take back".to_string(), theme.label),
        ],
    )];
    if let Some(free) = free(lent.free_mib) {
        second.push(Segment::parts(60, " · ", free));
    }
    let mut lines = vec![line(first), line(second)];
    // The model last asked for is a record, not what is on the card: apart, and not loaded.
    if let Some(key) = &lent.last_requested {
        lines.push(line(vec![last_requested(vm, key, theme)]));
    }
    lines
}

/// "last requested: Example 27B · not loaded": the model a lent card was last asked for, by the
/// name the model list gives it (its key when the list has none).
fn last_requested(vm: &ViewModel, key: &str, theme: &Theme) -> Segment {
    let name = vm
        .all_models
        .iter()
        .find(|row| row.key == key)
        .map_or_else(|| key.to_string(), |row| row.name.clone());
    Segment::parts(
        70,
        "  ",
        vec![
            ("last requested: ".to_string(), theme.label),
            (name, theme.value),
            (" · not loaded".to_string(), theme.label),
        ],
    )
}

// ---- crashed ----------------------------------------------------------------------------------

fn crashed(vm: &ViewModel, crash: &Crash, theme: &Theme) -> Vec<Line> {
    let name = crash.model.as_deref().map(|key| {
        vm.all_models
            .iter()
            .find(|row| row.key == key)
            .map_or_else(|| key.to_string(), |row| row.name.clone())
    });
    let first = vec![text(
        90,
        "  ",
        if crash.reload_on_request {
            "the engine stopped · the next request reloads it"
        } else {
            "the model stopped and stays stopped"
        },
        theme.danger,
    )];
    let mut detail = Vec::new();
    if let Some(name) = name {
        detail.push(text(90, "", name, theme.value));
    }
    if let Some(reason) = &crash.reason {
        detail.push(text(80, " · ", reason.clone(), theme.label));
    }
    if let Some(exit) = &crash.exit {
        detail.push(text(85, " · ", exit.clone(), theme.value));
    }
    if let Some(at) = crash.at_ms {
        detail.push(text(
            60,
            " · ",
            derive::time_of_day(at, vm.now_ms),
            theme.label,
        ));
    }
    let keys = vec![
        key_hint(95, "", "R", "restart", theme),
        key_hint(90, "  ", "d", "logs", theme),
    ];
    let mut lines = vec![line(first)];
    if !detail.is_empty() {
        lines.push(line(detail));
    }
    lines.push(line(keys));
    lines
}

/// A key letter in the accent colour and what it does.
fn key_hint(priority: u8, lead: &'static str, key: &str, what: &str, theme: &Theme) -> Segment {
    Segment::parts(
        priority,
        lead,
        vec![
            (key.to_string(), theme.accent),
            (format!(" {what}"), theme.label),
        ],
    )
}

// ---- loading ----------------------------------------------------------------------------------

/// The steps of a start or a switch: what it says while it is going on and once it is done.
const STEPS: [(&str, &str); 6] = [
    ("saving cache", "cache saved"),
    ("stopping", "stopped"),
    ("starting", "started"),
    ("loading weights", "weights loaded"),
    ("warmup", "warmed up"),
    ("ready", "ready"),
];

/// Where the load has got to: the step, and what it says when it is not the step's own words.
/// The daemon's transition phase comes first; its startup state only tells once the switch has
/// got as far as the model's own process.
fn current_step(loading: &Loading) -> (usize, &'static str) {
    let own = |step: usize| (step, STEPS[step].0);
    match loading.transition_phase {
        Some(TransitionPhase::SavingCache) => own(0),
        Some(TransitionPhase::Stopping | TransitionPhase::ReleasingGpu) => own(1),
        Some(TransitionPhase::Spawning) => own(2),
        Some(TransitionPhase::RestoringCache) => (4, "restoring cache"),
        // A phase or a startup state this build has no name for is said so, not guessed. The
        // step stays where the model's own process is, which is all that is known.
        Some(TransitionPhase::Unknown) => (3, "unknown"),
        _ => match loading.state {
            Some(StartupState::MainLoop) => own(4),
            Some(StartupState::RestoringCache) => (4, "restoring cache"),
            Some(StartupState::Failed) => (3, "startup failed"),
            Some(StartupState::Unknown) => (3, "unknown"),
            _ => own(3),
        },
    }
}

/// Whether the model being started has begun its own startup: until the switch has got as far
/// as loading, the daemon's startup figures (elapsed time, progress) are still the outgoing
/// model's, frozen at where it stopped.
pub(super) fn own_startup(loading: &Loading) -> bool {
    !matches!(
        loading.transition_phase,
        Some(
            TransitionPhase::SavingCache
                | TransitionPhase::Stopping
                | TransitionPhase::ReleasingGpu
                | TransitionPhase::Spawning
        )
    )
}

fn loading_lines(loading: &Loading, bounds: (u16, u16), theme: &Theme) -> Vec<Line> {
    let (current, doing) = current_step(loading);
    let mut first = vec![text(90, "  ", doing, theme.value)];
    if let Some(elapsed) = loading.elapsed_ms.filter(|_| own_startup(loading)) {
        let mut parts = reading(theme, Family::Time, &derive::secs(elapsed as f64 / 1000.0));
        parts.push((" elapsed".to_string(), theme.label));
        first.push(Segment::parts(70, " · ", parts));
    }

    // One finished step before the current one, then the rest.
    let from = current.saturating_sub(1);
    let steps = STEPS[from..]
        .iter()
        .enumerate()
        .map(|(offset, (going, done))| {
            let index = from + offset;
            match index.cmp(&current) {
                std::cmp::Ordering::Less => text(
                    priority_below(60, index),
                    if offset == 0 { "" } else { " " },
                    format!("✓ {done}"),
                    theme.label,
                ),
                std::cmp::Ordering::Equal => text(
                    100,
                    if offset == 0 { "" } else { " " },
                    format!("▸ {doing}"),
                    theme.value,
                ),
                std::cmp::Ordering::Greater => text(
                    priority_below(50, index),
                    " · ",
                    (*going).to_string(),
                    theme.label,
                ),
            }
        })
        .collect();
    let mut lines = vec![line(first), line(steps)];

    if let Some(progress) = loading.progress.as_ref().filter(|_| own_startup(loading))
        && let (Some(vram), Some(expected)) = (progress.vram_mib, progress.expected_mib)
        && expected > 0
    {
        lines.push(weights_line(
            loading,
            vram,
            expected,
            progress.read_bytes_per_s,
            theme,
        ));
    }
    if let Some(error) = &loading.error {
        let room = usize::from(bounds.1.saturating_sub(bounds.0)).saturating_sub("error ".len());
        let shown = fit_words(error.lines().next().unwrap_or_default(), room);
        if !shown.is_empty() {
            lines.push(line(vec![
                text(90, "", "error ", theme.label),
                text(90, "", shown, theme.danger),
            ]));
        }
    }
    lines
}

/// The weights progress: a gauge of the VRAM the model holds against its recorded peak, with
/// the amounts, the time left and the disk's read rate. A read rate near zero is normal when
/// the weights come from the page cache, so it is shown only when there is one to show, and
/// never called a stall.
fn weights_line(
    loading: &Loading,
    vram: u64,
    expected: u64,
    read_rate: Option<u64>,
    theme: &Theme,
) -> Line {
    let ratio = (vram as f64 / expected as f64).clamp(0.0, 1.0);
    let gpu = theme.family(Family::Gpu);
    let left = vec![Segment::parts(
        100,
        "",
        vec![
            (derive::gib(vram), gpu),
            (" / ".to_string(), theme.label),
            (derive::gib(expected), gpu),
            (" GiB".to_string(), theme.label),
            (format!(" · {:.0} %", ratio * 100.0), theme.label),
        ],
    )];
    let mut right = Vec::new();
    let eta = loading
        .elapsed_ms
        .and_then(|elapsed| derive::load_eta_s(elapsed, vram, expected))
        .filter(|seconds| *seconds > 0.0);
    if let Some(seconds) = eta {
        right.push(pair_of(
            80,
            "   ",
            "ETA",
            theme,
            (Family::Time, &derive::secs(seconds)),
        ));
    }
    if let Some(rate) = read_rate.filter(|rate| *rate >= MIN_READ_RATE) {
        right.push(pair(60, "  ", "read", derive::bytes_per_s(rate), theme));
    }
    Line {
        gauge: Some(("weights", ratio)),
        left,
        right,
    }
}

// ---- idle -------------------------------------------------------------------------------------

fn idle(cockpit: &Cockpit) -> Vec<Line> {
    let (theme, vm) = (&cockpit.theme, &cockpit.vm);
    let Some(last) = &vm.last_model else {
        return vec![line(vec![text(90, "  ", "no model on disk", theme.label)])];
    };
    // The model Enter loads: the one the ▸ was moved to, else the one used last.
    let chosen = cockpit
        .idle_choice()
        .and_then(|key| vm.models.iter().find(|row| row.key == key));
    let mut lines = vec![line(vec![text(
        90,
        "  ",
        match chosen {
            Some(row) => format!("⏎ load {}", row.name),
            None => format!("⏎ load last model {}", last.name),
        },
        theme.value,
    )])];
    lines.extend(model_table(cockpit));
    lines
}

/// The on-disk models as a table: a header row and a row each, the one idle would load
/// pointed at.
fn model_table(cockpit: &Cockpit) -> Vec<Line> {
    let vm = &cockpit.vm;
    let rows: Vec<&PickerRow> = vm.models.iter().collect();
    let pointer = cockpit.idle_pointer();
    picker::table(cockpit, &rows, pointer.as_deref())
        .into_iter()
        .map(line)
        .collect()
}

// ---- a request, or the last one ---------------------------------------------------------------

/// The big number and the words under it.
struct Number {
    text: String,
    style: Style,
    /// Two rows of caption beside the digits: the unit, and what the number is.
    caption: [&'static str; 2],
}

/// One row beside or under the number.
enum Row {
    /// A gauge, its value and the details that sit right of it.
    Gauge {
        label: &'static str,
        ratio: f64,
        value: Vec<Segment>,
        details: Vec<Segment>,
    },
    /// Plain text where the labels begin.
    Note(Segment),
    /// Plain text at the section's left edge, under its heading, at every width: the rows the
    /// gateway's figures take when the engine has none of its own (P1).
    Figure(Segment),
}

struct Live {
    heading: Vec<Segment>,
    heading_right: Vec<Segment>,
    number: Option<Number>,
    rows: Vec<Row>,
}

fn live(buffer: &mut Buffer, area: Rect, cockpit: &Cockpit, narrow: bool) {
    let theme = &cockpit.theme;
    let content = live_content(cockpit);
    let x1 = right_edge(area);
    put_sides(
        buffer,
        area.y,
        (area.x + INDENT, x1),
        (content.heading, content.heading_right),
        theme.label,
    );
    if !narrow && area.height > BigDigits::ROWS {
        wide_rows(buffer, area, theme, content.number.as_ref(), content.rows);
    } else {
        narrow_rows(buffer, area, theme, content.number, content.rows);
    }
}

/// How wide a gauge may be in a row of `available` columns whose text takes `value_width`, and
/// what the details would like.
fn gauge_width(available: u16, value_width: usize, details: u16, min: u16, max: u16) -> u16 {
    let text = saturating_u16_from_usize(value_width);
    available
        .saturating_sub(1)
        .saturating_sub(text)
        .saturating_sub(2)
        .saturating_sub(details)
        .clamp(min, max)
        .min(available)
}

fn widest_value(rows: &[Row]) -> usize {
    rows.iter()
        .filter_map(|row| match row {
            Row::Gauge { value, .. } => Some(natural_width(value)),
            Row::Note(_) | Row::Figure(_) => None,
        })
        .max()
        .unwrap_or(0)
}

/// Where a gauge row sits: its row, the column its label ends at, and the gauge's column and
/// width. `x1` clips the label and the gauge.
struct GaugeSlot {
    y: u16,
    label_end: u16,
    gauge_x: u16,
    width: u16,
    x1: u16,
}

impl GaugeSlot {
    /// The column the row's values start at: a space after the gauge.
    fn values_x(&self) -> u16 {
        self.gauge_x + self.width + 1
    }
}

/// A gauge row's label, right-aligned to end at the slot's label column, and its bar.
fn put_gauge(buffer: &mut Buffer, slot: &GaugeSlot, label: &str, ratio: f64, theme: &Theme) {
    let label_x = slot
        .label_end
        .saturating_sub(saturating_u16_from_usize(width_of(label)));
    put(
        buffer,
        At {
            x: label_x,
            y: slot.y,
            right: slot.x1,
        },
        label,
        theme.label,
    );
    let width = slot.width.min(slot.x1.saturating_sub(slot.gauge_x));
    Gauge8 {
        ratio,
        fill: theme.accent,
        track: theme.track,
    }
    .render(Rect::new(slot.gauge_x, slot.y, width, 1), buffer);
}

fn wide_rows(
    buffer: &mut Buffer,
    area: Rect,
    theme: &Theme,
    number: Option<&Number>,
    rows: Vec<Row>,
) {
    let x1 = right_edge(area);
    if let Some(number) = number {
        put_number(buffer, area, number, theme);
    }
    let shift = if area.width < COMPACT_WIDTH {
        COMPACT_SHIFT
    } else {
        0
    };
    let label_end = LABEL_END - shift;
    let gauge_x = area.x + label_end + 1;
    let available = x1.saturating_sub(gauge_x);
    let width = gauge_width(
        available,
        widest_value(&rows),
        DETAILS_RESERVE,
        MIN_GAUGE,
        MAX_GAUGE,
    );
    let (note_x, figure_x) = (area.x + label_end - LABEL_WIDTH, area.x + INDENT);
    for (offset, row) in rows.into_iter().enumerate() {
        let y = area.y + 1 + saturating_u16_from_usize(offset);
        if y >= area.bottom() {
            break;
        }
        match row {
            Row::Gauge {
                label,
                ratio,
                value,
                details,
            } => {
                let slot = GaugeSlot {
                    y,
                    label_end: area.x + label_end,
                    gauge_x,
                    width,
                    x1,
                };
                put_gauge(buffer, &slot, label, ratio, theme);
                put_sides(
                    buffer,
                    y,
                    (slot.values_x(), x1),
                    (value, details),
                    theme.label,
                );
            }
            Row::Note(segment) => put_note(buffer, y, (note_x, x1), segment, theme),
            Row::Figure(segment) => put_note(buffer, y, (figure_x, x1), segment, theme),
        }
    }
}

/// One plain row of the section: `segment` between the columns `x0` and `x1`.
fn put_note(buffer: &mut Buffer, y: u16, (x0, x1): (u16, u16), segment: Segment, theme: &Theme) {
    put_sides(
        buffer,
        y,
        (x0, x1),
        (vec![segment], Vec::new()),
        theme.label,
    );
}

/// The big number at the left of the wide NOW section, with its two caption lines beside it.
fn put_number(buffer: &mut Buffer, area: Rect, number: &Number, theme: &Theme) {
    let width = BigDigits::width_for(&number.text).min(area.width.saturating_sub(DIGITS_X + 1));
    let digits = Rect::new(area.x + DIGITS_X, area.y + 1, width, BigDigits::ROWS);
    BigDigits {
        text: &number.text,
        style: number.style,
    }
    .render(digits, buffer);
    for (offset, caption) in number.caption.iter().enumerate() {
        put_sides(
            buffer,
            area.y + 1 + saturating_u16_from_usize(offset),
            (area.x + CAPTION_X, right_edge(area)),
            (vec![text(100, "", *caption, theme.label)], Vec::new()),
            theme.label,
        );
    }
}

fn narrow_rows(
    buffer: &mut Buffer,
    area: Rect,
    theme: &Theme,
    number: Option<Number>,
    rows: Vec<Row>,
) {
    let x0 = area.x + INDENT;
    let x1 = right_edge(area);
    let mut y = area.y + 1;
    if let Some(number) = number {
        put_number_line(buffer, At::row((x0, x1), y), number, theme);
        y += 1;
    }
    let gauge_x = x0 + LABEL_WIDTH + 1;
    let available = x1.saturating_sub(gauge_x);
    let width = gauge_width(available, widest_value(&rows), 0, MIN_GAUGE, 24);
    let mut wrapped: Vec<Segment> = Vec::new();
    for row in rows {
        if y >= area.bottom() {
            break;
        }
        match row {
            Row::Gauge {
                label,
                ratio,
                value,
                details,
            } => {
                let slot = GaugeSlot {
                    y,
                    label_end: x0 + LABEL_WIDTH,
                    gauge_x,
                    width,
                    x1,
                };
                put_gauge(buffer, &slot, label, ratio, theme);
                put_sides(
                    buffer,
                    y,
                    (slot.values_x(), x1),
                    (value, Vec::new()),
                    theme.label,
                );
                wrapped.extend(details);
            }
            Row::Note(segment) | Row::Figure(segment) => {
                put_note(buffer, y, (x0, x1), segment, theme);
            }
        }
        y += 1;
    }
    // The right-hand details wrap onto a line of their own.
    if y < area.bottom() && !wrapped.is_empty() {
        for segment in &mut wrapped {
            segment.lead = " · ";
        }
        put_sides(buffer, y, (x0, x1), (wrapped, Vec::new()), theme.label);
    }
}

/// The big number of the narrow NOW section as one line: the digits in bold, then its captions.
fn put_number_line(buffer: &mut Buffer, at: At, number: Number, theme: &Theme) {
    let (x0, x1, y) = (at.x, at.right, at.y);
    let [unit, what] = number.caption;
    put_sides(
        buffer,
        y,
        (x0, x1),
        (
            vec![
                text(
                    100,
                    "",
                    number.text,
                    number.style.add_modifier(Modifier::BOLD),
                ),
                text(100, "  ", unit, theme.label),
                text(90, " ", what, theme.label),
            ],
            Vec::new(),
        ),
        theme.label,
    );
}

fn live_word(live: &NowLive) -> &'static str {
    match live.phase {
        LivePhase::Queued => "queued",
        LivePhase::Prefill => "reading the prompt",
        LivePhase::Decode => "decoding",
        LivePhase::Processing => "working",
    }
}

fn live_content(cockpit: &Cockpit) -> Live {
    let (theme, vm) = (&cockpit.theme, &cockpit.vm);
    match &vm.phase {
        Phase::Running(live) => running(vm, live, &cockpit.gauge, theme),
        _ => ready(cockpit),
    }
}

fn last_summary(request: &RecentRow, vm: &ViewModel, theme: &Theme) -> Vec<Segment> {
    let mut summary = vec![
        text(50, "   ", "last request", theme.label),
        text(
            45,
            " ",
            derive::time_of_day(request.ended_ms, vm.now_ms),
            theme.value,
        ),
    ];
    if let Some(ttft) = request.ttft_ms {
        summary.push(pair_of(
            40,
            " · ",
            "first token",
            theme,
            (Family::Time, &derive::secs(ttft as f64 / 1000.0)),
        ));
    }
    let mut total = reading(
        theme,
        Family::Time,
        &derive::secs(request.duration_ms as f64 / 1000.0),
    );
    total.push((" total".to_string(), theme.label));
    summary.push(Segment::parts(35, " · ", total));
    summary
}

fn ready(cockpit: &Cockpit) -> Live {
    let (vm, theme) = (&cockpit.vm, &cockpit.theme);
    let last = vm.recent.first();
    let waiting =
        gateway::busy_note(vm).unwrap_or_else(|| "ready · waiting for requests".to_string());
    let heading = vec![heading(theme, "NOW"), text(90, "  ", waiting, theme.label)];
    let mut rows = Vec::new();
    if let Some(last) = last {
        let mut prompt = vec![("prompt ".to_string(), theme.label)];
        prompt.extend(quantity(
            theme,
            Family::Tokens,
            derive::grouped(last.prompt_tokens),
            " tok",
        ));
        if let Some(pct) = derive::cache_pct(last.cached_tokens, last.prompt_tokens) {
            prompt.push((" · ".to_string(), theme.label));
            prompt.extend(quantity(
                theme,
                Family::Cache,
                format!("{pct:.0}"),
                " % cached",
            ));
        }
        rows.push(Row::Note(Segment::parts(90, "", prompt)));
        let mut output = vec![("output ".to_string(), theme.label)];
        output.extend(quantity(
            theme,
            Family::Tokens,
            derive::grouped(last.output_tokens),
            " tok",
        ));
        if let Some(tps) = last.decode_tps {
            output.push((" · ".to_string(), theme.label));
            output.extend(quantity(theme, Family::Speed, derive::rate(tps), " t/s"));
        }
        rows.push(Row::Note(Segment::parts(90, "", output)));
    }
    // The engine reports no request of its own: the rows it leaves empty are the port's to
    // fill, with the figures it counted for this model (U3).
    if rows.is_empty() {
        rows.extend(
            gateway::figure_rows(cockpit, theme)
                .into_iter()
                .map(Row::Figure),
        );
    }
    Live {
        heading,
        heading_right: last.map_or_else(Vec::new, |last| last_summary(last, vm, theme)),
        number: last.and_then(|last| last.decode_tps).map(|tps| Number {
            text: derive::rate(tps),
            style: theme.label,
            caption: ["tok/s", "last decode"],
        }),
        rows,
    }
}

fn running(vm: &ViewModel, live: &NowLive, gauge: &Gauge, theme: &Theme) -> Live {
    let mut heading = vec![
        heading(theme, "NOW"),
        text(90, "  ", live_word(live), theme.value),
    ];
    if let Some(slot) = live.slot {
        heading.push(text(55, " · ", format!("slot {slot}"), theme.label));
    }
    if let Some(task) = live.task {
        heading.push(text(50, " · ", format!("task {task}"), theme.label));
    }
    // A backend with slots has the gauges and no room in the rows for the last request; one
    // without says it there (see `note_rows`), so it is not said twice.
    let ttft = vm.recent.first().and_then(|last| last.ttft_ms);
    if let (Some(ttft), true) = (ttft, live.prompt_total.is_some()) {
        heading.push(pair_of(
            30,
            " · ",
            "last first token",
            theme,
            (Family::Time, &derive::secs(ttft as f64 / 1000.0)),
        ));
    }
    let queue = match (live.processing, live.queued) {
        (Some(running), Some(queued)) => Some(format!("{running} running · {queued} queued")),
        (Some(running), None) => Some(format!("{running} running")),
        (None, Some(queued)) => Some(format!("{queued} queued")),
        (None, None) => None,
    };
    let heading_right = queue
        .map(|queue| vec![text(60, "   ", queue, theme.label)])
        .unwrap_or_default();

    // The gauge's number is the one on its way to the reading, so the digits move between
    // snapshots.
    let number = live.big_number().map(|reading| Number {
        text: derive::rate(gauge.display(Some(reading)).unwrap_or(reading.1)),
        style: theme.accent,
        caption: ["tok/s", reading.0.caption()],
    });

    let rows = if live.prompt_total.is_some() {
        gauge_rows(live, theme)
    } else {
        note_rows(vm, live, theme)
    };
    Live {
        heading,
        heading_right,
        number,
        rows,
    }
}

/// The prompt, output and context gauges of a request a backend with slots reports.
fn gauge_rows(live: &NowLive, theme: &Theme) -> Vec<Row> {
    [
        prompt_gauge(live, theme),
        output_gauge(live, theme),
        context_gauge(live, theme),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn prompt_gauge(live: &NowLive, theme: &Theme) -> Option<Row> {
    let (done, total) = live.prompt_done.zip(live.prompt_total)?;
    let reading = live.phase == LivePhase::Prefill && done < total;
    let tokens = theme.family(Family::Tokens);
    let value = if reading {
        vec![
            (derive::grouped(done), tokens),
            (" / ".to_string(), theme.label),
            (derive::grouped(total), tokens),
            (" tok".to_string(), theme.label),
        ]
    } else {
        quantity(theme, Family::Tokens, derive::grouped(total), " tok")
    };
    let mut details = Vec::new();
    if reading
        && let Some(eta) = live
            .prompt_tps
            .and_then(|tps| derive::prefill_eta_s(total, done, tps))
    {
        details.push(pair_of(
            80,
            "   ",
            "ETA",
            theme,
            (Family::Time, &derive::secs(eta)),
        ));
    }
    if let Some(cached) = live
        .prompt_cached
        .and_then(|cached| derive::cache_pct(cached, total))
    {
        details.push(Segment::parts(
            70,
            " · ",
            quantity(theme, Family::Cache, format!("{cached:.0}"), " % cached"),
        ));
    }
    match (live.prompt_tps, live.avg_prompt_tps) {
        (Some(tps), _) => details.push(Segment::parts(
            50,
            " · ",
            quantity(theme, Family::Speed, derive::rate(tps), " tok/s"),
        )),
        (None, Some(avg)) => details.push(Segment::parts(
            50,
            " · ",
            quantity(theme, Family::Speed, derive::rate(avg), " tok/s avg"),
        )),
        (None, None) => {}
    }
    Some(Row::Gauge {
        label: "prompt",
        ratio: if reading {
            done as f64 / total.max(1) as f64
        } else {
            1.0
        },
        value: vec![Segment::parts(100, "", value)],
        details,
    })
}

fn output_gauge(live: &NowLive, theme: &Theme) -> Option<Row> {
    let generated = live.output_generated?;
    let cap = live
        .output_remaining
        .map(|remaining| generated.saturating_add(remaining));
    let tokens = theme.family(Family::Tokens);
    let value = match cap {
        Some(cap) => vec![
            (derive::grouped(generated), tokens),
            (" / ".to_string(), theme.label),
            (derive::grouped(cap), tokens),
        ],
        None => quantity(theme, Family::Tokens, derive::grouped(generated), " tok"),
    };
    let rate = live.decode_tps.or(live.avg_decode_tps);
    let mut details = Vec::new();
    if let Some(seconds) =
        rate.and_then(|rate| derive::decode_done_in_s(live.output_remaining, rate))
    {
        details.push(pair_of(
            60,
            "   ",
            "done in ≤",
            theme,
            (Family::Time, &derive::secs(seconds)),
        ));
    }
    Some(Row::Gauge {
        label: "output",
        ratio: cap.map_or(0.0, |cap| generated as f64 / cap.max(1) as f64),
        value: vec![Segment::parts(100, "", value)],
        details,
    })
}

fn context_gauge(live: &NowLive, theme: &Theme) -> Option<Row> {
    let (used, max) = live.context_used.zip(live.context_max)?;
    if max == 0 {
        return None;
    }
    let ratio = used as f64 / max as f64;
    let mut details = Vec::new();
    if let Some(accept) = live.draft_accept_pct {
        details.push(pair_of(
            60,
            "   ",
            "draft accept",
            theme,
            (Family::Speed, &format!("{accept:.0} %")),
        ));
    }
    let tokens = theme.family(Family::Tokens);
    Some(Row::Gauge {
        label: "context",
        ratio,
        value: vec![Segment::parts(
            100,
            "",
            vec![
                (derive::compact(used), tokens),
                (" / ".to_string(), theme.label),
                (derive::compact(max), tokens),
                (format!(" · {:.0} %", ratio * 100.0), theme.label),
            ],
        )],
        details,
    })
}

/// What a backend without slots can say about a request: the draft acceptance and the last
/// request's first token, labelled as the last request's.
fn note_rows(vm: &ViewModel, live: &NowLive, theme: &Theme) -> Vec<Row> {
    let mut rows = Vec::new();
    if let Some(accept) = live.draft_accept_pct {
        rows.push(Row::Note(pair_of(
            90,
            "",
            "draft accept",
            theme,
            (Family::Speed, &format!("{accept:.0} %")),
        )));
    }
    if let Some(last) = vm.recent.first() {
        let mut parts = vec![("last request ".to_string(), theme.label)];
        if let Some(ttft) = last.ttft_ms {
            parts.push(("first token ".to_string(), theme.label));
            parts.extend(reading(
                theme,
                Family::Time,
                &derive::secs(ttft as f64 / 1000.0),
            ));
            parts.push((" · ".to_string(), theme.label));
        }
        parts.extend(reading(
            theme,
            Family::Time,
            &derive::secs(last.duration_ms as f64 / 1000.0),
        ));
        parts.push((" total".to_string(), theme.label));
        rows.push(Row::Note(Segment::parts(80, "", parts)));
    }
    rows
}
