//! Where the sections go at each terminal size.

use super::layout::{MIN_HEIGHT, MIN_WIDTH, MainRects, Wants, gpu_width, main_rects};
use ratatui::layout::Rect;

/// What a busy running screen has: 32 requests, 40 events, a graph with data.
const BUSY: Wants = Wants {
    comparison_rows: 0,
    recent_rows: 32,
    events_rows: 40,
    now_rows: 0,
    gpu_rows: 3,
    speed_data: true,
    hour_data: true,
    gpu_history: true,
    model_loaded: true,
};

/// Nothing to list and no graph: a screen with no model.
const EMPTY: Wants = Wants {
    comparison_rows: 0,
    recent_rows: 0,
    events_rows: 0,
    now_rows: 0,
    gpu_rows: 3,
    speed_data: false,
    hour_data: false,
    gpu_history: false,
    model_loaded: false,
};

fn sections(rects: &MainRects) -> Vec<(&'static str, Rect)> {
    let mut all = vec![
        ("header", rects.header),
        ("now", rects.now),
        ("speed", rects.speed),
        ("gpu", rects.gpu),
        ("session", rects.session),
        ("footer", rects.footer),
    ];
    if let Some(recent) = rects.recent {
        all.push(("recent", recent));
    }
    if let Some(events) = rects.events {
        all.push(("events", events));
    }
    all.extend(rects.hour.map(|rect| ("hour", rect)));
    all.extend(rects.comparison.map(|rect| ("comparison", rect)));
    all.extend(rects.power.map(|rect| ("power", rect)));
    all.extend(rects.util.map(|rect| ("util", rect)));
    all
}

/// Every rect lies in `area`, none is empty, none overlaps another, and the rules lie in the
/// area on rows no section uses.
fn assert_sound(area: Rect, rects: &MainRects) {
    let all = sections(rects);
    for (name, rect) in &all {
        assert!(
            area.contains((rect.x, rect.y).into())
                && rect.right() <= area.right()
                && rect.bottom() <= area.bottom(),
            "{name} {rect:?} leaves {area:?}"
        );
        assert!(!rect.is_empty(), "{name} is empty in {area:?}");
    }
    for (index, (first_name, first)) in all.iter().enumerate() {
        for (second_name, second) in &all[index + 1..] {
            assert!(
                first.intersection(*second).is_empty(),
                "{first_name} {first:?} overlaps {second_name} {second:?} in {area:?}"
            );
        }
    }
    for y in rects.rules.into_iter().flatten() {
        assert!(y >= area.y && y < area.bottom(), "rule row {y} in {area:?}");
        for (name, rect) in &all {
            assert!(
                y < rect.y || y >= rect.bottom(),
                "a rule at {y} runs through {name} {rect:?}"
            );
        }
    }
}

#[test]
fn layout_breakpoints() {
    for (width, height) in [(80, 24), (105, 40), (160, 50), (220, 60)] {
        let area = Rect::new(0, 0, width, height);
        let rects = main_rects(area, BUSY);
        assert!(!rects.too_small, "{width}x{height}");
        assert_sound(area, &rects);
        assert_eq!(rects.side_by_side, width >= 150, "{width}x{height}");
        assert_eq!(rects.narrow, width <= 90, "{width}x{height}");
        assert_eq!(rects.header.y, 0);
        assert_eq!(rects.footer.y, height - 1);
        assert_eq!(rects.header.width, width);
        assert!(rects.recent.is_some(), "{width}x{height}");
    }
}

#[test]
fn pinned_comparison_uses_a_full_width_band_only_when_there_is_room() {
    let wants = Wants {
        comparison_rows: 7,
        ..BUSY
    };
    for (width, height) in [
        (80, 24),
        (105, 40),
        (149, 62),
        (160, 24),
        (150, 40),
        (220, 60),
        (228, 62),
    ] {
        let area = Rect::new(2, 1, width, height);
        let rects = main_rects(area, wants);
        assert_sound(area, &rects);
        if width >= 150 && height >= 40 {
            let comparison = rects
                .comparison
                .expect("pin gets room beside the live charts");
            assert_eq!(comparison.x, area.x);
            assert_eq!(comparison.width, area.width);
            assert_eq!(comparison.height, 7);
            assert!(comparison.y >= rects.now.bottom().max(rects.gpu.bottom()));
            assert!(comparison.bottom() < rects.speed.y);
            assert!(rects.speed.height >= 3 && rects.power.is_some() && rects.util.is_some());
        } else {
            assert!(
                rects.comparison.is_none(),
                "small terminals use the Models view"
            );
        }
    }
}

