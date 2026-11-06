//! Context-probe helpers the cockpit reads: whether a finished run's recommendation may be
//! applied, whether a run finished between two snapshots, and how the MTP acceptance of a
//! result reads in one cell.

use super::Fetch;
use super::data::truncate;
use serde_json::Value;

/// A finished probe's recommendation may be applied: no probe is running and the last result
/// says it can be.
pub(super) fn context_probe_can_apply_value(value: &Value) -> bool {
    value.get("active").map(Value::is_null).unwrap_or(true)
        && value
            .get("last_result")
            .and_then(|last| last.get("can_apply"))
            .and_then(Value::as_bool)
            .unwrap_or(false)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ContextProbeApplyCandidate {
    pub(super) result_id: u64,
    pub(super) recommended_context: u64,
    pub(super) model: String,
}

pub(super) fn context_probe_apply_candidate(
    context_probe: &Fetch<Value>,
) -> Option<ContextProbeApplyCandidate> {
    let value = context_probe.loaded()?;
    if !context_probe_can_apply_value(value) {
        return None;
    }
    let last = value.get("last_result")?;
    Some(ContextProbeApplyCandidate {
        result_id: last.get("id").and_then(Value::as_u64)?,
        recommended_context: last.get("recommended_context").and_then(Value::as_u64)?,
        model: last
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or("-")
            .to_string(),
    })
}

pub(super) fn context_probe_finished_since(
    previous: &Fetch<Value>,
    current: &Fetch<Value>,
) -> bool {
    let (Some(previous), Some(current)) = (previous.loaded(), current.loaded()) else {
        return false;
    };
    let previous_active = previous
        .get("active")
        .is_some_and(|active| !active.is_null());
    let current_idle = current.get("active").map(Value::is_null).unwrap_or(true);
    let completed = current
        .get("last_result")
        .and_then(|last| last.get("status"))
        .and_then(Value::as_str)
        == Some("completed");
    previous_active && current_idle && completed
}

/// The MTP acceptance of a probe result as one cell: `62% 130/210` when the counts are given,
/// else the percentage alone, else the text cut to fit.
pub(super) fn context_probe_mtp_summary(value: &str) -> String {
    let tokens = value.split_whitespace().collect::<Vec<_>>();
    let percent = tokens
        .first()
        .and_then(|token| token.parse::<f64>().ok())
        .map(|ratio| format!("{:.0}%", ratio * 100.0));
    let accepted = tokens
        .windows(2)
        .find(|pair| pair[1] == "accepted")
        .map(|pair| pair[0].trim_matches(|c| c == '(' || c == ')'));
    let generated = tokens
        .windows(2)
        .find(|pair| pair[1] == "generated)")
        .or_else(|| tokens.windows(2).find(|pair| pair[1] == "generated"))
        .map(|pair| pair[0].trim_matches(|c| c == '(' || c == ')'));
    match (percent, accepted, generated) {
        (Some(percent), Some(accepted), Some(generated)) => {
            format!("{percent} {accepted}/{generated}")
        }
        (Some(percent), _, _) => percent,
        _ => truncate(value, 14),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mtp_acceptance_reads_as_a_percentage_with_counts_when_given() {
        assert_eq!(
            context_probe_mtp_summary("0.62 (130 accepted / 210 generated)"),
            "62% 130/210"
        );
        assert_eq!(
            context_probe_mtp_summary("0.62 130 accepted 210 generated"),
            "62% 130/210"
        );
        assert_eq!(context_probe_mtp_summary("0.5"), "50%");
        assert_eq!(
            context_probe_mtp_summary("not measured by this backend at all"),
            "not measured …"
        );
    }
}
