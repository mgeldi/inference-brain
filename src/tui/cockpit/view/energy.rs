//! The energy pop-up: what the CPU and the GPU used, and what it cost, by period. The figures
//! are the daemon's (its history answer, priced at its tariff); the view only formats and
//! fits them, and says where a source is missing.

use super::{Segment, frame, natural_width, popup_rect, put_sides, right_cell, text};
use crate::protocol::energy::{BucketDto, EnergyHistoryDto, OwnerDto, OwnerKind, SourcesDto, Step};
use crate::tui::cockpit::derive::{self, civil_from_days};
use crate::tui::cockpit::energy::EnergyPeriod;
use crate::tui::cockpit::state::Cockpit;
use crate::tui::cockpit::theme::Theme;
use crate::tui::{EnergyAnswer, Fetch};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;

/// The columns the bar of a bucket row may use.
const BAR_WIDTH: usize = 15;
/// The columns of a bucket label (`Mon 13 Oct`, `13:00`).
const LABEL_WIDTH: usize = 10;
/// The columns of an owner's name.
const NAME_WIDTH: usize = 20;
/// The money and the energy columns of the bucket and owner rows.
const CELL_WIDTH: usize = 9;
/// The percentage column of the owner rows.
const PERCENT_WIDTH: usize = 6;
/// The hours column of the owner rows.
const HOURS_WIDTH: usize = 8;
/// The pop-up is at least this wide.
const MIN_WIDTH: usize = 52;
/// Rows the pop-up spends besides the buckets: the tab row and a blank row.
const CHROME_ROWS: usize = 2;

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

fn blank() -> Vec<Segment> {
    vec![text(100, "", "", Style::default())]
}

fn heading(words: &str, theme: &Theme) -> Vec<Segment> {
    vec![text(100, "", words, theme.label)]
}

/// The pop-up for the energy of a period.
pub(super) fn render(buffer: &mut Buffer, area: Rect, cockpit: &Cockpit, period: EnergyPeriod) {
    let theme = &cockpit.theme;
    let (before, buckets, after) = content(cockpit, period, theme);
    let tabs = tab_segments(period, theme);
    let mut wide = MIN_WIDTH.max(natural_width(&tabs));
    for line in before.iter().chain(buckets.iter()).chain(after.iter()) {
        wide = wide.max(natural_width(line));
    }
    let rect = popup_rect(
        area,
        wide + 6,
        before.len() + after.len() + buckets.len() + CHROME_ROWS + 2,
    );
    let inner = frame(buffer, rect, theme, "Energy");
    if inner.height < 2 || inner.width < 12 {
        return;
    }
    let bounds = (inner.x + 2, inner.right() - 2);
    put_sides(buffer, inner.y, bounds, (tabs, Vec::new()), theme.label);
    // The buckets scroll; the summary and the owners stay.
    let visible = usize::from(inner.height)
        .saturating_sub(1)
        .saturating_sub(before.len())
        .saturating_sub(after.len())
        .max(1);
    let offset = cockpit.energy_scroll.min(buckets.len().saturating_sub(1));
    let mut y = inner.y + 1;
    let lines = before
        .into_iter()
        .chain(buckets.into_iter().skip(offset).take(visible))
        .chain(after);
    for line in lines {
        if y < inner.bottom() - 1 {
            put_sides(buffer, y, bounds, (line, Vec::new()), theme.label);
            y = y.saturating_add(1);
        }
    }
}

