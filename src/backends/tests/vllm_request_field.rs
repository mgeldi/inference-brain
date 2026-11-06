//! R-13 at the launch: vLLM reads the thinking budget on the **request**, so no source of a launch
//! states it as a start argument. The row, the preset and the request are each refused, in the
//! spellings vLLM's own parser reads (`_` for `-` in a long option, and an unambiguous
//! abbreviation), and the refusal names the source and the option as it was written. A client's
//! field is no business of the launch: it travels on the request (`inference_gateway::routing`),
//! and a mode's budget reaches a request through the mode's launch (R-7), never by fixing one
//! value for every request that follows.

use super::*;

type Tweak = fn(&mut Config, &mut LaunchRequest);

/// The end of every refusal of this rule: the field, and where the engine reads it.
const READS_ON_THE_REQUEST: &str =
    "sets the request field `thinking_token_budget`, which vLLM reads on the request";

fn refusal(config: &Config, request: &LaunchRequest) -> String {
    build_command(config, request).unwrap_err().to_string()
}

#[test]
fn a_vllm_row_that_names_the_start_argument_is_refused() {
    let root = TempDir::new("vllm-request-field");
    let table: &[(&str, Tweak, &str)] = &[
        (
            "the row's argument",
            |config, _| {
                model_mut(config, "vllm-test").args = strings(&["--thinking-token-budget", "512"]);
            },
            "model option `--thinking-token-budget`",
        ),
        (
            "the row's inline argument",
            |config, _| {
                model_mut(config, "vllm-test").args = strings(&["--thinking-token-budget=512"]);
            },
            "model option `--thinking-token-budget`",
        ),
        (
            // vLLM reads `_` for `-` in a long option, so the underscore spelling is the same
            // argument, and is refused as one.
            "the row's underscore spelling",
            |config, _| {
                model_mut(config, "vllm-test").args = strings(&["--thinking_token_budget", "512"]);
            },
            "model option `--thinking_token_budget`",
        ),
        (
            // The parser takes an unambiguous abbreviation of a long option, as the rows of every
            // other option of this engine are read.
            "an abbreviation the parser reads",
            |config, _| {
                model_mut(config, "vllm-test").args = strings(&["--thinking-token", "512"]);
            },
            "model option `--thinking-token`",
        ),
        (
            "the preset's argument",
            |config, _| {
                config
                    .presets
                    .get_mut("balanced")
                    .unwrap()
                    .extend(strings(&["--thinking-token-budget", "512"]));
            },
            "preset option `--thinking-token-budget`",
        ),
        (
            "the request's argument",
            |_, launch| {
                launch.extra_args = strings(&["--thinking-token-budget", "512"]);
            },
            "request option `--thinking-token-budget`",
        ),
        (
            "the request's, behind a legal row and its own context",
            |config, launch| {
                model_mut(config, "vllm-test").args = strings(&["--host", "127.0.0.1"]);
                launch.extra_args =
                    strings(&["--max-model-len", "4096", "--thinking-token-budget=1"]);
            },
            "request option `--thinking-token-budget`",
        ),
    ];
    for (case, tweak, named) in table {
        let mut config = catalog(&root);
        let mut launch = request("vllm-test", "balanced", None, &[]);
        tweak(&mut config, &mut launch);
        assert_eq!(
            refusal(&config, &launch),
            format!("{named} {READS_ON_THE_REQUEST}"),
            "{case}"
        );
    }
    // The rule reads the declared words and nothing else: an option that sets no declared field
    // reaches the command as the adapter always passed it, and a budget no launch states stays the
    // client's to send.
    let mut config = catalog(&root);
    model_mut(&mut config, "vllm-test").args = strings(&["--dtype", "bfloat16"]);
    let command = build_command(&config, &request("vllm-test", "balanced", None, &[]))
        .unwrap_or_else(|error| panic!("an ordinary row option is refused: {error}"));
    assert!(command.args.contains(&"--dtype".to_string()));
    assert!(
        !command.args.iter().any(|arg| arg.contains("thinking")),
        "the budget reached the command line: {:?}",
        command.args
    );
}
