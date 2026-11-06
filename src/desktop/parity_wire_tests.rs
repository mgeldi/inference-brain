//! The documents the window parses, written by the daemon's own types and held in
//! `desktop/ui/src/api/wire/parity.json` (M4 Task 30, T-05D): the context probe the Expert view
//! reads, the status of a lent card, the events of two pre-start hooks and the samples of the
//! energy chart. The front end's `parityWire.test.ts` reads the file with the schemas and screens'
//! functions the window uses, so a key the daemon renames fails here first and there second, and
//! never silently in the window.
//!
//! The file is compared with what the types write (`cargo test --locked --lib
//! regenerate_parity_wire -- --ignored` rewrites it); the same builders serve the door tests of
//! `parity_tests`, which put these documents on the fake daemon's socket.

use crate::protocol::context_probe::{
    ActiveProbeDto, ActiveProbeState, ContextProbeStatusDto, ProbeCaseDto, ProbeCaseState,
    ProbeConfidence, ProbeEstimateDto, ProbeRunDto,
};
use crate::protocol::requests::ProbeProfile;
use crate::protocol::status::{HolderDto, LeaseDto, LeaseResumeDto, ProcessState, StatusDto};
use crate::telemetry::wire::{EventDto, EventsDto};
use crate::telemetry::{EventKind, EventSeverity, Live, Totals};
use crate::telemetry_history::{GpuPoint, Observed, TelemetryRing};
use crate::units::Generation;
use serde_json::{Value, json, to_value};
use std::path::Path;

/// The model the fake daemon runs (`dashboard_with` and the status default).
pub(super) const RUNNING_MODEL: &str = "first-model";

pub(super) fn probe_document() -> ContextProbeStatusDto {
    ContextProbeStatusDto {
        active: Some(ActiveProbeDto {
            id: 4,
            model: RUNNING_MODEL.into(),
            preset: "balanced".into(),
            profile: ProbeProfile::Quick,
            status: ActiveProbeState::Running,
            current_context: Some(131_072),
            completed_cases: 2,
            ok_cases: 1,
            failed_cases: 1,
            last_case_context: Some(262_144),
            last_reported_context: None,
            last_case_status: Some(ProbeCaseState::LoadFailed),
            output_dir: None,
        }),
        last_estimate: Some(ProbeEstimateDto {
            model: RUNNING_MODEL.into(),
            preset: "balanced".into(),
            configured_context: 65_536,
            metadata_context: Some(262_144),
            estimated_context: 217_088,
            confidence: ProbeConfidence::Metadata,
            kv_mib_per_token: 0.11,
            safety_margin_mib: 1_024,
        }),
        last_result: Some(ProbeRunDto {
            id: 3,
            model: RUNNING_MODEL.into(),
            preset: "balanced".into(),
            profile: ProbeProfile::Quick,
            status: "completed".into(),
            output_dir: "probe/3".into(),
            recommended_context: Some(217_088),
            can_apply: true,
            rows: vec![ProbeCaseDto {
                requested_context: 217_088,
                reported_context: Some(217_088),
                status: ProbeCaseState::Ok,
                ready_model_mib: Some(19_000),
                after_model_mib: Some(19_400),
                decode_tps: Some(61.4),
                draft_acceptance: None,
                log: "case-1.log".into(),
            }],
        }),
        output_root: "probe".into(),
    }
}

/// The two answers of the hooks in the daemon's event log, as its own `EventsDto` writes them and
/// as the supervisor words them (`pre_start_hook_event`): one that released the card, one that timed out.
pub(super) fn hook_events_document() -> Value {
    let events = EventsDto {
        events: vec![
            EventDto {
                id: 90,
                timestamp_ms: 1_700_000_000_000,
                kind: EventKind::PreStartHook.as_str(),
                severity: EventSeverity::Info.as_str(),
                message: "voice-assistant: HTTP 200 before starting alpha (switch)",
                model: Some("alpha"),
                pid: None,
                duration_ms: None,
                preflight_facts: None,
            },
            EventDto {
                id: 91,
                timestamp_ms: 1_700_000_100_000,
                kind: EventKind::PreStartHookFailed.as_str(),
                severity: EventSeverity::Warn.as_str(),
                message: "image-unload: no answer within 15000 ms; starting alpha anyway (switch)",
                model: Some("alpha"),
                pid: None,
                duration_ms: None,
                preflight_facts: None,
            },
        ],
    };
    to_value(&events).expect("the events document")
}

