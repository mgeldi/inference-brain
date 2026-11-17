//! The Hugging Face choice of a quantisation keeps the one reserve of system memory
//! (`launcher::fit::ram_margin`) when the machine has no card and the host's memory is the budget,
//! and the 2 GiB headroom it always kept of a card's memory otherwise.

use super::files::{FileRole, FitBudget, HubFile, RepoFiles};

const GIB: u64 = 1024 * 1024 * 1024;

fn repo() -> RepoFiles {
    let file = |quant: &str, bytes: u64| HubFile {
        path: format!("Widget-7B-{quant}.gguf"),
        quant: Some(quant.to_owned()),
        role: FileRole::Model,
        bytes,
        sha256: Some(format!("{bytes:064x}")),
        parts: Vec::new(),
    };
    RepoFiles {
        repo: "acme-lab/widget-7b-gguf".to_owned(),
        gated: false,
        licence: Some("mit".to_owned()),
        licence_link_only: false,
        revision: None,
        folder: Vec::new(),
        model_folder: None,
        architecture: None,
        files: vec![file("Q8_0", 8 * GIB), file("BF16", 14 * GIB)],
    }
}

fn chosen(budget: &FitBudget) -> (Option<String>, u64) {
    let fit = repo().fit(budget);
    (fit.chosen.and_then(|file| file.quant), fit.reserve_bytes)
}

#[test]
fn a_host_without_a_card_keeps_the_reserve_of_system_memory_free() {
    // 17 GiB of memory: the reserve is 4 GiB (5 % is 0.85), so 13 GiB are the model's. The 2 GiB of
    // a card's headroom would have offered the 14 GiB file.
    let host = FitBudget {
        gpu: None,
        bytes: 17 * GIB,
    };
    assert_eq!(chosen(&host), (Some("Q8_0".to_owned()), 4 * GIB));
    let fit = repo().fit(&host);
    assert!(fit.reason.contains("4.0 GiB kept free"), "{}", fit.reason);
}

#[test]
fn five_percent_of_a_large_host_is_more_than_four_gib() {
    // 100 GiB of memory: the reserve is 5 GiB, which the fit says and keeps; the 14 GiB file fits.
    let large = FitBudget {
        gpu: None,
        bytes: 100 * GIB,
    };
    assert_eq!(chosen(&large), (Some("BF16".to_owned()), 5 * GIB));
}

#[test]
fn a_card_keeps_its_two_gib_headroom_whatever_the_host_holds() {
    let card = FitBudget {
        gpu: Some("Widget GPU".to_owned()),
        bytes: 17 * GIB,
    };
    assert_eq!(chosen(&card), (Some("BF16".to_owned()), 2 * GIB));
}
