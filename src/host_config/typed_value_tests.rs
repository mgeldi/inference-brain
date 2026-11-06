//! The typed values of a row are in the domain of the options that write them, judged when the
//! catalog loads from the `ValueRule` of each knob row: a value in range loads, a value out of
//! range is an error of the file naming the model, the knob, the value and what the option
//! takes. The raw arguments of a row are not judged, in a schema 2 file or in a v1 file.
use crate::config::{Config, ConfigError};
use crate::testkit::TempDir;

/// A schema 2 catalog of one row `m` on `kind`, with `profile` after the row and `args` in it.
fn catalog(kind: &str, profile: &str, args: &str) -> String {
    format!(
        r#"schema = 2
[settings]
default_model = "m"
default_preset = "balanced"
default_port = 8081
model_dir = "/srv/models"

[backends.engine]
kind = "{kind}"
program = "/bin/true"

[presets.balanced]
args = []

[[models]]
key = "m"
file = "m.gguf"
alias = "m"
purpose = "test"
context = 4096
quant = "Q4"
kv = "K=q8_0,V=q8_0"
backend = "synthetic"
backend_kind = "{kind}"
backend_runtime = "engine"
hint = "test"
args = [{args}]
{profile}
"#
    )
}

fn load(text: &str) -> Result<Config, ConfigError> {
    let temp = TempDir::new("typed-values");
    let path = temp.write("inference-brain.models.toml", text);
    Config::load_with_env(&path, |_| None)
}

fn refusal(kind: &str, profile: &str, args: &str) -> Option<String> {
    load(&catalog(kind, profile, args))
        .err()
        .map(|error| error.to_string())
}

#[test]
fn llama_cpp_takes_a_temperature_from_zero_to_two() {
    let sampling =
        |value: &str| format!("[models.profile]\nsampling = {{ temperature = \"{value}\" }}");
    assert_eq!(refusal("llama-cpp", &sampling("0.8"), ""), None);
    assert_eq!(refusal("llama-cpp", &sampling("2"), ""), None);
    assert_eq!(
        refusal("llama-cpp", &sampling("2.5"), "").unwrap(),
        "model `m`: llama.cpp does not accept `2.5` for the typed knob `sampling.temperature`: it takes a decimal number from 0 to 2"
    );
    // The domain of the option, not the shape of the word: a speculative method is the engine's.
    let reasoning = "[models.profile]\nreasoning = { mode = \"on\", budget = 2048 }";
    assert_eq!(refusal("llama-cpp", reasoning, ""), None);
    // The word judged is the engine's: `off` of a rope scaling is `none` to llama.cpp.
    let rope = "[models.profile]\nrope = { scaling = \"off\" }";
    assert_eq!(refusal("llama-cpp", rope, ""), None);
    let reasoning = "[models.profile]\nreasoning = { mode = { effort = 1 } }";
    assert!(load(&catalog("llama-cpp", reasoning, "")).is_err());
}

#[test]
fn ninfer_takes_a_top_k_to_twenty_and_a_lane_count_to_eight() {
    let top_k = |value: u32| format!("[models.profile]\nsampling = {{ top_k = {value} }}");
    assert_eq!(refusal("ninfer", &top_k(20), ""), None);
    assert_eq!(refusal("ninfer", &top_k(0), ""), None);
    assert_eq!(
        refusal("ninfer", &top_k(25), "").unwrap(),
        "model `m`: NInfer does not accept `25` for the typed knob `sampling.top_k`: it takes a whole number from 0 to 20"
    );
    let lanes = |value: u32| format!("[models.profile]\nslots = {value}");
    assert_eq!(refusal("ninfer", &lanes(8), ""), None);
    let text = refusal("ninfer", &lanes(9), "").unwrap();
    assert!(
        text.ends_with("it takes a whole number from 1 to 8"),
        "{text}"
    );
    // A pool is a number or `auto`.
    let pool = "[models.profile]\ncontext_per_slot = 4096\nkv_pool = \"auto\"";
    let text = catalog("ninfer", pool, "").replace("context = 4096\n", "");
    assert!(load(&text).is_ok(), "{:?}", load(&text).err());
    // A KV type is one of the engine's.
    let kv = "[models.profile]\nkv = \"int4\"";
    let text = refusal("ninfer", kv, "").unwrap();
    assert!(
        text.contains("typed knob `kv`") && text.contains("one of `bf16`"),
        "{text}"
    );
}

