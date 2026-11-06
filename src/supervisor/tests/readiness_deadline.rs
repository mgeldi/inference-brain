//! How long a start may take before the deadline is recorded: the default its engine's spec
//! declares (the timeout of its HTTP readiness, or of its log markers), unless the model's own
//! `readiness_timeout_ms` or the settings' says otherwise, in that order.

use super::*;
use crate::backend_kind::BackendKind;
use crate::config::{Config, parse_config};
use crate::testkit::backend::isolate_cache_dirs;

const CATALOG: &str = include_str!("../../../tests/fixtures/catalog.toml");

fn daemon(temp: &TempDir, edit: impl FnOnce(&mut Config)) -> Supervisor {
    let mut config = parse_config(CATALOG).unwrap();
    isolate_cache_dirs(&mut config, temp);
    edit(&mut config);
    Supervisor::new(config, None)
}

#[test]
fn readiness_deadline_for_log_backends_is_1800_seconds_unless_the_row_overrides() {
    let temp = TempDir::new("supervisor");
    let seconds = Duration::from_secs;

    let plain = daemon(&temp, |_| {});
    assert_eq!(
        plain.readiness_deadline(BackendKind::LlamaCpp, "llama-test"),
        seconds(1_800)
    );
    // The engines that are polled keep the timeouts of their readiness spec.
    assert_eq!(
        plain.readiness_deadline(BackendKind::Vllm, "vllm-test"),
        seconds(30)
    );
    assert_eq!(
        plain.readiness_deadline(BackendKind::FreeToken, "freetoken-test"),
        seconds(1_800)
    );
    // A model that is not in the catalog has nothing to override its engine's default.
    assert_eq!(
        plain.readiness_deadline(BackendKind::LlamaCpp, "not-in-the-catalog"),
        seconds(1_800)
    );

    // The settings' value replaces the default of every engine; the model's replaces both.
    let settings = daemon(&temp, |config| {
        config.settings.readiness_timeout_ms = Some(240_000);
    });
    assert_eq!(
        settings.readiness_deadline(BackendKind::LlamaCpp, "llama-test"),
        seconds(240)
    );
    assert_eq!(
        settings.readiness_deadline(BackendKind::Vllm, "vllm-test"),
        seconds(240)
    );
    let row = daemon(&temp, |config| {
        config.settings.readiness_timeout_ms = Some(240_000);
        for model in &mut config.models {
            if model.key == "llama-test" {
                model.readiness_timeout_ms = Some(120_000);
            }
        }
    });
    assert_eq!(
        row.readiness_deadline(BackendKind::LlamaCpp, "llama-test"),
        seconds(120)
    );
    assert_eq!(
        row.readiness_deadline(BackendKind::NInfer, "ninfer-test"),
        seconds(240)
    );
}
