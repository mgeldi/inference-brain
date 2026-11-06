//! The `total_parameters_b` of a `GET /models` row: the model's total parameters in billions,
//! read from the header of its GGUF file by the memo of `kv_shapes` (once per version of the file)
//! and absent where the file states none.

use super::model_rows::{catalog_daemon, row_of};
use super::projector_rows::{KEY, dense_model, write_model};
use super::*;
use crate::testkit::Gguf;

/// A header that states `label` and holds one matrix of `elements` weights.
fn labelled(label: &str, elements: u64) -> Vec<u8> {
    Gguf::new()
        .string("general.architecture", "moeexample")
        .string("general.size_label", label)
        .tensor("blk.0.ffn.weight", &[1_024, elements / 1_024], 1, 0)
        .bytes()
}

#[test]
fn a_row_serves_the_total_its_file_states_and_not_the_active_share() {
    let temp = TempDir::new("supervisor");
    let daemon = catalog_daemon(&temp, |_| {});
    write_model(&daemon, &labelled("35B-A3B", 34 * 1_024 * 1_000_000), 1_024);

    let row = row_of(&daemon, KEY);
    assert_eq!(row["total_parameters_b"], 35.0, "{row}");
    assert!(
        row["active_parameters_b"].is_null(),
        "the catalog's active share is its own figure"
    );
}

#[test]
fn a_class_the_tensors_contradict_is_replaced_by_their_count() {
    let temp = TempDir::new("supervisor");
    let daemon = catalog_daemon(&temp, |_| {});
    // `512x56B` is 28,672 billion; the file stores 5.12 billion weights.
    write_model(&daemon, &labelled("512x56B", 5 * 1_024 * 1_000_000), 1_024);

    assert_eq!(row_of(&daemon, KEY)["total_parameters_b"], 5.12);
}

#[test]
fn a_file_that_states_no_size_is_counted_from_its_tensors_and_one_with_no_tensors_has_none() {
    let temp = TempDir::new("supervisor");
    let daemon = catalog_daemon(&temp, |_| {});
    write_model(
        &daemon,
        &Gguf::new()
            .string("general.architecture", "llama")
            .tensor("token_embd.weight", &[1_024, 1_000_000], 1, 0)
            .bytes(),
        1_024,
    );
    assert_eq!(row_of(&daemon, KEY)["total_parameters_b"], 1.024);

    // The metadata of a dense model and no tensor table: nothing says its size.
    write_model(&daemon, &dense_model(32), 1_025);
    daemon.expire_availability_for_test();
    let row = row_of(&daemon, KEY);
    assert!(
        row.get("total_parameters_b").is_none(),
        "an unknown total is absent, never a zero: {row}"
    );
}

#[test]
fn a_file_that_is_not_a_gguf_or_not_here_has_no_total() {
    let temp = TempDir::new("supervisor");
    let daemon = catalog_daemon(&temp, |_| {});
    // The fixture's weights are a sparse file of zeroes: sized, and no GGUF.
    assert!(row_of(&daemon, KEY).get("total_parameters_b").is_none());

    let model = daemon.config.model(KEY).expect("the model");
    std::fs::remove_file(daemon.config.settings.model_dir.join(&model.file)).expect("remove");
    daemon.expire_availability_for_test();
    assert!(row_of(&daemon, KEY).get("total_parameters_b").is_none());
}

#[test]
fn the_header_is_read_once_per_version_of_the_file() {
    let temp = TempDir::new("supervisor");
    let daemon = catalog_daemon(&temp, |_| {});
    write_model(&daemon, &labelled("27B", 26 * 1_024 * 1_000_000), 1_024);

    assert_eq!(row_of(&daemon, KEY)["total_parameters_b"], 27.0);
    let reads = daemon.kv_shapes.reads();
    // The dashboard polls the list over and over, and the list is rebuilt per availability
    // window: the file is not opened again.
    for _ in 0..3 {
        daemon.expire_availability_for_test();
        assert_eq!(row_of(&daemon, KEY)["total_parameters_b"], 27.0);
    }
    assert_eq!(daemon.kv_shapes.reads(), reads, "a poll re-reads nothing");

    // A replaced file (another size on disk) is a new version, and is read again.
    write_model(&daemon, &labelled("7B", 7 * 1_024 * 1_000_000), 2_048);
    daemon.expire_availability_for_test();
    assert_eq!(row_of(&daemon, KEY)["total_parameters_b"], 7.0);
    assert!(daemon.kv_shapes.reads() > reads);
}
