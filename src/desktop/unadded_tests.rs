//! The core tells a download that left a file and no row once, however often the window is rebuilt
//! (after the T-09Q review): the watch over the product service names the job in a notice,
//! the first time it sees the job ended that way, and never again.

use super::events::Notice;
use super::product_link::ProductWatch;
use super::unadded::untold;
use crate::product::{
    JobSnapshot, JobStage, JobStatus, ProductPaths, ProductService, ProductSnapshot,
};
use crate::testkit::TempDir;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::PathBuf;

fn service(dir: &TempDir) -> ProductService {
    ProductService::open(
        ProductPaths::from_root(dir.join("data")),
        PathBuf::from("ib"),
    )
    .expect("a product service on an empty root")
}

fn job(id: &str, status: JobStatus, result: Option<Value>) -> JobSnapshot {
    JobSnapshot {
        id: id.to_owned(),
        label: "Hugging Face download owner/repo model.gguf".to_owned(),
        stage: JobStage::Complete,
        status,
        progress: Some(1.0),
        downloaded_bytes: 1,
        total_bytes: Some(1),
        message: String::new(),
        log_path: PathBuf::from("job.log"),
        error: None,
        result,
        setup: None,
    }
}

/// A download that ended with its verified file and the library's refusal to add the row. The
/// refusal holds a path, as `CatalogMoved` does.
fn refused(file: &str) -> Option<Value> {
    Some(json!({
        "repo": "owner/repo",
        "file": file,
        "path": "/models/owner/model.gguf",
        "add_error": "the catalog /home/me/.config/inference-brain/catalog.toml moved",
    }))
}

fn snapshot(dir: &TempDir, jobs: Vec<JobSnapshot>) -> ProductSnapshot {
    let mut snapshot = service(dir).snapshot();
    snapshot.jobs = jobs;
    snapshot
}

fn not_added(job: &str, file: &str) -> Notice {
    Notice::DownloadNotAdded {
        job: job.to_owned(),
        file: file.to_owned(),
    }
}

#[test]
fn a_download_without_its_row_is_told_once_with_the_file_name_and_no_words_of_the_library() {
    let dir = TempDir::new("unadded-once");
    let mut watch = ProductWatch::new(None);
    let ended = snapshot(
        &dir,
        vec![job(
            "d1",
            JobStatus::Succeeded,
            refused("sub/dir/model.gguf"),
        )],
    );

    let first = watch.notices(&ended.jobs);
    // The webview was reloaded: the core still holds the job, and the same snapshot is seen again.
    let again = watch.notices(&ended.jobs);

    assert_eq!(first, [not_added("d1", "model.gguf")]);
    assert_eq!(again, []);
    let shown = format!("{}", first[0]);
    assert!(
        !shown.contains("catalog.toml") && !shown.contains("/home"),
        "{shown}"
    );
    assert!(
        !serde_json::to_string(&first[0]).unwrap().contains("home"),
        "the notice on the wire carries no path"
    );
}

#[test]
fn only_a_succeeded_download_that_states_why_its_row_is_missing_is_told() {
    let dir = TempDir::new("unadded-which");
    let mut watch = ProductWatch::new(None);
    let added = Some(json!({
        "file": "a.gguf",
        "added": {"key": "a", "name": "A"},
    }));
    let not_asked = Some(json!({"file": "b.gguf"}));
    let jobs = vec![
        job("running", JobStatus::Running, refused("r.gguf")),
        job("failed", JobStatus::Failed, refused("f.gguf")),
        job("cancelled", JobStatus::Cancelled, refused("c.gguf")),
        job("added", JobStatus::Succeeded, added),
        job("not-asked", JobStatus::Succeeded, not_asked),
        job("search", JobStatus::Succeeded, Some(json!([{"repo": "x"}]))),
        job("empty", JobStatus::Succeeded, None),
        job("refused", JobStatus::Succeeded, refused("z.gguf")),
    ];

    assert_eq!(
        watch.notices(&snapshot(&dir, jobs).jobs),
        [not_added("refused", "z.gguf")]
    );
}

#[test]
fn a_job_is_told_when_it_ends_and_not_while_it_runs() {
    let dir = TempDir::new("unadded-ends");
    let mut watch = ProductWatch::new(None);

    let running = watch.notices(&snapshot(&dir, vec![job("d1", JobStatus::Running, None)]).jobs);
    let ended = watch.notices(
        &snapshot(
            &dir,
            vec![job("d1", JobStatus::Succeeded, refused("m.gguf"))],
        )
        .jobs,
    );

    assert_eq!(running, []);
    assert_eq!(ended, [not_added("d1", "m.gguf")]);
}

#[test]
fn several_downloads_that_ended_together_are_told_each_once_in_the_order_of_the_snapshot() {
    let dir = TempDir::new("unadded-several");
    let mut watch = ProductWatch::new(None);
    let both = snapshot(
        &dir,
        vec![
            job("d1", JobStatus::Succeeded, refused("one.gguf")),
            job("d2", JobStatus::Succeeded, refused("two.gguf")),
        ],
    );

    assert_eq!(
        watch.notices(&both.jobs),
        [not_added("d1", "one.gguf"), not_added("d2", "two.gguf")]
    );
    // A third download ends later: only it is news.
    let later = snapshot(
        &dir,
        vec![
            job("d1", JobStatus::Succeeded, refused("one.gguf")),
            job("d2", JobStatus::Succeeded, refused("two.gguf")),
            job("d3", JobStatus::Succeeded, refused("three.gguf")),
        ],
    );
    assert_eq!(watch.notices(&later.jobs), [not_added("d3", "three.gguf")]);
}

#[test]
fn a_job_that_left_the_snapshot_is_forgotten_and_the_list_stays_bounded() {
    let dir = TempDir::new("unadded-forget");
    let mut told = HashSet::new();
    untold(
        &mut told,
        &snapshot(
            &dir,
            vec![job("d1", JobStatus::Succeeded, refused("one.gguf"))],
        )
        .jobs,
    );
    assert_eq!(told.len(), 1);

    // The store dropped the old job; its id is never reused, so nothing is told for it again.
    assert_eq!(untold(&mut told, &[]), []);
    assert!(told.is_empty());
}
