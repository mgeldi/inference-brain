//! Writing to the supervisor's event log: one `record_event` and the subject an event is about.

use super::Supervisor;
use crate::preflight_facts::PreflightFacts;
use crate::sync::LockExt;
use crate::telemetry::{EventKind, EventRecord, EventSeverity};
use crate::units::Pid;
use std::fmt;

/// What an event is about: the model and process it concerns, how long the step took and, for a
/// memory-check warning, the figures it was written from. Every part is optional, so an event
/// about the daemon itself is [`EventSubject::none`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct EventSubject {
    model: Option<String>,
    pid: Option<Pid>,
    duration_ms: Option<u128>,
    preflight_facts: Option<PreflightFacts>,
}

impl EventSubject {
    pub(crate) fn none() -> Self {
        Self::default()
    }

    pub(crate) fn model(model: Option<String>) -> Self {
        Self {
            model,
            ..Self::default()
        }
    }

    pub(crate) fn with_pid(mut self, pid: impl Into<Option<Pid>>) -> Self {
        self.pid = pid.into();
        self
    }

    pub(crate) fn with_duration(mut self, duration_ms: impl Into<Option<u128>>) -> Self {
        self.duration_ms = duration_ms.into();
        self
    }

    /// The figures of a memory-check finding, so that the event says them as numbers and a window
    /// can word them in its own language. Only a `preflight_warning` has them.
    pub(crate) fn with_preflight_facts(mut self, facts: impl Into<Option<PreflightFacts>>) -> Self {
        self.preflight_facts = facts.into();
        self
    }
}

/// What `/status` calls `last_event`: the kind of the last thing that happened, with the reason
/// after a colon when it has one (`switch_failed_fallback: <cause>`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LastEvent {
    pub(super) kind: EventKind,
    detail: Option<String>,
}

impl LastEvent {
    pub(crate) fn of(kind: EventKind) -> Self {
        Self { kind, detail: None }
    }

    pub(crate) fn because(kind: EventKind, detail: impl fmt::Display) -> Self {
        Self {
            kind,
            detail: Some(detail.to_string()),
        }
    }
}

impl fmt::Display for LastEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.detail {
            Some(detail) => write!(f, "{}: {detail}", self.kind),
            None => write!(f, "{}", self.kind),
        }
    }
}

impl Supervisor {
    pub(crate) fn record_event(
        &self,
        kind: EventKind,
        severity: EventSeverity,
        message: String,
        subject: EventSubject,
    ) {
        self.events.lock_recover().record(EventRecord {
            kind,
            severity,
            message,
            model: subject.model,
            pid: subject.pid,
            duration_ms: subject.duration_ms,
            preflight_facts: subject.preflight_facts,
        });
    }
}

#[cfg(test)]
mod limits_tests {
    use super::*;

    #[test]
    fn event_subject_collects_only_what_was_given() {
        assert_eq!(EventSubject::none(), EventSubject::default());
        let subject = EventSubject::model(Some("m".into()))
            .with_pid(Pid::from(7))
            .with_duration(12u128);
        assert_eq!(subject.model.as_deref(), Some("m"));
        assert_eq!(subject.pid, Some(Pid::from(7)));
        assert_eq!(subject.duration_ms, Some(12));
        assert_eq!(subject.preflight_facts, None);
        let unset = EventSubject::none().with_pid(None).with_duration(None);
        assert_eq!(unset, EventSubject::none());
        let facts = PreflightFacts {
            model: "m".into(),
            estimate_mib: Some(12),
            available_mib: None,
            weights_mib: None,
            vram_total_mib: None,
            ram_total_mib: None,
            engine_holds_mib: None,
        };
        let warned = EventSubject::model(Some("m".into())).with_preflight_facts(facts.clone());
        assert_eq!(warned.preflight_facts, Some(facts));
        assert_eq!(warned.model.as_deref(), Some("m"));
        assert_eq!(warned.pid, None);
    }
}
