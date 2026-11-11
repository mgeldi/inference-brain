//! A catalog kind that disagrees with the engine file its runtime holds is a warning, not a
//! refusal. PolyStrata is the `poly` variant of the Strata family and runs the engine at
//! `engine-poly/strata-poly`; the doctor reads that file through the same rule the prober does
//! and compares what it finds with the variant the kind declares. A runtime it cannot read says
//! nothing.

use super::*;
use crate::backend_kind::BackendKind;
use crate::backend_kind::strata_knobs::POLY_ENGINE_PATH as POLY_ENGINE;
use crate::testkit::TempDir;

const POLYSTRATA_CATALOG: &str = include_str!("../../tests/fixtures/polystrata-catalog.toml");

/// The fixture catalog with its one runtime at `runtime_dir` and its model of kind `kind`.
fn catalog(kind: BackendKind, runtime_dir: Option<&Path>) -> Config {
    let mut config = crate::config::parse_config(POLYSTRATA_CATALOG).unwrap();
    let runtime = config.backends.get_mut("polystrata").unwrap();
    runtime.kind = kind;
    runtime.runtime_dir = runtime_dir.map(Path::to_path_buf);
    config.models[0].backend_kind = kind;
    config
}

/// The doctor's text and notes for the catalog, inventory only: what the models need to launch is
/// not the question here.
fn inventory(config: &Config) -> (Result<(), DoctorError>, String, Vec<String>) {
    let (mut text, mut notes) = (String::new(), Vec::new());
    let result = check(
        &ReportContext {
            config_path: Path::new("catalog.toml"),
            config,
            places: &DaemonPlaces::of_testkit(),
        },
        &["--inventory".to_owned()],
        &mut text,
        Findings {
            notes: &mut notes,
            machine: None,
            reads_files: false,
        },
    );
    (result, text, notes)
}

fn variant_notes(notes: &[String]) -> Vec<&String> {
    notes
        .iter()
        .filter(|note| note.contains("variant"))
        .collect()
}

#[test]
fn a_catalog_kind_that_disagrees_with_the_engine_file_is_a_doctor_warning_not_a_refusal() {
    let runtime = TempDir::new("doctor-variant");
    // PolyStrata kind, runtime without the poly engine.
    let missing = catalog(BackendKind::PolyStrata, Some(runtime.path()));
    let (result, text, notes) = inventory(&missing);
    result.unwrap();
    let warning = variant_notes(&notes);
    assert_eq!(warning.len(), 1, "{notes:?}");
    assert!(warning[0].contains("polystrata-test"), "{}", warning[0]);
    assert!(warning[0].contains(POLY_ENGINE), "{}", warning[0]);
    assert!(
        warning[0].contains("`polystrata` is the poly variant of strata"),
        "{}",
        warning[0]
    );

    // The same kind with the engine file there: nothing to say, and the text is the same.
    runtime.write(POLY_ENGINE, "engine");
    let (result, same_text, notes) = inventory(&missing);
    result.unwrap();
    assert!(variant_notes(&notes).is_empty(), "{notes:?}");
    assert_eq!(same_text, text, "a warning never changes the report");

    // The main-line kind on a runtime that holds the poly engine disagrees the other way.
    let main_line = catalog(BackendKind::Strata, Some(runtime.path()));
    let (result, _, notes) = inventory(&main_line);
    result.unwrap();
    let warning = variant_notes(&notes);
    assert_eq!(warning.len(), 1, "{notes:?}");
    assert!(
        warning[0].contains("`strata` is the main line of strata, but"),
        "{}",
        warning[0]
    );
    assert!(warning[0].contains(POLY_ENGINE), "{}", warning[0]);
}

#[test]
fn a_runtime_the_rule_cannot_read_or_that_agrees_says_nothing() {
    let runtime = TempDir::new("doctor-variant-quiet");
    // Main line on a runtime without the poly engine: they agree.
    let (result, _, notes) = inventory(&catalog(BackendKind::Strata, Some(runtime.path())));
    result.unwrap();
    assert!(variant_notes(&notes).is_empty(), "{notes:?}");
    // No runtime directory in the catalog, or one the disk does not have: nothing was read.
    for directory in [None, Some(runtime.join("not-there"))] {
        let config = catalog(BackendKind::PolyStrata, directory.as_deref());
        let (result, _, notes) = inventory(&config);
        result.unwrap();
        assert!(variant_notes(&notes).is_empty(), "{directory:?}: {notes:?}");
    }
}

#[test]
fn engines_without_a_variant_rule_have_nothing_to_compare() {
    let config =
        crate::config::parse_config(include_str!("../../tests/fixtures/catalog.toml")).unwrap();
    let (result, _, notes) = inventory(&config);
    result.unwrap();
    assert!(variant_notes(&notes).is_empty(), "{notes:?}");
}
