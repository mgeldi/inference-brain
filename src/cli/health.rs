//! `ib health`: the operator health report built from the control API and the catalog.
use super::error::CliError;
use crate::backends::builds::EngineBuilds;
use crate::config::Config;
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::launcher;
use crate::platform::paths::default_socket_path;
use crate::protocol::client::{ControlClient, READ_TIMEOUT};
use crate::protocol::status::{ApprovalDto, StatusDto};
use crate::protocol::warnings::status_warnings;
use crate::telemetry::EventSeverity;
use std::path::Path;

pub(super) fn health(config_path: &Path, config: &Config) -> Result<(), CliError> {
    println!(
        "{}",
        operator_health_report(&collect_operator_health_snapshot(
            config_path,
            config,
            &default_socket_path(),
        ))
    );
    Ok(())
}

#[derive(Debug)]
pub(super) struct OperatorHealthSnapshot {
    pub(super) socket_available: bool,
    pub(super) config_reloadable: bool,
    pub(super) fallback_ready: bool,
    pub(super) fallback_model: String,
    pub(super) status_json: Option<String>,
    pub(super) gpu_json: Option<String>,
    pub(super) events_json: Option<String>,
}

fn collect_operator_health_snapshot(
    config_path: &Path,
    config: &Config,
    socket: &Path,
) -> OperatorHealthSnapshot {
    // best effort: an unreachable daemon is the finding the health report prints
    let status_json = daemon_json_body(socket, "/status").ok();
    let socket_available = status_json.is_some();
    let gpu_json = socket_available
        .then(|| daemon_json_body(socket, "/gpu").ok())
        .flatten();
    let events_json = socket_available
        .then(|| daemon_json_body(socket, "/events").ok())
        .flatten();
    OperatorHealthSnapshot {
        socket_available,
        config_reloadable: Config::load(config_path).is_ok(),
        fallback_ready: fallback_model_ready(config),
        fallback_model: config.fallback_model_key().to_string(),
        status_json,
        gpu_json,
        events_json,
    }
}

pub(super) fn daemon_json_body(socket: &Path, path: &str) -> Result<String, CliError> {
    ControlClient::new(socket)
        .get_text(path, READ_TIMEOUT)
        .map_err(CliError::quoted)
}

pub(super) fn fallback_model_ready(config: &Config) -> bool {
    let request = launcher::fallback_request(config);
    LaunchPlan::resolve(
        config,
        &EngineBuilds::static_only(),
        &request,
        LaunchRole::Preview,
    )
    .and_then(|plan| plan.check(config))
    .is_ok()
}

pub(super) fn operator_health_report(snapshot: &OperatorHealthSnapshot) -> String {
    let status = snapshot.status_json.as_deref().and_then(parse::<StatusDto>);
    let gpu = snapshot.gpu_json.as_deref().and_then(parse::<GpuHealth>);
    let events = snapshot
        .events_json
        .as_deref()
        .and_then(parse::<EventsHealth>);
    let status = status.as_ref();
    let lines = [
        "operator_health:".to_string(),
        format!(
            "  daemon: {}",
            if snapshot.socket_available && status.is_some() {
                "ok"
            } else {
                "unavailable"
            }
        ),
        format!(
            "  model: {}",
            or_unavailable(status.map(primary_health_summary))
        ),
        format!(
            "  approval: {}",
            or_unavailable(status.map(|status| approval_health_summary(&status.approval)))
        ),
        format!(
            "  gpu: {}",
            or_unavailable(gpu.as_ref().map(gpu_health_summary))
        ),
        fallback_line(snapshot, status),
        format!(
            "  config_reload: {}",
            if snapshot.config_reloadable {
                "ok"
            } else {
                "failed"
            }
        ),
        format!(
            "  last_event: {}",
            status
                .map(|status| status.last_event.clone())
                .filter(|event| !event.is_empty())
                .unwrap_or_else(|| "unknown".to_string())
        ),
        format!(
            "  recent_errors: {}",
            or_unavailable(events.as_ref().map(recent_error_summary))
        ),
        format!(
            "  warnings: {}",
            or_unavailable(status.map(warnings_summary))
        ),
    ];
    lines.join("\n")
}

/// A summary line's value, or `unavailable` when the document it comes from was not read.
fn or_unavailable(summary: Option<String>) -> String {
    summary.unwrap_or_else(|| "unavailable".to_string())
}

