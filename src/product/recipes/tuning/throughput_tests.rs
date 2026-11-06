//! The `[throughput]` table of a tuning recipe: the evidence the first-run recommendation of an
//! engine reads. Only a recipe whose status is `measured` may state it, and the rate must be one a
//! machine can have. The fixtures are synthetic.
use super::*;

fn recipe_with(status: &str, throughput: &str) -> String {
    format!(
        r#"id = "example-throughput"
status = "{status}"

[model]
repo = "example-org/Example-8B-Instruct-GGUF"
file = "Example-8B-Instruct-Q4_K_M.gguf"

[engine]
backend = "llama-cpp"
build = "b11574"

{throughput}
[provenance]
measured_on = "2026-10-12"
hardware = "one 32 GB GPU"
vram_mib = 32768
backend_revision = "llama.cpp b11574"
method = "synthetic: invented for the test"
"#
    )
}

#[test]
fn a_measured_recipe_states_how_fast_the_pair_answered() {
    let text = recipe_with(
        "measured",
        "[throughput]\ndecode_tokens_per_second = 87.5\n",
    );
    let recipe = parse(&text).expect("a measured recipe may state a throughput");
    let throughput = recipe.throughput.expect("the throughput is read");
    assert!((throughput.decode_tokens_per_second - 87.5).abs() < f64::EPSILON);
}

#[test]
fn a_recipe_without_a_throughput_has_none_and_the_shipped_examples_still_load() {
    assert_eq!(
        parse(&recipe_with("measured", ""))
            .expect("parses")
            .throughput,
        None
    );
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("recipes");
    let loaded = load_dir(&examples).expect("the shipped examples load");
    assert!(!loaded.is_empty());
    assert!(loaded.iter().all(|recipe| recipe.throughput.is_none()));
}

#[test]
fn an_example_may_not_state_a_throughput() {
    for status in ["example", ""] {
        let status_line = if status.is_empty() { "example" } else { status };
        let text = recipe_with(
            status_line,
            "[throughput]\ndecode_tokens_per_second = 87.5\n",
        );
        let error = parse(&text).expect_err("an example's number would be invented");
        assert!(
            matches!(error, TuningError::ThroughputUnmeasured { .. }),
            "{error}"
        );
    }
}

#[test]
fn a_rate_no_machine_has_is_refused() {
    for rate in ["0.0", "-3.0", "1000000.0", "nan", "inf"] {
        let text = recipe_with(
            "measured",
            &format!("[throughput]\ndecode_tokens_per_second = {rate}\n"),
        );
        let error = parse(&text).expect_err("the rate is out of range");
        assert!(
            matches!(error, TuningError::ThroughputRange { .. }),
            "{rate}: {error}"
        );
    }
}

#[test]
fn a_key_the_table_does_not_have_is_refused() {
    let text = recipe_with(
        "measured",
        "[throughput]\ndecode_tokens_per_second = 87.5\nprompt_tokens_per_second = 900.0\n",
    );
    assert!(matches!(
        parse(&text).expect_err("an unknown key"),
        TuningError::Parse { .. }
    ));
}
