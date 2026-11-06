//! The documents of a finished run: the case rows and the apply state `GET /context-probe`
//! publishes. The probe documents are typed (`ContextProbeStatusDto` and its parts): the text
//! they serialize to equals, byte for byte, what the `json!` builders they replaced wrote. The
//! oracle (`old_*`) is those builders, kept as they were.
use super::estimate::{ContextEstimate, EstimateConfidence};
use super::runner::ProbeCaseResult;
use super::status::{ActiveStatus, CaseStatus, RunStatus};
use super::wire::{active_probe_value, probe_run_summary_value, stored_estimate_value};
use super::{ActiveProbe, ContextProbeManager, ProbeRunSummary, StoredEstimate};
use crate::protocol::requests::ProbeProfile;
use crate::sync::LockExt;
use crate::testkit::TempDir;
use serde_json::{Value, json};
use std::path::PathBuf;

#[test]
fn probe_summary_json_includes_case_rows_and_apply_state() {
    let summary = ProbeRunSummary {
        id: 4,
        model: "target-model".to_string(),
        preset: "balanced".to_string(),
        profile: ProbeProfile::Quick,
        status: RunStatus::completed(),
        output_dir: PathBuf::from("benchmark-results/context-probe-test"),
        recommended_context: Some(73_728),
        rows: vec![
            ProbeCaseResult {
                requested_context: 65_536,
                reported_context: Some(65_536),
                status: CaseStatus::Ok,
                ready_model_mib: Some(21_000),
                after_model_mib: Some(27_000),
                decode_tps: Some(68.95),
                draft_acceptance: Some("0.83333 (5 accepted / 6 generated)".to_string()),
                log_path: PathBuf::from("run-65536.log"),
            },
            ProbeCaseResult {
                requested_context: 73_728,
                reported_context: Some(73_728),
                status: CaseStatus::Ok,
                ready_model_mib: Some(21_200),
                after_model_mib: Some(27_100),
                decode_tps: Some(59.53),
                draft_acceptance: Some("0.83333 (5 accepted / 6 generated)".to_string()),
                log_path: PathBuf::from("run-73728.log"),
            },
        ],
    };

    let json = probe_run_summary_value(&summary).to_string();

    assert!(json.contains(r#""can_apply":true"#));
    assert!(json.contains(r#""requested_context":73728"#));
    assert!(json.contains(r#""reported_context":73728"#));
    assert!(json.contains(r#""decode_tps":59.53"#));
}

/// `active_probe_value` before `ActiveProbeDto`.
fn old_active(active: &ActiveProbe) -> Value {
    json!({
        "id": active.id,
        "model": active.model,
        "preset": active.preset,
        "profile": active.profile,
        "status": active.status,
        "current_context": active.current_context,
        "completed_cases": active.completed_cases,
        "ok_cases": active.ok_cases,
        "failed_cases": active.failed_cases,
        "last_case_context": active.last_case_context,
        "last_reported_context": active.last_reported_context,
        "last_case_status": active.last_case_status,
        "output_dir": active.output_dir.as_ref().map(|path| path.display().to_string()),
    })
}

/// `stored_estimate_value` before `ProbeEstimateDto`.
fn old_estimate(stored: &StoredEstimate) -> Value {
    let confidence = match stored.estimate.confidence {
        EstimateConfidence::Measured => "measured",
        EstimateConfidence::Metadata => "metadata",
        EstimateConfidence::Low => "low",
    };
    json!({
        "model": stored.model,
        "preset": stored.preset,
        "configured_context": stored.configured_context,
        "metadata_context": stored.metadata_context,
        "estimated_context": stored.estimate.estimated_context,
        "confidence": confidence,
        "kv_mib_per_token": stored.estimate.kv_mib_per_token,
        "safety_margin_mib": stored.estimate.safety_margin_mib,
    })
}

/// `probe_run_summary_value` and `probe_case_result_value` before `ProbeRunDto`.
fn old_summary(summary: &ProbeRunSummary) -> Value {
    let rows = summary
        .rows
        .iter()
        .map(|row| {
            json!({
                "requested_context": row.requested_context,
                "reported_context": row.reported_context,
                "status": row.status,
                "ready_model_mib": row.ready_model_mib,
                "after_model_mib": row.after_model_mib,
                "decode_tps": row.decode_tps.map(|value| (value * 100.0).round() / 100.0),
                "draft_acceptance": row.draft_acceptance,
                "log": row.log_path.display().to_string(),
            })
        })
        .collect::<Vec<_>>();
    json!({
        "id": summary.id,
        "model": summary.model,
        "preset": summary.preset,
        "profile": summary.profile,
        "status": summary.status,
        "output_dir": summary.output_dir.display().to_string(),
        "recommended_context": summary.recommended_context,
        "can_apply": summary.status.is_completed() && summary.recommended_context.is_some(),
        "rows": rows,
    })
}

/// `status_json` of the manager before `ContextProbeStatusDto`.
fn old_status(manager: &ContextProbeManager) -> String {
    let state = manager.state.lock_recover();
    json!({
        "active": state.active.as_ref().map(old_active),
        "last_estimate": state.last_estimate.as_ref().map(old_estimate),
        "last_result": state.last_result.as_ref().map(old_summary),
        "output_root": manager.output_root.display().to_string(),
    })
    .to_string()
}

fn active(status: ActiveStatus) -> ActiveProbe {
    ActiveProbe {
        id: 3,
        model: "target \"model\"".to_string(),
        preset: "balanced".to_string(),
        profile: ProbeProfile::Deep,
        status,
        current_context: Some(81_920),
        completed_cases: 5,
        ok_cases: 4,
        failed_cases: 1,
        last_case_context: Some(73_728),
        last_reported_context: Some(73_700),
        last_case_status: Some(CaseStatus::InvalidContext),
        output_dir: Some(PathBuf::from("/out/context-probe-1")),
    }
}

fn bare_active() -> ActiveProbe {
    ActiveProbe {
        current_context: None,
        completed_cases: 0,
        ok_cases: 0,
        failed_cases: 0,
        last_case_context: None,
        last_reported_context: None,
        last_case_status: None,
        output_dir: None,
        profile: ProbeProfile::Quick,
        ..active(ActiveStatus::Queued)
    }
}

fn estimate(confidence: EstimateConfidence, metadata_context: Option<u64>) -> StoredEstimate {
    StoredEstimate {
        model: "target-model".to_string(),
        preset: "balanced".to_string(),
        configured_context: 131_072,
        metadata_context,
        estimate: ContextEstimate {
            estimated_context: 98_304,
            confidence,
            kv_mib_per_token: 0.025,
            safety_margin_mib: 1_024,
        },
    }
}

fn case(status: CaseStatus, decode_tps: Option<f64>) -> ProbeCaseResult {
    ProbeCaseResult {
        requested_context: 65_536,
        reported_context: Some(65_536),
        status,
        ready_model_mib: Some(21_000),
        after_model_mib: None,
        decode_tps,
        draft_acceptance: None,
        log_path: PathBuf::from("run \"65536\".log"),
    }
}

fn summary(
    status: RunStatus,
    recommended_context: Option<u64>,
    rows: Vec<ProbeCaseResult>,
) -> ProbeRunSummary {
    ProbeRunSummary {
        id: 9,
        model: "target-model".to_string(),
        preset: "balanced".to_string(),
        profile: ProbeProfile::Quick,
        status,
        output_dir: PathBuf::from("benchmark-results/context-probe-test"),
        recommended_context,
        rows,
    }
}

#[test]
fn an_active_probe_matches_the_old_text_in_every_state() {
    for status in [
        ActiveStatus::Queued,
        ActiveStatus::Estimating,
        ActiveStatus::Running,
        ActiveStatus::Cancelling,
    ] {
        let probe = active(status);
        assert_eq!(active_probe_value(&probe), old_active(&probe));
        assert_eq!(
            active_probe_value(&probe).to_string(),
            old_active(&probe).to_string()
        );
    }
    let bare = bare_active();
    assert_eq!(
        active_probe_value(&bare).to_string(),
        old_active(&bare).to_string()
    );
    for status in [
        CaseStatus::Ok,
        CaseStatus::LoadFailed,
        CaseStatus::SpawnFailed,
        CaseStatus::CommandFailed,
        CaseStatus::RequestFailed,
        CaseStatus::InvalidContext,
    ] {
        let probe = ActiveProbe {
            last_case_status: Some(status),
            ..active(ActiveStatus::Running)
        };
        assert_eq!(
            active_probe_value(&probe).to_string(),
            old_active(&probe).to_string()
        );
    }
}

#[test]
fn a_stored_estimate_matches_the_old_text() {
    for confidence in [
        EstimateConfidence::Measured,
        EstimateConfidence::Metadata,
        EstimateConfidence::Low,
    ] {
        for metadata_context in [None, Some(262_144)] {
            let stored = estimate(confidence.clone(), metadata_context);
            assert_eq!(
                stored_estimate_value(&stored).to_string(),
                old_estimate(&stored).to_string()
            );
        }
    }
}

#[test]
fn a_run_summary_matches_the_old_text_in_every_branch() {
    let mut failed_restore = RunStatus::failed_because("no case came up");
    failed_restore.lifecycle_failed("restore", "port busy");
    let rows = || {
        vec![
            case(CaseStatus::Ok, Some(68.954_9)),
            case(CaseStatus::LoadFailed, None),
            ProbeCaseResult {
                draft_acceptance: Some("0.5 (1 accepted / 2 generated)".to_string()),
                decode_tps: Some(f64::NAN),
                ..case(CaseStatus::RequestFailed, Some(1.0))
            },
        ]
    };
    for (status, recommended) in [
        (RunStatus::completed(), Some(73_728)),
        (RunStatus::completed(), None),
        (RunStatus::cancelled(), Some(65_536)),
        (RunStatus::failed(), None),
        (failed_restore, Some(1)),
    ] {
        let run = summary(status, recommended, rows());
        assert_eq!(
            probe_run_summary_value(&run).to_string(),
            old_summary(&run).to_string()
        );
    }
    let empty = summary(RunStatus::completed(), None, Vec::new());
    assert_eq!(
        probe_run_summary_value(&empty).to_string(),
        old_summary(&empty).to_string()
    );
}

#[test]
fn the_status_document_matches_the_old_text() {
    let dir = TempDir::new("probe-wire");
    let manager = ContextProbeManager::new(dir.join("probes \"x\""));
    assert_eq!(manager.status_json(), old_status(&manager));
    assert_eq!(
        manager.status_json(),
        format!(
            r#"{{"active":null,"last_estimate":null,"last_result":null,"output_root":{}}}"#,
            json!(dir.join("probes \"x\"").display().to_string())
        )
    );
    {
        let mut state = manager.state.lock_recover();
        state.active = Some(active(ActiveStatus::Running));
        state.last_estimate = Some(estimate(EstimateConfidence::Measured, Some(262_144)));
        state.last_result = Some(summary(
            RunStatus::completed(),
            Some(73_728),
            vec![case(CaseStatus::Ok, Some(59.531))],
        ));
    }
    assert_eq!(manager.status_json(), old_status(&manager));
    assert_eq!(
        crate::protocol::to_json(&manager.status_dto()),
        old_status(&manager)
    );
}
