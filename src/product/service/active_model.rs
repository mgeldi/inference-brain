//! Which model the daemon serves, as its `/status` says it: the one-button setup asks it before it
//! starts the model it set up (a model that runs already is not restarted, another one is left
//! running), and the quick test asks it before it sends a sample.
//!
//! `/status` names the model in `model` beside the process `state`; only a running process serves
//! it (a stopped one keeps the name of the model it last ran). Older documents, and the tests'
//! fixtures, name it `current_model` or as an object `{ "key": … }`, which are read as before.
//! Reading only those once made every running model "none": the setup then started the model it
//! had just set up again, restarting it although nothing in its line had changed.

use serde_json::Value;

/// The catalog key of the model `status` says the daemon serves, if any.
pub(super) fn status_active_model(status: Option<&Value>) -> Option<&str> {
    let status = status?;
    let running = status.get("state").and_then(Value::as_str) == Some("running");
    status
        .get("current_model")
        .and_then(Value::as_str)
        .or_else(|| status.pointer("/active_model/key").and_then(Value::as_str))
        .or_else(|| status.pointer("/model/key").and_then(Value::as_str))
        .or_else(|| {
            running
                .then(|| status.get("model").and_then(Value::as_str))
                .flatten()
        })
}

/// Whether the running launch loads draft layers of their own (`draft_layers` of `/status`);
/// `None` when no process runs or the document does not say.
pub(super) fn status_draft_layers(status: Option<&Value>) -> Option<bool> {
    let status = status?;
    if status.get("state").and_then(Value::as_str) != Some("running") {
        return None;
    }
    status.get("draft_layers").and_then(Value::as_bool)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_status_names_the_served_model_only_while_the_process_runs() {
        let running = json!({ "state": "running", "model": "strata-swift-1-5-iq3-s" });
        assert_eq!(
            status_active_model(Some(&running)),
            Some("strata-swift-1-5-iq3-s")
        );
        let stopped = json!({ "state": "stopped", "model": "strata-swift-1-5-iq3-s" });
        assert_eq!(status_active_model(Some(&stopped)), None);
        assert_eq!(
            status_active_model(Some(&json!({ "current_model": "alpha" }))),
            Some("alpha")
        );
        assert_eq!(status_active_model(None), None);
    }

    #[test]
    fn the_running_lines_draft_layers_are_read_only_while_it_runs() {
        let with = json!({ "state": "running", "model": "m", "draft_layers": true });
        assert_eq!(status_draft_layers(Some(&with)), Some(true));
        let without = json!({ "state": "running", "model": "m", "draft_layers": false });
        assert_eq!(status_draft_layers(Some(&without)), Some(false));
        let stopped = json!({ "state": "stopped", "draft_layers": true });
        assert_eq!(status_draft_layers(Some(&stopped)), None);
        assert_eq!(
            status_draft_layers(Some(&json!({ "state": "running" }))),
            None
        );
    }
}
