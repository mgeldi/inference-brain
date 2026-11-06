//! Readers for the daemon's `/runtime` document: the launch parameters a loaded model runs
//! with, and the live parameters of its slots.

use super::Fetch;
use serde_json::Value;

/// The `slots` array of the `/runtime` document as JSON text: `[]` when it has none or the
/// document is not there.
pub(super) fn runtime_slots_json(runtime: &Fetch<Value>) -> String {
    runtime
        .loaded()
        .and_then(|runtime| runtime.get("slots"))
        .filter(|slots| slots.is_array())
        .map(Value::to_string)
        .unwrap_or_else(|| "[]".to_string())
}

/// The parameters of the slot that is processing, else of the first slot.
pub(super) fn runtime_slot_params(runtime: &Value) -> Option<&Value> {
    let slots = runtime.get("slots").and_then(Value::as_array)?;
    slots
        .iter()
        .find(|slot| {
            slot.get("is_processing")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        })
        .or_else(|| slots.first())
        .and_then(|slot| slot.get("params"))
}

/// A parameter as the slot runs it, else as the model was launched with it.
pub(super) fn runtime_param_value<'a>(
    slot_params: Option<&'a Value>,
    launch_params: Option<&'a Value>,
    key: &str,
) -> Option<&'a Value> {
    slot_params
        .and_then(|params| params.get(key))
        .or_else(|| launch_params.and_then(|params| params.get(key)))
}

/// A parameter value as one word: booleans as `on`/`off`, anything that is no scalar as `-`.
pub(super) fn runtime_value_label(value: &Value) -> String {
    match value {
        Value::String(value) => value.clone(),
        Value::Bool(true) => "on".to_string(),
        Value::Bool(false) => "off".to_string(),
        Value::Number(number) => number.to_string(),
        _ => "-".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn runtime_slots_json_extracts_slots_array() {
        let runtime = r#"{"primary":{"mode":"coding"},"slots":[{"id":0,"params":{"temperature":0.6},"next_token":[{"n_decoded":8}]}],"slots_error":null}"#;

        assert_eq!(
            serde_json::from_str::<Value>(&runtime_slots_json(&Fetch::from_body(runtime))).unwrap(),
            json!([{"id":0,"params":{"temperature":0.6},"next_token":[{"n_decoded":8}]}])
        );
        assert_eq!(
            runtime_slots_json(&Fetch::from_body(r#"{"slots":"none"}"#)),
            "[]"
        );
        assert_eq!(runtime_slots_json(&Fetch::from_body("not json")), "[]");
        assert_eq!(runtime_slots_json(&Fetch::NotFetched), "[]");
    }

    #[test]
    fn the_processing_slot_is_read_before_the_first() {
        let runtime = json!({"slots": [
            {"is_processing": false, "params": {"temperature": 0.2}},
            {"is_processing": true, "params": {"temperature": 0.7}},
        ]});
        assert_eq!(runtime_slot_params(&runtime).unwrap()["temperature"], 0.7);
        let idle = json!({"slots": [
            {"is_processing": false, "params": {"temperature": 0.2}},
            {"params": {"temperature": 0.9}},
        ]});
        assert_eq!(runtime_slot_params(&idle).unwrap()["temperature"], 0.2);
        assert!(runtime_slot_params(&json!({"slots": []})).is_none());
        assert!(runtime_slot_params(&json!({})).is_none());
    }

    #[test]
    fn a_parameter_comes_from_the_slot_and_falls_back_to_the_launch() {
        let slot = json!({"top_k": 20});
        let launch = json!({"top_k": 40, "min_p": 0.05});
        assert_eq!(
            runtime_param_value(Some(&slot), Some(&launch), "top_k"),
            Some(&json!(20))
        );
        assert_eq!(
            runtime_param_value(Some(&slot), Some(&launch), "min_p"),
            Some(&json!(0.05))
        );
        assert_eq!(
            runtime_param_value(None, Some(&launch), "top_k"),
            Some(&json!(40))
        );
        assert_eq!(runtime_param_value(None, None, "top_k"), None);
    }

    #[test]
    fn values_read_as_one_word() {
        assert_eq!(runtime_value_label(&json!("fast")), "fast");
        assert_eq!(runtime_value_label(&json!(true)), "on");
        assert_eq!(runtime_value_label(&json!(false)), "off");
        assert_eq!(runtime_value_label(&json!(0.6)), "0.6");
        assert_eq!(runtime_value_label(&json!(null)), "-");
        assert_eq!(runtime_value_label(&json!([1])), "-");
    }
}
