//! The dashboard contract every front end reads: the path of one poll, and the marker the daemon
//! writes in place of a model list the client already holds.
//!
//! The terminal UI, the desktop shell and the daemon share these facts. The control plane's
//! `snapshot.rs` writes the marker (`"models": {"unchanged": true}`); the reader here is the
//! clients' side of the same sentence, kept in one place so a front end cannot decide on its own
//! what counts as "unchanged". The poll tags that go with it are `protocol::POLL_TAGS`.

use serde_json::Value;

/// The aggregate read of the front ends.
pub(crate) const DASHBOARD: &str = "/dashboard";
/// The query key a client names the revision of its model list with.
pub(crate) const MODELS_REV: &str = "models_rev";
/// The one key of the marker that stands in for an unchanged model list.
const UNCHANGED: &str = "unchanged";

/// The path of one poll: the whole payload when the client holds no revision of the model list.
pub(crate) fn dashboard_path(models_rev: Option<u64>) -> String {
    match models_rev {
        Some(revision) => format!("{DASHBOARD}?{MODELS_REV}={revision}"),
        None => DASHBOARD.to_owned(),
    }
}

/// Whether a `models` answer is the daemon's marker for a list the client already has: one key,
/// `unchanged`, true. A list of the same name is not the marker, and a marker with a second key
/// beside it is not the marker either.
pub(crate) fn is_unchanged_marker(models: &Value) -> bool {
    models.as_object().is_some_and(|marker| {
        marker.len() == 1 && marker.get(UNCHANGED) == Some(&Value::Bool(true))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_poll_names_the_revision_it_holds() {
        assert_eq!(dashboard_path(None), "/dashboard");
        assert_eq!(dashboard_path(Some(0)), "/dashboard?models_rev=0");
        assert_eq!(dashboard_path(Some(7)), "/dashboard?models_rev=7");
    }

    #[test]
    fn only_the_marker_the_daemon_writes_is_an_unchanged_list() {
        assert!(is_unchanged_marker(&json!({"unchanged": true})));
        assert!(!is_unchanged_marker(&json!({"unchanged": false})));
        assert!(!is_unchanged_marker(
            &json!({"unchanged": true, "extra": 1})
        ));
        assert!(!is_unchanged_marker(&json!({"models": []})));
        assert!(!is_unchanged_marker(&json!([])));
    }
}
