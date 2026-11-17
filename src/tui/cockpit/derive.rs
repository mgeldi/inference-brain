//! Pure metrics and formatting for the cockpit views.
//!
//! Nothing here touches the model or the terminal: numbers in, numbers or short strings out.
//! Every formatter allocates only the `String` it returns, and every one of them answers junk
//! (`NaN`, infinities, negatives) with a dash instead of a made-up number.

use crate::units::{f64_to_u64_saturating, to_i64_saturating};

/// What a junk number prints as.
const DASH: &str = "—";

// ---- metrics ----------------------------------------------------------------------------------

/// Seconds until the prompt has been processed at the current prefill rate. `Some(0.0)` when
/// it already has been; `None` when the size or the speed is not known yet.
pub(crate) fn prefill_eta_s(prompt_total: u64, prompt_done: u64, prompt_tps: f64) -> Option<f64> {
    if prompt_total == 0 || !prompt_tps.is_finite() || prompt_tps <= 0.0 {
        return None;
    }
    Some(prompt_total.saturating_sub(prompt_done) as f64 / prompt_tps)
}

/// Upper bound on the seconds until generation ends: the tokens still allowed at the current
/// rate. The model may stop sooner, so views prefix it with `≤`. `None` without a token cap
/// or a measured rate.
pub(crate) fn decode_done_in_s(remaining_tokens: Option<u64>, decode_tps: f64) -> Option<f64> {
    if !decode_tps.is_finite() || decode_tps <= 0.0 {
        return None;
    }
    Some(remaining_tokens? as f64 / decode_tps)
}

/// The cached share of a prompt in percent, `0..=100`. `None` for an empty prompt.
pub(crate) fn cache_pct(cached: u64, total: u64) -> Option<f64> {
    if total == 0 {
        return None;
    }
    Some((cached as f64 / total as f64 * 100.0).min(100.0))
}

/// Joules per generated token from a millijoule delta and a token delta. `None` when no token
/// was generated in the interval.
pub(crate) fn joules_per_token(energy_mj_delta: u64, tokens_delta: u64) -> Option<f64> {
    if tokens_delta == 0 {
        return None;
    }
    Some(energy_mj_delta as f64 / 1000.0 / tokens_delta as f64)
}

/// Joules as watt-hours. Junk (`NaN`, negative) counts as no energy.
pub(crate) fn watt_hours(energy_j: f64) -> f64 {
    if energy_j.is_finite() && energy_j > 0.0 {
        energy_j / 3600.0
    } else {
        0.0
    }
}

/// A model's name cut for a narrow place: whole ` · ` parts while they stay within `max`
/// columns (the first one always, cut with `…` if it alone is too long). `HB · Qwen 27B AWQ ·
/// 262K · NVFP4 KV · Vision` at 34 columns is `HB · Qwen 27B AWQ · 262K`.
pub(crate) fn short_model_name(name: &str, max: usize) -> String {
    let width = |text: &str| text.chars().count();
    let mut kept = String::new();
    for part in name.split(" · ") {
        let next = if kept.is_empty() {
            part.to_string()
        } else {
            format!("{kept} · {part}")
        };
        if width(&next) > max {
            if kept.is_empty() {
                let cut: String = part.chars().take(max.saturating_sub(1)).collect();
                return format!("{cut}…");
            }
            break;
        }
        kept = next;
    }
    kept
}

/// Seconds until the weights are in, extrapolating the fill so far: the elapsed time again,
/// scaled by the share still missing. `Some(0.0)` once the expected amount is there; `None`
/// before anything has loaded or when the peak or the elapsed time is unknown.
pub(crate) fn load_eta_s(elapsed_ms: u64, vram_mib: u64, expected_mib: u64) -> Option<f64> {
    if elapsed_ms == 0 || vram_mib == 0 || expected_mib == 0 {
        return None;
    }
    if vram_mib >= expected_mib {
        return Some(0.0);
    }
    Some(elapsed_ms as f64 / 1000.0 * (expected_mib - vram_mib) as f64 / vram_mib as f64)
}

/// Whether a model fits on the card right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fit {
    Fits {
        spare_mib: u64,
    },
    Short {
        missing_mib: u64,
    },
    /// The model has no recorded peak.
    Unknown,
}

/// Judges `need_mib` against the card minus what other processes hold (the loaded model is
/// about to go, so it is not one of them).
pub(crate) fn fits_now(need_mib: Option<u64>, total_mib: u64, other_holders_mib: u64) -> Fit {
    let Some(need) = need_mib else {
        return Fit::Unknown;
    };
    let available = total_mib.saturating_sub(other_holders_mib);
    if need <= available {
        Fit::Fits {
            spare_mib: available - need,
        }
    } else {
        Fit::Short {
            missing_mib: need - available,
        }
    }
}

/// Which gauge a value belongs to, for [`danger`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Gauge {
    Vram,
    Temp,
    Power,
}