/// The fallback model, as the daemon names it or else as the catalog does, and whether it
/// could be launched.
fn fallback_line(snapshot: &OperatorHealthSnapshot, status: Option<&StatusDto>) -> String {
    let fallback_model = status
        .map(|status| status.fallback_model.clone())
        .filter(|model| !model.is_empty())
        .unwrap_or_else(|| snapshot.fallback_model.clone());
    format!(
        "  fallback: {} {}",
        fallback_model,
        if snapshot.fallback_ready {
            "ready"
        } else {
            "not_ready"
        }
    )
}

/// The status warnings, separated by `; `, or `none`.
fn warnings_summary(status: &StatusDto) -> String {
    let warnings = status_warnings(status);
    if warnings.is_empty() {
        "none".to_string()
    } else {
        let texts: Vec<_> = warnings.iter().map(ToString::to_string).collect();
        texts.join("; ")
    }
}

fn parse<T: serde::de::DeserializeOwned>(input: &str) -> Option<T> {
    serde_json::from_str(input).ok()
}

/// A value the report shows, or `unknown` when the daemon sent none.
fn shown<T: std::fmt::Display>(value: Option<T>) -> String {
    value.map_or_else(|| "unknown".to_string(), |value| value.to_string())
}

fn primary_health_summary(status: &StatusDto) -> String {
    format!(
        "{} {} preset={} port={} pid={} startup={}",
        status.state,
        shown(status.model.as_deref()),
        shown(status.preset.as_deref()),
        shown(status.port),
        shown(status.pid),
        shown(status.startup_state()),
    )
}

fn approval_health_summary(approval: &ApprovalDto) -> String {
    format!(
        "{} {} port={} pid={}",
        approval.state,
        shown(approval.model.as_deref()),
        shown(approval.port),
        shown(approval.pid),
    )
}

/// The part of `/gpu` the report reads; the document itself stays untyped until M3/M4.
#[derive(Default, serde::Deserialize)]
#[serde(default)]
struct GpuHealth {
    available: bool,
    error: Option<String>,
    memory_used_mib: Option<u64>,
    memory_free_mib: Option<u64>,
    model_memory_mib: Option<u64>,
    approval_memory_mib: Option<u64>,
}

fn gpu_health_summary(gpu: &GpuHealth) -> String {
    if !gpu.available {
        return format!(
            "unavailable {}",
            gpu.error.as_deref().unwrap_or("unknown_error")
        );
    }
    format!(
        "ok used={}MiB free={}MiB model={}MiB approval={}MiB",
        shown(gpu.memory_used_mib),
        shown(gpu.memory_free_mib),
        shown(gpu.model_memory_mib),
        shown(gpu.approval_memory_mib),
    )
}

/// The part of `/events` the report reads.
#[derive(Default, serde::Deserialize)]
#[serde(default)]
struct EventsHealth {
    events: Option<Vec<EventHealth>>,
}

#[derive(Default, serde::Deserialize)]
#[serde(default)]
struct EventHealth {
    kind: Option<String>,
    severity: Option<String>,
    level: Option<String>,
    message: Option<String>,
}

fn recent_error_summary(events: &EventsHealth) -> String {
    let Some(items) = events.events.as_ref() else {
        return "unavailable".to_string();
    };
    let errors = items
        .iter()
        .rev()
        .filter(|event| event_is_operational_error(event))
        .filter_map(|event| event.kind.clone())
        .take(3)
        .collect::<Vec<_>>();
    if errors.is_empty() {
        "none".to_string()
    } else {
        errors.join(",")
    }
}

fn event_is_operational_error(event: &EventHealth) -> bool {
    let lowered = |text: &Option<String>| text.as_deref().unwrap_or_default().to_ascii_lowercase();
    let severity = event
        .severity
        .as_ref()
        .or(event.level.as_ref())
        .and_then(|word| word.to_ascii_lowercase().parse::<EventSeverity>().ok());
    let kind = lowered(&event.kind);
    let message = lowered(&event.message);
    matches!(severity, Some(EventSeverity::Error | EventSeverity::Warn))
        || kind.contains("unexpected")
        || kind.contains("failed")
        || kind.contains("crash")
        || message.contains("unexpected")
        || message.contains("failed")
        || message.contains("crash")
}
