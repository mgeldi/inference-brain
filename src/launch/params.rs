//! The launch parameters shown to users: `launch_params_json` reads a launch's final arguments and
//! returns a JSON object with a key for each option it finds (`context`, `threads`, `kv_dtype`,
//! ...), holding the option's last value, or `true` for a flag. One table, `VALUE_PARAMS` and
//! `FLAG_PARAMS`, covers the spellings of every backend; options it does not know are left out.
//! The supervisor's status views call it. It reports what the command line says, not what the
//! server settled on.
//!
//! A field the engine reads on the request is not a parameter of a launch, and has no row here
//! (R-13): the words a `request_fields` declaration names — vLLM's `thinking_token_budget` among
//! them — are the client's to send, and the adapter refuses the start argument that would fix one,
//! so a launch can never state them and there is nothing to report.

use super::argv::{THREAD_BATCH_OPTIONS, THREAD_OPTIONS, has_option, last_option_value};

/// The launch options shown as parameters: the JSON key, and the option spellings whose last
/// value the key reports.
const VALUE_PARAMS: &[(&str, &[&str])] = &[
    (
        "context",
        &[
            "-c",
            "--ctx-size",
            "--ctx_size",
            "--max-context",
            "--max-seq-len-override",
            // vLLM's window, stated after the `-c` that starts its Python launcher.
            "--max-model-len",
        ],
    ),
    ("predict", &["-n", "--predict", "--n-predict"]),
    ("batch", &["-b", "--batch-size"]),
    ("ubatch", &["-ub", "--ubatch-size"]),
    ("threads", &THREAD_OPTIONS),
    ("threads_batch", &THREAD_BATCH_OPTIONS),
    ("parallel", &["--parallel", "--max-running"]),
    ("cache_type_k", &["-ctk", "--cache-type-k"]),
    ("cache_type_v", &["-ctv", "--cache-type-v"]),
    ("reasoning", &["--reasoning"]),
    ("reasoning_budget", &["--reasoning-budget"]),
    ("reasoning_budget_message", &["--reasoning-budget-message"]),
    ("chat_template_kwargs", &["--chat-template-kwargs"]),
    ("temperature", &["--temp", "--temperature"]),
    ("top_k", &["--top-k"]),
    ("top_p", &["--top-p"]),
    ("min_p", &["--min-p"]),
    ("repeat_penalty", &["--repeat-penalty"]),
    ("presence_penalty", &["--presence-penalty"]),
    ("frequency_penalty", &["--frequency-penalty"]),
    ("dry_multiplier", &["--dry-multiplier"]),
    ("mirostat", &["--mirostat"]),
    ("kv_capacity", &["--kv-capacity"]),
    ("max_concurrency", &["--max-concurrency"]),
    ("prefill_chunk", &["--prefill-chunk"]),
    ("kv_dtype", &["--kv-dtype"]),
    ("spec", &["--spec"]),
    ("draft_tokens", &["--draft-tokens"]),
    ("default_max_tokens", &["--default-max-tokens"]),
    ("max_seq_len_override", &["--max-seq-len-override"]),
    ("num_tokens", &["--num-tokens"]),
    ("max_prefill_length", &["--max-prefill-length"]),
    ("moe_cache_size", &["--moe-cache-size"]),
    ("quant_backend", &["--quant-backend"]),
    ("ple_backend", &["--ple-backend"]),
    ("moe_strategy", &["--moe-strategy"]),
    ("memory_ratio", &["--memory-ratio"]),
    ("max_running_requests", &["--max-running-requests"]),
    ("reasoning_effort", &["--reasoning-effort"]),
    ("expert_cache", &["--expert-cache"]),
    ("prefill", &["--prefill"]),
    ("spec_min_p", &["--spec-min-p"]),
    ("kv", &["--kv"]),
    ("kv_resident", &["--kv-resident"]),
    ("vram_reserve_mib", &["--vram-reserve-mib"]),
    ("image_max_tokens", &["--image-max-tokens"]),
];