/// Whether a reading is in the danger zone: VRAM at 98 % of `max` or more, temperature at
/// 85 °C or more (`max` is unused). Power is never danger: it gets a chip when capped.
pub(crate) fn danger(kind: Gauge, value: f64, max: f64) -> bool {
    match kind {
        Gauge::Vram => {
            value.is_finite() && max.is_finite() && max > 0.0 && value * 100.0 >= max * 98.0
        }
        Gauge::Temp => value.is_finite() && value >= 85.0,
        Gauge::Power => false,
    }
}

// ---- formatters -------------------------------------------------------------------------------

/// `12.3k`-style text from tenths of a unit.
fn tenths(value: u64, unit: char) -> String {
    format!("{}.{}{unit}", value / 10, value % 10)
}

/// A count in at most six characters: `999`, `1.2k`, `80.9k`, `262.1k`, `1.2M`.
pub(crate) fn compact(n: u64) -> String {
    if n < 1_000 {
        return n.to_string();
    }
    let kilo = n.saturating_add(50) / 100;
    if kilo < 10_000 {
        tenths(kilo, 'k')
    } else {
        tenths(n.saturating_add(50_000) / 100_000, 'M')
    }
}

/// Tokens per second: `291`, `7.3k`, and one decimal below ten (`4.6`).
pub(crate) fn rate(tps: f64) -> String {
    if !tps.is_finite() || tps < 0.0 {
        return DASH.to_owned();
    }
    let below_ten = f64_to_u64_saturating((tps * 10.0).round());
    if below_ten < 100 {
        return match below_ten {
            0 => "0".to_owned(),
            _ => format!("{}.{}", below_ten / 10, below_ten % 10),
        };
    }
    let whole = f64_to_u64_saturating(tps.round());
    if whole < 1_000 {
        return whole.to_string();
    }
    let kilo = f64_to_u64_saturating((tps / 100.0).round());
    if kilo < 10_000 {
        tenths(kilo, 'k')
    } else {
        tenths(f64_to_u64_saturating((tps / 100_000.0).round()), 'M')
    }
}

/// A count with a comma between thousands: `80,942`.
pub(crate) fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

/// Two decimals below 10, one decimal below 100, none from there on. The rounded value
/// decides, so 9.996 reads `10.0` and not `10.00`.
fn significant(value: f64) -> String {
    if (value * 100.0).round() < 1_000.0 {
        format!("{value:.2}")
    } else if (value * 10.0).round() < 1_000.0 {
        format!("{value:.1}")
    } else {
        format!("{value:.0}")
    }
}

/// Energy from joules, as Wh (`0.31 Wh`, `89.9 Wh`, `559 Wh`) and from 1000 Wh as kWh
/// (`1.00 kWh`, `12.3 kWh`).
pub(crate) fn energy(energy_j: f64) -> String {
    if !energy_j.is_finite() || energy_j < 0.0 {
        return DASH.to_owned();
    }
    let wh = watt_hours(energy_j);
    if wh >= 999.5 {
        format!("{} kWh", significant(wh / 1_000.0))
    } else {
        format!("{} Wh", significant(wh))
    }
}

/// An amount of money in `currency`: the euro's symbol for `EUR` (`€0.13`), the code after the
/// figure for every other currency (`0.77 CHF`), and whole amounts from a thousand; a dash
/// when the amount is not a figure.
pub(crate) fn money(amount: f64, currency: &str) -> String {
    match format_amount(amount) {
        Some(figure) if currency == "EUR" => format!("€{figure}"),
        Some(figure) => format!("{figure} {currency}"),
        None => DASH.to_owned(),
    }
}

/// The price per kilowatt-hour in `currency`, with the number as the file holds it (up to
/// four decimals, not the two of money amounts): `€0.3285` for the euro, `0.3285 EUR`
/// for every other code.
pub(crate) fn price(per_kwh: f64, currency: &str) -> String {
    let figure = super::config::format_price(per_kwh);
    if currency == "EUR" {
        format!("€{figure}")
    } else {
        format!("{figure} {currency}")
    }
}

/// The number of a money figure: two decimals, dropped from a thousand. `None` for junk
/// (`NaN`, negative), which the callers write as a dash.
fn format_amount(amount: f64) -> Option<String> {
    if !amount.is_finite() || amount < 0.0 {
        return None;
    }
    Some(if (amount * 100.0).round() < 100_000.0 {
        format!("{amount:.2}")
    } else {
        format!("{amount:.0}")
    })
}

/// A read rate: whole `820 MiB/s`, and `1.4 GiB/s` from a gibibyte.
pub(crate) fn bytes_per_s(bytes: u64) -> String {
    let mib = bytes as f64 / 1_048_576.0;
    if mib.round() >= 1_024.0 {
        format!("{:.1} GiB/s", mib / 1_024.0)
    } else {
        format!("{:.0} MiB/s", mib)
    }
}

/// A duration: `5.8 s`, `1m12`, `1h02`.
pub(crate) fn secs(s: f64) -> String {
    if !s.is_finite() || s < 0.0 {
        return DASH.to_owned();
    }
    let tenths = f64_to_u64_saturating((s * 10.0).round());
    if tenths < 600 {
        return format!("{}.{} s", tenths / 10, tenths % 10);
    }
    let total = f64_to_u64_saturating(s.round());
    if total < 3_600 {
        format!("{}m{:02}", total / 60, total % 60)
    } else {
        format!("{}h{:02}", total / 3_600, total % 3_600 / 60)
    }
}