#[test]
fn vllm_and_freetoken_take_chunks_and_token_counts_of_at_least_one() {
    for (kind, name) in [("vllm", "vLLM"), ("freetoken", "FreeToken")] {
        let chunk = |value: u32| format!("[models.profile]\nprefill_chunk = {value}");
        assert_eq!(refusal(kind, &chunk(1), ""), None, "{kind}");
        assert_eq!(
            refusal(kind, &chunk(0), "").unwrap(),
            format!(
                "model `m`: {name} does not accept `0` for the typed knob `prefill_chunk`: it takes a whole number of at least 1"
            ),
            "{kind}"
        );
    }
    let tokens = |value: u32| format!("[models.profile]\nmax_output_tokens = {value}");
    assert_eq!(refusal("freetoken", &tokens(2048), ""), None);
    let text = refusal("freetoken", &tokens(0), "").unwrap();
    assert!(text.contains("typed knob `max_output_tokens`"), "{text}");
}

#[test]
fn the_raw_arguments_of_a_row_are_not_judged() {
    // Out of the domain of the option, in a schema 2 row without a profile and with one.
    let raw = [
        ("llama-cpp", "\"--temp\", \"3\", \"-b\", \"0\""),
        (
            "ninfer",
            "\"--top-k\", \"25\", \"--max-concurrency\", \"9\"",
        ),
        ("vllm", "\"--max-num-batched-tokens\", \"0\""),
        ("freetoken", "\"--max-prefill-length\", \"0\""),
    ];
    for (kind, args) in raw {
        assert!(load(&catalog(kind, "", args)).is_ok(), "{kind}");
        let profile = "[models.profile]\nslots = 2";
        assert!(load(&catalog(kind, profile, args)).is_ok(), "{kind}");
    }
}

#[test]
fn a_v1_file_is_unaffected() {
    let v1 = r#"[settings]
default_model = "m"
default_preset = "balanced"
default_port = 8081
model_dir = "/srv/models"

[backends.engine]
kind = "ninfer"
program = "/bin/true"

[presets.balanced]
args = []

[[models]]
key = "m"
file = "m.gguf"
alias = "m"
purpose = "test"
context = 4096
quant = "Q4"
kv = "K=q8_0,V=q8_0"
backend = "synthetic"
backend_kind = "ninfer"
backend_runtime = "engine"
hint = "test"
args = ["--top-k", "25", "--max-concurrency", "9", "--prefill-chunk", "100"]
"#;
    assert!(load(v1).is_ok(), "{:?}", load(v1).err());
}

#[test]
fn a_figure_the_adapter_works_out_is_judged_like_the_ones_it_writes() {
    // The ceiling and a pool equal to it write no token of their own, so only the state of the
    // profile can be judged: NInfer's `--max-context` takes a whole number from 1.
    let zero = "[models.profile]\ncontext_per_slot = 0";
    let text = catalog("ninfer", zero, "").replace("context = 4096\n", "");
    let text = load(&text).err().map(|error| error.to_string()).unwrap();
    assert!(
        text.starts_with(
            "model `m`: NInfer does not accept `0` for the typed knob `context_per_slot`"
        ) && text.ends_with("it takes a whole number from 1 to 2147483647"),
        "{text}"
    );
}

#[test]
fn a_reasoning_mode_the_engine_leaves_to_the_server_loads() {
    // `auto` is no option of NInfer's: it writes nothing, and loads.
    let auto = "[models.profile]\nreasoning = { mode = \"auto\" }";
    assert_eq!(refusal("ninfer", auto, ""), None);
}
