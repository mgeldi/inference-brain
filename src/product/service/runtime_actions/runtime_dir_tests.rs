//! The directory of a runtime (`runtimes/<id>`) exists when there is a build to put in it and not
//! before: an install that fails or is cancelled leaves no empty folder behind, and a publish that
//! fails leaves the folders of the versions already installed alone.
use super::{publish_new, remove_empty_runtime_dir};
use crate::product::ProductError;
use crate::product::jobs::JobStore;
use crate::testkit::TempDir;
use std::path::{Path, PathBuf};

fn staged_tree(root: &Path) -> PathBuf {
    let source = root.join("staging/edge0-0.2.0-j1");
    std::fs::create_dir_all(source.join("bin")).unwrap();
    std::fs::write(source.join("bin/edge0-infer"), b"synthetic").unwrap();
    source
}

#[test]
fn a_publish_makes_the_directory_of_the_runtime_and_puts_the_build_in_it() {
    let temp = TempDir::new("runtime-dir-publish");
    let source = staged_tree(temp.path());
    let target = temp.join("runtimes/edge0/0.2.0");
    let job = JobStore::default().create("publish", temp.join("job.log"));
    assert!(!target.parent().unwrap().exists());

    publish_new(&source, &target, &job).unwrap();

    assert!(target.join("bin/edge0-infer").is_file());
    assert!(!source.exists());
}

#[test]
fn a_cancelled_publish_leaves_no_empty_directory_of_the_runtime() {
    let temp = TempDir::new("runtime-dir-cancel");
    let source = staged_tree(temp.path());
    let target = temp.join("runtimes/edge0/0.2.0");
    let store = JobStore::default();
    let job = store.create("publish", temp.join("job.log"));
    store.cancel(job.id()).unwrap();

    let error = publish_new(&source, &target, &job).unwrap_err();

    assert!(error.is_cancelled(), "{error:?}");
    assert!(!temp.join("runtimes/edge0").exists());
    assert!(
        source.join("bin/edge0-infer").is_file(),
        "the stage is the caller's to remove"
    );
}

#[test]
fn a_publish_that_fails_keeps_the_folder_of_another_version() {
    let temp = TempDir::new("runtime-dir-sibling");
    let other = temp.join("runtimes/edge0/0.1.0");
    std::fs::create_dir_all(&other).unwrap();
    let target = temp.join("runtimes/edge0/0.2.0");
    let job = JobStore::default().create("publish", temp.join("job.log"));

    // A stage that is not there: the move fails after the directory was made.
    let error = publish_new(&temp.join("staging/gone"), &target, &job).unwrap_err();

    assert!(matches!(error, ProductError::Publish(_)), "{error:?}");
    assert!(other.is_dir());
    assert!(!target.exists());
}

#[test]
fn a_publish_that_fails_on_a_new_runtime_leaves_nothing_of_it() {
    let temp = TempDir::new("runtime-dir-failed");
    let target = temp.join("runtimes/edge0/0.2.0");
    let job = JobStore::default().create("publish", temp.join("job.log"));

    let error = publish_new(&temp.join("staging/gone"), &target, &job).unwrap_err();

    assert!(matches!(error, ProductError::Publish(_)), "{error:?}");
    assert!(!temp.join("runtimes/edge0").exists());
}

#[test]
fn only_an_empty_directory_of_a_runtime_is_removed() {
    let temp = TempDir::new("runtime-dir-empty");
    let empty = temp.join("runtimes/ninfer/64d10fb");
    let held = temp.join("runtimes/edge0/0.1.0");
    std::fs::create_dir_all(empty.parent().unwrap()).unwrap();
    std::fs::create_dir_all(&held).unwrap();

    remove_empty_runtime_dir(&empty);
    remove_empty_runtime_dir(&temp.join("runtimes/edge0/0.2.0"));

    assert!(!temp.join("runtimes/ninfer").exists());
    assert!(held.is_dir());
}
