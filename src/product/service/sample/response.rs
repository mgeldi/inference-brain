//! The quick test succeeds only when a completion contains visible chat text.

use crate::product::ProductError;
use serde_json::Value;

/// A brief connection test asks for visible text without altering the saved thinking mode.
pub(super) fn body(target: &super::SampleTarget, prompt: &str) -> Value {
    let mut body = serde_json::json!({"model": target.model, "messages": [{"role":"user", "content":prompt}], "stream":false, "max_tokens":128});
    if let Some(backend) = target.backend {
        backend.capabilities().sample_thinking.apply(&mut body);
    }
    body
}

pub(super) fn text(value: &Value) -> Result<String, ProductError> {
    if let Some(text) = value
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty())
    {
        return Ok(text.to_owned());
    }
    if value
        .pointer("/choices/0/finish_reason")
        .and_then(Value::as_str)
        == Some("length")
    {
        return Err(ProductError::SampleTokenLimit);
    }
    Err(ProductError::SampleNoContent)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn short_tests_disable_thinking_with_each_engines_request_spelling() {
        use crate::backend_kind::BackendKind;
        for (backend, extra) in [
            (
                BackendKind::LlamaCpp,
                json!({"chat_template_kwargs":{"enable_thinking":false}}),
            ),
            (
                BackendKind::Vllm,
                json!({"chat_template_kwargs":{"enable_thinking":false}}),
            ),
            (
                BackendKind::FreeToken,
                json!({"chat_template_kwargs":{"enable_thinking":false}}),
            ),
            (BackendKind::NInfer, json!({"enable_thinking":false})),
            (BackendKind::Strata, json!({"reasoning_effort":"none"})),
            (BackendKind::PolyStrata, json!({"reasoning_effort":"none"})),
        ] {
            let target = super::super::SampleTarget {
                port: 8081,
                model: "local-key".into(),
                backend: Some(backend),
            };
            let sent = body(&target, "brief reply");
            assert_eq!(sent["max_tokens"], 128);
            assert_eq!(sent["model"], "local-key");
            assert_eq!(sent["messages"][0]["content"], "brief reply");
            for (key, expected) in extra.as_object().unwrap() {
                assert_eq!(sent[key], *expected, "{backend:?}");
            }
        }
    }

    #[test]
    fn reasoning_that_uses_the_budget_is_not_a_successful_chat_test() {
        let answer = json!({"choices":[{"message":{"content":"", "reasoning_content":"thinking"},"finish_reason":"length"}]});
        let error = text(&answer).unwrap_err();
        assert!(matches!(error, ProductError::SampleTokenLimit));
        assert_eq!(
            error.job_result().unwrap()["error_code"],
            "sample_token_limit"
        );
    }

    #[test]
    fn missing_null_and_blank_content_fail_but_visible_text_is_kept() {
        for value in [json!({}), json!(null), json!("  \n")] {
            let answer = json!({"choices":[{"message":{"content":value},"finish_reason":"stop"}]});
            assert!(matches!(text(&answer), Err(ProductError::SampleNoContent)));
        }
        let answer = json!({"choices":[{"message":{"content":"Hello"},"finish_reason":"length"}]});
        assert_eq!(text(&answer).unwrap(), "Hello");
    }
}
