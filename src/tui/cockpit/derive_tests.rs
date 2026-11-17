//! The pure metric and formatting helpers: exact strings, rounding boundaries, `None` and `NaN`.

use super::derive::{
    Fit, Gauge, bytes_per_s, cache_pct, civil_from_days, compact, context_k, danger,
    days_from_civil, decode_done_in_s, energy, fits_now, gib, grouped, joules_per_token,
    load_eta_s, money, prefill_eta_s, rate, relative_day, relative_day_with, secs,
    short_model_name, time_of_day, time_of_day_with, uptime, watt_hours,
};

fn close(actual: Option<f64>, expected: f64) {
    let actual = actual.expect("a value");
    assert!(
        (actual - expected).abs() < 1e-9,
        "{actual} is not {expected}"
    );
}

// ---- metrics --------------------------------------------------------------------------------

#[test]
fn prefill_eta_divides_the_remaining_prompt_by_the_rate() {
    close(prefill_eta_s(1000, 250, 750.0), 1.0);
    close(prefill_eta_s(80_942, 0, 7_300.0), 80_942.0 / 7_300.0);
}

#[test]
fn prefill_eta_is_zero_when_done_and_none_when_unknowable() {
    close(prefill_eta_s(1000, 1000, 500.0), 0.0);
    close(prefill_eta_s(1000, 1500, 500.0), 0.0);
    assert_eq!(prefill_eta_s(0, 0, 500.0), None, "no prompt size");
    assert_eq!(prefill_eta_s(1000, 10, 0.0), None, "no speed yet");
    assert_eq!(prefill_eta_s(1000, 10, -3.0), None);
    assert_eq!(prefill_eta_s(1000, 10, f64::NAN), None);
    assert_eq!(prefill_eta_s(1000, 10, f64::INFINITY), None);
}

#[test]
fn decode_done_in_is_the_upper_bound_from_the_remaining_tokens() {
    close(decode_done_in_s(Some(6_988), 291.0), 6_988.0 / 291.0);
    close(decode_done_in_s(Some(240), 10.0), 24.0);
    close(decode_done_in_s(Some(0), 291.0), 0.0);
    assert_eq!(decode_done_in_s(None, 291.0), None, "no token cap");
    assert_eq!(decode_done_in_s(Some(240), 0.0), None);
    assert_eq!(decode_done_in_s(Some(240), f64::NAN), None);
    assert_eq!(decode_done_in_s(Some(240), -1.0), None);
}

#[test]
fn cache_pct_is_the_cached_share_of_the_prompt() {
    close(cache_pct(78, 100), 78.0);
    close(cache_pct(63_135, 80_942), 63_135.0 / 80_942.0 * 100.0);
    close(cache_pct(0, 100), 0.0);
    close(cache_pct(150, 100), 100.0);
    assert_eq!(cache_pct(0, 0), None);
    assert_eq!(cache_pct(5, 0), None);
}

#[test]
fn joules_per_token_converts_millijoules() {
    close(joules_per_token(1_500_000, 1_000), 1.5);
    close(joules_per_token(1_500, 1_000), 0.0015);
    close(joules_per_token(0, 40), 0.0);
    assert_eq!(joules_per_token(1_500, 0), None);
    assert_eq!(joules_per_token(0, 0), None);
}

#[test]
fn watt_hours_divides_by_3600_and_never_returns_junk() {
    assert_eq!(watt_hours(3_600.0), 1.0);
    assert_eq!(watt_hours(0.0), 0.0);
    assert!((watt_hours(1_116.0) - 0.31).abs() < 1e-9);
    assert_eq!(watt_hours(f64::NAN), 0.0);
    assert_eq!(watt_hours(-5.0), 0.0);
}

#[test]
fn fits_now_judges_against_the_card_minus_other_holders() {
    // 32_000 total, 2_000 held by others: 30_000 available.
    assert_eq!(
        fits_now(Some(27_900), 32_000, 2_000),
        Fit::Fits { spare_mib: 2_100 }
    );
    assert_eq!(
        fits_now(Some(30_000), 32_000, 2_000),
        Fit::Fits { spare_mib: 0 },
        "exactly fits"
    );
    assert_eq!(
        fits_now(Some(30_001), 32_000, 2_000),
        Fit::Short { missing_mib: 1 },
        "short by one MiB"
    );
    assert_eq!(fits_now(None, 32_000, 2_000), Fit::Unknown);
    assert_eq!(
        fits_now(Some(1), 32_000, 40_000),
        Fit::Short { missing_mib: 1 },
        "other holders beyond the card leave nothing"
    );
    assert_eq!(
        fits_now(Some(0), 32_000, 2_000),
        Fit::Fits { spare_mib: 30_000 }
    );
}

