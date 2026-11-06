//! Metadata goes through the shared atomic write: the file is replaced whole and private, and
//! whatever a crash leaves of the write is something maintenance sweeps. The write probe is the
//! opposite on purpose, a plain create and remove, and its leftovers are swept the same way.
use super::*;
use crate::platform::fs::injection::observe_staged;
use crate::platform::fs::temp_sibling;
use crate::testkit::{TempDir, entry_names};
use std::os::unix::fs::{MetadataExt, PermissionsExt};

#[test]
fn metadata_replaces_the_file_whole_and_private_and_leaves_no_temporary() {
    let scratch = TempDir::new("metadata-atomic");
    let path = meta_path(scratch.path(), "model");

    write_metadata(&path, &serde_json::json!({"generation": 1})).unwrap();
    let first = fs::metadata(&path).unwrap();
    write_metadata(&path, &serde_json::json!({"generation": 2})).unwrap();
    let second = fs::metadata(&path).unwrap();

    assert_ne!(first.ino(), second.ino(), "the file was rewritten in place");
    assert_eq!(second.permissions().mode() & 0o7777, 0o600);
    assert_eq!(
        read_metadata(&path),
        Some(serde_json::json!({"generation": 2}))
    );
    assert_eq!(entry_names(scratch.path()), ["model.state.json"]);
}

#[test]
fn a_temporary_left_by_a_crashed_metadata_write_is_pruned_in_every_directory_mode() {
    for mode in [DirectoryMode::Private, DirectoryMode::Preserve] {
        let scratch = TempDir::new("metadata-leftover");
        let dir = scratch.path();
        let path = meta_path(dir, "model");
        let leftover = temp_sibling(&path);
        fs::write(&leftover, b"half a file").unwrap();
        let mine = fs::write(dir.join("other.txt"), b"not ours").map(|()| dir.join("other.txt"));

        prune_to_budget(dir, 4, u64::MAX, mode).unwrap();

        assert!(
            !leftover.exists(),
            "{mode:?}: {:?} survived the sweep",
            entry_names(dir)
        );
        assert!(mine.unwrap().exists(), "{mode:?}: an unrelated file went");
    }
}

#[test]
fn a_crashed_probe_is_swept_in_every_directory_mode() {
    for mode in [DirectoryMode::Private, DirectoryMode::Preserve] {
        let scratch = TempDir::new("probe-leftover");
        let dir = scratch.path();
        let leftover = write_probe_path(dir);
        fs::write(&leftover, b"").unwrap();

        prune_to_budget(dir, 4, u64::MAX, mode).unwrap();

        assert_eq!(entry_names(dir), Vec::<String>::new(), "{mode:?}");
    }
}

#[test]
fn the_probe_is_a_plain_create_and_remove_that_leaves_nothing() {
    let scratch = TempDir::new("probe-plain");
    let dir = scratch.path();
    let staged = std::rc::Rc::new(std::cell::Cell::new(0));
    let observer = {
        let staged = std::rc::Rc::clone(&staged);
        observe_staged(move |_| staged.set(staged.get() + 1))
    };

    probe_writable(dir).unwrap();
    drop(observer);

    assert_eq!(staged.get(), 0, "the probe went through the atomic write");
    assert_eq!(entry_names(dir), Vec::<String>::new());
}

#[test]
fn probe_names_are_unique_and_shaped_like_the_temporary_metadata() {
    let scratch = TempDir::new("probe-names");
    let first = write_probe_path(scratch.path());
    let second = write_probe_path(scratch.path());

    assert_ne!(first, second);
    let name = first.file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.starts_with(".write-probe.state.json.tmp-"), "{name}");
}