#[test]
fn pinned_layout_stays_sound_across_sizes_and_large_content() {
    for width in [60, 105, 149, 150, 160, 220, 300] {
        for height in 16..=90 {
            for (comparison_rows, now_rows) in [(3, 0), (7, 6), (u16::MAX, 40)] {
                let area = Rect::new(3, 2, width, height);
                assert_sound(
                    area,
                    &main_rects(
                        area,
                        Wants {
                            comparison_rows,
                            now_rows,
                            ..BUSY
                        },
                    ),
                );
            }
        }
    }
}

/// Every combination of what the sections might want that the sweep below visits.
fn every_wants() -> impl Iterator<Item = Wants> {
    [0, 1, 3, 32].into_iter().flat_map(|recent_rows| {
        [0, 2, 40].into_iter().flat_map(move |events_rows| {
            [(0, 3, false), (0, 5, true), (9, 4, true), (40, 5, false)]
                .into_iter()
                .flat_map(move |(now_rows, gpu_rows, speed_data)| {
                    [
                        (false, false, false),
                        (true, false, true),
                        (false, true, false),
                        (false, true, true),
                        (true, true, true),
                    ]
                    .into_iter()
                    .map(move |(hour_data, gpu_history, model_loaded)| Wants {
                        comparison_rows: 0,
                        recent_rows,
                        events_rows,
                        now_rows,
                        gpu_rows,
                        speed_data,
                        hour_data,
                        gpu_history,
                        model_loaded,
                    })
                })
        })
    })
}

#[test]
fn every_size_from_the_minimum_up_is_sound() {
    for width in (MIN_WIDTH..=230)
        .step_by(5)
        .chain([89, 90, 91, 149, 150, 151])
    {
        for height in MIN_HEIGHT..=90 {
            for wants in every_wants() {
                let area = Rect::new(2, 1, width, height);
                let rects = main_rects(area, wants);
                assert!(!rects.too_small);
                assert_sound(area, &rects);
            }
        }
    }
}

#[test]
fn below_60_by_16_only_the_message_fits() {
    for (width, height) in [(59, 40), (200, 15), (60, 15), (40, 10), (1, 1), (0, 0)] {
        let area = Rect::new(0, 0, width, height);
        let rects = main_rects(area, BUSY);
        assert!(rects.too_small, "{width}x{height}");
        assert!(rects.recent.is_none() && rects.events.is_none());
        assert!(!rects.side_by_side);
        for (name, rect) in sections(&rects) {
            assert!(rect.is_empty(), "{name} in {width}x{height}");
            assert!(rect.right() <= area.right() && rect.bottom() <= area.bottom());
        }
        assert_eq!(rects.rules, [None; 3]);
    }
    assert!(!main_rects(Rect::new(0, 0, MIN_WIDTH, MIN_HEIGHT), EMPTY).too_small);
}

// ---- SPEED ------------------------------------------------------------------------------------

#[test]
fn speed_is_a_heading_and_two_graph_rows_and_the_bar_below_32_rows() {
    for width in [80, 105, 160] {
        // Spec 2.3: below 32 rows the graph shrinks to two rows; the heading and the last-hour
        // bar come with it.
        assert_eq!(
            main_rects(Rect::new(0, 0, width, 24), BUSY).speed.height,
            2 + 2,
            "{width}"
        );
        assert_eq!(
            main_rects(Rect::new(0, 0, width, 31), BUSY).speed.height,
            2 + 2,
            "{width}"
        );
    }
}

#[test]
fn a_half_screen_tile_gives_the_graph_first_and_recent_eight_rows() {
    // 105x40 with data: the graph is at least eight rows, RECENT exactly eight, EVENTS the
    // rest.
    let rects = main_rects(Rect::new(0, 0, 105, 40), BUSY);
    assert!(rects.speed.height >= 8 + 2, "{}", rects.speed.height);
    assert_eq!(rects.recent.map(|r| r.height), Some(1 + 8));
    assert!(rects.events.is_some());
    // The same at 105x45 and 105x50: RECENT is eight rows or more, the graph at least eight.
    for height in [45, 50] {
        let rects = main_rects(Rect::new(0, 0, 105, height), BUSY);
        assert!(rects.speed.height >= 8 + 2, "{height}");
        // A heading and at least eight rows.
        assert!(rects.recent.expect("recent").height > 8, "{height}");
    }
}

