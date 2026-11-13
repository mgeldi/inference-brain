//! The output of an engine that reports no figures of its own (vLLM), as the public port counted it
//! (WIN-183): the `usage.completion_tokens` its answers carried, per launch, into the reported
//! output the speed history keeps (`ElectricityTotals::reported_output_tokens`), so that "a model
//! answered on this PC" (`product::engine_facts::answered_models`) survives a daemon restart.
//!
//! The figure's source is the kind's own declaration: an engine whose `request_telemetry` names a
//! `gap` has no output figures but the port's, so every reported output of such a model is
//! gateway-counted. No time is taken from it; the port does not time an engine's decode.
//!
//! The port counts per model since the daemon started, and a launch restarts this struct: the count
//! at the first observation of a launch is its baseline, and the launch's output is the growth from
//! there. Start at [`ActiveEnergy::observe_gateway_output`]. Every platform.

use super::ActiveEnergy;
use crate::protocol::request_telemetry::RequestTelemetryDto;

impl ActiveEnergy {
    /// Takes the port's count of `model`'s output into the reported output, when the engine gives
    /// none of its own (`telemetry.gap`) and `telemetry` is about `model`. A launch's first
    /// observation sets the baseline; nothing is counted while no launch is followed.
    pub(crate) fn observe_gateway_output(&mut self, model: &str, telemetry: &RequestTelemetryDto) {
        if self.generation.is_none()
            || telemetry.gap.is_none()
            || telemetry.model.as_deref() != Some(model)
        {
            return;
        }
        let counted = telemetry.gateway.completion_tokens;
        let baseline = *self.gateway_baseline.get_or_insert(counted);
        self.reported_output_tokens = self
            .reported_output_tokens
            .max(counted.saturating_sub(baseline));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::request_telemetry::{GatewayRequestsDto, TelemetryGapDto};
    use crate::units::Generation;

    fn counted(model: &str, completion_tokens: u64, gap: bool) -> RequestTelemetryDto {
        RequestTelemetryDto {
            model: Some(model.to_owned()),
            source: (!gap).then(|| "llama-cpp-metrics".to_owned()),
            gap: gap.then(TelemetryGapDto::default),
            gateway: GatewayRequestsDto {
                completion_tokens,
                ..GatewayRequestsDto::default()
            },
        }
    }

    fn launch(generation: u64) -> ActiveEnergy {
        let mut energy = ActiveEnergy::new();
        energy.sample(Some(Generation::from(generation)), 1_000, None, None);
        energy
    }

    #[test]
    fn the_port_counts_the_output_of_an_engine_without_figures_from_the_launch_on() {
        let mut energy = launch(1);
        energy.observe_gateway_output("vllm-row", &counted("vllm-row", 900, true));
        assert_eq!(
            energy.electricity().reported_output_tokens,
            0,
            "an earlier launch's"
        );
        energy.observe_gateway_output("vllm-row", &counted("vllm-row", 1_200, true));
        assert_eq!(energy.electricity().reported_output_tokens, 300);
        // The next launch starts from the count it finds.
        energy.sample(Some(Generation::from(2)), 2_000, None, None);
        energy.observe_gateway_output("vllm-row", &counted("vllm-row", 1_200, true));
        energy.observe_gateway_output("vllm-row", &counted("vllm-row", 1_250, true));
        assert_eq!(energy.electricity().reported_output_tokens, 50);
    }

    #[test]
    fn an_engine_with_figures_another_model_and_no_launch_are_not_counted() {
        let mut energy = launch(1);
        energy.observe_gateway_output("llama-row", &counted("llama-row", 0, false));
        energy.observe_gateway_output("llama-row", &counted("llama-row", 500, false));
        energy.observe_gateway_output("vllm-row", &counted("other-row", 0, true));
        energy.observe_gateway_output("vllm-row", &counted("other-row", 500, true));
        assert_eq!(energy.electricity().reported_output_tokens, 0);
        let mut idle = ActiveEnergy::new();
        idle.observe_gateway_output("vllm-row", &counted("vllm-row", 500, true));
        assert_eq!(idle.electricity().reported_output_tokens, 0);
    }
}