/// How long a process has been up: `14m`, `3h05`, `2d4h`.
pub(crate) fn uptime(ms: u64) -> String {
    let minutes = ms / 60_000;
    let days = minutes / (24 * 60);
    let hours = minutes / 60 % 24;
    let minutes = minutes % 60;
    if days > 0 {
        format!("{days}d{hours}h")
    } else if hours > 0 {
        format!("{hours}h{minutes:02}")
    } else {
        format!("{minutes}m")
    }
}

/// A context length as a model card writes it: `262144` is `262k`, and from a million up it is
/// `1M`, `1.3M`: a header that states 1,048,576 tokens reads `1M`, not `1049k`.
pub(crate) fn context_k(tokens: u64) -> String {
    if tokens.saturating_add(500) < 1_000_000 {
        return format!("{}k", tokens.saturating_add(500) / 1_000);
    }
    let tenths = tokens.saturating_add(50_000) / 100_000;
    match (tenths / 10, tenths % 10) {
        (whole, 0) => format!("{whole}M"),
        (whole, tenth) => format!("{whole}.{tenth}M"),
    }
}

/// MiB as GiB with one decimal, without the unit: `29725` gives `29.0`.
pub(crate) fn gib(mib: u64) -> String {
    let tenths = mib.saturating_mul(10).saturating_add(512) / 1_024;
    format!("{}.{}", tenths / 10, tenths % 10)
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// A timestamp relative to today in the local zone: `today 11:02`, `yesterday`, `Sep 26`,
/// and `2025-12-31` for another year.
pub(crate) fn relative_day(ms: u64, now_ms: u64) -> String {
    relative_day_with(ms, now_ms, local_offset_s)
}

/// [`relative_day`] with the zone supplied: `offset_s` maps a Unix second to the seconds east
/// of UTC in force then.
pub(super) fn relative_day_with(ms: u64, now_ms: u64, offset_s: impl Fn(i64) -> i64) -> String {
    let local = |ms: u64| {
        let unix_s = to_i64_saturating(ms / 1_000);
        unix_s + offset_s(unix_s)
    };
    let (then, now) = (local(ms), local(now_ms));
    let (then_day, now_day) = (then.div_euclid(86_400), now.div_euclid(86_400));
    match now_day - then_day {
        0 => {
            let second = then.rem_euclid(86_400);
            format!("today {:02}:{:02}", second / 3_600, second % 3_600 / 60)
        }
        1 => "yesterday".to_owned(),
        _ => {
            let (year, month, day) = civil_from_days(then_day);
            if year == civil_from_days(now_day).0 {
                format!("{} {day}", MONTHS[month as usize - 1])
            } else {
                format!("{year:04}-{month:02}-{day:02}")
            }
        }
    }
}

/// The time of day with seconds (`11:02:41`) for a moment on today's local date, and
/// [`relative_day`]'s word or date for any other day. RECENT rows a few seconds apart need
/// the seconds.
pub(crate) fn time_of_day(ms: u64, now_ms: u64) -> String {
    time_of_day_with(ms, now_ms, local_offset_s)
}

/// [`time_of_day`] with the zone supplied, as [`relative_day_with`] takes it.
pub(super) fn time_of_day_with(ms: u64, now_ms: u64, offset_s: impl Fn(i64) -> i64) -> String {
    let text = relative_day_with(ms, now_ms, &offset_s);
    if text.starts_with("today ") {
        let unix_s = to_i64_saturating(ms / 1_000);
        let second = (unix_s + offset_s(unix_s)).rem_euclid(86_400);
        format!(
            "{:02}:{:02}:{:02}",
            second / 3_600,
            second % 3_600 / 60,
            second % 60
        )
    } else {
        text
    }
}

/// Seconds east of UTC at `unix_s` in the process's local zone; `0` if the zone is unreadable.
fn local_offset_s(unix_s: i64) -> i64 {
    crate::platform::local_offset(unix_s)
}

/// Proleptic Gregorian `(year, month 1..=12, day 1..=31)` of a day count since 1970-01-01.
pub(super) fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    // The algorithm yields a day in 1..=31 and a month in 1..=12; the fallbacks are never read.
    let day = u32::try_from(day_of_year - (153 * shifted_month + 2) / 5 + 1).unwrap_or(1);
    let month = u32::try_from(if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    })
    .unwrap_or(1);
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// The day count since 1970-01-01 of a proleptic Gregorian date: the inverse of
/// [`civil_from_days`].
pub(super) fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    // March-based year, the same shift the inverse applies.
    let (y, m) = if month > 2 {
        (year, month as i64)
    } else {
        (year - 1, month as i64 + 12)
    };
    let era = y.div_euclid(400);
    let y_of_era = y.rem_euclid(400);
    let day_of_year = (153 * (m - 3).rem_euclid(12) + 2) / 5 + day as i64 - 1;
    let day_of_era = y_of_era * 365 + y_of_era / 4 - y_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}
