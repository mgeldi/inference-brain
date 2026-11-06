//! Raw request electricity evidence. Prices are applied by the view, never stored here.

use serde::{Deserialize, Serialize};

/// Why an electricity checkpoint could not be saved to the model history. It serializes as
/// `{"code", "message"}`, the shape in which the status document reports a history failure.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(untagged)]
pub(crate) enum CheckpointError {
    /// The history refused the counters or could not store them; `message` is its text, unchanged.
    #[error("{message}")]
    NotSaved { code: String, message: String },
}

pub(crate) type ElectricityCheckpointFn = std::sync::Arc<
    dyn Fn(
            Option<crate::backend_kind::BackendKind>,
            Option<crate::units::Port>,
            &crate::performance::PerformanceSnapshot,
        ) -> Result<(), CheckpointError>
        + Send
        + Sync,
>;

#[derive(Clone)]
pub(crate) struct ElectricityCheckpoint(pub ElectricityCheckpointFn);

impl std::fmt::Debug for ElectricityCheckpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ElectricityCheckpoint")
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct EnergyLedger {
    pub energy_j: f64,
    pub output_tokens: u64,
    pub requests: u64,
    pub approximate_requests: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct ElectricityTotals {
    /// All requests with complete GPU energy readings.
    pub gpu: EnergyLedger,
    /// Requests with complete GPU and CPU-package readings, with their combined energy.
    pub system: EnergyLedger,
    /// All reported output, including output without a measured request window.
    pub reported_output_tokens: u64,
    /// Distinct finished request records seen, including unmeasurable and failed requests.
    pub observed_requests: u64,
}

impl EnergyLedger {
    pub(crate) fn is_valid(&self) -> bool {
        self.energy_j.is_finite()
            && self.energy_j >= 0.0
            && self.approximate_requests <= self.requests
            && (self.requests > 0 || (self.energy_j == 0.0 && self.output_tokens == 0))
    }
}

impl ElectricityTotals {
    pub(crate) fn is_valid(&self) -> bool {
        self.gpu.is_valid()
            && self.system.is_valid()
            && self.gpu.requests <= self.observed_requests
            && self.system.requests <= self.gpu.requests
            && self.system.output_tokens <= self.gpu.output_tokens
            && self.gpu.output_tokens <= self.reported_output_tokens
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model_history::{Counter, HistoryError};

    #[test]
    fn checkpoint_error_text_matches_history_error() {
        for (code, message, history) in [
            (
                "history_counter_overflow",
                "history electricity counter overflow",
                HistoryError::CounterOverflow(Counter::Electricity),
            ),
            (
                "profile_identity_conflict",
                "profile abc changed label",
                HistoryError::ProfileLabelChanged {
                    profile: "abc".to_owned(),
                },
            ),
            (
                "invalid_history_value",
                "history electricity must have finite non-negative joules and consistent request/token counters",
                HistoryError::InvalidElectricity,
            ),
            (
                "history_profile_limit",
                "model speed history profile limit reached",
                HistoryError::ProfileLimit,
            ),
        ] {
            assert_eq!(
                (history.code(), history.to_string()),
                (code, message.to_owned())
            );
            let checkpoint = CheckpointError::from(history.clone());
            assert_eq!(checkpoint.to_string(), history.to_string());
            // Compared as text: `Value` equality ignores the order of the keys.
            assert_eq!(
                serde_json::to_string(&checkpoint).unwrap(),
                serde_json::to_string(&history).unwrap(),
                "the status document keeps its {{code, message}} shape"
            );
        }
    }

    #[test]
    fn checkpoint_error_serializes_to_the_exact_status_document_text() {
        let checkpoint = CheckpointError::from(HistoryError::CounterOverflow(Counter::Electricity));

        assert_eq!(
            serde_json::to_string(&checkpoint).unwrap(),
            r#"{"code":"history_counter_overflow","message":"history electricity counter overflow"}"#
        );
    }
}
