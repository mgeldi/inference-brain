//! `jobs`: the store behind the setup screens' progress rows. Cancellation is a flag the running
//! action polls; only the action turns it into a `Cancelled` status.

use super::jobs::{JobHandle, JobStore, MAX_FINISHED_JOBS, raise_sequence_to};
use super::types::{JobSnapshot, JobStage, JobStatus};
use super::{Cancelled, Cause, ProductError};
use crate::testkit::TempDir;
use serde_json::json;

/// A failure that is only a message, as an action reports one.
fn failure(text: &str) -> ProductError {
    ProductError::Validator(Cause::message(text))
}

fn cancellation() -> ProductError {
    Cancelled.into()
}

fn new_job(store: &JobStore, label: &str) -> JobHandle {
    store.create(label, std::path::PathBuf::from(format!("logs/{label}.log")))
}

fn snapshot_of(store: &JobStore, handle: &JobHandle) -> JobSnapshot {
    store
        .snapshots()
        .into_iter()
        .find(|snapshot| snapshot.id == handle.id())
        .expect("the job is in the store")
}

#[test]
fn a_new_job_is_queued_with_a_unique_id_and_shares_the_store_with_its_clones() {
    let tmp = TempDir::new("product-jobs-new");
    let store = JobStore::default();

    let first = store.create("Install llama.cpp", tmp.join("first.log"));
    let second = store.create("Check configuration", tmp.join("second.log"));

    assert_ne!(first.id(), second.id());
    let snapshot = snapshot_of(&store, &first);
    assert_eq!(snapshot.label, "Install llama.cpp");
    assert_eq!(snapshot.stage, JobStage::Queued);
    assert_eq!(snapshot.status, JobStatus::Queued);
    assert_eq!(snapshot.message, "Waiting to start");
    assert_eq!(snapshot.log_path, tmp.join("first.log"));
    assert_eq!(
        (
            snapshot.progress,
            snapshot.total_bytes,
            snapshot.downloaded_bytes
        ),
        (None, None, 0)
    );
    assert!(snapshot.result.is_none() && snapshot.error.is_none());
    assert_eq!(
        store.snapshots().len(),
        2,
        "a job created through a clone is in the original"
    );
}

#[test]
fn a_download_of_several_parts_counts_against_their_sum() {
    // WIN-168: an engine of two archives showed "446.1 of 637.3 MB", then "383.3 of 383.3 MB": each
    // part's download reported its own size as the total.
    let store = JobStore::default();
    let job = new_job(&store, "Install PolyStrata");
    let whole = 637;

    job.within(0, whole)
        .progress(JobStage::Downloading, 200, Some(254), "Downloaded");
    let first = snapshot_of(&store, &job);
    assert_eq!(
        (first.downloaded_bytes, first.total_bytes),
        (200, Some(whole))
    );

    job.within(254, whole)
        .progress(JobStage::Downloading, 100, Some(383), "Downloaded");
    let second = snapshot_of(&store, &job);
    assert_eq!(
        (second.downloaded_bytes, second.total_bytes),
        (354, Some(whole))
    );
    assert_eq!(second.progress, Some(354.0 / 637.0));

    // never past the whole; the job itself reports a download as it is
    job.within(254, whole)
        .progress(JobStage::Downloading, 999, None, "Downloaded");
    assert_eq!(snapshot_of(&store, &job).downloaded_bytes, whole);
    job.progress(JobStage::Downloading, 5, Some(10), "Downloaded");
    let plain = snapshot_of(&store, &job);
    assert_eq!((plain.downloaded_bytes, plain.total_bytes), (5, Some(10)));
}

#[test]
fn cancelling_a_queued_job_sets_its_flag_and_leaves_the_status_to_the_action() {
    let store = JobStore::default();
    let job = new_job(&store, "queued");
    assert!(!job.is_cancelled());
    job.check_cancelled().unwrap();

    store.cancel(job.id()).unwrap();

    assert!(job.is_cancelled());
    assert_eq!(job.check_cancelled(), Err(Cancelled));
    assert_eq!(
        snapshot_of(&store, &job).status,
        JobStatus::Queued,
        "nothing observed it yet"
    );

    job.fail(&cancellation());
    let snapshot = snapshot_of(&store, &job);
    assert_eq!(snapshot.status, JobStatus::Cancelled);
    assert_eq!(snapshot.error.as_deref(), Some("operation cancelled"));
}

