//! Small terminal form for values that do not fit the tray's preset lists.

use super::error::{AppError, InvalidAnswer};
use crate::hibernation_policy::{GIB_BYTES, HibernationPolicy, UnsupportedBackendPolicy};
use std::io::{BufRead, IsTerminal, Write};
use std::path::Path;

pub(crate) fn run_editor(socket: &Path) -> Result<(), AppError> {
    let current = crate::app::client::hibernation_policy(socket)?;
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut input = stdin.lock();
    let mut output = stdout.lock();
    writeln!(
        output,
        "Inference Brain · Hibernation\nEnter a value, or press Enter to keep the current value. Type cancel to leave.\n"
    )?;
    match edit_policy(&current, &mut input, &mut output)? {
        Some(policy) => {
            crate::app::client::save_hibernation_policy(socket, &policy)?;
            writeln!(
                output,
                "\nSaved: sleep {}, {} idle minutes, {} conversations, {} GiB.",
                if policy.enabled { "on" } else { "off" },
                policy.idle_minutes,
                policy.max_contexts,
                crate::app::menu::format_gib(policy.max_cache_bytes)
            )?;
        }
        None => writeln!(output, "\nCancelled. Settings were not changed.")?,
    }
    if stdin.is_terminal() {
        write!(output, "Press Enter to close.").and_then(|()| output.flush())?;
        let mut line = String::new();
        // best effort: end of input or a read error leaves the line empty, which keeps the current setting
        let _ = input.read_line(&mut line);
    }
    Ok(())
}

pub(crate) fn edit_policy<R: BufRead, W: Write>(
    current: &HibernationPolicy,
    input: &mut R,
    output: &mut W,
) -> Result<Option<HibernationPolicy>, AppError> {
    let mut form = Form { input, output };
    let Some(enabled) = form.enabled(current.enabled)? else {
        return Ok(None);
    };
    let Some(idle_minutes) = form.idle_minutes(current.idle_minutes)? else {
        return Ok(None);
    };
    let Some(max_contexts) = form.max_contexts(current.max_contexts)? else {
        return Ok(None);
    };
    let Some(max_cache_bytes) = form.max_cache_bytes(current.max_cache_bytes)? else {
        return Ok(None);
    };
    let Some(unsupported_backend) = form.unsupported_backend(current.unsupported_backend)? else {
        return Ok(None);
    };
    let policy = HibernationPolicy {
        enabled,
        idle_minutes,
        max_contexts,
        max_cache_bytes,
        unsupported_backend,
    };
    policy.validate()?;
    Ok(Some(policy))
}

/// The terminal the form asks its questions on.
struct Form<'a, R, W> {
    input: &'a mut R,
    output: &'a mut W,
}

impl<R: BufRead, W: Write> Form<'_, R, W> {
    fn enabled(&mut self, current: bool) -> Result<Option<bool>, AppError> {
        let shown = if current { "on" } else { "off" };
        self.ask(
            "Sleep after inactivity (on/off)",
            shown,
            current,
            parse_on_off,
        )
    }

    fn idle_minutes(&mut self, current: u64) -> Result<Option<u64>, AppError> {
        self.ask(
            "Idle timeout (minutes)",
            &current.to_string(),
            current,
            parse_minutes,
        )
    }

    fn max_contexts(&mut self, current: usize) -> Result<Option<usize>, AppError> {
        self.ask(
            "Saved conversations",
            &current.to_string(),
            current,
            parse_positive_count,
        )
    }

    fn max_cache_bytes(&mut self, current: u64) -> Result<Option<u64>, AppError> {
        self.ask(
            "Cache size (GiB)",
            &crate::app::menu::format_gib(current),
            current,
            parse_gib,
        )
    }

    fn unsupported_backend(
        &mut self,
        current: UnsupportedBackendPolicy,
    ) -> Result<Option<UnsupportedBackendPolicy>, AppError> {
        let shown = if current == UnsupportedBackendPolicy::Unload {
            "unload"
        } else {
            "keep"
        };
        self.ask(
            "Models without saved state (unload/keep)",
            shown,
            current,
            parse_unload_or_keep,
        )
    }

    /// Asks until the answer parses. `None` when the user cancels or the input ends; an empty
    /// answer keeps `current`.
    fn ask<T: Copy>(
        &mut self,
        label: &str,
        shown: &str,
        current: T,
        parse: impl Fn(&str) -> Result<T, InvalidAnswer>,
    ) -> Result<Option<T>, AppError> {
        loop {
            write!(self.output, "{label} [{shown}]: ").and_then(|()| self.output.flush())?;
            let mut line = String::new();
            if self.input.read_line(&mut line)? == 0 {
                return Ok(None);
            }
            let value = line.trim();
            if value.eq_ignore_ascii_case("cancel") {
                return Ok(None);
            }
            if value.is_empty() {
                return Ok(Some(current));
            }
            match parse(&value.to_ascii_lowercase()) {
                Ok(value) => return Ok(Some(value)),
                Err(error) => writeln!(self.output, "{error}. Try again.")?,
            }
        }
    }
}