#[test]
fn danger_thresholds_per_gauge() {
    assert!(danger(Gauge::Vram, 98.0, 100.0), "98 % is the threshold");
    assert!(!danger(Gauge::Vram, 97.9, 100.0));
    assert!(danger(Gauge::Vram, 31_400.0, 32_000.0));
    assert!(!danger(Gauge::Vram, 29_725.0, 32_607.0));
    assert!(!danger(Gauge::Vram, 10.0, 0.0), "no total");
    assert!(!danger(Gauge::Vram, f64::NAN, 100.0));
    assert!(!danger(Gauge::Vram, 100.0, f64::NAN));
    assert!(
        danger(Gauge::Temp, 85.0, 100.0),
        "85 degrees is the threshold"
    );
    assert!(!danger(Gauge::Temp, 84.9, 100.0));
    assert!(!danger(Gauge::Temp, f64::NAN, 100.0));
    assert!(
        !danger(Gauge::Power, 480.0, 480.0),
        "power gets a chip, not danger"
    );
    assert!(!danger(Gauge::Power, 9_999.0, 1.0));
}

// ---- formatters -----------------------------------------------------------------------------

#[test]
fn compact_scales_with_one_decimal() {
    assert_eq!(compact(0), "0");
    assert_eq!(compact(999), "999");
    assert_eq!(compact(1_000), "1.0k");
    assert_eq!(compact(1_204), "1.2k");
    assert_eq!(compact(80_942), "80.9k");
    assert_eq!(compact(1_200_000), "1.2M");
    assert_eq!(compact(12_345_678), "12.3M");
}

#[test]
fn compact_rounds_over_the_unit_boundary() {
    assert_eq!(compact(999_949), "999.9k");
    assert_eq!(compact(999_950), "1.0M", "999.95k is not '1000.0k'");
    assert_eq!(compact(u64::MAX).chars().last(), Some('M'), "no overflow");
}

#[test]
fn rate_is_whole_tokens_per_second_and_k_above_a_thousand() {
    assert_eq!(rate(0.0), "0");
    assert_eq!(rate(291.4), "291");
    assert_eq!(rate(291.5), "292");
    assert_eq!(rate(999.4), "999");
    assert_eq!(rate(7_300.0), "7.3k");
    assert_eq!(rate(1_000.0), "1.0k");
    assert_eq!(rate(123_456.0), "123.5k");
}

#[test]
fn rate_rounds_over_the_unit_boundary_and_keeps_a_decimal_below_ten() {
    assert_eq!(rate(999.6), "1.0k", "999.6 is not '1000'");
    assert_eq!(rate(4.62), "4.6");
    assert_eq!(rate(9.96), "10", "9.96 is not '10.0'");
    assert_eq!(rate(0.04), "0");
}

#[test]
fn rate_dashes_out_junk() {
    assert_eq!(rate(f64::NAN), "—");
    assert_eq!(rate(f64::INFINITY), "—");
    assert_eq!(rate(-1.0), "—");
}

#[test]
fn secs_reads_as_seconds_minutes_or_hours() {
    assert_eq!(secs(0.0), "0.0 s");
    assert_eq!(secs(5.83), "5.8 s");
    assert_eq!(secs(59.94), "59.9 s");
    assert_eq!(secs(72.0), "1m12");
    assert_eq!(secs(600.0), "10m00");
    assert_eq!(secs(3_720.0), "1h02");
    assert_eq!(secs(90_000.0), "25h00");
}

#[test]
fn secs_rounds_over_the_unit_boundary() {
    assert_eq!(secs(59.96), "1m00", "59.96 s is not '60.0 s'");
    assert_eq!(secs(3_599.4), "59m59");
    assert_eq!(secs(3_599.6), "1h00", "3599.6 s is not '60m00'");
}

#[test]
fn secs_dashes_out_junk() {
    assert_eq!(secs(f64::NAN), "—");
    assert_eq!(secs(f64::INFINITY), "—");
    assert_eq!(secs(-0.5), "—");
}