/// The pop-up's content: a sentence for a daemon that keeps no energy at all, words while the
/// answer for the open period is not there yet, the answer when it is.
fn content(cockpit: &Cockpit, period: EnergyPeriod, theme: &Theme) -> Lines {
    let loading = || {
        (
            vec![vec![text(100, "", "loading the history…", theme.label)]],
            Vec::new(),
            Vec::new(),
        )
    };
    // A daemon without an energy component keeps no history and takes no price: one sentence
    // stands where the answer would be, and nothing is fetched for it.
    if cockpit.vm.energy.is_none() {
        return (
            vec![vec![text(
                100,
                "",
                "this background service keeps no energy history yet",
                theme.label,
            )]],
            Vec::new(),
            Vec::new(),
        );
    }
    match &cockpit.vm.energy_history {
        // An answer of another range or step is the previous period's answer: until the
        // fetch for this one returns, it is no answer at all.
        Fetch::NotFetched => loading(),
        Fetch::Loaded(answer) if stale(answer, period, cockpit.vm.now_ms) => loading(),
        Fetch::Failed(words) => (
            vec![vec![text(100, "", failure(words), theme.label)]],
            Vec::new(),
            Vec::new(),
        ),
        Fetch::Unreadable(_) => (
            vec![vec![text(
                100,
                "",
                "the history answer was not readable",
                theme.label,
            )]],
            Vec::new(),
            Vec::new(),
        ),
        Fetch::Loaded(answer) => body(period, &answer.history, theme),
    }
}

