//! The hibernation policy edit a front end asks for: idle sleep on or off, the idle minutes and the
//! limits of the saved conversations.
//!
//! [`HibernationEdit`] is the request of `ControlAction::SetHibernation`. Every field is optional
//! and an absent one keeps what the daemon runs under now, so a front end that shows one control
//! sends one field and never writes back a value it did not read. The values are the daemon's own
//! (`POST /hibernation`, `hibernation_policy::HibernationPolicy`): minutes, a count and bytes. An
//! edit that changes nothing is an error ([`HibernationEdit::is_empty`]), not a write.
//!
//! The edit is applied by [`HibernationEdit::apply`] to the policy the daemon reports, and the
//! result goes through the daemon's own validation twice: here before it is sent, and in the
//! daemon when it is received, which writes the file atomically and takes the policy up at once.

use crate::hibernation_policy::{HibernationPolicy, PolicyError};
use serde::{Deserialize, Serialize};

/// One edit of the hibernation policy. An absent field is not changed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HibernationEdit {
    /// Put the model to sleep when nobody asks for it (`enabled`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// Minutes without a request before the model sleeps (`idle_minutes`), at least 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle_minutes: Option<u64>,
    /// How many saved conversations are kept (`max_contexts`), at least 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_contexts: Option<usize>,
    /// How many bytes the saved conversations may take on disk (`max_cache_bytes`), more than 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_cache_bytes: Option<u64>,
}

impl HibernationEdit {
    /// Whether the edit names no field at all.
    pub fn is_empty(&self) -> bool {
        self.enabled.is_none()
            && self.idle_minutes.is_none()
            && self.max_contexts.is_none()
            && self.max_cache_bytes.is_none()
    }

    /// `current` with the fields of this edit put in, validated as the daemon validates a policy.
    pub(crate) fn apply(
        &self,
        current: &HibernationPolicy,
    ) -> Result<HibernationPolicy, PolicyError> {
        let policy = HibernationPolicy {
            enabled: self.enabled.unwrap_or(current.enabled),
            idle_minutes: self.idle_minutes.unwrap_or(current.idle_minutes),
            max_contexts: self.max_contexts.unwrap_or(current.max_contexts),
            max_cache_bytes: self.max_cache_bytes.unwrap_or(current.max_cache_bytes),
            ..current.clone()
        };
        policy.validate()?;
        Ok(policy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hibernation_policy::{GIB_BYTES, UnsupportedBackendPolicy};

    fn current() -> HibernationPolicy {
        HibernationPolicy {
            enabled: true,
            idle_minutes: 15,
            max_contexts: 8,
            max_cache_bytes: 40 * GIB_BYTES,
            unsupported_backend: UnsupportedBackendPolicy::KeepLoaded,
        }
    }

    #[test]
    fn a_field_the_edit_leaves_out_keeps_what_the_daemon_runs_under() {
        let edit = HibernationEdit {
            idle_minutes: Some(30),
            ..HibernationEdit::default()
        };

        let policy = edit.apply(&current()).unwrap();

        assert_eq!(policy.idle_minutes, 30);
        assert_eq!(
            HibernationPolicy {
                idle_minutes: 15,
                ..policy
            },
            current(),
            "the sleep switch, the limits and the unsupported-backend word are the daemon's"
        );
    }

    #[test]
    fn the_limits_the_daemon_refuses_are_refused_before_they_are_sent() {
        for edit in [
            HibernationEdit {
                idle_minutes: Some(0),
                ..HibernationEdit::default()
            },
            HibernationEdit {
                idle_minutes: Some(u64::MAX),
                ..HibernationEdit::default()
            },
            HibernationEdit {
                max_contexts: Some(0),
                ..HibernationEdit::default()
            },
            HibernationEdit {
                max_cache_bytes: Some(0),
                ..HibernationEdit::default()
            },
        ] {
            assert!(edit.apply(&current()).is_err(), "{edit:?}");
        }
    }

    #[test]
    fn the_wire_form_names_the_daemons_own_keys_and_refuses_others() {
        let edit: HibernationEdit =
            serde_json::from_str(r#"{"enabled":false,"max_cache_bytes":1073741824}"#).unwrap();

        assert_eq!(edit.enabled, Some(false));
        assert_eq!(edit.max_cache_bytes, Some(GIB_BYTES));
        assert_eq!(
            serde_json::to_string(&edit).unwrap(),
            r#"{"enabled":false,"max_cache_bytes":1073741824}"#
        );
        assert!(serde_json::from_str::<HibernationEdit>(r#"{"idle":5}"#).is_err());
        assert!(HibernationEdit::default().is_empty());
        assert!(!edit.is_empty());
    }
}