#[test]
fn job_cancelled_while_running_sets_the_flag() {
    let store = JobStore::default();
    let running = new_job(&store, "running");
    let bystander = new_job(&store, "bystander");
    running.running(JobStage::Extracting, "Extracting verified runtime");

    store.cancel(running.id()).unwrap();

    assert!(running.is_cancelled());
    assert!(
        !bystander.is_cancelled(),
        "cancelling one job must not cancel another"
    );
    let snapshot = snapshot_of(&store, &running);
    assert_eq!(
        snapshot.status,
        JobStatus::Running,
        "the action decides when it stops"
    );
    assert_eq!(snapshot.stage, JobStage::Extracting);
}

#[test]
fn a_finished_or_unknown_job_cannot_be_cancelled() {
    let store = JobStore::default();
    let succeeded = new_job(&store, "ok");
    succeeded.succeed(json!({}), "done");
    let failed = new_job(&store, "failed");
    failed.fail(&failure("boom"));
    let cancelled = new_job(&store, "cancelled");
    cancelled.fail(&cancellation());

    for job in [&succeeded, &failed, &cancelled] {
        let error = store.cancel(job.id()).unwrap_err();
        assert!(
            matches!(error, ProductError::JobFinished { .. }),
            "{error:?}"
        );
        assert_eq!(
            error.to_string(),
            format!("job `{}` is already finished", job.id())
        );
        assert!(!job.is_cancelled());
    }
    let missing = store.cancel("no-such-job").unwrap_err();
    assert!(
        matches!(missing, ProductError::JobNotFound { .. }),
        "{missing:?}"
    );
    assert_eq!(missing.to_string(), "job `no-such-job` was not found");
}

#[test]
fn progress_is_a_fraction_of_the_known_total_clamped_to_one() {
    let store = JobStore::default();
    let job = new_job(&store, "download");

    job.progress(JobStage::Downloading, 50, Some(200), "Downloaded 50 B");
    let quarter = snapshot_of(&store, &job);
    assert_eq!(quarter.progress, Some(0.25));
    assert_eq!(
        (quarter.downloaded_bytes, quarter.total_bytes),
        (50, Some(200))
    );
    assert_eq!(
        (quarter.stage, quarter.status),
        (JobStage::Downloading, JobStatus::Running)
    );
    assert_eq!(quarter.message, "Downloaded 50 B");

    job.progress(JobStage::Downloading, 400, Some(200), "more than announced");
    assert_eq!(snapshot_of(&store, &job).progress, Some(1.0));

    for total in [None, Some(0)] {
        job.progress(JobStage::Downloading, 10, total, "unknown size");
        assert_eq!(
            snapshot_of(&store, &job).progress,
            None,
            "total {total:?} gives no fraction"
        );
    }
}

#[test]
fn a_failure_keeps_its_stage_and_message_and_a_cancellation_is_not_a_failure() {
    let store = JobStore::default();
    let job = new_job(&store, "install");
    job.running(JobStage::Verifying, "Checking release checksum");

    job.fail(&failure("SHA-256 mismatch: expected a, received b"));

    let failed = snapshot_of(&store, &job);
    assert_eq!(failed.status, JobStatus::Failed);
    assert_eq!(
        failed.stage,
        JobStage::Verifying,
        "the stage says where it stopped"
    );
    assert_eq!(failed.message, "SHA-256 mismatch: expected a, received b");
    assert_eq!(
        failed.error.as_deref(),
        Some("SHA-256 mismatch: expected a, received b")
    );

    job.fail(&cancellation());
    assert_eq!(snapshot_of(&store, &job).status, JobStatus::Cancelled);
}