/// The launch flags shown as parameters: the JSON key and the flag, reported as `true` when given.
const FLAG_PARAMS: [(&str, &str); 3] = [
    ("lm_head_draft", "--lm-head-draft"),
    ("preserve_thinking", "--preserve-thinking"),
    ("vision", "--vision"),
];

pub(crate) fn launch_params_json(args: &[String]) -> serde_json::Value {
    let mut fields = serde_json::Map::new();
    for (key, options) in VALUE_PARAMS {
        if let Some(value) = last_option_value(args, options) {
            fields.insert(key.to_string(), serde_json::Value::String(value));
        }
    }
    for (key, option) in FLAG_PARAMS {
        if has_option(args, option) {
            fields.insert(key.to_string(), serde_json::Value::Bool(true));
        }
    }
    serde_json::Value::Object(fields)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_params_exposes_freetoken_performance_fields() {
        let params = launch_params_json(&[
            "--max-seq-len-override".into(),
            "262144".into(),
            "--num-tokens".into(),
            "262144".into(),
            "--max-prefill-length".into(),
            "16384".into(),
            "--moe-cache-size".into(),
            "2048".into(),
            "--quant-backend".into(),
            "moe.nvfp4=b12x".into(),
            "--ple-backend".into(),
            "disk".into(),
            "--moe-strategy".into(),
            "offload".into(),
            "--memory-ratio".into(),
            "0.85".into(),
            "--max-running-requests".into(),
            "1".into(),
        ]);

        assert_eq!(params["max_seq_len_override"], "262144");
        assert_eq!(params["num_tokens"], "262144");
        assert_eq!(params["max_prefill_length"], "16384");
        assert_eq!(params["moe_cache_size"], "2048");
        assert_eq!(params["quant_backend"], "moe.nvfp4=b12x");
        assert_eq!(params["ple_backend"], "disk");
        assert_eq!(params["moe_strategy"], "offload");
        assert_eq!(params["memory_ratio"], "0.85");
        assert_eq!(params["max_running_requests"], "1");
    }

    #[test]
    fn ninfer_launch_params_include_native_runtime_fields() {
        let params = launch_params_json(&[
            "--max-context".to_string(),
            "200000".to_string(),
            "--kv-capacity=220000".to_string(),
            "--max-concurrency".to_string(),
            "1".to_string(),
            "--prefill-chunk".to_string(),
            "1024".to_string(),
            "--kv-dtype".to_string(),
            "fp8".to_string(),
            "--spec".to_string(),
            "mtp".to_string(),
            "--draft-tokens".to_string(),
            "4".to_string(),
            "--default-max-tokens".to_string(),
            "32768".to_string(),
            "--lm-head-draft".to_string(),
            "--preserve-thinking".to_string(),
        ]);

        assert_eq!(params["context"], "200000");
        assert_eq!(params["kv_capacity"], "220000");
        assert_eq!(params["max_concurrency"], "1");
        assert_eq!(params["prefill_chunk"], "1024");
        assert_eq!(params["kv_dtype"], "fp8");
        assert_eq!(params["spec"], "mtp");
        assert_eq!(params["draft_tokens"], "4");
        assert_eq!(params["default_max_tokens"], "32768");
        assert_eq!(params["lm_head_draft"], true);
        assert_eq!(params["preserve_thinking"], true);
    }

    /// R-13: the thinking budget has no row in this table, because no launch states it — vLLM
    /// reads it on the request, and its adapter refuses the start argument that would fix one. A
    /// budget a launch **does** state (llama.cpp's `--reasoning-budget`, which a mode's launch
    /// carries, R-7) is reported as any other parameter is.
    #[test]
    fn the_thinking_budget_is_not_a_reported_launch_parameter() {
        let args = |items: &[&str]| items.iter().map(ToString::to_string).collect::<Vec<_>>();
        let written = launch_params_json(&args(&[
            "--thinking-token-budget",
            "512",
            "--thinking_token_budget=256",
        ]));
        assert_eq!(written, serde_json::Value::Object(serde_json::Map::new()));
        assert!(written.get("thinking_token_budget").is_none());

        let stated = launch_params_json(&args(&["--reasoning-budget", "512"]));
        assert_eq!(stated["reasoning_budget"], "512");
    }
}
