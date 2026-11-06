//! Writing the last-model file: private, atomic, and never a reason to fail the request.
use super::remember_last_model;
use crate::testkit::TempDir;
use std::os::unix::fs::PermissionsExt;

fn mode_of(path: &std::path::Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o7777
}

#[test]
fn remember_last_model_writes_a_private_file_and_creates_its_directory() {
    let temp = TempDir::new("last-model-private");
    let path = temp.join("state/inference-brain/last-model");

    remember_last_model(&path, "dense-test").unwrap();
    let before = std::os::unix::fs::MetadataExt::ino(&std::fs::metadata(&path).unwrap());
    remember_last_model(&path, "moe-test").unwrap();
    let after = std::os::unix::fs::MetadataExt::ino(&std::fs::metadata(&path).unwrap());
    assert_ne!(before, after, "the file was rewritten in place");

    assert_eq!(std::fs::read_to_string(&path).unwrap(), "moe-test\n");
    assert_eq!(mode_of(&path), 0o600);
    assert_eq!(mode_of(path.parent().unwrap()), 0o700);
    let names: Vec<_> = std::fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, ["last-model"], "no temporary file is left beside it");
}

#[test]
fn remember_last_model_keeps_the_previous_content_when_the_replace_fails() {
    // A directory with content at the path: the rename fails once the new file is complete.
    let temp = TempDir::new("last-model-interrupted");
    let path = temp.join("last-model");
    temp.write("last-model/keep.txt", b"previous");

    let error = remember_last_model(&path, "dense-test").unwrap_err();

    assert!(
        error.to_string().contains("write remembered model"),
        "{error}"
    );
    assert_eq!(std::fs::read(path.join("keep.txt")).unwrap(), b"previous");
    let names: Vec<_> = std::fs::read_dir(temp.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, ["last-model"], "the temporary file was left behind");
}
