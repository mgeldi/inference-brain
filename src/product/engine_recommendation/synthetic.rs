//! Synthetic machines and synthetic measurements for the tests of the recommendation: the same
//! facts in the unit tests of the ranking and in the wire document the window reads.

use super::evidence::Evidence;
use super::machine::{Card, Machine};
use crate::backend_kind::{BackendKind, GpuVendor};

/// The model the synthetic figures answered.
pub(super) const MODEL: &str = "example-org/Example-MoE-GGUF/Example-Q4_K_M.gguf";

/// A PC with at most one card of `vendor` with `card_mib` of memory, and `ram_gib` of system
/// memory. Its name is `Example Card`, which no bandwidth table of `product::pairs::gpus` carries.
pub(super) fn machine(vendor: Option<GpuVendor>, card_mib: u64, ram_gib: u64) -> Machine {
    Machine {
        cards: vendor
            .into_iter()
            .map(|vendor| Card {
                vendor,
                name: "Example Card".to_owned(),
                memory_mib: Some(card_mib),
                compute_cap: None,
            })
            .collect(),
        ram_mib: Some(ram_gib * 1024),
        processor_graphics: false,
    }
}

/// A figure that `backend` at `build` answered `MODEL` at, on one card of 24 GiB in a machine with
/// 64 GiB of system memory.
pub(super) fn figure(backend: BackendKind, build: &str, tokens_per_second: f64) -> Evidence {
    Evidence {
        backend,
        build: build.to_owned(),
        flavour: String::new(),
        model: MODEL.to_owned(),
        tokens_per_second,
        measured_on: "2026-10-12".to_owned(),
        card_mib: Some(24_576),
        gpu_count: Some(1),
        ram_mib: Some(64 * 1024),
    }
}

/// The same figure for another model.
pub(super) fn on_model(model: &str, mut evidence: Evidence) -> Evidence {
    model.clone_into(&mut evidence.model);
    evidence
}
