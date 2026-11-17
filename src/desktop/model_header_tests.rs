//! The memory of the model page's read of a model file: a file is read once per version of it, the
//! version being its length and its modification time, and the memory is bounded.
//!
//! The reader is passed in, so a test counts the reads; the one test of `tensor_facts` reads a
//! synthetic GGUF written with the testkit.

use super::model_header::{HeaderMemo, KEPT, tensor_facts};
use crate::model_file::gguf::{GgufFacts, Want};
use crate::testkit::TempDir;
use crate::testkit::gguf::Gguf;
use std::cell::Cell;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

/// Facts that say nothing, for a reader that has to answer something.
fn some_facts() -> Option<GgufFacts> {
    Some(GgufFacts::default())
}

/// A file of `len` bytes, written fresh.
fn file(dir: &TempDir, name: &str, len: usize) -> PathBuf {
    dir.write(name, vec![7u8; len])
}

/// Moves the modification time of `path` by `by` without touching its length.
fn touch(path: &Path, by: Duration) {
    let file = File::options()
        .write(true)
        .open(path)
        .expect("the file opens for writing");
    file.set_modified(SystemTime::now() + by)
        .expect("the time is set");
}

#[test]
fn a_file_is_read_once_and_answered_from_memory_after() {
    let dir = TempDir::new("model-header-once");
    let path = file(&dir, "a.gguf", 100);
    let memo = HeaderMemo::new();
    let reads = Cell::new(0);
    let read = |_: &Path| {
        reads.set(reads.get() + 1);
        some_facts()
    };

    let first = memo.facts_of(&path, read).expect("the facts");
    let second = memo.facts_of(&path, read).expect("the same facts");
    let third = memo.facts_of(&path, read).expect("and again");

    assert_eq!(reads.get(), 1, "one read for three asks");
    assert!(Arc::ptr_eq(&first, &second), "the same facts, not a copy");
    assert!(Arc::ptr_eq(&first, &third));
}

#[test]
fn a_file_whose_length_moved_is_read_again() {
    let dir = TempDir::new("model-header-length");
    let path = file(&dir, "a.gguf", 100);
    let memo = HeaderMemo::new();
    let reads = Cell::new(0);
    let read = |_: &Path| {
        reads.set(reads.get() + 1);
        some_facts()
    };
    let before = memo.facts_of(&path, read).expect("the facts");

    std::fs::write(&path, vec![7u8; 101]).expect("the file is replaced");
    let after = memo
        .facts_of(&path, read)
        .expect("the facts of the new file");

    assert_eq!(reads.get(), 2, "a file of another length is another file");
    assert!(!Arc::ptr_eq(&before, &after), "and its facts are read anew");
    memo.facts_of(&path, read).expect("kept again");
    assert_eq!(reads.get(), 2, "the new version is kept");
}

#[test]
fn a_file_whose_time_moved_is_read_again_at_the_same_length() {
    let dir = TempDir::new("model-header-time");
    let path = file(&dir, "a.gguf", 100);
    let memo = HeaderMemo::new();
    let reads = Cell::new(0);
    let read = |_: &Path| {
        reads.set(reads.get() + 1);
        some_facts()
    };
    memo.facts_of(&path, read).expect("the facts");

    touch(&path, Duration::from_secs(3_600));
    memo.facts_of(&path, read)
        .expect("the facts after the touch");

    assert_eq!(
        reads.get(),
        2,
        "a file rewritten in place under the same length moves its time and is read again"
    );
}

#[test]
fn a_file_that_is_not_there_is_asked_of_the_reader_every_time_and_kept_for_nothing() {
    let dir = TempDir::new("model-header-missing");
    let path = dir.path().join("gone.gguf");
    let memo = HeaderMemo::new();
    let reads = Cell::new(0);
    let read = |_: &Path| {
        reads.set(reads.get() + 1);
        None
    };

    assert!(memo.facts_of(&path, read).is_none());
    assert!(memo.facts_of(&path, read).is_none());

    assert_eq!(reads.get(), 2, "nothing stood for a file that is not there");
    assert_eq!(memo.held(), 0, "and nothing is kept for it");
}

#[test]
fn a_file_that_does_not_parse_is_kept_as_no_facts_under_its_version() {
    let dir = TempDir::new("model-header-unparsable");
    let path = file(&dir, "bad.gguf", 100);
    let memo = HeaderMemo::new();
    let reads = Cell::new(0);
    let read = |_: &Path| {
        reads.set(reads.get() + 1);
        None
    };

    assert!(memo.facts_of(&path, read).is_none());
    assert!(memo.facts_of(&path, read).is_none());
    assert_eq!(
        reads.get(),
        1,
        "a file read as unreadable is not read again"
    );

    std::fs::write(&path, vec![7u8; 200]).expect("the file is replaced");
    assert!(memo.facts_of(&path, read).is_none());
    assert_eq!(reads.get(), 2, "until it is another file");
}

#[test]
fn the_memo_holds_a_bounded_number_of_files_and_forgets_the_one_used_longest_ago() {
    let dir = TempDir::new("model-header-bound");
    let memo = HeaderMemo::new();
    let reads = Cell::new(0);
    let read = |_: &Path| {
        reads.set(reads.get() + 1);
        some_facts()
    };
    let paths: Vec<PathBuf> = (0..=KEPT)
        .map(|number| file(&dir, &format!("{number}.gguf"), 10 + number))
        .collect();

    for path in &paths[..KEPT] {
        memo.facts_of(path, read).expect("the facts");
    }
    // the first file is used again, so the second is the one used longest ago
    memo.facts_of(&paths[0], read).expect("kept");
    assert_eq!(reads.get(), KEPT, "{KEPT} files, {KEPT} reads");
    memo.facts_of(&paths[KEPT], read).expect("one more file");
    assert_eq!(memo.held(), KEPT, "the memory does not grow");

    let before = reads.get();
    memo.facts_of(&paths[0], read).expect("still kept");
    assert_eq!(reads.get(), before, "the file used lately stayed");
    memo.facts_of(&paths[1], read).expect("read again");
    assert_eq!(reads.get(), before + 1, "the file used longest ago went");
}

/// A GGUF a launch can be priced from: two layers, and a tail that makes the tensors the file.
fn gguf() -> Vec<u8> {
    Gguf::new()
        .string("general.architecture", "fixture")
        .number("fixture.context_length", 4_096)
        .number("fixture.block_count", 2)
        .number("fixture.embedding_length", 64)
        .number("fixture.attention.head_count", 4)
        .number("fixture.attention.head_count_kv", 2)
        .tensor("token_embd.weight", &[64, 64], 1, 0)
        .tail(vec![0u8; 64 * 64 * 2])
        .bytes()
}

#[test]
fn the_tensor_facts_of_a_model_file_are_read_once_through_the_one_memory_of_the_process() {
    let dir = TempDir::new("model-header-tensor");
    let path = dir.write("model.gguf", gguf());
    crate::launcher::plan::file_facts::reads();

    let first = tensor_facts(&path).expect("the facts of a GGUF");
    let second = tensor_facts(&path).expect("the same facts");

    assert!(Arc::ptr_eq(&first, &second), "the second ask is a memory's");
    assert_eq!(
        crate::launcher::plan::file_facts::reads(),
        vec![(path, Want::TensorWeights)],
        "one read, at the depth the prices need"
    );
}
