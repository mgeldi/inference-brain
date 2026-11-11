//! The doctor names a model whose weights would not fit this machine, or would fit but for the
//! VRAM the card has, as a `note:`; a model that fits or cannot be judged gets no line, and a note
//! is never a refusal. It judges the machine as if nothing ran on it, measures it at most once per
//! run and never in the report the product service reads. The machine is a figure the test hands
//! over, so nothing reads the host.

use super::*;
use crate::testkit::TempDir;
use crate::testkit::backend::{config_with_fake_server, ready_script};
use std::cell::Cell;

const MODEL: &str = "dense-test";
const MIB: u64 = 1_048_576;

/// A valid catalog whose `MODEL` keeps every layer on the card and weighs `weights` bytes.
pub(super) fn catalog(temp: &TempDir, weights: u64) -> Config {
    let mut config = config_with_fake_server(temp, &ready_script(&temp.join("launches.log")));
    for model in &mut config.models {
        model
            .args
            .extend(["-ngl", "99", "-fit", "off"].map(String::from));
    }
    let file = config
        .settings
        .model_dir
        .join(&config.model(MODEL).unwrap().file);
    std::fs::File::create(file)
        .and_then(|file| file.set_len(weights))
        .expect("size the weights");
    config
}

/// The preflight notes of validating `MODEL` and the fallback (every model if `strict`) on
/// `machine`, `None` for a run that measures nothing.
pub(super) fn notes_of(
    config: &Config,
    strict: bool,
    machine: Option<&dyn Fn() -> MemoryFacts>,
) -> Vec<String> {
    let mut notes = Vec::new();
    let result = require_valid_launches(
        config,
        config.model(MODEL),
        strict,
        Findings {
            notes: &mut notes,
            machine,
            reads_files: false,
        },
    );
    result.expect("a note is never a refusal");
    notes
        .into_iter()
        .filter(|note| note.contains("fit"))
        .collect()
}

/// A 32000 MiB card with `ram` MiB of memory, as the doctor sees it: nothing else on it.
pub(super) fn machine(ram: u64) -> MemoryFacts {
    MemoryFacts {
        vram_total_mib: Some(32_000),
        vram_free_mib: Some(100),
        ram_total_mib: Some(ram),
        commit_free_mib: None,
        engine_holds_mib: None,
    }
    .emptied()
}

#[test]
fn a_model_that_cannot_fit_or_may_not_fit_is_a_note_and_a_launch_that_fits_is_not() {
    let temp = TempDir::new("doctor-preflight");

    // 100000 MiB of weights against a 32000 MiB card and 60000 MiB of memory.
    let blocked = notes_of(
        &catalog(&temp, 100_000 * MIB),
        false,
        Some(&|| machine(60_000)),
    );
    assert_eq!(blocked.len(), 1, "{blocked:?}");
    assert!(
        blocked[0].starts_with(&format!("model {MODEL} cannot fit")),
        "{blocked:?}"
    );

    // 30000 MiB of weights: with the allowance and the KV cache more than the whole card has.
    let warned = notes_of(
        &catalog(&temp, 30_000 * MIB),
        false,
        Some(&|| machine(60_000)),
    );
    assert_eq!(warned.len(), 1, "{warned:?}");
    assert!(
        warned[0].starts_with(&format!("model {MODEL} may not fit")),
        "{warned:?}"
    );
    // The note says what it was judged against: the whole machine, not what is free today.
    assert!(
        warned[0]
            .ends_with("(judged against the whole card and all the RAM, not what is free now)"),
        "{warned:?}"
    );

    // 20000 MiB fit an empty 32000 MiB card, whatever else runs on it today.
    let fits = notes_of(
        &catalog(&temp, 20_000 * MIB),
        false,
        Some(&|| machine(60_000)),
    );
    assert_eq!(fits, Vec::<String>::new());
}

#[test]
fn a_model_that_cannot_be_judged_is_not_even_measured() {
    let temp = TempDir::new("doctor-preflight");
    // Under 1 MiB is no model's weights: a placeholder file.
    let config = catalog(&temp, MIB - 1);

    let notes = notes_of(
        &config,
        true,
        Some(&|| panic!("the machine was measured for a placeholder")),
    );

    assert_eq!(notes, Vec::<String>::new());
}

#[test]
fn a_run_that_keeps_no_notes_measures_nothing() {
    let temp = TempDir::new("doctor-preflight");
    // The report of the product service passes no machine: not even the file is weighed, and
    // the verdict a block would have been is not asked for.
    let config = catalog(&temp, 100_000 * MIB);

    assert_eq!(notes_of(&config, true, None), Vec::<String>::new());
    let report = report(
        Path::new("catalog.toml"),
        &config,
        &[],
        &DaemonPlaces::of_testkit(),
    )
    .expect("a report");
    assert!(report.contains("required_launches_valid=true"), "{report}");
}

#[test]
fn a_run_measures_the_machine_once_however_many_models_it_judges() {
    let temp = TempDir::new("doctor-preflight");
    let config = catalog(&temp, 30_000 * MIB);
    // The fallback is judged beside the model: both are large.
    let fallback = config.fallback_model().unwrap();
    std::fs::File::create(config.settings.model_dir.join(&fallback.file))
        .and_then(|file| file.set_len(30_000 * MIB))
        .expect("size the weights");
    let measured = Cell::new(0);
    let machine = sampled_once(|| {
        measured.set(measured.get() + 1);
        machine(60_000)
    });

    let notes = notes_of(&config, false, Some(&machine));

    assert_eq!(notes.len(), 2, "both models are judged: {notes:?}");
    assert_eq!(measured.get(), 1);
}
