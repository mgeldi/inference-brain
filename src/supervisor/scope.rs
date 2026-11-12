//! A started backend in a systemd user scope of its own, and the one event that says how that went.
//!
//! The supervisor asks its host (`ProcessHost::place_in_scope`) right after the spawn, next to the
//! `oom_score_adj` it gives the same process. The outcome is an event and nothing else: a host
//! with no user manager (a container, a distribution without systemd, Windows, macOS, a headless
//! build) keeps the backend in the daemon's control group, exactly as before, and so does a user
//! manager that refuses. A start is never refused because of a scope (`platform::scope`). A
//! platform with no systemd at all (Windows, macOS) records no event: the Linux words would stand
//! in its event list at every start.

use super::Supervisor;
use super::events::EventSubject;
use crate::launch::LaunchCommand;
use crate::platform::scope::{Placement, ScopeError, ScopeRequest, ScopeRole};
use crate::telemetry::{EventKind, EventSeverity};
use crate::units::{Mib, Pid};

impl Supervisor {
    /// Moves the backend `pid` of `command` into a scope of its own and records the outcome: an
    /// `info` event with the unit name, an `info` event for a host that has no user manager, a
    /// `warn` for a user manager that was there and said no.
    pub(super) fn place_backend_in_scope(&self, command: &LaunchCommand, pid: Pid) {
        let request = ScopeRequest {
            role: ScopeRole::Backend,
            label: &command.model_key,
            pid,
            memory_high: self.config.host.backend_memory_high_mib.map(Mib::from),
        };
        let outcome = self.host.process.place_in_scope(&request);
        // A platform with no systemd has nothing to tell at every start.
        if outcome.as_ref().is_err_and(ScopeError::is_platform_absence) {
            return;
        }
        let (kind, severity, message) = scope_event(outcome, &command.model_key, pid);
        self.record_event(
            kind,
            severity,
            message,
            EventSubject::model(Some(command.model_key.clone())).with_pid(pid),
        );
    }
}

/// The event kind, severity and message for what the placement of `model`'s backend came to.
pub(super) fn scope_event(
    outcome: Result<Placement, ScopeError>,
    model: &str,
    pid: Pid,
) -> (EventKind, EventSeverity, String) {
    match outcome {
        Ok(placement) => (
            EventKind::BackendScoped,
            EventSeverity::Info,
            format!(
                "{model} (pid {pid}) runs in its own systemd scope {}{}",
                placement.unit,
                placement.dropped_note()
            ),
        ),
        Err(error) if error.is_expected_absence() => (
            EventKind::BackendScopeUnavailable,
            EventSeverity::Info,
            format!("{model} (pid {pid}) stays in the daemon's control group: {error}"),
        ),
        Err(error) => (
            EventKind::BackendScopeUnavailable,
            EventSeverity::Warn,
            format!(
                "could not put {model} (pid {pid}) in a systemd scope of its own, it stays in the daemon's control group: {error}"
            ),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::scope_event;
    use crate::platform::scope::{ScopeError, Unavailable};
    use crate::telemetry::{EventKind, EventSeverity};
    use crate::units::Pid;

    #[test]
    fn a_host_without_a_manager_is_an_info_event_naming_the_model_and_the_pid() {
        let outcome = Err(ScopeError::from(Unavailable::Disabled));
        let (kind, severity, message) = scope_event(outcome, "m", Pid::from(42));
        assert_eq!(kind, EventKind::BackendScopeUnavailable);
        assert_eq!(severity, EventSeverity::Info);
        assert!(
            message.contains("m (pid 42) stays in the daemon's control group"),
            "{message}"
        );
    }
}