fn parse_on_off(value: &str) -> Result<bool, InvalidAnswer> {
    match value {
        "on" | "yes" | "true" => Ok(true),
        "off" | "no" | "false" => Ok(false),
        _ => Err(InvalidAnswer::OnOrOff),
    }
}

fn parse_minutes(value: &str) -> Result<u64, InvalidAnswer> {
    let minutes = value
        .parse::<u64>()
        .map_err(|_| InvalidAnswer::PositiveWholeNumber)?;
    if minutes == 0 || minutes.checked_mul(60).is_none() {
        return Err(InvalidAnswer::Minutes);
    }
    Ok(minutes)
}

fn parse_positive_count(value: &str) -> Result<usize, InvalidAnswer> {
    value
        .parse::<usize>()
        .ok()
        .filter(|value| *value > 0)
        .ok_or(InvalidAnswer::PositiveWholeNumber)
}

fn parse_unload_or_keep(value: &str) -> Result<UnsupportedBackendPolicy, InvalidAnswer> {
    match value {
        "unload" => Ok(UnsupportedBackendPolicy::Unload),
        "keep" | "keep_loaded" => Ok(UnsupportedBackendPolicy::KeepLoaded),
        _ => Err(InvalidAnswer::UnloadOrKeep),
    }
}

pub(crate) fn parse_gib(input: &str) -> Result<u64, InvalidAnswer> {
    let error = || InvalidAnswer::Gib;
    let (whole, fraction) = input.split_once('.').unwrap_or((input, ""));
    if whole.is_empty()
        || !whole.bytes().all(|byte| byte.is_ascii_digit())
        || fraction.len() > 9
        || !fraction.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(error());
    }
    let whole = whole.parse::<u128>().map_err(|_| error())?;
    let fraction_bytes = if fraction.is_empty() {
        0
    } else {
        fraction.parse::<u128>().map_err(|_| error())? * u128::from(GIB_BYTES)
            / 10_u128.pow(crate::units::saturating_u32_from_usize(fraction.len()))
    };
    let bytes = whole
        .checked_mul(u128::from(GIB_BYTES))
        .and_then(|value| value.checked_add(fraction_bytes))
        .and_then(|value| u64::try_from(value).ok())
        .filter(|value| *value > 0)
        .ok_or_else(error)?;
    Ok(bytes)
}

#[cfg(test)]
mod limits_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_form_accepts_each_policy_field_and_decimal_gib() {
        let mut input = std::io::Cursor::new("on\n37\n11\n1.25\nkeep\n");
        let changed = edit_policy(&HibernationPolicy::default(), &mut input, &mut Vec::new())
            .unwrap()
            .unwrap();
        assert!(changed.enabled);
        assert_eq!(changed.idle_minutes, 37);
        assert_eq!(changed.max_contexts, 11);
        assert_eq!(changed.max_cache_bytes, GIB_BYTES + GIB_BYTES / 4);
        assert_eq!(
            changed.unsupported_backend,
            UnsupportedBackendPolicy::KeepLoaded
        );
    }

    #[test]
    fn blank_fields_preserve_exact_preferences_and_eof_cancels_the_entire_form() {
        let current = HibernationPolicy {
            max_cache_bytes: 123456789,
            ..HibernationPolicy::default()
        };
        let mut input = std::io::Cursor::new("\n\n\n\n\n");
        assert_eq!(
            edit_policy(&current, &mut input, &mut Vec::new()).unwrap(),
            Some(current.clone())
        );
        let mut input = std::io::Cursor::new("on\n23\n");
        assert_eq!(
            edit_policy(&current, &mut input, &mut Vec::new()).unwrap(),
            None
        );
    }

    #[test]
    fn invalid_custom_values_retry_before_any_policy_is_published() {
        let mut input = std::io::Cursor::new("maybe\non\n0\n7\n0\n3\n-1\n0.5\nother\nunload\n");
        let mut output = Vec::new();
        let changed = edit_policy(&HibernationPolicy::default(), &mut input, &mut output)
            .unwrap()
            .unwrap();
        assert_eq!(changed.idle_minutes, 7);
        assert_eq!(changed.max_contexts, 3);
        assert_eq!(changed.max_cache_bytes, GIB_BYTES / 2);
        assert!(String::from_utf8(output).unwrap().contains("Try again"));
    }

    #[test]
    fn decimal_sizes_are_positive_bounded_and_do_not_use_floating_point() {
        assert_eq!(parse_gib("123").unwrap(), 123 * GIB_BYTES);
        assert_eq!(parse_gib("0.000000001").unwrap(), 1);
        for invalid in [
            "0",
            "-1",
            "NaN",
            "inf",
            "1e9",
            "1.0000000000",
            "9999999999999999999999999999999999999999999999",
        ] {
            assert!(parse_gib(invalid).is_err(), "{invalid}");
        }
    }
}