#[test]
fn without_data_speed_is_a_heading_and_a_message_at_every_size() {
    for width in [60, 80, 105, 160, 220] {
        for height in MIN_HEIGHT..=70 {
            let rects = main_rects(Rect::new(0, 0, width, height), EMPTY);
            assert_eq!(rects.speed.height, 2, "{width}x{height}");
        }
    }
}

// ---- the spare rows ---------------------------------------------------------------------------

#[test]
fn events_are_capped_at_six_rows_while_the_graph_has_data() {
    for height in 30..=100 {
        let rects = main_rects(Rect::new(0, 0, 105, height), BUSY);
        if let Some(events) = rects.events {
            assert!(events.height <= 1 + 6, "{height}: {events:?}");
        }
        if let (Some(recent), Some(events)) = (rects.recent, rects.events) {
            assert!(events.y > recent.bottom());
        }
    }
}

#[test]
fn gpu_and_session_stay_at_the_bottom_in_every_state() {
    for width in [60, 80, 105, 149] {
        for height in MIN_HEIGHT..=90 {
            for wants in [
                BUSY,
                EMPTY,
                Wants {
                    now_rows: 9,
                    ..EMPTY
                },
            ] {
                let area = Rect::new(0, 0, width, height);
                let rects = main_rects(area, wants);
                assert_eq!(rects.footer.y, height - 1);
                assert_eq!(rects.session.y, height - 2);
                assert_eq!(rects.rules[2], Some(height - 3), "{width}x{height}");
                assert_eq!(rects.gpu.bottom(), height - 3, "{width}x{height}");
                assert_eq!(rects.rules[1], Some(rects.gpu.y - 1));
            }
        }
    }
}

#[test]
fn recent_keeps_a_row_below_32_rows_and_is_gone_only_when_nothing_fits() {
    // 80x24: NOW and GPU are taller, the graph shrinks to two rows and RECENT keeps a heading
    // and one row.
    let narrow = main_rects(
        Rect::new(0, 0, 80, 24),
        Wants {
            gpu_rows: 4,
            ..BUSY
        },
    );
    assert_eq!(narrow.recent.map(|r| r.height), Some(1 + 1));
    // 105x24 has a few rows to spare.
    let wide = main_rects(Rect::new(0, 0, 105, 24), BUSY);
    assert!(wide.recent.expect("recent").height > 2);
    // At the smallest size every row is taken by the minimums.
    assert!(
        main_rects(Rect::new(0, 0, MIN_WIDTH, MIN_HEIGHT), BUSY)
            .recent
            .is_none()
    );
    // Nothing to list, nothing to show.
    assert!(main_rects(Rect::new(0, 0, 105, 40), EMPTY).recent.is_none());
    // Fewer requests than rows: only what there is.
    assert_eq!(
        main_rects(
            Rect::new(0, 0, 105, 60),
            Wants {
                recent_rows: 2,
                ..BUSY
            }
        )
        .recent
        .map(|r| r.height),
        Some(1 + 2)
    );
}

// ---- NOW and GPU ------------------------------------------------------------------------------

#[test]
fn narrow_terminals_get_a_taller_now() {
    let narrow = main_rects(Rect::new(0, 0, 80, 40), EMPTY);
    let wide = main_rects(Rect::new(0, 0, 105, 40), EMPTY);
    assert!(narrow.now.height > wide.now.height);
}

#[test]
fn gpu_gets_the_rows_it_asks_for_when_there_are_any() {
    let at = |width, height, gpu_rows| {
        main_rects(Rect::new(0, 0, width, height), Wants { gpu_rows, ..BUSY })
            .gpu
            .height
    };
    assert_eq!(at(80, 40, 5), 5);
    assert_eq!(at(105, 40, 3), 3);
    assert_eq!(at(160, 50, 5), 5);
    assert_eq!(at(220, 60, 4), 4);
    // Never fewer than three, and never more than the terminal can spare.
    assert_eq!(at(105, 40, 1), 3);
    assert_eq!(at(60, MIN_HEIGHT, 5), 3);
}

