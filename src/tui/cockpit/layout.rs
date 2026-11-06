//! Where each section of the main screen goes at a given terminal size (spec §2.3).
//!
//! No row is left blank while a chart can use it. Every section first gets what it needs (NOW, GPU,
//! a SPEED graph, the first rows of RECENT and EVENTS, the smallest GPU history and HOUR worth
//! drawing); RECENT then lists the rest of its ring, and what is left grows the charts (SPEED, the
//! GPU history, HOUR, in that order of weight), each up to a cap.
//!
//! Below 150 columns the sections are stacked: NOW, SPEED, HOUR, RECENT, EVENTS, the GPU history,
//! then GPU and SESSION at the bottom. The GPU history is POWER beside UTIL, or above it once each
//! has room for [`HISTORY_STACKED`] rows. SPEED is a chart whenever a model is loaded, and a
//! heading and a message otherwise.
//!
//! From 150 columns NOW sits beside GPU, and two columns follow: SPEED, HOUR and EVENTS on the
//! left, POWER, UTIL and RECENT on the right, each column growing its own charts. Without a SPEED
//! chart (no model) UTIL moves to the left column, so neither is left empty.

use crate::units::saturating_u16_from_usize;
use ratatui::layout::Rect;

/// Below this the cockpit only says the terminal is too small.
pub(crate) const MIN_WIDTH: u16 = 60;
pub(crate) const MIN_HEIGHT: u16 = 16;
/// Whether a terminal of this size is below what the cockpit can use.
pub(crate) fn is_too_small(width: u16, height: u16) -> bool {
    width < MIN_WIDTH || height < MIN_HEIGHT
}

/// From this width NOW sits beside GPU and SPEED beside RECENT.
const SIDE_BY_SIDE_WIDTH: u16 = 150;
/// Up to this width the labels shorten and the right-hand details wrap onto their own lines,
/// which needs a few more rows in NOW and GPU.
pub(crate) const NARROW_WIDTH: u16 = 90;
/// The columns between the two halves when sections sit side by side: the sections' own
/// gutters (two on each side) are what separates their text.
const COLUMN_GAP: u16 = 1;

/// Rows a section needs at least, then would like.
const NOW_MIN: u16 = 3;
const GPU_MIN: u16 = 3;
/// A heading, one graph row and the last-hour bar; without data in the window, a heading and
/// the message row.
const SPEED_MIN: u16 = 3;
const SPEED_EMPTY: u16 = 2;
/// The first band when NOW sits beside GPU.
const BAND_ONE: u16 = 4;

/// What the sections would like, beyond their minimum.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Wants {
    /// Heading, column labels and a compact set of comparison rows when pinned.
    pub comparison_rows: u16,
    /// Finished requests there are to list (the ring holds 32).
    pub recent_rows: usize,
    /// Events there are to list.
    pub events_rows: usize,
    /// Rows NOW would like beyond its usual height: the idle screen's model table.
    pub now_rows: u16,
    /// Rows GPU would like: 3, or a few more when its details wrap.
    pub gpu_rows: u16,
    /// The SPEED window has something to draw. Without it SPEED is a heading and a message.
    pub speed_data: bool,
    /// The last hour has decode to chart: the HOUR section exists only then.
    pub hour_data: bool,
    /// The window has GPU power or load readings: the GPU history exists only then.
    pub gpu_history: bool,
    /// A model is loaded (serving, busy or loading): SPEED is a chart even before its first
    /// request, so the screen does not change shape when the first one comes.
    pub model_loaded: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MainRects {
    pub comparison: Option<Rect>,
    pub header: Rect,
    pub now: Rect,
    pub speed: Rect,
    /// `None` when there is nothing to list or no room for a row.
    pub recent: Option<Rect>,
    /// The latest events; `None` when there are none or no room for a row.
    pub events: Option<Rect>,
    /// HOUR, under SPEED, when the hour has decode and there is room for it.
    pub hour: Option<Rect>,
    /// POWER and UTIL history, when the window has readings and there is room for them.
    pub power: Option<Rect>,
    pub util: Option<Rect>,
    pub gpu: Rect,
    pub session: Rect,
    pub footer: Rect,
    pub side_by_side: bool,
    /// The terminal is 90 columns wide or less: labels shorten and the details wrap. Decided by
    /// the terminal's width, not by the rect a section got (side by side, NOW's rect is
    /// narrower than that while the terminal is not).
    pub narrow: bool,
    /// The terminal is smaller than 60x16: draw only a message. Every rect is empty.
    pub too_small: bool,
    /// The rows of the thin full-width rules: under the header, above GPU and above SESSION.
    /// A layout with no such gap (GPU sits beside NOW) leaves it `None`.
    pub rules: [Option<u16>; 3],
}