/// An hour's first minute of the daemon's own ring: a sample every five seconds, the board's
/// power and energy counter as given (`None` is a board that reports none).
pub(super) fn ring_body(watts: Option<u32>) -> String {
    let mut ring = TelemetryRing::new();
    for step in 0..12_u64 {
        let totals = Totals {
            generated: Some(step * 300),
            decode_s: Some(step as f64 * 5.0),
            ..Totals::default()
        };
        let observed = Observed {
            totals: &totals,
            gpu: GpuPoint {
                util: Some(55),
                power_w: watts.map(f64::from),
                energy_mj: watts.map(|watts| step * 5_000 * u64::from(watts)),
            },
            live: Live {
                decode_tps: Some(61.0),
                prompt_tps: None,
            },
        };
        ring.observe(
            Some(Generation::from(3)),
            1_700_000_000_000 + step * 5_000,
            observed,
        );
    }
    ring.json()
}

/// The lease of a card lent to a render job, with the model that resumes afterwards.
pub(super) fn lent_lease() -> LeaseDto {
    LeaseDto {
        holders: vec![HolderDto {
            id: "lease-1".into(),
            holder: "render-job".into(),
            pid: 4_242,
            reason: Some("rendering".into()),
            since_ms: 1_700_000_000_000,
        }],
        resume: Some(LeaseResumeDto {
            model: RUNNING_MODEL.into(),
            need_mib: 19_000,
            free_mib: Some(2_000),
            stable_ms: 0,
        }),
        restores: None,
    }
}

// --- the documents the window parses, written by the daemon's own types ------------------------------

/// A status whose lease has a holder and a model to resume, as the daemon's `StatusDto` writes it.
fn lent_status_document() -> Value {
    let status = StatusDto {
        state: ProcessState::Running,
        model: Some(RUNNING_MODEL.to_owned()),
        lease: lent_lease(),
        ..StatusDto::default()
    };
    to_value(&status).expect("a status document")
}

/// What the front end's `parityWire.test.ts` parses: the context probe, the status of a lent card,
/// the events of two hooks and twelve samples, one run with the board's power and one without.
fn parity_wire() -> Value {
    let history = |watts: Option<u32>| -> Value {
        serde_json::from_str(&ring_body(watts)).expect("the ring writes JSON")
    };
    json!({
        "context_probe": to_value(probe_document()).expect("the probe document"),
        "status_lent": lent_status_document(),
        "hook_events": hook_events_document(),
        "history": history(Some(312)),
        "history_unreported": history(None),
    })
}

fn parity_wire_path() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("desktop/ui/src/api/wire/parity.json")
}

#[test]
fn the_parity_wire_file_is_what_the_daemons_types_write() {
    let text = std::fs::read_to_string(parity_wire_path()).expect("the parity wire file");
    let written: Value = serde_json::from_str(&text).expect("the file is JSON");
    assert_eq!(
        written,
        parity_wire(),
        "desktop/ui/src/api/wire/parity.json is not what the daemon's types write: run \
         `cargo test --locked --lib regenerate_parity_wire -- --ignored`, read the diff, and make \
         the front end's schemas agree"
    );
}

#[test]
#[ignore = "rewrites desktop/ui/src/api/wire/parity.json from the daemon's types"]
fn regenerate_parity_wire() {
    let mut text = serde_json::to_string_pretty(&parity_wire()).expect("the wire document");
    text.push('\n');
    std::fs::write(parity_wire_path(), text).expect("write the wire file");
}
