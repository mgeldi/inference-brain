//! The pieces the function-limit refactor pulled out of the probe job: the summary a job ends
//! with, the check that gates a start, and the two results tables.
use super::runner::{probe_run_status, write_probe_results};
use super::*;
use crate::testkit::TempDir;
use std::fs;

fn job_in(output_dir: PathBuf) -> ProbeJob {
    ProbeJob {
        id: 7,
        model: "target".to_string(),
        preset: "balanced".to_string(),
        profile: ProbeProfile::Quick,
        output_dir,
    }
}

fn case(context: u64) -> ProbeCaseResult {
    ProbeCaseResult {
        requested_context: context,
        reported_context: Some(context - 1),
        status: CaseStatus::Ok,
        ready_model_mib: Some(1_000),
        after_model_mib: Some(1_100),
        decode_tps: Some(41.256),
        draft_acceptance: Some("0.75".to_string()),
        log_path: PathBuf::from(format!("ctx-{context}.log")),
    }
}

#[test]
fn probe_job_stages_a_run_that_ended_early_has_the_job_and_no_rows() {
    let job = job_in(PathBuf::from("out"));

    let summary = job.ended(RunStatus::cancelled());

    assert_eq!(summary.id, 7);
    assert_eq!(summary.model, "target");
    assert_eq!(summary.preset, "balanced");
    assert_eq!(summary.profile, ProbeProfile::Quick);
    assert_eq!(summary.status.to_string(), "cancelled");
    assert_eq!(summary.output_dir, PathBuf::from("out"));
    assert_eq!(summary.recommended_context, None);
    assert!(summary.rows.is_empty());
}

#[test]
fn probe_job_stages_a_queued_probe_starts_with_no_progress() {
    let active = ActiveProbe::queued(&job_in(PathBuf::from("out")));

    assert_eq!(active.status, ActiveStatus::Queued);
    assert_eq!(active.id, 7);
    assert_eq!(active.output_dir, Some(PathBuf::from("out")));
    assert_eq!(
        (active.completed_cases, active.ok_cases, active.failed_cases),
        (0, 0, 0)
    );
    assert_eq!(active.current_context, None);
}

#[test]
fn probe_job_stages_a_start_is_refused_while_shutting_down_or_while_a_probe_runs() {
    let mut state = ContextProbeState::default();
    assert!(ensure_probe_can_start(&state).is_ok());

    state.active = Some(ActiveProbe::queued(&job_in(PathBuf::from("out"))));
    assert!(matches!(
        ensure_probe_can_start(&state),
        Err(ProbeError::AlreadyActive)
    ));

    state.shutting_down = true;
    assert!(matches!(
        ensure_probe_can_start(&state),
        Err(ProbeError::ShuttingDown)
    ));
}

#[test]
fn probe_job_stages_case_cells_leave_unknown_values_empty() {
    let known = case(8_192).cells();
    assert_eq!(
        known,
        [
            "8192",
            "8191",
            "ok",
            "1000",
            "1100",
            "41.26",
            "0.75",
            "ctx-8192.log"
        ]
    );

    let mut unknown = case(4_096);
    unknown.reported_context = None;
    unknown.ready_model_mib = None;
    unknown.after_model_mib = None;
    unknown.decode_tps = None;
    unknown.draft_acceptance = None;
    unknown.status = CaseStatus::LoadFailed;
    assert_eq!(
        unknown.cells(),
        ["4096", "", "load_failed", "", "", "", "", "ctx-4096.log"]
    );
}

#[test]
fn probe_job_stages_results_are_written_as_a_tsv_and_a_markdown_table() {
    let temp = TempDir::new("probe-results");
    let job = job_in(temp.path().to_path_buf());

    write_probe_results(&job, &[case(8_192)]).unwrap();

    assert_eq!(
        fs::read_to_string(temp.path().join("results.tsv")).unwrap(),
        "model\tpreset\tprofile\trequested_context\treported_context\tstatus\tready_model_mib\tafter_model_mib\tdecode_tps\tdraft_acceptance\tlog\n\
         target\tbalanced\tquick\t8192\t8191\tok\t1000\t1100\t41.26\t0.75\tctx-8192.log\n"
    );
    assert_eq!(
        fs::read_to_string(temp.path().join("results.md")).unwrap(),
        "# Context Probe\n\n- Model: `target`\n- Preset: `balanced`\n- Profile: `quick`\n\n\
         | Requested ctx | Reported ctx | Status | Ready model MiB | After model MiB | Decode tok/s | Draft acceptance | Log |\n\
         |---:|---:|---|---:|---:|---:|---:|---|\n\
         | 8192 | 8191 | ok | 1000 | 1100 | 41.26 | 0.75 | `ctx-8192.log` |\n"
    );
}

#[test]
fn probe_job_stages_a_results_directory_that_is_missing_is_a_write_error() {
    let temp = TempDir::new("probe-results-missing");
    let job = job_in(temp.path().join("absent"));

    let error = write_probe_results(&job, &[case(8_192)]).unwrap_err();

    assert!(matches!(error, ProbeError::WriteResults { .. }));
}

#[test]
fn probe_job_stages_a_run_is_cancelled_failed_or_completed() {
    assert_eq!(
        probe_run_status(true, &[case(8_192)]),
        RunStatus::cancelled()
    );
    assert_eq!(
        probe_run_status(false, &[case(8_192)]),
        RunStatus::completed()
    );
    let mut failed = case(8_192);
    failed.status = CaseStatus::RequestFailed;
    assert_eq!(probe_run_status(false, &[failed]), RunStatus::failed());
    assert_eq!(probe_run_status(false, &[]), RunStatus::failed());
}
