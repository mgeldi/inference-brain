//! The total parameters a header states: the size classes `parse_size_label` reads, the keys the
//! reader keeps for them, and which witness `total_of` believes when they disagree.

use super::gguf::{GgufFacts, Want, read_from};
use super::parameters::{ParameterCount, parse_size_label, total_of};
use crate::testkit::Gguf;
use crate::testkit::gguf::{FLOAT32, STRING, UINT32};
use std::io::BufReader;

/// The class in billions, `None` for a label that is no size.
fn billions(label: &str) -> Option<f64> {
    parse_size_label(label).map(ParameterCount::billions)
}

fn read(document: &Gguf) -> GgufFacts {
    let bytes = document.bytes();
    read_from(&mut BufReader::new(bytes.as_slice()), Want::TensorWeights)
        .expect("the fixture parses")
}

/// A shard that states `label` and holds `elements` weights (a matrix of `elements / 1024` rows).
fn shard(label: Option<&str>, elements: u64) -> Option<GgufFacts> {
    let mut document = Gguf::new().string("general.architecture", "moeexample");
    if let Some(label) = label {
        document = document.string("general.size_label", label);
    }
    Some(read(&document.tensor(
        "blk.0.ffn.weight",
        &[1_024, elements / 1_024],
        1,
        0,
    )))
}

#[test]
fn a_size_class_is_its_total_in_billions() {
    assert_eq!(billions("27B"), Some(27.0));
    assert_eq!(billions("1.7B"), Some(1.7));
    assert_eq!(billions("0.6B"), Some(0.6));
    assert_eq!(billions("135M"), Some(0.135));
    assert_eq!(billions("1T"), Some(1_000.0));
    assert_eq!(
        billions("27b"),
        Some(27.0),
        "a lower-case unit reads as the upper-case one"
    );
    assert_eq!(
        billions(" 27B "),
        Some(27.0),
        "blanks around the label are not part of it"
    );
}

#[test]
fn a_mixture_of_experts_class_gives_its_total_not_its_active_share() {
    assert_eq!(billions("80B-A3B"), Some(80.0));
    assert_eq!(billions("35B-A3B"), Some(35.0));
    assert_eq!(billions("30B-a3b"), Some(30.0));
    assert_eq!(billions("100B-A6.5B"), Some(100.0));
}

#[test]
fn an_experts_times_size_class_multiplies() {
    assert_eq!(billions("8x7B"), Some(56.0));
    assert_eq!(billions("8X7B"), Some(56.0));
    assert_eq!(billions("64x1.5B"), Some(96.0));
    assert_eq!(
        billions("512x56B"),
        Some(28_672.0),
        "the class says what it says; total_of judges it"
    );
}

#[test]
fn a_label_that_is_no_size_is_unknown() {
    for label in [
        "",
        " ",
        "garbage",
        "27",
        "B",
        "A3B",
        "E4B",
        "0B",
        "0x7B",
        "8x",
        "x7B",
        "-A3B",
        "27B-",
        "27B-A",
        "27B-it",
        "27B-Instruct",
        "1..7B",
        "1.B",
        ".5B",
        "1.7.2B",
        "+7B",
        "-7B",
        "7 B",
        "7BB",
        "1.1234567890123B",
        "99999999999999999999T",
    ] {
        assert_eq!(billions(label), None, "{label:?} is not a size");
    }
}

#[test]
fn the_reader_keeps_the_size_class_the_count_and_the_tensor_elements_of_a_header() {
    let facts = read(
        &Gguf::new()
            .string("general.size_label", "80B-A3B")
            .number("general.parameter_count", 79_900_000_000)
            .tensor("a.weight", &[1_024, 4_096], 1, 0)
            .tensor("b.weight", &[8, 16, 4], 1, 0),
    );
    assert_eq!(facts.size_label.as_deref(), Some("80B-A3B"));
    assert_eq!(facts.parameter_count, Some(79_900_000_000));
    assert_eq!(facts.tensor_elements, Some(1_024 * 4_096 + 8 * 16 * 4));

    // A shallower read walks no tensor table, so it counts no tensor.
    let bytes = Gguf::new().string("general.size_label", "7B").bytes();
    let metadata =
        read_from(&mut BufReader::new(bytes.as_slice()), Want::Metadata).expect("parses");
    assert_eq!(metadata.size_label.as_deref(), Some("7B"));
    assert_eq!(metadata.tensor_elements, None);
}

