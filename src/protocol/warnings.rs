//! The warnings a `/status` document carries that its state words alone hide. The cockpit's
//! badge and `ib health` both ask this one place, so a daemon is never "late" in one and
//! "fine" in the other. A pure function of [`StatusDto`], so it sits with the wire types.

use super::status::StatusDto;
use std::fmt;

/// An operator-facing warning about the daemon, read from its status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StatusWarning {
    /// The readiness deadline passed and the backend is not ready: it keeps loading.
    DeadlineExceeded,
    /// A lifecycle worker has panicked since the daemon started; the daemon runs on, degraded.
    Degraded { panics: u64 },
}

impl StatusWarning {
    /// The short word a badge shows.
    pub(crate) const fn badge(self) -> &'static str {
        match self {
            Self::DeadlineExceeded => "DEADLINE",
            Self::Degraded { .. } => "DEGRADED",
        }
    }
}

impl fmt::Display for StatusWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DeadlineExceeded => f.write_str("readiness deadline exceeded (still loading)"),
            Self::Degraded { panics } => {
                write!(f, "DEGRADED: lifecycle worker panicked {panics}×")
            }
        }
    }
}

/// What `status` warns of, the readiness deadline first. A reader that knows the model is not
/// loading (stopped, crashed, lent) may drop [`StatusWarning::DeadlineExceeded`]: the startup
/// document keeps the deadline of the last launch.
pub(crate) fn status_warnings(status: &StatusDto) -> Vec<StatusWarning> {
    let mut warnings = Vec::new();
    if status
        .startup
        .as_ref()
        .is_some_and(|startup| startup.deadline_exceeded && !startup.state.is_ready())
    {
        warnings.push(StatusWarning::DeadlineExceeded);
    }
    if let Some(degraded) = &status.degraded {
        warnings.push(StatusWarning::Degraded {
            panics: degraded.lifecycle_worker_panics,
        });
    }
    warnings
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn status(document: Value) -> StatusDto {
        serde_json::from_value(document).expect("a status document")
    }

    fn texts(status: &StatusDto) -> Vec<String> {
        status_warnings(status)
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    #[test]
    fn status_warnings_name_a_missed_deadline_and_a_degraded_worker() {
        let loading = status(json!({
            "startup": {"state": "main_loop", "deadline_exceeded": true},
            "degraded": {"lifecycle_worker_panics": 2, "last_panic": "boom"},
        }));
        assert_eq!(
            texts(&loading),
            [
                "readiness deadline exceeded (still loading)",
                "DEGRADED: lifecycle worker panicked 2×",
            ]
        );
        // A late model that became ready is not still loading.
        let ready = status(json!({
            "startup": {"state": "ready", "deadline_exceeded": true},
            "degraded": null,
        }));
        assert!(status_warnings(&ready).is_empty());
        assert!(status_warnings(&status(json!({"state": "stopped"}))).is_empty());
    }

    #[test]
    fn a_warning_has_one_badge_and_one_text() {
        let both = status(json!({
            "startup": {"state": "starting", "deadline_exceeded": true},
            "degraded": {"lifecycle_worker_panics": 1},
        }));
        let badges: Vec<_> = status_warnings(&both)
            .into_iter()
            .map(StatusWarning::badge)
            .collect();
        assert_eq!(badges, ["DEADLINE", "DEGRADED"]);
        // A state this build has no word for is not ready, so a late deadline still warns.
        let newer = status(json!({
            "startup": {"state": "warming_up", "deadline_exceeded": true},
        }));
        assert_eq!(status_warnings(&newer), [StatusWarning::DeadlineExceeded]);
    }
}
