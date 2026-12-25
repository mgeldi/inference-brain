//! A row whose typed profile cannot launch on its engine is an error of the catalog, found when it
//! loads: the knob an engine has no option for, the value its option does not take, the rule the
//! typed knobs break. The text names the model, the engine and the knob or the rule; what a row
//! may state in `args` or in the default preset still loads, because it always did.
use crate::config::{Config, ConfigError};
use crate::testkit::TempDir;

/// A schema 2 catalog of one row `m` on `kind`, with `profile` after the row and `preset` as the
/// arguments of its default preset.
fn catalog(kind: &str, profile: &str, args: &str, preset: &str) -> String {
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
args = [{preset}]

[presets.other]
args = ["-fa", "off"]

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
    let temp = TempDir::new("typed-profile");
    let path = temp.write("inference-brain.models.toml", text);
    Config::load_with_env(&path, |_| None)
}

#[test]
fn a_start_keeps_the_other_models_and_says_why_a_row_cannot_run() {
    let good = catalog("ninfer", "", "", "");
    let row = &good[good.find("[[models]]").unwrap()..];
    let bad = row
        .replace("\"m\"", "\"bad\"")
        .replace("context = 4096\n", "");
    let text =
        format!("{good}\n{bad}\n[models.profile]\ncontext_per_slot = 8192\nkv_pool = 4096\n");
    let temp = TempDir::new("typed-profile-start");
    let path = temp.write("inference-brain.models.toml", &text);

    let refused = Config::load(&path).unwrap_err().to_string();
    let (config, refusals) = Config::load_to_start(&path).unwrap();

    let keys: Vec<_> = config
        .models
        .iter()
        .map(|model| model.key.as_str())
        .collect();
    assert_eq!(keys, ["m", "bad"]);
    assert_eq!(refusals.len(), 1);
    assert_eq!(refusals[0].to_string(), refused);
    assert!(
        refused.starts_with("model `bad`: typed knobs break"),
        "{refused}"
    );
}

/// The text of the refusal, or `None` when the catalog loads.
fn refusal(kind: &str, profile: &str, args: &str, preset: &str) -> Option<String> {
    load(&catalog(kind, profile, args, preset))
        .err()
        .map(|error| error.to_string())
}

#[test]
fn a_backend_that_renders_some_knobs_refuses_the_ones_it_has_no_option_for() {
    let rope = "[models.profile]\nrope = { scaling = \"yarn\" }";
    for (kind, name) in [
        ("ninfer", "NInfer"),
        ("vllm", "vLLM"),
        ("freetoken", "FreeToken"),
    ] {
        let text = refusal(kind, rope, "", "").unwrap();
        assert_eq!(
            text,
            format!("model `m`: {name} has no option for the typed knob `rope.scaling`"),
            "{kind}"
        );
    }
    // What they do have an option for loads.
    let kv = "[models.profile]\nkv = \"int8\"\nprefill_chunk = 1024";
    for kind in ["ninfer", "vllm"] {
        assert_eq!(refusal(kind, kv, "", ""), None, "{kind}");
    }
    let tokens = "[models.profile]\nmax_output_tokens = 2048\nprefill_chunk = 1024";
    assert_eq!(refusal("freetoken", tokens, "", ""), None);
    // A value with no spelling there is refused by the field.
    let unlimited = "[models.profile]\nmax_output_tokens = \"unlimited\"";
    let text = refusal("freetoken", unlimited, "", "").unwrap();
    assert!(
        text.ends_with("the typed knob `max_output_tokens`"),
        "{text}"
    );
}

#[test]
fn the_slots_and_what_states_nothing_load_on_strata() {
    let profile = "[models.profile]\nslots = 2\nslot_policy = \"replicated\"\nkv_pool = 4096\ncontext_per_slot = 4096\nsampling = {}\nvision = { projector = \"auto\" }";
    let text = catalog("strata", profile, "", "").replace("context = 4096\n", "");
    assert!(load(&text).is_ok(), "{:?}", load(&text).err());
}