#[test]
fn now_takes_extra_rows_for_the_idle_table_before_events() {
    let area = Rect::new(0, 0, 105, 40);
    let plain = main_rects(area, EMPTY);
    let idle = main_rects(
        area,
        Wants {
            now_rows: 8,
            events_rows: 40,
            ..EMPTY
        },
    );
    assert_eq!(plain.now.height, 4);
    assert_eq!(idle.now.height, 8);
    // The picker's rows came before the events', which take what is left.
    let events = idle.events.expect("events");
    assert!(events.height > 1);
    // It never starves SPEED of its minimum, however much it wants.
    for height in MIN_HEIGHT..=60 {
        for width in [60, 80, 105, 160, 220] {
            let area = Rect::new(0, 0, width, height);
            let rects = main_rects(
                area,
                Wants {
                    now_rows: 40,
                    events_rows: 40,
                    ..EMPTY
                },
            );
            assert_sound(area, &rects);
            assert!(rects.speed.height >= 2, "{width}x{height}");
        }
    }
}

#[test]
fn only_terminals_up_to_90_columns_are_narrow() {
    for (width, narrow) in [
        (60, true),
        (80, true),
        (90, true),
        (91, false),
        (105, false),
    ] {
        assert_eq!(
            main_rects(Rect::new(0, 0, width, 40), BUSY).narrow,
            narrow,
            "{width}"
        );
    }
    // Side by side is never narrow, however its left column measures.
    assert!(!main_rects(Rect::new(0, 0, 150, 40), BUSY).narrow);
}

// ---- side by side -----------------------------------------------------------------------------

#[test]
fn side_by_side_stretches_the_first_band_for_gpus_wrapped_rows() {
    let plain = main_rects(Rect::new(0, 0, 160, 50), BUSY);
    let wrapped = main_rects(
        Rect::new(0, 0, 160, 50),
        Wants {
            gpu_rows: 5,
            ..BUSY
        },
    );
    assert_eq!(plain.gpu.height, 3);
    assert_eq!(wrapped.gpu.height, 5);
    assert_eq!(wrapped.now.height, 5);
}

#[test]
fn gpu_width_is_the_whole_width_or_the_right_column() {
    assert_eq!(gpu_width(105), 105);
    assert_eq!(gpu_width(149), 149);
    for width in [150, 160, 200, 220] {
        let rects = main_rects(Rect::new(0, 0, width, 50), BUSY);
        assert_eq!(gpu_width(width), rects.gpu.width, "{width}");
    }
}

// ---- no wasted rows ---------------------------------------------------------------------------

/// The rows of column `x` between the first band and the rule above SESSION that no section
/// and no rule covers.
fn blank_rows_at(rects: &MainRects, x: u16) -> Vec<u16> {
    let rule = rects.rules[2].expect("a rule above session");
    let covered = |y: u16| {
        sections(rects)
            .iter()
            .any(|(_, rect)| rect.contains((x, y).into()))
            || rects.rules.into_iter().flatten().any(|rule| rule == y)
    };
    (rects.now.bottom()..rule)
        .filter(|&y| !covered(y))
        .collect()
}

/// No two blank rows follow each other in column `x`: the only blank rows are the single
/// spacers between sections.
fn assert_no_blank_run(rects: &MainRects, x: u16, what: &str) {
    let blank = blank_rows_at(rects, x);
    for pair in blank.windows(2) {
        assert!(pair[1] != pair[0] + 1, "{what}: blank rows {blank:?}");
    }
}

/// A screen with a model, a few tiny requests and some events: what a fresh daemon shows.
const FRESH: Wants = Wants {
    comparison_rows: 0,
    recent_rows: 3,
    events_rows: 7,
    now_rows: 0,
    gpu_rows: 3,
    speed_data: true,
    hour_data: true,
    gpu_history: true,
    model_loaded: true,
};

#[test]
fn stacked_no_two_rows_are_blank_while_a_chart_can_grow() {
    for width in [80, 105, 115, 149] {
        for height in 24..=90 {
            for wants in [
                BUSY,
                FRESH,
                Wants {
                    speed_data: false,
                    ..FRESH
                },
            ] {
                let rects = main_rects(Rect::new(0, 0, width, height), wants);
                assert_no_blank_run(&rects, 0, &format!("{width}x{height} {wants:?}"));
            }
        }
    }
}

