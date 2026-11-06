//! The doctor and the archived row: a card is skipped by every check that would look at its weights,
//! the summary counts the cards it skipped, a role that names a card is a note, and a missing file of
//! a **live** row stays the error it always was (D2). The catalogs are the synthetic fixture of
//! `testkit`, the model directory and the socket are the test's own `TempDir`, and no machine is
//! measured: the notes are collected, the memory of the host is never sampled.

use super::DaemonPlaces;
use super::Findings;
use super::ReportContext;
use super::check;
use super::*;
use crate::config::{Config, ModelArchive, ModelConfig};
use crate::testkit::TempDir;
use crate::testkit::backend::{config_with_fake_server, ready_script};

/// The card the fixture catalog gains: a copy of its live row, keyed `card-test`, archived, and with
/// a file no catalog row uses.
fn add_card<'a>(config: &'a mut Config, file: &str) -> &'a mut ModelConfig {
    let mut card: ModelConfig = config.models[0].clone();
    card.key = "card-test".to_owned();
    card.display_name = "card-test".to_owned();
    card.file = file.to_owned();
    card.alias = "card-test".to_owned();
    card.archive = Some(ModelArchive {
        archived_at: "2026-11-04T09:12:31Z".to_owned(),
        freed_bytes: 4096,
    });
    config.models.push(card);
    config
        .models
        .iter_mut()
        .find(|model| model.key == "card-test")
        .expect("the card is a row")
}

/// One doctor run: the report text, its notes and its verdict.
fn doctor(
    config: &Config,
    temp: &TempDir,
    args: &[&str],
) -> (String, Vec<String>, Result<(), DoctorError>) {
    let args: Vec<String> = args.iter().map(ToString::to_string).collect();
    let mut text = String::new();
    let mut notes = Vec::new();
    let findings = Findings {
        notes: &mut notes,
        machine: None,
        reads_files: false,
    };
    let places = DaemonPlaces {
        socket: temp.join("control.sock"),
        log_dir: Some(temp.join("logs")),
    };
    let outcome = check(
        &ReportContext {
            config_path: &temp.join("catalog.toml"),
            config,
            places: &places,
        },
        &args,
        &mut text,
        findings,
    );
    (text, notes, outcome)
}

/// The fixture catalog, with its own model directory and a weights file for `dense-test`.
fn fixture(temp: &TempDir) -> Config {
    let mut config = config_with_fake_server(temp, &ready_script(&temp.join("launches.log")));
    config.settings.model_dir = temp.join("models");
    std::fs::create_dir_all(&config.settings.model_dir).expect("the model directory");
    std::fs::File::create(config.settings.model_dir.join("dense-test.gguf"))
        .and_then(|file| file.set_len(1024))
        .expect("the weights of the live row");
    config
}

#[test]
fn a_card_is_skipped_by_the_inventory_and_counted_by_the_summary() {
    let temp = TempDir::new("doctor-archived-inventory");
    let mut config = fixture(&temp);
    add_card(&mut config, "card-test.gguf");
    let (text, notes, outcome) = doctor(&config, &temp, &[]);
    outcome.expect("a catalog of a live row and a card passes the doctor");
    assert_eq!(
        text.matches("  model card-test ").count(),
        0,
        "the card has no inventory line: {text}"
    );
    assert!(
        text.contains("  model dense-test "),
        "the live row is inventoried as it was: {text}"
    );
    assert_eq!(
        text.lines().find(|line| line.starts_with("  archived=")),
        Some("  archived=1"),
        "the summary counts the card it skipped: {text}"
    );
    assert!(text.contains("required_launches_valid=true"), "{text}");
    assert!(notes.is_empty(), "a card alone says nothing: {notes:?}");
}

#[test]
fn a_catalog_with_no_card_states_no_count() {
    // The line is the card's, so the report of a catalog that never archived a card is byte for byte
    // the report it always was.
    let temp = TempDir::new("doctor-no-card");
    let config = fixture(&temp);
    let (text, _, outcome) = doctor(&config, &temp, &[]);
    outcome.expect("the fixture catalog passes");
    assert!(
        !text.contains("archived="),
        "no card, no count line: {text}"
    );
}