/// Hands out rows from a budget, never more than are left.
struct Rows(u16);

impl Rows {
    fn take(&mut self, want: u16) -> u16 {
        let got = want.min(self.0);
        self.0 -= got;
        got
    }
}

/// RECENT's first rows and EVENTS' cap stacked; EVENTS' cap side by side.
const RECENT_FIRST_ROWS: usize = 8;
const EVENTS_ROWS: usize = 6;
const EVENTS_SIDE_ROWS: usize = 10;

/// The rows of the SPEED graph given `spare` rows to share: two fifths of them, from three to
/// twelve; two on a terminal under 32 rows (spec 2.3), whatever the spare rows. More come later
/// from the rows nothing else uses.
fn graph_rows(height: u16, spare: u16) -> u16 {
    if height < 32 {
        2
    } else {
        (spare * 2 / 5).clamp(3, 12)
    }
}

/// The columns the GPU section gets: the whole width, or the right column side by side.
pub(crate) fn gpu_width(width: u16) -> u16 {
    if width >= SIDE_BY_SIDE_WIDTH {
        let left = (width - COLUMN_GAP) * 55 / 100;
        width - left - COLUMN_GAP
    } else {
        width
    }
}

/// The least chart rows a GPU history chart and HOUR are drawn with.
const HISTORY_MIN: u16 = 3;
const HOUR_MIN: u16 = 3;
/// Stacked, POWER goes above UTIL (each the full width) once each would get this many rows.
const HISTORY_STACKED: u16 = 6;
/// How tall the charts may grow: the SPEED graph's rows, one GPU history chart's rows and
/// HOUR's bars.
const GRAPH_MAX: u16 = 30;
const HISTORY_MAX: u16 = 16;
const HOUR_MAX: u16 = 12;

/// A chart that takes rows nothing else uses: how many it has, its cap, and how many it takes
/// per round when several share.
struct Growing<'a> {
    rows: &'a mut u16,
    cap: u16,
    weight: u16,
}

