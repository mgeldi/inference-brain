//! The watch over the product service: what counts as "the state moved", so a download's progress
//! is an event and a repeated state is not.

use super::product_link::{ATTACH_POLL, ProductChange, ProductWatch, fingerprint, pauses};
use crate::product::{
    JobSnapshot, JobStage, JobStatus, ProductPaths, ProductService, ProductSnapshot,
};
use crate::testkit::TempDir;
use std::path::PathBuf;

fn service(dir: &TempDir) -> ProductService {
    ProductService::open(
        ProductPaths::from_root(dir.join("data")),
        PathBuf::from("ib"),
    )
    .expect("a product service on an empty root")
}

/// A snapshot with one engine download under way.
fn downloading(service: &ProductService) -> ProductSnapshot {
    let mut snapshot = service.snapshot();
    snapshot.jobs.push(JobSnapshot {
        id: "job-1".to_owned(),
        label: "Install an engine".to_owned(),
        stage: JobStage::Downloading,
        status: JobStatus::Running,
        progress: Some(0.1),
        downloaded_bytes: 1_000,
        total_bytes: Some(10_000),
        message: "Downloading".to_owned(),
        log_path: PathBuf::from("job-1.log"),
        error: None,
        result: None,
        setup: None,
    });
    snapshot
}

#[test]
fn a_jobs_progress_bytes_and_message_move_the_fingerprint_not_only_its_status() {
    let dir = TempDir::new("link-fingerprint");
    let service = service(&dir);
    let base = downloading(&service);
    let print = fingerprint(&base).expect("a snapshot writes");
    assert_eq!(
        fingerprint(&base),
        Some(print),
        "the same state, the same print"
    );
    type Edit = fn(&mut JobSnapshot);
    let moves: [(&str, Edit); 4] = [
        ("progress", |job| job.progress = Some(0.2)),
        ("downloaded bytes", |job| job.downloaded_bytes = 2_000),
        ("message", |job| job.message = "Verifying".to_owned()),
        ("total", |job| job.total_bytes = Some(20_000)),
    ];
    for (what, edit) in moves {
        let mut next = base.clone();
        edit(&mut next.jobs[0]);
        assert_ne!(
            fingerprint(&next),
            Some(print),
            "a change of the job's {what} is a product event"
        );
    }
}

#[test]
fn an_edit_that_keeps_the_catalog_length_still_moves_the_fingerprint() {
    let dir = TempDir::new("link-catalog");
    let service = service(&dir);
    let base = service.snapshot();
    let mut next = base.clone();
    // the length of the TOML text is the same; the text is not
    next.catalog.toml = next.catalog.toml.replacen("balanced", "balancer", 1);
    assert_eq!(next.catalog.toml.len(), base.catalog.toml.len());
    assert_ne!(next.catalog.toml, base.catalog.toml);
    assert_ne!(fingerprint(&next), fingerprint(&base));
}

#[test]
fn the_watch_returns_a_snapshot_once_per_change() {
    let dir = TempDir::new("link-watch");
    let mut watch = ProductWatch::new(Some(service(&dir)));
    let Some(ProductChange::Whole(first)) = watch.changed() else {
        panic!("the first look is the whole snapshot");
    };
    // Reuse the same state: other tests and builds may move the live free-disk figure.
    assert!(
        watch.changed_snapshot(*first).is_none(),
        "the same state is not"
    );
    let mut idle = ProductWatch::new(None);
    assert!(idle.changed().is_none(), "no service, nothing to say");
}

/// A download moves its own figures every second: they go out alone while it runs, and the end of
/// the last job, or a change of anything else, brings the whole snapshot again.
#[test]
fn the_jobs_go_out_alone_while_one_runs_and_nothing_else_moved() {
    let dir = TempDir::new("link-jobs");
    let service = service(&dir);
    let mut watch = ProductWatch::new(Some(service.clone()));
    assert!(matches!(watch.changed(), Some(ProductChange::Whole(_))));

    let job = service.job_for_test("download", dir.join("job.log"));
    job.running(JobStage::Downloading, "begun");
    assert!(matches!(watch.changed(), Some(ProductChange::Whole(_))));
    job.running(JobStage::Downloading, "one");
    let Some(ProductChange::Jobs(jobs)) = watch.changed() else {
        panic!("only the jobs moved");
    };
    assert_eq!(jobs[0].message, "one");
    assert!(watch.changed().is_none(), "nothing moved");
    job.running(JobStage::Downloading, "two");
    assert!(matches!(watch.changed(), Some(ProductChange::Jobs(_))));

    job.succeed(serde_json::json!({}), "done");
    let Some(ProductChange::Whole(ended)) = watch.changed() else {
        panic!("the end of the last job brings the whole snapshot");
    };
    assert_eq!(ended.jobs[0].message, "done");
}

#[test]
fn the_wait_for_the_attach_looks_often_at_first_and_settles_at_the_old_pace() {
    let first: Vec<u64> = pauses()
        .take(8)
        .map(|pause| u64::try_from(pause.as_millis()).expect("a few milliseconds"))
        .collect();
    assert_eq!(
        first,
        [1, 2, 4, 8, 16, 20, 20, 20],
        "an attach that settles in a few milliseconds is seen in a few, and a long one is looked at as it always was"
    );
    assert!(
        pauses().take(100).all(|pause| pause <= ATTACH_POLL),
        "no pause is longer than the old poll"
    );
}
