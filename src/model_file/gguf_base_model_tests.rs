//! The models a file says it was made from: `general.base_model.<n>.repo_url` and `.name`, read
//! into two bounded lists, in the file's order. Synthetic documents from `testkit::gguf`; no real
//! file is opened.

use super::gguf::{MAX_BASE_MODELS, MAX_NAME_BYTES, Want, read_from};
use crate::testkit::Gguf;
use std::io::BufReader;

fn facts_of(document: &Gguf) -> super::gguf::GgufFacts {
    read_from(
        &mut BufReader::new(document.bytes().as_slice()),
        Want::Metadata,
    )
    .expect("the fixture parses")
}

#[test]
fn the_base_models_a_file_names_are_kept_in_order() {
    let facts = facts_of(
        &Gguf::new()
            .string("general.architecture", "qwen4exp")
            .string("general.base_model.count", "x")
            .string(
                "general.base_model.0.repo_url",
                "https://huggingface.co/Qwen/Qwen3.8-Flash-Next",
            )
            .string("general.base_model.0.name", "Qwen3.8 Flash Next")
            .string(
                "general.base_model.1.repo_url",
                "https://huggingface.co/other/base/",
            )
            .number("qwen4exp.context_length", 262_144),
    );
    assert_eq!(
        facts.base_model_repos,
        [
            "https://huggingface.co/Qwen/Qwen3.8-Flash-Next",
            "https://huggingface.co/other/base/"
        ]
    );
    assert_eq!(facts.base_model_names, ["Qwen3.8 Flash Next"]);
    assert_eq!(
        facts.context_length,
        Some(262_144),
        "the keys behind the base model are reached"
    );
}

#[test]
fn a_file_that_names_no_base_model_has_empty_lists() {
    let facts = facts_of(
        &Gguf::new()
            .string("general.architecture", "qwen4exp")
            .string("general.name", "Nvfp4 Src"),
    );
    assert!(facts.base_model_repos.is_empty());
    assert!(facts.base_model_names.is_empty());
    assert_eq!(facts.name.as_deref(), Some("Nvfp4 Src"));
}

#[test]
fn only_the_two_texts_of_a_numbered_entry_are_read() {
    let facts = facts_of(
        &Gguf::new()
            .string("general.base_model.x.repo_url", "not numbered")
            .string("general.base_model..name", "no number")
            .string("general.base_model.0.organization", "Qwen")
            .string("general.base_model.0.version", "3.8")
            .string("general.base_model.0.repo_url.extra", "deeper"),
    );
    assert!(facts.base_model_repos.is_empty());
    assert!(facts.base_model_names.is_empty());
}

#[test]
fn a_long_or_mistyped_entry_is_left_out_and_the_keys_behind_it_are_read() {
    let long = "x".repeat(usize::try_from(MAX_NAME_BYTES).expect("small") + 1);
    let facts = facts_of(
        &Gguf::new()
            .string("general.base_model.0.repo_url", &long)
            .number("general.base_model.0.name", 7)
            .string("general.base_model.1.name", "kept")
            .number("llama.context_length", 4096),
    );
    assert!(
        facts.base_model_repos.is_empty(),
        "too long to be an address"
    );
    assert_eq!(facts.base_model_names, ["kept"], "a number is no name");
    assert_eq!(facts.context_length, Some(4096));
}

#[test]
fn the_lists_stop_at_their_bound() {
    let mut document = Gguf::new();
    for index in 0..MAX_BASE_MODELS + 3 {
        document = document.string(
            &format!("general.base_model.{index}.name"),
            &format!("base {index}"),
        );
    }
    let facts = facts_of(&document);
    assert_eq!(facts.base_model_names.len(), MAX_BASE_MODELS);
    assert_eq!(
        facts.base_model_names.last().map(String::as_str),
        Some("base 7")
    );
}
