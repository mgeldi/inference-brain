//! The doctor judges a vision model with the projector its card would hold: a model that fits
//! without it and not with it gets the note, and a projector whose file is not there leaves the
//! model unjudged and the doctor saying nothing about its memory (the launch check says what is
//! missing). `LaunchPlan::judgeable_artifacts` is the one call that weighs the projector for the
//! doctor and for `/switch`.

use super::preflight_tests::{catalog, machine, notes_of};
use super::*;
use crate::testkit::TempDir;

const MODEL: &str = "dense-test";
const MIB: u64 = 1_048_576;

/// A catalog whose `MODEL` weighs 10000 MiB and names a projector of `projector_mib` MiB
/// (`None`: the file is not there).
fn vision_catalog(temp: &TempDir, projector_mib: Option<u64>) -> Config {
    let mut config = catalog(temp, 10_000 * MIB);
    let path = config.settings.model_dir.join("dense/mmproj.gguf");
    config
        .models
        .iter_mut()
        .find(|model| model.key == MODEL)
        .expect("the fixture has the model")
        .mmproj = Some("dense/mmproj.gguf".to_owned());
    if let Some(mib) = projector_mib {
        std::fs::create_dir_all(path.parent().expect("the projector has a folder"))
            .expect("create the projector's folder");
        std::fs::File::create(&path)
            .and_then(|file| file.set_len(mib * MIB))
            .expect("size the projector");
    }
    config
}

#[test]
fn a_projector_the_card_would_hold_is_part_of_what_the_doctor_judges() {
    let temp = TempDir::new("doctor-projector");

    // 10000 MiB of weights, the allowance and the cache fit an empty 32000 MiB card; a projector
    // of 20000 MiB on the same card does not.
    let small = notes_of(
        &vision_catalog(&temp, Some(1)),
        false,
        Some(&|| machine(60_000)),
    );
    assert_eq!(small, Vec::<String>::new(), "a small projector fits");

    let large = notes_of(
        &vision_catalog(&temp, Some(20_000)),
        false,
        Some(&|| machine(60_000)),
    );
    assert_eq!(large.len(), 1, "{large:?}");
    assert!(
        large[0].starts_with(&format!("model {MODEL} may not fit")),
        "{large:?}"
    );
}

#[test]
fn a_projector_that_is_not_there_is_the_launch_checks_to_report_and_no_memory_note() {
    let temp = TempDir::new("doctor-projector");
    let config = vision_catalog(&temp, None);
    let machine = || machine(60_000);
    let mut notes = Vec::new();

    let result = require_valid_launches(
        &config,
        config.model(MODEL),
        false,
        Findings {
            notes: &mut notes,
            machine: Some(&machine),
            reads_files: false,
        },
    );

    assert!(
        matches!(&result, Err(DoctorError::Validation { failures }) if failures.iter().any(
            |failure| failure.to_string().contains("mmproj")
        )),
        "the missing projector is reported by the launch check: {result:?}"
    );
    assert!(
        notes.iter().all(|note| !note.contains("fit")),
        "an unweighed projector is unknown, and an unknown makes no memory note: {notes:?}"
    );
}
