//! The parts the layout functions were split into: how many rows each hands out.
use super::*;

fn busy() -> Wants {
    Wants {
        recent_rows: 32,
        events_rows: 40,
        gpu_rows: 3,
        speed_data: true,
        hour_data: true,
        gpu_history: true,
        model_loaded: true,
        ..Wants::default()
    }
}

/// A few wants that shape the sections differently.
fn varied() -> [Wants; 4] {
    [
        busy(),
        Wants::default(),
        Wants {
            gpu_rows: 5,
            now_rows: 9,
            recent_rows: 3,
            events_rows: 2,
            ..Wants::default()
        },
        Wants {
            gpu_history: true,
            recent_rows: 5,
            ..Wants::default()
        },
    ]
}

#[test]
fn the_stacked_sections_share_exactly_the_rows_of_the_body() {
    for height in MIN_HEIGHT..=90 {
        for wants in varied() {
            for narrow in [false, true] {
                let h = stacked_heights(height, narrow, wants);
                let sections = [
                    h.now, h.gap, h.speed, h.gpu, h.recent, h.events, h.history, h.hour, h.blank,
                ];
                // The header, its rule, two more rules, SESSION and the footer are not the body's.
                assert_eq!(
                    sections.iter().sum::<u16>(),
                    height - 6,
                    "{height} rows, narrow {narrow}: {sections:?}"
                );
            }
        }
    }
}

#[test]
fn a_stacked_screen_keeps_the_minimum_of_each_section() {
    let h = stacked_heights(MIN_HEIGHT, false, busy());
    assert!(
        h.now >= NOW_MIN && h.gpu >= GPU_MIN && h.speed >= SPEED_MIN,
        "{}",
        h.now
    );
}

#[test]
fn the_side_columns_never_hand_out_more_rows_than_they_have() {
    for rows in 0..=60u16 {
        for wants in varied() {
            for util_left in [false, true] {
                let right = right_column(rows, wants, util_left);
                let right_total = right.charts[0] + right.charts[1] + right.recent;
                assert!(right_total <= rows, "{rows} rows, right {right_total}");
                let left = left_column(40, rows, wants, util_left);
                let left_total = left.speed + left.util + left.hour + left.events;
                assert!(left_total <= rows, "{rows} rows, left {left_total}");
            }
        }
    }
}

#[test]
fn a_side_column_with_a_chart_leaves_no_blank_rows() {
    for rows in 13..=60u16 {
        let right = right_column(rows, busy(), false);
        assert!(right.charts[0] > 0, "{rows} rows");
        assert_eq!(right.charts[0] + right.charts[1] + right.recent, rows);
        let left = left_column(40, rows, busy(), false);
        assert_eq!(left.speed + left.util + left.hour + left.events, rows);
    }
}

#[test]
fn utilisation_goes_to_the_left_column_only_without_a_speed_chart() {
    let area = Rect::new(0, 0, 200, 60);
    let history = Wants {
        gpu_history: true,
        ..Wants::default()
    };

    // No SPEED chart (nothing to draw, no model loaded): UTIL is the left column's chart, so it
    // has a chart to grow, and POWER stays on the right.
    let without = main_rects(area, history);
    assert!(without.side_by_side);
    let (power, util) = (without.power.expect("POWER"), without.util.expect("UTIL"));
    assert!(util.x < power.x, "UTIL at {}, POWER at {}", util.x, power.x);

    // With one, both history charts are in the right column.
    let with = main_rects(
        area,
        Wants {
            model_loaded: true,
            ..history
        },
    );
    let (power, util) = (with.power.expect("POWER"), with.util.expect("UTIL"));
    assert_eq!(util.x, power.x);
    assert!(util.y > power.y, "UTIL under POWER");
}

#[test]
fn a_section_placed_after_a_blank_row_gets_the_rect_under_it() {
    let mut y = 10;
    let first = place_section((2, 30), &mut y, 5, false);
    assert_eq!(first, Some(Rect::new(2, 10, 30, 5)));
    assert_eq!(y, 15);
    let second = place_section((2, 30), &mut y, 4, true);
    assert_eq!(second, Some(Rect::new(2, 16, 30, 3)));
    assert_eq!(y, 19);
    assert_eq!(place_section((2, 30), &mut y, 0, true), None);
    assert_eq!(y, 19);
}