/// Hands `spare`'s rows to the charts in rounds, each taking up to its weight per round, until
/// the rows are gone or every chart is at its cap; the first chart then takes what is still
/// left, so a column with a chart never has blank rows (the caps only share the rows out).
fn grow(spare: &mut Rows, charts: &mut [Growing<'_>]) {
    loop {
        let mut took = false;
        for chart in charts.iter_mut() {
            let room = chart.cap.saturating_sub(*chart.rows);
            let got = spare.take(room.min(chart.weight));
            *chart.rows += got;
            took |= got > 0;
        }
        if !took {
            break;
        }
    }
    if let Some(first) = charts.first_mut() {
        *first.rows += spare.take(spare.0);
    }
}

/// A listing (RECENT, EVENTS) of `wanted` rows: a blank row, a heading and at least one row, or
/// nothing.
fn listing(rows: &mut Rows, wanted: usize) -> u16 {
    if wanted > 0 && rows.0 >= 3 {
        let listed = saturating_u16_from_usize(wanted.min(usize::from(rows.0 - 2)));
        rows.take(2 + listed)
    } else {
        0
    }
}

/// The rects of the main screen.
pub(crate) fn main_rects(area: Rect, wants: Wants) -> MainRects {
    let nothing = Rect::new(area.x, area.y, 0, 0);
    if is_too_small(area.width, area.height) {
        return MainRects {
            comparison: None,
            header: nothing,
            now: nothing,
            speed: nothing,
            recent: None,
            events: None,
            hour: None,
            power: None,
            util: None,
            gpu: nothing,
            session: nothing,
            footer: nothing,
            side_by_side: false,
            narrow: false,
            too_small: true,
            rules: [None; 3],
        };
    }
    let header = Rect::new(area.x, area.y, area.width, 1);
    let footer = Rect::new(area.x, area.bottom() - 1, area.width, 1);
    if area.width >= SIDE_BY_SIDE_WIDTH {
        side_by_side(area, header, footer, wants)
    } else {
        stacked(area, header, footer, wants)
    }
}

/// Whether SPEED is a chart: there is something to draw, or a model is loaded.
fn speed_chart(wants: Wants) -> bool {
    wants.speed_data || wants.model_loaded
}

/// The heights of the stacked layout's sections, before they are placed.
struct StackedHeights {
    now: u16,
    /// The blank row between NOW and SPEED.
    gap: u16,
    speed: u16,
    gpu: u16,
    recent: u16,
    events: u16,
    history: u16,
    hour: u16,
    /// Rows nothing uses: they stay blank above GPU's rule.
    blank: u16,
}

/// Shares the body's rows out over the stacked sections: the minimums first, then what the
/// content wants, then what is left to the charts.
fn stacked_heights(height: u16, narrow: bool, wants: Wants) -> StackedHeights {
    let chart = speed_chart(wants);
    // Header, its rule, two more rules, SESSION and the footer are always there.
    let now_usual = if narrow { 6 } else { 4 };
    let mut rows = Rows(height - 6);
    let mut now = rows.take(NOW_MIN);
    let mut gpu = rows.take(GPU_MIN);
    let mut speed = rows.take(if chart { SPEED_MIN } else { SPEED_EMPTY });
    let gap = rows.take(1);
    now += rows.take(now_usual - NOW_MIN);
    gpu += rows.take(wants.gpu_rows.saturating_sub(gpu));
    now += rows.take(wants.now_rows.saturating_sub(now));
    if chart {
        // The graph's first share, then the lists' first rows.
        let graph = graph_rows(height, rows.0);
        speed += rows.take((graph + 2).saturating_sub(speed));
    }
    let mut recent = listing(&mut rows, wants.recent_rows.min(RECENT_FIRST_ROWS));
    // Without a graph the events are the main thing under NOW: twice as many.
    let events_cap = if chart { EVENTS_ROWS } else { 2 * EVENTS_ROWS };
    let events = listing(&mut rows, wants.events_rows.min(events_cap));
    // The GPU history: a blank row, a heading and its chart rows.
    let history = if wants.gpu_history && rows.0 >= 2 + HISTORY_MIN {
        rows.take(2 + HISTORY_MIN)
    } else {
        0
    };
    // HOUR: a blank row, a heading, its bars and a row of time labels.
    let hour = if chart && wants.hour_data && rows.0 >= 3 + HOUR_MIN {
        rows.take(3 + HOUR_MIN)
    } else {
        0
    };
    if recent > 0 {
        let more = wants.recent_rows.saturating_sub(usize::from(recent - 2));
        recent += rows.take(saturating_u16_from_usize(more));
    }
    let mut heights = StackedHeights {
        now,
        gap,
        speed,
        gpu,
        recent,
        events,
        history,
        hour,
        blank: 0,
    };
    grow_stacked_charts(&mut rows, &mut heights, chart);
    heights.blank = rows.0;
    heights
}

/// What is left grows the charts. The GPU history may reach two stacked charts. Under 32 rows
/// the graph got two rows first (spec 2.3); it still takes rows nothing else uses.
fn grow_stacked_charts(rows: &mut Rows, heights: &mut StackedHeights, chart: bool) {
    let mut charts = Vec::new();
    if chart {
        charts.push(Growing {
            rows: &mut heights.speed,
            cap: GRAPH_MAX + 2,
            weight: 3,
        });
    }
    if heights.history > 0 {
        charts.push(Growing {
            rows: &mut heights.history,
            cap: 1 + 2 * (1 + HISTORY_MAX) + 1,
            weight: 2,
        });
    }
    if heights.hour > 0 {
        charts.push(Growing {
            rows: &mut heights.hour,
            cap: 3 + HOUR_MAX,
            weight: 1,
        });
    }
    grow(rows, &mut charts);
}

fn stacked(area: Rect, header: Rect, footer: Rect, wants: Wants) -> MainRects {
    let row = |y: u16, height: u16| Rect::new(area.x, y, area.width, height);
    let narrow = area.width <= NARROW_WIDTH;
    let heights = stacked_heights(area.height, narrow, wants);
    let mut y = area.y + 2;
    let now = row(y, heights.now);
    y += heights.now + heights.gap;
    let speed = row(y, heights.speed);
    y += heights.speed;
    // A section after a blank row: the rect under the blank.
    let mut place = |height: u16| {
        (height > 0).then(|| {
            let rect = row(y + 1, height - 1);
            y += height;
            rect
        })
    };
    let hour = place(heights.hour);
    let recent = place(heights.recent);
    let events = place(heights.events);
    let history = place(heights.history);
    let (power, util) = match history {
        Some(band) => split_history(band),
        None => (None, None),
    };
    y += heights.blank;
    let rule_gpu = y;
    y += 1;
    let gpu = row(y, heights.gpu);
    y += heights.gpu;
    let rule_session = y;
    y += 1;
    let session = row(y, 1);
    MainRects {
        comparison: None,
        header,
        now,
        speed,
        recent,
        events,
        hour,
        power,
        util,
        gpu,
        session,
        footer,
        side_by_side: false,
        narrow,
        too_small: false,
        rules: [Some(area.y + 1), Some(rule_gpu), Some(rule_session)],
    }
}

/// POWER and UTIL in the GPU history band: one above the other (a blank row between) when each
/// gets a heading and [`HISTORY_STACKED`] rows that way, else side by side.
fn split_history(band: Rect) -> (Option<Rect>, Option<Rect>) {
    if band.height > 2 * (1 + HISTORY_STACKED) {
        let power_h = (band.height - 1) / 2;
        let util_h = band.height - 1 - power_h;
        (
            Some(Rect::new(band.x, band.y, band.width, power_h)),
            Some(Rect::new(band.x, band.y + power_h + 1, band.width, util_h)),
        )
    } else {
        let power_w = (band.width - COLUMN_GAP) / 2;
        let util_x = band.x + power_w + COLUMN_GAP;
        (
            Some(Rect::new(band.x, band.y, power_w, band.height)),
            Some(Rect::new(
                util_x,
                band.y,
                band.right() - util_x,
                band.height,
            )),
        )
    }
}

/// The SPEED graph side by side: a share of the body that grows with the terminal; two on a
/// terminal under 32 rows (spec 2.3). More come from the rows the column leaves.
fn side_graph_rows(height: u16) -> u16 {
    if height < 32 {
        2
    } else {
        (height.saturating_sub(2) * 30 / 100).clamp(8, 22)
    }
}

/// The first band of the side-by-side layout (NOW beside GPU, and the pinned comparison under
/// them) and where the second band, the two columns, starts and how tall it is.
struct SideBands {
    now: Rect,
    gpu: Rect,
    comparison: Option<Rect>,
    /// The second band's first row and its height.
    band_y: u16,
    second_band: u16,
    left_w: u16,
    right_x: u16,
    right_w: u16,
}

fn side_bands(area: Rect, wants: Wants) -> SideBands {
    let speed_min = if speed_chart(wants) {
        SPEED_MIN
    } else {
        SPEED_EMPTY
    };
    // Header, its rule, the first band, a blank row, a rule, SESSION and the footer.
    let stretch = wants
        .now_rows
        .max(wants.gpu_rows)
        .saturating_sub(BAND_ONE)
        .min((area.height - (BAND_ONE + 6)).saturating_sub(speed_min));
    let band_one = BAND_ONE + stretch;
    let mut second_band = area.height - (band_one + 6);
    let left_w = (area.width - COLUMN_GAP) * 55 / 100;
    let right_x = area.x + left_w + COLUMN_GAP;
    let right_w = area.right() - right_x;
    let top = area.y + 2;
    let now = Rect::new(area.x, top, left_w, band_one);
    let gpu = Rect::new(
        right_x,
        top,
        right_w,
        wants.gpu_rows.clamp(GPU_MIN, band_one),
    );
    let mut band_y = top + band_one + 1;
    // Pinning never takes the minimum room needed by the live charts. On small or crowded
    // terminals the preference remains set and the full table stays available with `m`.
    let comparison_h = wants.comparison_rows.min(7);
    let comparison = (area.height >= 40 && comparison_h >= 3 && second_band >= comparison_h + 13)
        .then(|| Rect::new(area.x, band_y, area.width, comparison_h));
    if let Some(rect) = comparison {
        band_y += rect.height + 1;
        second_band -= rect.height + 1;
    }
    SideBands {
        now,
        gpu,
        comparison,
        band_y,
        second_band,
        left_w,
        right_x,
        right_w,
    }
}

/// The right column's section heights: the GPU history charts (POWER, and UTIL unless it goes
/// left), each a heading and its rows with a blank row after, then RECENT.
struct RightColumn {
    charts: [u16; 2],
    recent: u16,
}

fn right_column(rows: u16, wants: Wants, util_left: bool) -> RightColumn {
    let mut right = Rows(rows);
    let right_charts = if util_left { 1 } else { 2 };
    let mut charts = [0u16; 2];
    if wants.gpu_history && right.0 >= right_charts * (2 + HISTORY_MIN) + 3 {
        for height in charts.iter_mut().take(usize::from(right_charts)) {
            *height = right.take(2 + HISTORY_MIN);
        }
    }
    let recent = if wants.recent_rows > 0 && right.0 >= 2 {
        let listed = saturating_u16_from_usize(wants.recent_rows.min(usize::from(right.0 - 1)));
        right.take(1 + listed)
    } else {
        0
    };
    {
        let [first, second] = &mut charts;
        let mut growing: Vec<Growing<'_>> = [first, second]
            .into_iter()
            .filter(|rows| **rows > 0)
            .map(|rows| Growing {
                rows,
                cap: 2 + HISTORY_MAX,
                weight: 1,
            })
            .collect();
        grow(&mut right, &mut growing);
    }
    RightColumn { charts, recent }
}

/// The left column's section heights: SPEED, HOUR, EVENTS (and UTIL without a SPEED chart).
struct LeftColumn {
    speed: u16,
    util: u16,
    hour: u16,
    events: u16,
}

fn left_column(area_height: u16, rows: u16, wants: Wants, util_left: bool) -> LeftColumn {
    let chart = speed_chart(wants);
    let mut left = Rows(rows);
    let mut speed = left.take(if chart {
        side_graph_rows(area_height) + 2
    } else {
        SPEED_EMPTY
    });
    let mut util = if util_left && left.0 >= 2 + HISTORY_MIN + 3 {
        left.take(1 + 1 + HISTORY_MIN)
    } else {
        0
    };
    let mut hour = if chart && wants.hour_data && left.0 >= 3 + HOUR_MIN + 3 {
        left.take(3 + HOUR_MIN)
    } else {
        0
    };
    let events = listing(&mut left, wants.events_rows.min(EVENTS_SIDE_ROWS));
    let mut charts = Vec::new();
    if chart {
        charts.push(Growing {
            rows: &mut speed,
            cap: GRAPH_MAX + 2,
            weight: 2,
        });
    }
    if hour > 0 {
        charts.push(Growing {
            rows: &mut hour,
            cap: 3 + HOUR_MAX,
            weight: 1,
        });
    }
    if util > 0 {
        charts.push(Growing {
            rows: &mut util,
            cap: 2 + HISTORY_MAX,
            weight: 1,
        });
    }
    grow(&mut left, &mut charts);
    LeftColumn {
        speed,
        util,
        hour,
        events,
    }
}

/// A section of a column, `height` rows from `*y` down; with `blank_before` its first row is the
/// blank one, and the rect is under it. `*y` moves past the section. `None` for no rows.
fn place_section(column: (u16, u16), y: &mut u16, height: u16, blank_before: bool) -> Option<Rect> {
    (height > 0).then(|| {
        let skip = u16::from(blank_before);
        let rect = Rect::new(column.0, *y + skip, column.1, height - skip);
        *y += height;
        rect
    })
}

/// NOW beside GPU, then two columns: SPEED, HOUR and EVENTS on the left; POWER, UTIL and RECENT
/// on the right. Each column grows its own charts with the rows it has left.
fn side_by_side(area: Rect, header: Rect, footer: Rect, wants: Wants) -> MainRects {
    let bands = side_bands(area, wants);
    // Without a SPEED chart UTIL goes left, so the left column has a chart to grow.
    let util_left = wants.gpu_history && !speed_chart(wants);
    let right = right_column(bands.second_band, wants, util_left);
    let left = left_column(area.height, bands.second_band, wants, util_left);

    // Placing: a section after a blank row gets the rect under the blank.
    let has_right = right.charts[0] > 0 || right.recent > 0;
    let left_width = if has_right { bands.left_w } else { area.width };
    let left_column = (area.x, left_width);
    let mut y = bands.band_y;
    let speed = place_section(left_column, &mut y, left.speed, false).unwrap_or(Rect::new(
        area.x,
        bands.band_y,
        left_width,
        0,
    ));
    let hour = place_section(left_column, &mut y, left.hour, true);
    let events = place_section(left_column, &mut y, left.events, true);
    let util_on_left = place_section(left_column, &mut y, left.util, true);

    let right_column = (bands.right_x, bands.right_w);
    let mut y = bands.band_y;
    // The first chart has no blank row above it (the band's own blank row is there); the
    // charts' blank row comes after them instead.
    let power = (right.charts[0] > 0).then(|| {
        let rect = Rect::new(bands.right_x, y, bands.right_w, right.charts[0] - 1);
        y += right.charts[0];
        rect
    });
    let util_on_right = (right.charts[1] > 0).then(|| {
        let rect = Rect::new(bands.right_x, y, bands.right_w, right.charts[1] - 1);
        y += right.charts[1];
        rect
    });
    let recent = place_section(right_column, &mut y, right.recent, false);
    let rule_session = bands.band_y + bands.second_band;
    MainRects {
        comparison: bands.comparison,
        header,
        now: bands.now,
        speed,
        recent,
        events,
        hour,
        power,
        util: util_on_right.or(util_on_left),
        gpu: bands.gpu,
        session: Rect::new(area.x, rule_session + 1, area.width, 1),
        footer,
        side_by_side: true,
        narrow: false,
        too_small: false,
        rules: [Some(area.y + 1), None, Some(rule_session)],
    }
}

#[cfg(test)]
mod limits_tests;