#[test]
fn side_by_side_no_column_has_two_blank_rows_while_a_chart_can_grow() {
    for width in [150, 160, 200, 235] {
        for height in 32..=90 {
            for wants in [BUSY, FRESH] {
                let rects = main_rects(Rect::new(0, 0, width, height), wants);
                let what = format!("{width}x{height} {wants:?}");
                assert_no_blank_run(&rects, 0, &format!("left {what}"));
                assert_no_blank_run(&rects, rects.gpu.x, &format!("right {what}"));
            }
        }
    }
}

#[test]
fn the_idle_screen_fills_with_the_picker_events_and_the_gpu_history() {
    // No model: SPEED is a heading and a message, the GPU history takes what the picker and
    // the events leave, in both layouts.
    let idle = Wants {
        now_rows: 8,
        events_rows: 3,
        gpu_history: true,
        ..EMPTY
    };
    for (width, height) in [(115, 60), (105, 40), (235, 62), (160, 45)] {
        let rects = main_rects(Rect::new(0, 0, width, height), idle);
        assert_eq!(rects.speed.height, 2, "{width}x{height}");
        assert!(
            rects.power.is_some() && rects.util.is_some(),
            "{width}x{height}"
        );
        assert_no_blank_run(&rects, 0, &format!("{width}x{height}"));
        if rects.side_by_side {
            assert_no_blank_run(&rects, rects.gpu.x, &format!("right {width}x{height}"));
            // UTIL moves to the left column, which has no SPEED chart to grow.
            assert!(rects.util.expect("util").x < rects.gpu.x);
        }
    }
    // Many events without a graph: more than the six a graph leaves them.
    let many = main_rects(
        Rect::new(0, 0, 105, 60),
        Wants {
            events_rows: 40,
            ..idle
        },
    );
    assert!(many.events.expect("events").height > 1 + 6);
}

#[test]
fn a_loaded_model_keeps_a_speed_chart_before_its_first_request() {
    let waiting = Wants {
        speed_data: false,
        model_loaded: true,
        ..FRESH
    };
    for (width, height) in [(115, 60), (235, 62), (105, 40)] {
        let rects = main_rects(Rect::new(0, 0, width, height), waiting);
        assert!(
            rects.speed.height > 2 + 2,
            "{width}x{height}: {:?}",
            rects.speed
        );
    }
}

#[test]
fn the_speed_graph_gets_its_share_first_and_grows_into_the_rows_left() {
    let speed = |width, height, wants| {
        main_rects(Rect::new(0, 0, width, height), wants)
            .speed
            .height
    };
    for height in 32..=120u16 {
        // Stacked: at least two fifths of the spare rows (three to twelve).
        let spare = i32::from(height) - 6 - (4 + 3 + 3 + 1);
        let share = u16::try_from((spare * 2 / 5).clamp(3, 12)).unwrap();
        let stacked = speed(105, height, BUSY);
        assert!(stacked >= share + 2, "105x{height}: {stacked}");
        // Side by side: at least 30 % of the body (eight to twenty-two).
        let share = ((height - 2) * 30 / 100).clamp(8, 22);
        let side = speed(160, height, BUSY);
        assert!(side >= share + 2, "160x{height}: {side}");
    }
    // Below 32 rows it gets two rows first (spec 2.3): with a full RECENT that is all it has
    // (under 24 rows RECENT has no room, and the graph takes the rows).
    for height in 24..32 {
        assert_eq!(speed(105, height, BUSY), 2 + 2, "{height}");
    }
    // With little to list the graph is what grows.
    assert!(speed(115, 60, FRESH) > speed(115, 60, BUSY));
}