#[test]
fn uptime_shows_the_two_largest_units() {
    assert_eq!(uptime(0), "0m");
    assert_eq!(uptime(59_999), "0m");
    assert_eq!(uptime(14 * 60_000), "14m");
    assert_eq!(uptime(3_599_999), "59m");
    assert_eq!(uptime(3 * 3_600_000 + 5 * 60_000), "3h05");
    assert_eq!(uptime(24 * 3_600_000), "1d0h");
    assert_eq!(uptime(2 * 86_400_000 + 4 * 3_600_000 + 59 * 60_000), "2d4h");
}

#[test]
fn gib_is_one_decimal_from_mib() {
    assert_eq!(gib(0), "0.0");
    assert_eq!(gib(512), "0.5");
    assert_eq!(gib(1_024), "1.0");
    assert_eq!(gib(1_536), "1.5");
    assert_eq!(gib(29_725), "29.0");
    assert_eq!(gib(32_607), "31.8");
}

#[test]
fn gib_rounds_at_the_half_tenth() {
    assert_eq!(gib(51), "0.0", "0.0498 GiB");
    assert_eq!(gib(52), "0.1", "0.0508 GiB");
    assert_eq!(gib(1_075), "1.0");
    assert_eq!(gib(1_077), "1.1");
    assert!(gib(u64::MAX).contains('.'), "no overflow");
}

// ---- relative day -----------------------------------------------------------------------------

/// 2026-09-29 13:05:00 UTC, which is 15:05 at UTC+2.
const NOW_MS: u64 = 1_790_687_100_000;
const PLUS_TWO: i64 = 2 * 3_600;
const MINUS_FIVE: i64 = -5 * 3_600;

fn at(offset_s: i64) -> impl Fn(i64) -> i64 {
    move |_| offset_s
}

#[test]
fn relative_day_names_today_with_the_local_time() {
    // 09:02 UTC is 11:02 local.
    assert_eq!(
        relative_day_with(1_790_672_520_000, NOW_MS, at(PLUS_TWO)),
        "today 11:02"
    );
    assert_eq!(
        relative_day_with(NOW_MS, NOW_MS, at(PLUS_TWO)),
        "today 15:05"
    );
}

#[test]
fn relative_day_flips_at_local_midnight() {
    // 22:00:00 UTC is 00:00:00 local, the first second of today.
    assert_eq!(
        relative_day_with(1_790_632_800_000, NOW_MS, at(PLUS_TWO)),
        "today 00:00"
    );
    // One second earlier is the last second of yesterday.
    assert_eq!(
        relative_day_with(1_790_632_799_000, NOW_MS, at(PLUS_TWO)),
        "yesterday"
    );
    // The same instants seen from UTC-5: now is 08:05 on the 29th, so 04:59:59 UTC is the
    // last second of the 28th and 05:00:00 UTC is 00:00 today.
    assert_eq!(
        relative_day_with(1_790_657_999_000, NOW_MS, at(MINUS_FIVE)),
        "yesterday"
    );
    assert_eq!(
        relative_day_with(1_790_658_000_000, NOW_MS, at(MINUS_FIVE)),
        "today 00:00"
    );
}

#[test]
fn relative_day_falls_back_to_the_date() {
    // 2026-09-26 08:00 UTC, three days earlier.
    assert_eq!(
        relative_day_with(1_790_409_600_000, NOW_MS, at(PLUS_TWO)),
        "Sep 26"
    );
    // A different year carries the year, so it cannot be misread.
    assert_eq!(
        relative_day_with(1_767_182_400_000, NOW_MS, at(PLUS_TWO)),
        "2025-12-31"
    );
}

#[test]
fn relative_day_handles_the_future_and_zero() {
    // 21:59:59 UTC is 23:59:59 local, still today.
    assert_eq!(
        relative_day_with(1_790_719_199_000, NOW_MS, at(PLUS_TWO)),
        "today 23:59"
    );
    // 22:00:00 UTC is 00:00 tomorrow.
    assert_eq!(
        relative_day_with(1_790_719_200_000, NOW_MS, at(PLUS_TWO)),
        "Sep 30"
    );
    assert_eq!(relative_day_with(0, NOW_MS, at(0)), "1970-01-01");
}

#[test]
fn relative_day_reads_the_real_local_zone() {
    // Whatever the zone, "now" is today and prints `today HH:MM`.
    let text = relative_day(NOW_MS, NOW_MS);
    let clock = text.strip_prefix("today ").expect("today");
    assert_eq!(clock.len(), 5);
    assert_eq!(clock.as_bytes()[2], b':');
}

