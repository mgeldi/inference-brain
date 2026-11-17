//! How far the search of the context probe may go: the length the model file states, widened by
//! the rope scaling the row itself applies (`GgufMetadata::row_ceiling`). A row that stretches its
//! model (the Memory slider writes the rope fields, or a catalog written by hand carries them as
//! raw arguments) is probed up to what it runs, not only up to the trained length; a row that
//! states nothing is bounded by the file as it always was. Pure: a catalog row and the metadata
//! of a file, no model is read and nothing starts.

use super::gguf::GgufMetadata;
use crate::config::schema_v2::{Rope, RopeScaling};
use crate::config::{ModelConfig, Profile, parse_config};

fn row(args: &[&str], profile: Option<Profile>) -> ModelConfig {
    let mut config =
        parse_config(include_str!("../../tests/fixtures/catalog.toml")).expect("the fixture");
    let mut row = config
        .models
        .iter_mut()
        .find(|model| model.key == "llama-test")
        .expect("the llama.cpp row")
        .clone();
    row.args = args.iter().map(ToString::to_string).collect();
    row.profile = profile;
    row
}

fn file(trained: u64, original: Option<u64>) -> GgufMetadata {
    GgufMetadata {
        context_length: Some(trained),
        rope_original_context: original,
        ..GgufMetadata::default()
    }
}

#[test]
fn a_row_that_stretches_nothing_is_bounded_by_the_file() {
    let plain = row(&["-ngl", "99"], None);
    assert_eq!(file(262_144, None).row_ceiling(&plain), Some(262_144));
    assert_eq!(
        GgufMetadata::default().row_ceiling(&plain),
        None,
        "a file with no length"
    );
}

#[test]
fn raw_rope_words_widen_the_bound() {
    let stretched = row(
        &[
            "--rope-scaling",
            "yarn",
            "--rope-scale",
            "4",
            "--yarn-orig-ctx",
            "262144",
        ],
        None,
    );
    assert_eq!(file(262_144, None).row_ceiling(&stretched), Some(1_048_576));
    let two = row(&["--rope-scaling", "yarn", "--rope-scale", "2"], None);
    assert_eq!(
        file(262_144, None).row_ceiling(&two),
        Some(524_288),
        "a yarn scaling with no original context starts from the file's length"
    );
    assert_eq!(
        file(131_072, Some(4_096)).row_ceiling(&row(
            &["--rope-scaling", "yarn", "--rope-scale", "32"],
            None
        )),
        Some(131_072),
        "a file that already holds its extension (gpt-oss) is not widened again by the scale that made it"
    );
}

#[test]
fn typed_rope_fields_widen_it_the_same_and_a_raw_word_outranks_them() {
    let profile = Profile {
        rope: Some(Rope {
            scaling: Some(RopeScaling::Yarn),
            scale: Some("2".to_owned()),
            original_context: Some(262_144),
        }),
        ..Profile::default()
    };
    let typed = row(&["-ngl", "99"], Some(profile.clone()));
    assert_eq!(file(262_144, None).row_ceiling(&typed), Some(524_288));
    let outranked = row(&["--rope-scale", "4"], Some(profile));
    assert_eq!(
        file(262_144, None).row_ceiling(&outranked),
        Some(1_048_576),
        "the raw argument comes later in the command and counts"
    );
}

#[test]
fn a_scaling_that_widens_nothing_leaves_the_file_in_charge() {
    for args in [
        &["--rope-scaling", "none", "--rope-scale", "4"][..],
        &["--rope-scale", "4"][..],
        &["--rope-scaling", "yarn", "--rope-scale", "1"][..],
    ] {
        assert_eq!(
            file(262_144, None).row_ceiling(&row(args, None)),
            Some(262_144),
            "{args:?}"
        );
    }
}
