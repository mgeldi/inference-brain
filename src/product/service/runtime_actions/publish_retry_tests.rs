//! WIN-28: on Windows the atomic publish of an installed runtime retries a move that the system
//! briefly refuses (a file of the tree is still open) and stops at once on any other error or on
//! a cancelled job. The refusal is made by a real open handle inside the staged tree.
use super::publish_payload;
use crate::product::ProductError;
use crate::product::jobs::JobStore;
use crate::testkit::TempDir;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long a publish is watched to show it has neither finished nor failed while refused.
const OBSERVATION: Duration = Duration::from_millis(300);

fn staged_tree(root: &Path) -> (PathBuf, PathBuf) {
    let source = root.join("staging");
    std::fs::create_dir_all(source.join("bin")).unwrap();
    std::fs::write(source.join("bin").join("server.exe"), b"synthetic").unwrap();
    (source, root.join("published"))
}

#[test]
fn a_move_refused_while_a_file_is_open_is_retried_and_lands_once_it_is_closed() {
    let temp = TempDir::new("publish-retry");
    let (source, target) = staged_tree(temp.path());
    let job = JobStore::default().create("publish", temp.path().join("job.log"));
    let held = File::open(source.join("bin").join("server.exe")).unwrap();

    let result = std::thread::scope(|scope| {
        let publish = scope.spawn(|| publish_payload(&source, &target, &job));
        // negative assertion: bounded observation window
        std::thread::sleep(OBSERVATION);
        assert!(
            !publish.is_finished(),
            "a refused move is retried, not reported"
        );
        assert!(!target.exists());
        drop(held);
        publish.join().unwrap()
    });

    result.unwrap();
    assert!(target.join("bin").join("server.exe").is_file());
    assert!(!source.exists());
}

#[test]
fn a_cancelled_job_stops_the_retries_and_leaves_the_staged_tree_where_it_was() {
    let temp = TempDir::new("publish-cancel");
    let (source, target) = staged_tree(temp.path());
    let store = JobStore::default();
    let job = store.create("publish", temp.path().join("job.log"));
    let held = File::open(source.join("bin").join("server.exe")).unwrap();

    let result = std::thread::scope(|scope| {
        let publish = scope.spawn(|| publish_payload(&source, &target, &job));
        // negative assertion: bounded observation window
        std::thread::sleep(OBSERVATION);
        assert!(!publish.is_finished());
        store.cancel(job.id()).unwrap();
        publish.join().unwrap()
    });
    drop(held);

    assert!(
        matches!(result, Err(ProductError::Cancelled(_))),
        "{result:?}"
    );
    assert!(source.join("bin").join("server.exe").is_file());
    assert!(!target.exists());
}

#[test]
fn a_missing_staged_tree_is_an_error_at_once_and_not_retried() {
    let temp = TempDir::new("publish-missing");
    let job = JobStore::default().create("publish", temp.path().join("job.log"));
    let result = publish_payload(
        &temp.path().join("absent"),
        &temp.path().join("published"),
        &job,
    );
    let Err(ProductError::Publish(error)) = result else {
        panic!("expected a publish error, got {result:?}");
    };
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
}