#[test]
fn success_completes_the_job_with_its_result_and_clears_an_earlier_error() {
    let store = JobStore::default();
    let job = new_job(&store, "install");
    job.fail(&failure("first attempt failed"));

    job.succeed(json!({"runtime": "llama-cpp"}), "installed");

    let snapshot = snapshot_of(&store, &job);
    assert_eq!(
        (snapshot.stage, snapshot.status),
        (JobStage::Complete, JobStatus::Succeeded)
    );
    assert_eq!(snapshot.progress, Some(1.0));
    assert_eq!(snapshot.message, "installed");
    assert_eq!(snapshot.result, Some(json!({"runtime": "llama-cpp"})));
    assert!(snapshot.error.is_none());
}

#[test]
fn snapshots_list_the_newest_job_first_even_within_one_millisecond() {
    // Ids end in a sequence number and compare as text, so ordering by id would put `-1000`
    // before `-999`. The sequence is shared by the whole test run, so place the boundary
    // relative to where it stands: move it to just below the next power of ten and create jobs
    // across that.
    let sequence = |id: &str| id.rsplit('-').next().unwrap().parse::<u64>().unwrap();
    let digits = |number: u64| u32::try_from(number.to_string().len()).unwrap();
    let probe = sequence(new_job(&JobStore::default(), "probe").id());
    let boundary = 10_u64.pow(digits(probe + 1_000));
    raise_sequence_to(boundary - 500);
    let store = JobStore::default();
    let mut created: Vec<String> = (0..1_000)
        .map(|_| new_job(&store, "job").id().to_owned())
        .collect();
    assert!(
        sequence(&created[0]) < boundary && sequence(&created[999]) >= boundary,
        "the jobs did not straddle {boundary}: {} to {}",
        created[0],
        created[999]
    );

    let listed: Vec<String> = store
        .snapshots()
        .into_iter()
        .map(|snapshot| snapshot.id)
        .collect();

    created.reverse();
    assert_eq!(listed, created);
}

/// Finishes `job` in one of the three final ways, by position.
fn finish(job: &JobHandle, index: usize) {
    match index % 3 {
        0 => job.succeed(json!({}), "done"),
        1 => job.fail(&failure("boom")),
        _ => job.fail(&cancellation()),
    }
}

fn ids(store: &JobStore) -> Vec<String> {
    store
        .snapshots()
        .into_iter()
        .map(|snapshot| snapshot.id)
        .collect()
}

#[test]
fn finished_jobs_are_trimmed_to_the_limit() {
    let store = JobStore::default();
    let extra = 10;
    let jobs: Vec<JobHandle> = (0..MAX_FINISHED_JOBS + extra)
        .map(|index| new_job(&store, &format!("job-{index}")))
        .collect();

    for (index, job) in jobs.iter().enumerate() {
        finish(job, index);
    }

    let kept = ids(&store);
    assert_eq!(kept.len(), MAX_FINISHED_JOBS);
    let newest: Vec<String> = jobs[extra..]
        .iter()
        .rev()
        .map(|job| job.id().to_owned())
        .collect();
    assert_eq!(
        kept, newest,
        "the jobs that finished first are the ones dropped"
    );
}

#[test]
fn queued_and_running_jobs_are_never_trimmed() {
    let store = JobStore::default();
    let waiting: Vec<JobHandle> = (0..MAX_FINISHED_JOBS + 5)
        .map(|index| {
            let job = new_job(&store, &format!("waiting-{index}"));
            if index % 2 == 0 {
                job.running(JobStage::Downloading, "working");
            }
            job
        })
        .collect();

    for index in 0..MAX_FINISHED_JOBS + 5 {
        finish(&new_job(&store, &format!("done-{index}")), index);
    }

    let kept = ids(&store);
    assert_eq!(kept.len(), waiting.len() + MAX_FINISHED_JOBS);
    for job in &waiting {
        assert!(
            kept.iter().any(|id| id == job.id()),
            "{} was dropped",
            job.id()
        );
    }
}

