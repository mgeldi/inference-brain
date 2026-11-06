//! `ib doctor` reports the rules that need a fact of the model file — R-02 (the block of the
//! K/V cache type against the attention head) and R-10 (MTP without an MTP head in the file) — as
//! a `note:` for every catalog row whose artifact is a GGUF that exists. A note never fails the
//! run. A row whose artifact is not a GGUF, is missing, or cannot be read, says nothing, and a run
//! that drops its notes reads no file. The catalog is the portable test catalog, so these tests
//! run on every target.

use super::*;
use crate::config::parse_config;
use crate::model_file::gguf::{self, Want};
use crate::testkit::gguf::Gguf;
use crate::testkit::{TempDir, isolate_cache_dirs};
use std::fs;
use std::path::PathBuf;

const MODEL: &str = "llama-test";
const OFFENDING: u64 = 80;
const FITTING: u64 = 128;

/// A GGUF artifact: the head sizes and, when `nextn` states a number, the MTP key; `tensors`
/// adds the tensor-info record of an MTP head.
fn artifact(head: u64, value_head: u64, nextn: Option<u64>, tensors: bool) -> Vec<u8> {
    let mut document = Gguf::new()
        .string("general.architecture", "qwen35")
        .number("qwen35.attention.key_length", head)
        .number("qwen35.attention.value_length", value_head);
    if let Some(layers) = nextn {
        document = document.number("qwen35.nextn_predict_layers", layers);
    }
    if tensors {
        document = document.tensor("blk.0.nextn.predict.weight", &[8, 8], 10, 0);
    }
    document.bytes()
}

/// The portable test catalog, with `MODEL`'s row arguments and its artifact set as the test asks.
fn catalog(temp: &TempDir, gguf: &[u8], args: &[&str]) -> (Config, PathBuf) {
    let mut config = parse_config(include_str!("../../tests/fixtures/catalog.toml"))
        .expect("the test catalog parses");
    isolate_cache_dirs(&mut config, temp);
    config.settings.model_dir = temp.join("models");
    let model = config
        .models
        .iter_mut()
        .find(|model| model.key == MODEL)
        .expect("the fixture has the model");
    model.args = args.iter().map(ToString::to_string).collect();
    let artifact = temp.write(Path::new("models").join(&model.file), gguf);
    (config, artifact)
}

/// The file-rule notes of an inventory run: one per row that breaks R-02 or R-10. `reads_files`
/// is whether the run keeps its notes (`ib doctor`) or drops them (the product service).
fn run_notes(config: &Config, reads_files: bool) -> Vec<String> {
    let mut text = String::new();
    let mut notes = Vec::new();
    check(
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
            reads_files,
        },
    )
    .expect("a note is never a refusal");
    notes
        .into_iter()
        .filter(|note| note.contains("R-02") || note.contains("R-10"))
        .collect()
}

fn file_rule_notes(config: &Config) -> Vec<String> {
    run_notes(config, true)
}

#[test]
fn a_row_whose_gguf_head_size_offends_its_cache_block_is_a_doctor_note() {
    let temp = TempDir::new("doctor-file-rules-head");
    let (config, _) = catalog(
        &temp,
        &artifact(OFFENDING, FITTING, None, false),
        &["-ctk", "q8_0"],
    );

    let notes = file_rule_notes(&config);

    assert_eq!(
        notes,
        vec![format!(
            "model {MODEL}: R-02: head size 80 is not a multiple of q8_0's block of 32"
        )]
    );
}

#[test]
fn a_row_that_launches_mtp_without_an_mtp_head_in_its_file_is_a_doctor_note() {
    let temp = TempDir::new("doctor-file-rules-mtp");
    let (config, _) = catalog(
        &temp,
        &artifact(FITTING, FITTING, None, false),
        &["--spec-type", "draft-mtp"],
    );

    let notes = file_rule_notes(&config);

    assert_eq!(
        notes,
        vec![format!(
            "model {MODEL}: R-10: the file states no `nextn_predict_layers` and its tensors hold no `blk.N.nextn.*` head"
        )]
    );
}