/// The tab row of the periods: the words and whether the tab is the open one.
fn period_tabs(period: EnergyPeriod) -> [(&'static str, bool); 5] {
    [
        ("today", period == EnergyPeriod::Today),
        ("7 days", period == EnergyPeriod::Days7),
        ("30 days", period == EnergyPeriod::Days30),
        ("this month", period == EnergyPeriod::ThisMonth),
        ("last month", period == EnergyPeriod::LastMonth),
    ]
}

/// The tab row as segments, so that when the pop-up is narrow the far periods drop whole and
/// the open period with its neighbours stays.
fn tab_segments(period: EnergyPeriod, theme: &Theme) -> Vec<Segment> {
    let (prev, next) = (period.prev().label(), period.next().label());
    period_tabs(period)
        .into_iter()
        .map(|(name, open)| {
            let (glyph, style) = if open {
                (
                    "▸ ",
                    theme.accent.add_modifier(ratatui::style::Modifier::BOLD),
                )
            } else {
                ("· ", theme.label)
            };
            let priority = if open {
                100
            } else if name == next {
                90
            } else if name == prev {
                85
            } else {
                70
            };
            text(priority, "    ", format!("{glyph}{name}"), style)
        })
        .collect()
}

/// Whether a stored answer is not this period's: the answer was fetched for the query that
/// rides with it, and that query is compared against the open period's. The daemon's own
/// bounds play no part in the test — it answers an open period with the end aligned up to
/// the step, so the answer's `to_ms` is not the `to_ms` it was asked for. The same period a
/// moment ago is still its answer while the refetch for this minute runs: only its open end
/// moved, by a minute or two, so the figures stay on the screen instead of a loading line.
fn stale(answer: &EnergyAnswer, period: EnergyPeriod, now_ms: u64) -> bool {
    let expected = period.query(now_ms, crate::platform::local_offset);
    let asked = &answer.asked;
    asked.from_ms != expected.from_ms
        || asked.step != expected.step
        || asked.to_ms > expected.to_ms
        || expected.to_ms - asked.to_ms > STILL_CURRENT_MS
}

/// How far the open end of an answer may lag the open period's and still be shown: the
/// minute roll plus a slow refetch.
const STILL_CURRENT_MS: u64 = 2 * 60_000;

/// A failed read in the overlay's own words: the client's status line carries the daemon's
/// body, which is not for the screen.
fn failure(words: &str) -> String {
    let code = words
        .strip_prefix("HTTP ")
        .and_then(|rest| rest.split_once(':').map(|(code, _)| code))
        .filter(|code| !code.is_empty() && code.chars().all(|c| c.is_ascii_digit()));
    match code {
        Some(code) => format!("the background service answered with HTTP {code}"),
        None => format!("the history could not be read: {words}"),
    }
}

/// The lines of a loaded history: the summary and the coverage up top, the buckets in the
/// middle, the owners at the bottom.
type Lines = (Vec<Vec<Segment>>, Vec<Vec<Segment>>, Vec<Vec<Segment>>);

fn body(period: EnergyPeriod, history: &EnergyHistoryDto, theme: &Theme) -> Lines {
    let mut before = vec![summary(period, history, theme)];
    if coverage_line(history) {
        before.push(coverage(history, theme));
    }
    before.extend(source_notes(&history.sources, theme));
    before.push(blank());
    before.push(heading(
        if history.step == Step::Hour {
            "per hour, total"
        } else {
            "per day, total"
        },
        theme,
    ));
    let buckets = bucket_rows(history, theme);
    let mut after = Vec::new();
    if !history.owners.is_empty() {
        after.push(blank());
        after.push(heading("by model, while loaded (estimate)", theme));
        after.extend(
            history
                .owners
                .iter()
                .map(|owner| owner_row(owner, history, theme)),
        );
    }
    (before, buckets, after)
}

/// `30 days   CPU 9.70 kWh €3.10 · GPU 29.1 kWh €9.30 · Total 38.8 kWh €12.4`: the money is
/// left out without a tariff, and a part nobody measured is a dash.
fn summary(period: EnergyPeriod, history: &EnergyHistoryDto, theme: &Theme) -> Vec<Segment> {
    let totals = &history.totals.figures;
    let currency = history.currency.as_deref();
    let part = |name: &str, wh: Option<f64>, cost: Option<f64>| -> String {
        let energy = wh.map_or_else(|| "—".to_string(), |wh| derive::energy(wh * 3_600.0));
        let money = match (cost, currency) {
            (Some(cost), Some(currency)) => Some(derive::money(cost, currency)),
            _ => None,
        };
        match money {
            Some(money) => format!("{name} {energy} {money}"),
            None => format!("{name} {energy}"),
        }
    };
    // The total is what the owner asked for by default, so it is what the line keeps first
    // after the label; the parts fall away one by one.
    vec![
        text(100, "", period.label(), theme.label).at_least(10),
        text(
            80,
            "  ",
            part("CPU", totals.cpu_wh, totals.cpu_cost),
            theme.value,
        ),
        text(
            70,
            "  ",
            part("GPU", totals.gpu_wh, totals.gpu_cost),
            theme.value,
        ),
        text(
            90,
            "  ",
            part("Total", totals.total_wh, totals.total_cost),
            theme.value,
        ),
    ]
}

/// Whether the coverage line is worth a row: the recorded time is well short of the span.
fn coverage_line(history: &EnergyHistoryDto) -> bool {
    let totals = &history.totals;
    totals.figures.recorded_s * 100 < totals.span_s * 99
}

/// `measured 21 d 4 h of 30 d · price €0.32/kWh`: the price is the period's own (its `prices`
/// steps, not the tariff in force now), left out without a tariff.
fn coverage(history: &EnergyHistoryDto, theme: &Theme) -> Vec<Segment> {
    let totals = &history.totals;
    let words = format!(
        "measured {} of {}",
        days_hours(totals.figures.recorded_s),
        days_hours(totals.span_s)
    );
    let mut line = vec![text(100, "", words, theme.label)];
    if let Some(words) = price_words(history) {
        line.push(text(80, " · ", words, theme.label));
    }
    line
}

/// The price in force over the period, from the period's own price steps: one price that
/// stood from the period's start is plain, one that began in the period says when, and a
/// period that saw a change names both ends. No tariff, no price.
fn price_words(history: &EnergyHistoryDto) -> Option<String> {
    let prices = &history.prices;
    let currency = history.currency.as_deref()?;
    let (first, last) = (prices.first()?, prices.last()?);
    let since = if first.from_ms > history.from_ms {
        format!(
            " since {}",
            derive::relative_day(first.from_ms, history.now_ms)
        )
    } else {
        String::new()
    };
    if prices.len() == 1 || first.per_kwh == last.per_kwh {
        Some(format!(
            "price {}/kWh{since}",
            derive::price(first.per_kwh, currency)
        ))
    } else {
        let low = prices
            .iter()
            .map(|step| step.per_kwh)
            .fold(f64::INFINITY, f64::min);
        let high = prices
            .iter()
            .map(|step| step.per_kwh)
            .fold(f64::NEG_INFINITY, f64::max);
        Some(format!(
            "price from {} to {}/kWh{since}",
            derive::price(low, currency),
            derive::price(high, currency)
        ))
    }
}

/// `21 d 4 h`, `4 h`, `30 d 0 h`.
fn days_hours(s: u64) -> String {
    let days = s / 86_400;
    let hours = s / 3_600 % 24;
    if days > 0 {
        format!("{days} d {hours} h")
    } else {
        format!("{hours} h")
    }
}

/// What the daemon does not read: one dim line per missing source.
fn source_notes(sources: &SourcesDto, theme: &Theme) -> Vec<Vec<Segment>> {
    let mut notes = Vec::new();
    if sources.cpu.is_none() {
        notes.push(vec![text(
            100,
            "",
            "this PC reports no CPU power",
            theme.label,
        )]);
    }
    if sources.gpu.is_none() {
        notes.push(vec![text(
            100,
            "",
            "this PC reports no GPU power",
            theme.label,
        )]);
    }
    notes
}

/// One line per bucket: the label, the bar scaled to the period's largest total, the cost and
/// the energy; a bucket nobody recorded is a dash and the words `not measured`. The bar goes
/// first when the terminal is narrow; the figures stay.
fn bucket_rows(history: &EnergyHistoryDto, theme: &Theme) -> Vec<Vec<Segment>> {
    let currency = history.currency.as_deref();
    let largest = history
        .buckets
        .iter()
        .map(|bucket| bucket.figures.total_wh.unwrap_or(0.0))
        .fold(0.0_f64, f64::max);
    history
        .buckets
        .iter()
        .map(|bucket| bucket_line(bucket, history.step, currency, largest, theme))
        .collect()
}

fn bucket_line(
    bucket: &BucketDto,
    step: Step,
    currency: Option<&str>,
    largest: f64,
    theme: &Theme,
) -> Vec<Segment> {
    let unmeasured = bucket.figures.recorded_s == 0;
    let fraction = if unmeasured || largest <= 0.0 {
        None
    } else {
        Some(bucket.figures.total_wh.unwrap_or(0.0) / largest)
    };
    let mut line = vec![
        text(100, "", bucket_label(bucket.start_ms, step), theme.label).at_least(LABEL_WIDTH),
        text(50, "  ", bar(fraction), theme.value),
    ];
    if unmeasured {
        line.push(text(90, "  ", "not measured", theme.label));
    } else {
        // The money the owner asked for stays before the figure it prices.
        if let (Some(cost), Some(currency)) = (bucket.figures.total_cost, currency) {
            line.push(right_cell(
                90,
                CELL_WIDTH,
                &derive::money(cost, currency),
                theme.value,
            ));
        }
        line.push(right_cell(
            80,
            CELL_WIDTH,
            &bucket
                .figures
                .total_wh
                .map_or_else(|| "—".to_string(), |wh| derive::energy(wh * 3_600.0)),
            theme.value,
        ));
    }
    line
}

/// The words of a bucket's start, at the step served: the local time of day at the hour, the
/// local date at the day.
fn bucket_label(start_ms: u64, step: Step) -> String {
    let unix_s = i64::try_from(start_ms / 1_000).unwrap_or(0);
    let local = unix_s + crate::platform::local_offset(unix_s);
    let day = local.div_euclid(86_400);
    if step == Step::Hour {
        let second = local.rem_euclid(86_400);
        return format!("{:02}:00", second / 3_600);
    }
    let (_, month, day_of_month) = civil_from_days(day);
    let weekday = WEEKDAYS[usize::try_from((day + 4).rem_euclid(7)).unwrap_or(0)];
    format!("{weekday} {day_of_month:>2} {}", MONTHS[month as usize - 1])
}

/// The bar of a bucket: full blocks, a half from a third, and a dot where nothing was used.
fn bar(fraction: Option<f64>) -> String {
    let fraction = fraction.unwrap_or(0.0).clamp(0.0, 1.0);
    let scaled = fraction * BAR_WIDTH as f64;
    // The clamp above keeps `scaled` between 0.0 and 15.0, so the saturating cast only floors.
    let full = crate::units::f64_to_usize_saturating(scaled);
    let mut chars = vec!['█'; full.min(BAR_WIDTH)];
    if full < BAR_WIDTH && scaled - full as f64 >= 0.35 {
        chars.push('▌');
    }
    if chars.is_empty() {
        chars.push('·');
    }
    chars.extend(" ".repeat(BAR_WIDTH - chars.len()).chars());
    chars.into_iter().collect()
}

/// Who had the machine: the model by its display name, else by its key, and the words for the
/// other owners.
fn owner_name(owner: &OwnerDto) -> String {
    match owner.kind {
        OwnerKind::Model => owner
            .name
            .clone()
            .or_else(|| owner.model.clone())
            .unwrap_or_else(|| "a model".to_string()),
        OwnerKind::None => "no model loaded".to_string(),
        OwnerKind::Lent => "GPU lent".to_string(),
    }
}

fn owner_row(owner: &OwnerDto, history: &EnergyHistoryDto, theme: &Theme) -> Vec<Segment> {
    let currency = history.currency.as_deref();
    let total_wh = history.totals.figures.total_wh;
    let mut line = vec![text(100, "", owner_name(owner), theme.label).at_least(NAME_WIDTH)];
    if let (Some(cost), Some(currency)) = (owner.total_cost, currency) {
        line.push(right_cell(
            85,
            CELL_WIDTH,
            &derive::money(cost, currency),
            theme.value,
        ));
    }
    if let (Some(wh), Some(total)) = (owner.total_wh, total_wh)
        && total > 0.0
    {
        line.push(right_cell(
            80,
            PERCENT_WIDTH,
            &format!("{} %", (wh / total * 100.0).round()),
            theme.value,
        ));
    }
    if owner.kind == OwnerKind::Model {
        line.push(right_cell(
            70,
            HOURS_WIDTH,
            &format!("{} h", owner.recorded_s / 3_600),
            theme.value,
        ));
    }
    line
}
#[cfg(test)]
mod tests {
    use super::super::fit_segments;
    use super::{bar, bucket_line};
    use crate::protocol::energy::{BucketDto, Step};
    use crate::tui::cockpit::theme::{Mode, Theme};

    /// The line of a measured bucket, as the view assembles it.
    fn line(total_wh: f64, cost: f64, largest: f64) -> Vec<super::Segment> {
        let value = serde_json::json!({
            "start_ms": 0,
            "end_ms": 86_400_000,
            "total_wh": total_wh,
            "total_cost": cost,
            "recorded_s": 86_400,
            "cpu_s": 0,
            "gpu_s": 86_400
        });
        let bucket: BucketDto = serde_json::from_value(value).unwrap();
        bucket_line(
            &bucket,
            Step::Day,
            Some("EUR"),
            largest,
            &Theme::new(Mode::Accent, false),
        )
    }

    /// The bar goes first when the line is short of room; next to go is the figure, never the
    /// money.
    #[test]
    fn the_bar_of_a_bucket_goes_first_when_the_line_is_narrow() {
        let line = line(585.0, 0.1872, 585.0);
        assert!(fit_segments(&line, 52).iter().all(|kept| *kept));
        let mid = fit_segments(&line, 34);
        assert!(mid[0] && !mid[1] && mid[2] && mid[3], "{mid:?}");
        let narrow = fit_segments(&line, 25);
        assert!(
            narrow[0] && !narrow[1] && narrow[2] && !narrow[3],
            "{narrow:?}"
        );
    }

    /// A measured fraction fills blocks, adds a half from a third, and nothing is a dot; the
    /// bar always takes its full column.
    #[test]
    fn the_bar_of_a_bucket_counts_its_fraction() {
        assert_eq!(bar(Some(1.0)), "███████████████");
        assert_eq!(bar(Some(0.0)), "·              ");
        assert_eq!(bar(Some(0.5)), "███████▌       ");
        assert_eq!(bar(Some(0.3)), "████▌          ");
    }
}