#[test]
fn stacked_sections_come_in_their_order() {
    let rects = main_rects(Rect::new(0, 0, 115, 70), BUSY);
    let (hour, recent, events, power, util) = (
        rects.hour.expect("hour"),
        rects.recent.expect("recent"),
        rects.events.expect("events"),
        rects.power.expect("power"),
        rects.util.expect("util"),
    );
    // SPEED, HOUR, RECENT, EVENTS, the GPU history, then the rule, GPU and SESSION.
    assert_eq!(hour.y, rects.speed.bottom() + 1);
    assert_eq!(recent.y, hour.bottom() + 1);
    assert_eq!(events.y, recent.bottom() + 1);
    assert_eq!(power.y, events.bottom() + 1);
    assert!(rects.rules[1].expect("rule above gpu") >= power.bottom().max(util.bottom()));
    assert_eq!(rects.gpu.y, rects.rules[1].unwrap() + 1);
    // RECENT gets its first eight rows, EVENTS six.
    assert!(recent.height > 8);
    assert_eq!(events.height, 1 + 6);
    // POWER sits beside UTIL while their band is short, above it once each has six rows.
    assert_eq!(power.y, util.y);
    assert!(util.x > power.right().saturating_sub(1));
    let tall = main_rects(
        Rect::new(0, 0, 115, 90),
        Wants {
            recent_rows: 0,
            events_rows: 0,
            ..FRESH
        },
    );
    let (power, util) = (tall.power.expect("power"), tall.util.expect("util"));
    assert_eq!(power.x, util.x);
    assert!(util.y > power.bottom());
}

#[test]
fn side_by_side_columns_hold_their_sections() {
    let area = Rect::new(0, 0, 228, 62);
    let rects = main_rects(area, BUSY);
    assert!(rects.side_by_side);
    assert_eq!(rects.now.y, rects.gpu.y);
    let (hour, events, power, util, recent) = (
        rects.hour.expect("hour"),
        rects.events.expect("events"),
        rects.power.expect("power"),
        rects.util.expect("util"),
        rects.recent.expect("recent"),
    );
    // Left: SPEED, HOUR, EVENTS. Right: POWER, UTIL, RECENT, from the graph's row down.
    assert_eq!(hour.x, rects.speed.x);
    assert_eq!(hour.y, rects.speed.bottom() + 1);
    assert_eq!(events.y, hour.bottom() + 1);
    assert!(events.height <= 1 + 10);
    assert_eq!((power.x, power.y), (rects.gpu.x, rects.speed.y));
    assert_eq!(util.y, power.bottom() + 1);
    assert_eq!(recent.y, util.bottom() + 1);
    // The ring's 32 requests are listed, down to the rule above SESSION.
    assert_eq!(recent.height, 1 + 32);
    assert_eq!(recent.bottom(), rects.rules[2].expect("session rule"));
    assert_eq!(recent.width + rects.speed.width + 1, area.width);
    // Without the GPU history RECENT starts level with the graph, and without anything on the
    // right the left takes the whole width.
    let plain = main_rects(
        area,
        Wants {
            gpu_history: false,
            ..BUSY
        },
    );
    assert_eq!(plain.speed.y, plain.recent.expect("recent").y);
    let alone = main_rects(
        Rect::new(0, 0, 200, 24),
        Wants {
            recent_rows: 0,
            gpu_history: false,
            ..BUSY
        },
    );
    assert!(alone.recent.is_none() && alone.power.is_none());
    assert_eq!(alone.speed.width, 200);
}

#[test]
fn hour_and_the_gpu_history_come_with_data_and_room() {
    // No room: a short terminal has neither.
    for (width, height) in [(228, 20), (105, 24)] {
        let rects = main_rects(Rect::new(0, 0, width, height), BUSY);
        assert!(rects.hour.is_none(), "{width}x{height}");
    }
    // Room in both layouts: both.
    for (width, height) in [(115, 60), (228, 47), (105, 70)] {
        let rects = main_rects(Rect::new(0, 0, width, height), BUSY);
        assert!(rects.hour.is_some(), "{width}x{height}");
        assert!(
            rects.power.is_some() && rects.util.is_some(),
            "{width}x{height}"
        );
    }
    // No data: none of them, and nothing else gets less for it.
    let none = Wants {
        hour_data: false,
        gpu_history: false,
        ..BUSY
    };
    let rects = main_rects(Rect::new(0, 0, 228, 62), none);
    assert!(rects.hour.is_none() && rects.power.is_none() && rects.util.is_none());
    // No SPEED chart (no model, no data): no HOUR either.
    let rects = main_rects(
        Rect::new(0, 0, 228, 62),
        Wants {
            hour_data: true,
            ..EMPTY
        },
    );
    assert!(rects.hour.is_none());
}