#[test]
fn days_from_civil_inverts_civil_from_days() {
    for days in [
        0i64,
        1,
        18_000,
        19_000,
        19_358,
        19_723,
        365 * 400 - 1,
        365 * 400,
    ] {
        let (year, month, day) = civil_from_days(days);
        assert_eq!(
            days_from_civil(year, month, day),
            days,
            "{year}-{month}-{day}"
        );
    }
    assert_eq!(days_from_civil(2030, 1, 1), 21_915);
    assert_eq!(days_from_civil(2029, 2, 28), 21_608);
    assert_eq!(days_from_civil(2028, 2, 29), 21_243, "leap day");
}

// ---- money ------------------------------------------------------------------------------------

#[test]
fn money_is_the_euro_symbol_for_eur_and_the_code_after_other_currencies() {
    assert_eq!(money(0.13, "EUR"), "€0.13");
    assert_eq!(money(0.126, "EUR"), "€0.13");
    assert_eq!(money(0.0, "EUR"), "€0.00");
    assert_eq!(money(0.004, "EUR"), "€0.00");
    assert_eq!(money(12.0, "EUR"), "€12.00");
    assert_eq!(money(999.99, "EUR"), "€999.99");
    assert_eq!(money(1_235.0, "EUR"), "€1235");
    // Every other currency writes the code after the figure.
    assert_eq!(money(0.77, "CHF"), "0.77 CHF");
    assert_eq!(money(12.0, "CHF"), "12.00 CHF");
    assert_eq!(money(1_235.0, "CHF"), "1235 CHF");
}

#[test]
fn money_dashes_out_junk() {
    assert_eq!(money(f64::NAN, "EUR"), "—");
    assert_eq!(money(-0.5, "CHF"), "—");
}

#[test]
fn energy_has_two_decimals_below_ten_wh_then_one_then_none() {
    assert_eq!(energy(0.0), "0.00 Wh");
    assert_eq!(energy(1_116.0), "0.31 Wh");
    assert_eq!(energy(3_600.0), "1.00 Wh");
    assert_eq!(energy(34_200.0), "9.50 Wh");
    assert_eq!(energy(36_000.0), "10.0 Wh");
    assert_eq!(energy(323_640.0), "89.9 Wh");
    assert_eq!(energy(360_000.0), "100 Wh");
    assert_eq!(energy(2_013_462.7), "559 Wh");
}

#[test]
fn energy_switches_to_kwh_from_a_thousand_wh() {
    assert_eq!(energy(3_600_000.0), "1.00 kWh");
    assert_eq!(energy(44_442_000.0), "12.3 kWh");
    assert_eq!(energy(360_000_000.0), "100 kWh");
    assert_eq!(energy(3_600_000_000.0), "1000 kWh");
}

#[test]
fn energy_rounds_over_the_unit_and_precision_boundaries() {
    // 9.996 Wh reads 10.0, not 10.00; 99.96 reads 100; 999.6 reads 1.00 kWh.
    assert_eq!(energy(9.996 * 3_600.0), "10.0 Wh");
    assert_eq!(energy(99.96 * 3_600.0), "100 Wh");
    assert_eq!(energy(999.6 * 3_600.0), "1.00 kWh");
    assert_eq!(energy(9.994 * 3_600.0), "9.99 Wh");
    assert_eq!(energy(9_996.0 * 3_600.0), "10.0 kWh");
}

#[test]
fn energy_dashes_out_junk() {
    assert_eq!(energy(f64::NAN), "—");
    assert_eq!(energy(-1.0), "—");
    assert_eq!(energy(f64::INFINITY), "—");
}

// ---- more formatters --------------------------------------------------------------------------

#[test]
fn grouped_puts_a_comma_between_thousands() {
    assert_eq!(grouped(0), "0");
    assert_eq!(grouped(999), "999");
    assert_eq!(grouped(1_000), "1,000");
    assert_eq!(grouped(1_204), "1,204");
    assert_eq!(grouped(80_942), "80,942");
    assert_eq!(grouped(262_144), "262,144");
    assert_eq!(grouped(1_234_567), "1,234,567");
    assert_eq!(grouped(u64::MAX), "18,446,744,073,709,551,615");
}

#[test]
fn context_k_rounds_to_thousands() {
    assert_eq!(context_k(262_144), "262k");
    assert_eq!(context_k(200_000), "200k");
    assert_eq!(context_k(131_072), "131k");
    assert_eq!(context_k(1_499), "1k");
    assert_eq!(context_k(1_500), "2k");
    assert_eq!(context_k(0), "0k");
    assert_eq!(context_k(999_000), "999k");
}

