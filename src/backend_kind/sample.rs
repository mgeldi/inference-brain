//! Request defaults for the short visible-answer test, declared by each backend.
//! They affect only this diagnostic request, never the model's saved reasoning policy.

/// The request spelling an engine accepts to disable thinking for a short chat test.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SampleThinking {
    /// llama.cpp, vLLM and FreeToken pass options to the model's chat template.
    Template,
    /// NInfer's native request field, including older ports without template kwargs.
    Flag,
    /// Strata's shared OpenAI request option.
    Effort,
}

impl SampleThinking {
    pub(crate) fn apply(self, body: &mut serde_json::Value) {
        match self {
            Self::Template => {
                body["chat_template_kwargs"] = serde_json::json!({"enable_thinking": false})
            }
            Self::Flag => body["enable_thinking"] = serde_json::json!(false),
            Self::Effort => body["reasoning_effort"] = serde_json::json!("none"),
        }
    }
}