#[test]
fn a_label_of_another_type_or_over_the_bound_is_unknown_and_the_keys_behind_it_are_reached() {
    let long = "9".repeat(80);
    for document in [
        Gguf::new().integer("general.size_label", UINT32, 7),
        Gguf::new().string("general.size_label", &long),
        Gguf::new().entry(
            "general.size_label",
            FLOAT32,
            7.0_f32.to_le_bytes().to_vec(),
        ),
    ] {
        let facts = read(&document.number("qwen35.block_count", 96));
        assert_eq!(facts.size_label, None);
        assert_eq!(
            facts.block_count,
            Some(96),
            "the key behind the label is read"
        );
    }
    // A parameter count of another type is unknown too, not an error.
    let facts = read(
        &Gguf::new()
            .string("general.parameter_count", "many")
            .number("qwen35.block_count", 4),
    );
    assert_eq!(facts.parameter_count, None);
    assert_eq!(facts.block_count, Some(4));
    // Bytes that are not text are not a class.
    let facts = read(&Gguf::new().entry(
        "general.size_label",
        STRING,
        [2_u64.to_le_bytes().to_vec(), vec![0xff, 0xfe]].concat(),
    ));
    assert_eq!(facts.size_label, None);
}

#[test]
fn a_stated_class_that_the_tensors_agree_with_stands() {
    // 4,096 x 4,096 x 2 = 33.5 million weights stated as 27 million: within a factor of two.
    let one = shard(Some("30M"), 4_096 * 8_192);
    assert_eq!(
        total_of(&[one]).map(ParameterCount::billions),
        Some(0.03),
        "the class is what the file says; the tensors only check it"
    );
}

#[test]
fn a_class_the_tensors_contradict_gives_way_to_the_count_of_the_tensors() {
    // The converter's `512x56B` for a file that stores 5 billion weights is the case the module
    // exists for: the expert size was wrong, and the product is 28,672 billion.
    let wrong = shard(Some("512x56B"), 5 * 1_024 * 1_000_000);
    let counted = total_of(&[wrong])
        .map(ParameterCount::billions)
        .expect("counted");
    assert!((counted - 5.12).abs() < 1e-9, "{counted}");

    // Too small a class is contradicted just the same.
    let small = shard(Some("1B"), 5 * 1_024 * 1_000_000);
    assert!(
        (total_of(&[small])
            .map(ParameterCount::billions)
            .expect("counted")
            - 5.12)
            .abs()
            < 1e-9
    );
}

#[test]
fn a_count_stated_as_a_number_outranks_the_class() {
    let document = Gguf::new()
        .string("general.size_label", "8B")
        .number("general.parameter_count", 7_600_000_000)
        .tensor("w", &[1_024, 7_000_000], 1, 0);
    assert_eq!(
        total_of(&[Some(read(&document))]).map(ParameterCount::billions),
        Some(7.6)
    );
}

#[test]
fn a_file_with_no_class_is_counted_from_its_tensors_in_every_shard() {
    let split = [shard(None, 1_024 * 1_000), shard(None, 1_024 * 2_000)];
    let total = total_of(&split)
        .map(ParameterCount::billions)
        .expect("counted");
    assert!((total - 0.003_072).abs() < 1e-12, "{total}");
}

#[test]
fn a_shard_that_was_not_read_leaves_the_stated_class_alone_or_nothing() {
    // The class is the first shard's, so a missing second shard does not take it away, and there
    // is no count of the tensors to check it against.
    let labelled = [shard(Some("27B"), 1_024 * 1_000), None];
    assert_eq!(
        total_of(&labelled).map(ParameterCount::billions),
        Some(27.0)
    );
    // Without a class, a count of part of the model is no count.
    let unlabelled = [shard(None, 1_024 * 1_000), None];
    assert_eq!(total_of(&unlabelled), None);
    // No first shard, no header to read.
    assert_eq!(total_of(&[None, shard(Some("27B"), 1_024 * 1_000)]), None);
    assert_eq!(total_of(&[]), None);
}

#[test]
fn a_file_that_states_nothing_and_holds_no_tensor_is_unknown() {
    let empty = Some(read(&Gguf::new().string("general.architecture", "llama")));
    assert_eq!(total_of(&[empty]), None);
}