#[test]
fn context_k_writes_a_million_and_more_as_millions() {
    assert_eq!(context_k(999_499), "999k");
    assert_eq!(context_k(999_500), "1M", "1000k is a million");
    assert_eq!(context_k(1_000_000), "1M");
    assert_eq!(context_k(1_048_576), "1M", "not 1049k");
    assert_eq!(context_k(1_310_720), "1.3M");
    assert_eq!(context_k(1_500_000), "1.5M");
    assert_eq!(context_k(2_097_152), "2.1M");
    assert_eq!(context_k(10_240_000), "10.2M");
    assert_eq!(
        context_k(u64::MAX),
        "18446744073709.5M",
        "no overflow at the largest number"
    );
}

#[test]
fn bytes_per_s_reads_mib_then_gib() {
    assert_eq!(bytes_per_s(0), "0 MiB/s");
    assert_eq!(bytes_per_s(820 * 1_048_576), "820 MiB/s");
    assert_eq!(bytes_per_s(1_483_210_752), "1.4 GiB/s");
    assert_eq!(bytes_per_s(1_073_741_824), "1.0 GiB/s");
    // Rounds up over the unit boundary: 1023.6 MiB is a gibibyte.
    assert_eq!(bytes_per_s(1_073_300_000), "1.0 GiB/s");
}

#[test]
fn load_eta_extrapolates_the_fill_rate() {
    // 17,204 of 28,570 MiB after 11.24 s: the rest takes 11,366 / 17,204 of that again.
    close(
        load_eta_s(11_240, 17_204, 28_570),
        11.24 * (28_570.0 - 17_204.0) / 17_204.0,
    );
    close(load_eta_s(10_000, 5_000, 10_000), 10.0);
    close(load_eta_s(10_000, 10_000, 10_000), 0.0);
    close(load_eta_s(10_000, 12_000, 10_000), 0.0);
}

#[test]
fn load_eta_is_unknown_before_anything_has_loaded() {
    assert_eq!(load_eta_s(10_000, 0, 10_000), None);
    assert_eq!(load_eta_s(10_000, 5_000, 0), None);
    assert_eq!(load_eta_s(0, 5_000, 10_000), None);
}

#[test]
fn time_of_day_has_seconds_for_today_and_the_relative_day_otherwise() {
    // 09:02:41 UTC is 11:02:41 local.
    assert_eq!(
        time_of_day_with(1_790_672_561_000, NOW_MS, at(PLUS_TWO)),
        "11:02:41"
    );
    assert_eq!(time_of_day_with(NOW_MS, NOW_MS, at(PLUS_TWO)), "15:05:00");
    assert_eq!(
        time_of_day_with(1_790_632_799_000, NOW_MS, at(PLUS_TWO)),
        "yesterday"
    );
    assert_eq!(
        time_of_day_with(1_790_409_600_000, NOW_MS, at(PLUS_TWO)),
        "Sep 26"
    );
    // Seconds apart read differently, which is the point.
    assert_ne!(
        time_of_day_with(1_790_672_561_000, NOW_MS, at(0)),
        time_of_day_with(1_790_672_581_000, NOW_MS, at(0))
    );
}

#[test]
fn time_of_day_reads_the_real_local_zone() {
    let text = time_of_day(NOW_MS, NOW_MS);
    assert_eq!(text.len(), 8, "{text}");
    assert_eq!(&text[2..3], ":");
    assert_eq!(&text[5..6], ":");
}

// ---- short names ----------------------------------------------------------------------------

#[test]
fn a_short_name_keeps_whole_parts_up_to_the_width() {
    let name = "HB · Qwen 27B AWQ+GPTQ · 262K · NVFP4 KV · Vision";
    assert_eq!(short_model_name(name, 34), "HB · Qwen 27B AWQ+GPTQ · 262K");
    assert_eq!(short_model_name(name, 22), "HB · Qwen 27B AWQ+GPTQ");
    assert_eq!(short_model_name(name, 60), name);
    assert_eq!(
        short_model_name(
            "Qwen 3.8 27B · OBLITERATED · NInfer NVFP4 · 200K · MTP5 · Vision",
            34
        ),
        "Qwen 3.8 27B · OBLITERATED"
    );
    // The first part alone too long: cut, with the ellipsis inside the width.
    let long = short_model_name("An extremely long first part · and more", 12);
    assert_eq!(long, "An extremel…");
    assert_eq!(long.chars().count(), 12, "the ellipsis is inside the width");
    assert_eq!(short_model_name("", 10), "");
    assert_eq!(short_model_name("Plain", 10), "Plain");
}