#[test]
fn llama_cpp_refuses_the_knobs_it_has_no_option_for() {
    let text = refusal("llama-cpp", "[models.profile]\nkv_pool = \"auto\"", "", "").unwrap();
    assert_eq!(
        text,
        "model `m`: llama.cpp has no option for the typed knob `kv_pool`"
    );
    // A pool as large as the ceiling is what every engine has without the option.
    let profile = "[models.profile]\ncontext_per_slot = 4096\nkv_pool = 4096";
    let text = catalog("llama-cpp", profile, "", "").replace("context = 4096\n", "");
    assert!(load(&text).is_ok(), "{:?}", load(&text).err());
}

#[test]
fn a_typed_knob_that_breaks_a_rule_is_refused_and_the_same_words_in_args_are_not() {
    let typed = "[models.profile]\nkv = { v = \"q8_0\" }";
    let text = refusal("llama-cpp", typed, "\"-fa\", \"off\"", "").unwrap();
    assert!(
        text.starts_with("model `m`: typed knobs break llama.cpp rule R-01"),
        "{text}"
    );
    assert!(text.contains("flash attention"), "{text}");
    // The default preset counts: `/models` and the default start read the same launch.
    let text = refusal("llama-cpp", typed, "", "\"-fa\", \"off\"").unwrap();
    assert!(text.contains("rule R-01"), "{text}");
    // A preset the default start does not use is the launch's to refuse, not the catalog's.
    assert_eq!(refusal("llama-cpp", typed, "", ""), None);
    // Written in `args` alone it is a finding on the launch, as it always was.
    let raw = catalog("llama-cpp", "", "\"-ctv\", \"q8_0\", \"-fa\", \"off\"", "");
    assert!(load(&raw).is_ok());
}

#[test]
fn a_projector_switched_off_next_to_a_projector_in_args_is_refused() {
    let typed = "[models.profile]\nvision = { projector = \"off\" }";
    let text = refusal("llama-cpp", typed, "\"--mmproj\", \"p.gguf\"", "").unwrap();
    assert!(
        text.contains("contradicts the raw option `--mmproj`"),
        "{text}"
    );
    assert_eq!(refusal("llama-cpp", typed, "\"--jinja\"", ""), None);
}

#[test]
fn a_catalog_without_a_profile_is_checked_for_nothing() {
    let text = catalog("ninfer", "", "\"--spec\", \"mtp\"", "");
    assert!(load(&text).is_ok());
}

#[test]
fn the_rules_of_a_backend_that_renders_knobs_judge_its_typed_profile_at_load() {
    // R-06: a pool below the ceiling (more lanes than the server has is the domain of the
    // option, found first: `typed_value_tests`).
    let pool = "[models.profile]\ncontext_per_slot = 8192\nkv_pool = 4096";
    let text = catalog("ninfer", pool, "", "").replace("context = 4096\n", "");
    let text = load(&text).err().map(|error| error.to_string()).unwrap();
    assert!(
        text.starts_with("model `m`: typed knobs break NInfer rule R-06"),
        "{text}"
    );
    // The same figures written in args are the launch's to refuse, as before.
    let raw = catalog("ninfer", "", "\"--max-concurrency\", \"9\"", "");
    assert!(load(&raw).is_ok());
}

#[test]
fn a_typed_speculative_method_needs_a_depth_on_ninfer() {
    // R-07: the server's `--spec` needs `--draft-tokens`; a typed method without the depth would
    // start a launch it refuses.
    let speculative = |body: &str| format!("[models.profile]\nspeculative = {{ {body} }}");
    let text = refusal("ninfer", &speculative("mode = \"mtp\""), "", "").unwrap();
    assert!(
        text.starts_with("model `m`: typed knobs break NInfer rule R-07")
            && text.contains("`--spec` needs `--draft-tokens`"),
        "{text}"
    );
    assert_eq!(
        refusal("ninfer", &speculative("mode = \"mtp\", depth = 3"), "", ""),
        None
    );
    assert_eq!(
        refusal("ninfer", &speculative("mode = \"off\""), "", ""),
        None
    );
    // The depth in the row's arguments is the same depth: the rule reads the merged row.
    let depth = speculative("mode = \"mtp\"");
    assert_eq!(
        refusal("ninfer", &depth, "\"--draft-tokens\", \"3\"", ""),
        None
    );
}