#[test]
fn a_row_whose_file_announces_the_head_it_launches_is_no_note() {
    let temp = TempDir::new("doctor-file-rules-present");
    let mtp = ["--spec-type", "draft-mtp"];

    // The metadata announces the head.
    let (config, _) = catalog(&temp, &artifact(FITTING, FITTING, Some(1), false), &mtp);
    assert_eq!(file_rule_notes(&config), Vec::<String>::new());

    // The tensors witness it, with no key in the metadata.
    let (config, _) = catalog(&temp, &artifact(FITTING, FITTING, None, true), &mtp);
    assert_eq!(file_rule_notes(&config), Vec::<String>::new());
}

#[test]
fn a_row_whose_mtp_head_is_a_file_of_its_own_is_no_note() {
    // The head of such a launch is loaded from the draft file, and the main file (here without
    // the key and without a head tensor) is not where it lives: it works, and doctor is quiet.
    let temp = TempDir::new("doctor-file-rules-head-file");
    let head = temp.write(
        "models/mtp-head.gguf",
        artifact(FITTING, FITTING, Some(4), false),
    );
    let head = head.display().to_string();
    let main = artifact(FITTING, FITTING, None, false);

    let (config, _) = catalog(&temp, &main, &["--spec-type", "draft-mtp", "-md", &head]);
    assert_eq!(file_rule_notes(&config), Vec::<String>::new());
    let (config, _) = catalog(
        &temp,
        &main,
        &["--spec-type", "draft-mtp", "--spec-draft-model", &head],
    );
    assert_eq!(file_rule_notes(&config), Vec::<String>::new());
    // The same main file, asked for the head with no file to take it from, is at fault.
    let (config, _) = catalog(&temp, &main, &["--spec-type", "draft-mtp"]);
    assert_eq!(file_rule_notes(&config).len(), 1);
}

#[test]
fn a_row_whose_head_fits_is_no_note() {
    let temp = TempDir::new("doctor-file-rules-fits");
    let (config, _) = catalog(
        &temp,
        &artifact(FITTING, FITTING, None, false),
        &["-ctk", "q8_0", "-ctv", "q8_0"],
    );

    assert_eq!(file_rule_notes(&config), Vec::<String>::new());
}

#[test]
fn a_run_that_drops_its_notes_reads_no_file() {
    let temp = TempDir::new("doctor-file-rules-dropped");
    let (config, _) = catalog(
        &temp,
        &artifact(OFFENDING, OFFENDING, None, false),
        &["-ctk", "q8_0"],
    );

    // The product service's run keeps no notes, so the offending file is not even looked at.
    assert_eq!(run_notes(&config, false), Vec::<String>::new());
    assert_eq!(run_notes(&config, true).len(), 1);
}

#[test]
fn a_row_whose_artifact_is_not_a_readable_gguf_is_no_note() {
    let temp = TempDir::new("doctor-file-rules-unreadable");
    let (config, _) = catalog(&temp, b"not a gguf file", &["-ctk", "q8_0"]);
    assert_eq!(file_rule_notes(&config), Vec::<String>::new());

    let (config, artifact) = catalog(
        &temp,
        &artifact(OFFENDING, OFFENDING, None, false),
        &["-ctk", "q8_0"],
    );
    fs::remove_file(&artifact).expect("take the artifact away");
    assert_eq!(file_rule_notes(&config), Vec::<String>::new());
}

#[test]
fn a_row_whose_artifact_is_not_named_a_gguf_is_no_note() {
    let temp = TempDir::new("doctor-file-rules-not-gguf");
    let (mut config, artifact) = catalog(
        &temp,
        &artifact(OFFENDING, OFFENDING, None, true),
        &["-ctk", "q8_0"],
    );
    // The same bytes, the same offending head, under a name that is not a GGUF artifact.
    let renamed = artifact.with_extension("safetensors");
    fs::rename(&artifact, &renamed).expect("rename the artifact");
    config
        .models
        .iter_mut()
        .find(|model| model.key == MODEL)
        .expect("the fixture has the model")
        .file = "test.safetensors".to_owned();

    assert_eq!(file_rule_notes(&config), Vec::<String>::new());
    // The file's facts do break the rule: it is the row's artifact that is not read.
    let facts = gguf::read(&renamed, Want::TensorNames).expect("the artifact reads");
    assert_eq!(facts.key_length, Some(OFFENDING));
    assert_eq!(facts.nextn_tensor, Some(true));
}
