//! `measured_for`, the door the pair recommendation reads one model's speed through, and the
//! measurements the build ships as evidence for every PC (`Library::shipping`).

use super::evidence::Evidence;
use super::library::Library;
use super::synthetic::{MODEL, figure, machine, on_model};
use super::{Machine, measured_for};
use crate::backend_kind::{BackendKind, GpuVendor};
use crate::product::pairs::MEASURED;
use crate::testkit::TempDir;

/// A PC like the synthetic figures' rig: one 24 GiB NVIDIA card and 64 GiB of system memory.
fn pc() -> Machine {
    machine(Some(GpuVendor::Nvidia), 24_576, 64)
}

fn of(figures: &[Evidence], reference: Option<&str>) -> Option<super::evidence::Measured> {
    measured_for(&pc(), figures, BackendKind::LlamaCpp, MODEL, reference)
}

#[test]
fn a_figure_of_the_class_speaks_with_the_rig_it_was_taken_on() {
    let measured = of(
        &[figure(BackendKind::LlamaCpp, "b11574", 61.5)],
        Some("b11574"),
    )
    .expect("a measured figure");
    assert_eq!(measured.build, "b11574");
    assert!((measured.tokens_per_second - 61.5).abs() < f64::EPSILON);
    assert!(!measured.build_differs);
    assert_eq!(measured.measured_on, "2026-10-12");
    assert_eq!(
        (measured.card_mib, measured.gpu_count, measured.ram_mib),
        (Some(24_576), Some(1), Some(64 * 1024))
    );
}

#[test]
fn another_model_another_engine_or_another_class_of_rig_says_nothing() {
    let llama = figure(BackendKind::LlamaCpp, "b11574", 61.5);
    assert_eq!(
        measured_for(
            &pc(),
            &[on_model("example-org/Other/File.gguf", llama.clone())],
            BackendKind::LlamaCpp,
            MODEL,
            None
        ),
        None
    );
    assert_eq!(
        measured_for(
            &pc(),
            std::slice::from_ref(&llama),
            BackendKind::Strata,
            MODEL,
            None
        ),
        None
    );
    // A card of three times the memory, one of a third, two cards, and the processor flavour.
    let mut big = llama.clone();
    big.card_mib = Some(3 * 24_576);
    let mut small = llama.clone();
    small.card_mib = Some(8_192);
    let mut two = llama.clone();
    two.gpu_count = Some(2);
    let mut cpu = llama.clone();
    cpu.flavour = "cpu".to_owned();
    for figure in [big, small, two, cpu] {
        assert_eq!(of(std::slice::from_ref(&figure), None), None, "{figure:?}");
    }
    // A figure that states no card cannot be compared with this PC's.
    let mut unstated = llama;
    unstated.card_mib = None;
    assert_eq!(of(&[unstated], None), None);
    assert_eq!(of(&[], None), None);
}

#[test]
fn the_build_the_person_gets_speaks_and_the_newest_says_so_when_there_is_none() {
    let figures = [
        figure(BackendKind::LlamaCpp, "b10", 50.0),
        figure(BackendKind::LlamaCpp, "b12", 80.0),
    ];
    let own = of(&figures, Some("b10")).expect("a figure");
    assert_eq!((own.build.as_str(), own.build_differs), ("b10", false));
    assert!((own.tokens_per_second - 50.0).abs() < f64::EPSILON);
    let other = of(&figures, Some("b11")).expect("a figure");
    assert_eq!((other.build.as_str(), other.build_differs), ("b12", true));
    // Nothing is registered and the product installs nothing: the newest, with no claim.
    let none = of(&figures, None).expect("a figure");
    assert_eq!((none.build.as_str(), none.build_differs), ("b12", false));
}

#[test]
fn the_median_of_a_build_counts_and_its_nearest_figure_carries_the_rig() {
    let mut low = figure(BackendKind::LlamaCpp, "b10", 60.0);
    low.card_mib = Some(20_480);
    low.measured_on = "2026-10-01".to_owned();
    let mut high = figure(BackendKind::LlamaCpp, "b10", 140.0);
    high.measured_on = "2026-10-02".to_owned();
    let mut middle = figure(BackendKind::LlamaCpp, "b10", 62.0);
    middle.card_mib = Some(22_528);
    middle.measured_on = "2026-10-03".to_owned();
    let measured = of(&[low, high, middle], Some("b10")).expect("a figure");
    assert!((measured.tokens_per_second - 62.0).abs() < f64::EPSILON);
    assert_eq!(
        (measured.card_mib, measured.measured_on.as_str()),
        (Some(22_528), "2026-10-03")
    );
}

fn recipe(id: &str, status: &str, rate: &str) -> String {
    format!(
        r#"id = "{id}"
status = "{status}"

[model]
repo = "example-org/Example-MoE-GGUF"
file = "Example-Q4_K_M.gguf"
quant = "Q4_K_M"

[engine]
backend = "llama-cpp"
build = "b11574"

{rate}
[provenance]
measured_on = "2026-10-12"
hardware = "one 24 GB card"
vram_mib = 24576
gpu_count = 1
ram_mib = 65536
backend_revision = "llama-cpp b11574"
method = "synthetic: the numbers are invented for the test"
"#
    )
}

#[test]
fn the_measurements_the_build_ships_are_evidence_on_every_pc() {
    let measured = recipe(
        "shipped",
        "measured",
        "[throughput]\ndecode_tokens_per_second = 44.0\n",
    );
    let example = recipe("example", "example", "");
    let library = Library::shipping(&[measured.as_str(), example.as_str(), "not a recipe"]);
    // Only the measured recipe that states a rate counts; the rest are left out.
    let temp = TempDir::new("shipped-evidence");
    let loaded = library.read(&temp.join("recipes"));
    assert_eq!(loaded.evidence.len(), 1);
    assert!((loaded.evidence[0].tokens_per_second - 44.0).abs() < f64::EPSILON);
    assert!(!loaded.unreadable && loaded.skipped.is_empty());
    // A directory that cannot be read leaves them in place, and a recipe of the directory comes
    // after them.
    temp.write("unreadable", "a file where a directory should be");
    let loaded = library.read(&temp.join("unreadable"));
    assert!(loaded.unreadable);
    assert_eq!(loaded.evidence.len(), 1);
    temp.write(
        "recipes/own.toml",
        recipe(
            "own",
            "measured",
            "[throughput]\ndecode_tokens_per_second = 51.0\n",
        ),
    );
    let loaded = library.read(&temp.join("recipes"));
    let rates = loaded
        .evidence
        .iter()
        .map(|figure| figure.tokens_per_second)
        .collect::<Vec<_>>();
    assert_eq!(rates, [44.0, 51.0]);
}

#[test]
fn the_build_ships_the_measurements_it_lists() {
    let temp = TempDir::new("shipped-evidence-default");
    let loaded = Library::default().read(&temp.join("recipes"));
    assert_eq!(loaded.evidence.len(), MEASURED.len());
}