#[test]
fn a_job_that_finishes_late_is_kept_and_the_one_that_finished_first_goes() {
    // A long install started before a stream of quick refresh jobs: when it finally finishes,
    // its result must still be there for the screen to read.
    let store = JobStore::default();
    let slow = new_job(&store, "install");
    slow.running(JobStage::Installing, "working");
    let quick: Vec<JobHandle> = (0..MAX_FINISHED_JOBS)
        .map(|index| new_job(&store, &format!("refresh-{index}")))
        .collect();
    for job in &quick {
        job.succeed(json!({}), "done");
    }
    assert_eq!(store.snapshots().len(), MAX_FINISHED_JOBS + 1);

    slow.succeed(json!({"runtime": "llama-cpp"}), "installed");

    let kept = ids(&store);
    assert_eq!(kept.len(), MAX_FINISHED_JOBS);
    assert!(
        kept.iter().any(|id| id == slow.id()),
        "the late finisher was trimmed"
    );
    assert!(
        !kept.iter().any(|id| id == quick[0].id()),
        "the first to finish stayed"
    );
    assert_eq!(
        snapshot_of(&store, &slow).result,
        Some(json!({"runtime": "llama-cpp"}))
    );
}

// --- the driver job of the one-button setup (T-09Z3) ----------------------------------------------

use super::pairs::{PartState, SetupPart, SetupProgress, SkipBecause};

#[test]
fn one_job_is_read_by_id_without_the_rest_of_the_store() {
    let store = JobStore::default();
    let first = new_job(&store, "first");
    let second = new_job(&store, "second");
    second.running(JobStage::Downloading, "working");

    let read = store.get(second.id()).expect("the job is there");

    assert_eq!(read.label, "second");
    assert_eq!(read.status, JobStatus::Running);
    assert_eq!(
        store.get(first.id()).map(|job| job.label),
        Some("first".into())
    );
    assert!(store.get("nobody-1").is_none());
}

#[test]
fn a_job_shows_the_progress_of_the_setup_it_drives_and_nothing_else_has_it() {
    let store = JobStore::default();
    let driver = new_job(&store, "driver");
    let other = new_job(&store, "other");
    assert!(snapshot_of(&store, &driver).setup.is_none());
    let mut progress = SetupProgress::begin("qwen3-8b", "Qwen3 8B");
    progress.engine = PartState::Skipped {
        because: SkipBecause::AlreadyInstalled,
    };
    progress.now = SetupPart::Model;
    progress.model = PartState::Running;

    driver.set_setup(progress.clone());

    assert_eq!(snapshot_of(&store, &driver).setup, Some(progress));
    assert!(snapshot_of(&store, &other).setup.is_none());
}

#[test]
fn mirroring_a_sub_job_copies_its_progress_and_leaves_the_status_and_the_setup_alone() {
    let store = JobStore::default();
    let sub = new_job(&store, "download");
    sub.progress(
        JobStage::Downloading,
        600,
        Some(1_000),
        "Downloading the file",
    );
    let driver = new_job(&store, "driver");
    driver.running(JobStage::Preflight, "Preparing");
    driver.set_setup(SetupProgress::begin("qwen3-8b", "Qwen3 8B"));

    driver.mirror(&snapshot_of(&store, &sub), (0, None));

    let mirrored = snapshot_of(&store, &driver);
    assert_eq!(mirrored.stage, JobStage::Downloading);
    assert_eq!(mirrored.downloaded_bytes, 600);
    assert_eq!(mirrored.total_bytes, Some(1_000));
    assert_eq!(mirrored.progress, Some(0.6));
    assert_eq!(mirrored.message, "Downloading the file");
    assert_eq!(
        mirrored.status,
        JobStatus::Running,
        "the driver's own status"
    );
    assert!(mirrored.setup.is_some(), "the setup is the driver's own");
    assert!(mirrored.result.is_none() && mirrored.error.is_none());
}

#[test]
fn a_driver_that_ends_keeps_the_last_progress_it_showed() {
    let store = JobStore::default();
    let driver = new_job(&store, "driver");
    let mut progress = SetupProgress::begin("qwen3-8b", "Qwen3 8B");
    progress.model = PartState::Failed {
        because: super::pairs::FailBecause::Download,
    };
    driver.set_setup(progress.clone());

    driver.fail(&failure("huggingface.co answered 503"));

    let ended = snapshot_of(&store, &driver);
    assert_eq!(ended.status, JobStatus::Failed);
    assert_eq!(
        ended.setup,
        Some(progress),
        "the window reads the part that failed"
    );
}