#[test]
fn the_strict_run_skips_the_card_and_still_refuses_a_live_row_whose_file_is_gone() {
    // D2: a missing file of a row that is not archived is a problem, and the archive does not
    // silence it.
    let temp = TempDir::new("doctor-strict-card");
    let mut config = fixture(&temp);
    add_card(&mut config, "card-test.gguf");
    let mut live: ModelConfig = config.models[0].clone();
    live.key = "gone-test".to_owned();
    live.display_name = "gone-test".to_owned();
    live.file = "gone-test.gguf".to_owned();
    live.alias = "gone-test".to_owned();
    config.models.push(live);
    let (text, _, outcome) = doctor(&config, &temp, &["--strict"]);
    let error = outcome.expect_err(&format!(
        "a live row of no file fails the strict run: {text}"
    ));
    let words = error.to_string();
    assert!(words.contains("gone-test"), "{words}");
    assert!(
        !words.contains("card-test"),
        "the card is not one of them: {words}"
    );
}

#[test]
fn the_strict_run_passes_a_catalog_of_a_live_row_and_a_card() {
    let temp = TempDir::new("doctor-strict-pass");
    let mut config = fixture(&temp);
    add_card(&mut config, "card-test.gguf");
    let (text, _, outcome) = doctor(&config, &temp, &["--strict"]);
    outcome.expect("a card is not a launch to validate: {text}");
    assert!(text.contains("required_launches_valid=true"), "{text}");
}

#[test]
fn the_inventory_run_skips_the_card_and_counts_it() {
    let temp = TempDir::new("doctor-archived-inventory-flag");
    let mut config = fixture(&temp);
    add_card(&mut config, "card-test.gguf");
    let (text, _, outcome) = doctor(&config, &temp, &["--inventory"]);
    outcome.expect("the inventory is informational");
    assert_eq!(
        text.matches("  model card-test ").count(),
        0,
        "the card has no inventory line: {text}"
    );
    assert!(text.contains("  archived=1"), "{text}");
}

#[test]
fn a_selector_naming_a_card_is_skipped_and_names_no_failure() {
    let temp = TempDir::new("doctor-archived-selector");
    let mut config = fixture(&temp);
    add_card(&mut config, "card-test.gguf");
    let (text, _, outcome) = doctor(&config, &temp, &["card-test"]);
    outcome.expect("the doctor has no launch of a card to validate: {text}");
    assert!(text.contains("  archived=1"), "{text}");
}

#[test]
fn a_role_naming_a_card_is_a_note_and_never_a_refusal() {
    let temp = TempDir::new("doctor-archived-role");
    let mut config = fixture(&temp);
    add_card(&mut config, "card-test.gguf");
    config.roles.insert(
        "coder".to_owned(),
        crate::config::Role {
            name: "coder".to_owned(),
            model: "card-test".to_owned(),
            mode: None,
        },
    );
    for args in [vec![], vec!["--strict".to_string()]] {
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let (text, notes, outcome) = doctor(&config, &temp, &refs);
        if let Err(error) = outcome {
            panic!("the catalog that holds such a role loads and runs: {text}: {error}");
        }
        assert_eq!(notes.len(), 1, "one note, naming the role: {notes:?}");
        assert!(notes[0].contains("card-test"), "{notes:?}");
        assert!(notes[0].contains("coder"), "{notes:?}");
        assert!(notes[0].contains("archived"), "{notes:?}");
    }
}

#[test]
fn a_projector_of_a_card_is_no_missing_projector() {
    let temp = TempDir::new("doctor-archived-projector");
    let mut config = fixture(&temp);
    let card = add_card(&mut config, "card-test.gguf");
    card.mmproj = Some("card-test-mmproj.gguf".to_owned());
    let (text, _, outcome) = doctor(&config, &temp, &[]);
    outcome.expect("the catalog passes: {text}");
    assert!(
        text.contains("  missing_projectors=0"),
        "the projector of a card went with its weights: {text}"
    );
}
