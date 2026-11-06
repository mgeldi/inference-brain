//! What a probe reads back from a llama.cpp backend: the context it loaded, its decode speed and
//! draft acceptance from its log, the context of its slots from `/slots`, and the model memory
//! from a GPU snapshot.
//!
//! These readers know llama.cpp's wording and run only for a backend whose capabilities declare
//! `context_probe` (`probe_target_model` refuses the others). A line or field that is not there is
//! `None`, never an error: a case then reports what it could measure.

use super::status::CaseStatus;
use serde_json::Value;
use std::fs;
use std::path::Path;

pub(super) fn gpu_model_mib(json: &str) -> Option<u64> {
    serde_json::from_str::<Value>(json)
        .ok()?
        .get("model_memory_mib")
        .and_then(Value::as_u64)
}

pub(super) fn status_after_reported_context(
    status: CaseStatus,
    requested: u64,
    reported: Option<u64>,
) -> CaseStatus {
    if status.is_ok() && reported.is_some_and(|reported| reported != requested) {
        CaseStatus::InvalidContext
    } else {
        status
    }
}

pub(super) fn extract_reported_context(path: &Path) -> Option<u64> {
    let log = fs::read_to_string(path).ok()?;
    reported_context_from_log(&log)
}

fn reported_context_from_log(log: &str) -> Option<u64> {
    log.lines()
        .find(|line| line.contains("slot") && line.contains("load_model") && line.contains("n_ctx"))
        .and_then(number_after_n_ctx)
        .or_else(|| {
            log.lines()
                .find(|line| line.contains("llama_context:") && line.contains("n_ctx_seq"))
                .and_then(number_after_n_ctx)
        })
        .or_else(|| {
            log.lines()
                .find(|line| line.contains("llama_context:") && line.contains("n_ctx"))
                .and_then(number_after_n_ctx)
        })
        .or_else(|| {
            log.lines()
                .filter(|line| line.contains("-c "))
                .find_map(|line| line.rsplit("-c ").next().and_then(first_number))
        })
}

fn number_after_n_ctx(line: &str) -> Option<u64> {
    line.split("n_ctx").nth(1).and_then(first_number)
}

pub(super) fn extract_decode_tps(path: &Path) -> Option<f64> {
    let log = fs::read_to_string(path).ok()?;
    log.lines().rev().find_map(|line| {
        line.split("tokens per second")
            .next()
            .filter(|_| line.contains("tokens per second"))
            .and_then(last_float)
    })
}

pub(super) fn extract_draft_acceptance(path: &Path) -> Option<String> {
    let log = fs::read_to_string(path).ok()?;
    log.lines().rev().find_map(|line| {
        line.split("draft acceptance rate =")
            .nth(1)
            .map(str::trim)
            .map(str::to_string)
    })
}

fn first_number(input: &str) -> Option<u64> {
    let digits = input
        .chars()
        .skip_while(|ch| !ch.is_ascii_digit())
        .take_while(|ch| ch.is_ascii_digit())
        .collect::<String>();
    (!digits.is_empty()).then(|| digits.parse().ok()).flatten()
}

fn last_float(input: &str) -> Option<f64> {
    let mut current = String::new();
    let mut last = None;
    for ch in input.chars() {
        if ch.is_ascii_digit() || ch == '.' {
            current.push(ch);
        } else if !current.is_empty() {
            // best effort: a non-numeric log field is not a measurement
            last = current.parse::<f64>().ok();
            current.clear();
        }
    }
    if !current.is_empty() {
        // best effort: a non-numeric log field is not a measurement
        last = current.parse::<f64>().ok();
    }
    last
}

pub(super) fn slot_context(slots_json: &str) -> Option<u64> {
    let value = serde_json::from_str::<Value>(slots_json).ok()?;
    value
        .as_array()?
        .iter()
        .filter_map(|slot| slot.get("n_ctx").and_then(Value::as_u64))
        .max()
}
