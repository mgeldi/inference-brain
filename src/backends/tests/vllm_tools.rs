//! WIN-196: vLLM answers every request that carries `tools` with a 400 unless it was started with
//! `--enable-auto-tool-choice` and a `--tool-call-parser`. The adapter adds both for a model family
//! vLLM has a parser for — read from the row's `architecture`, else the name of its model — and
//! leaves the launch alone for a family it does not know, and for a row or request that already
//! says anything about tool calling.

use super::{build_command, catalog, model_mut, request, strings};
use crate::testkit::TempDir;

/// The tool-calling options of the built command, in order.
fn tool_options(args: &[String]) -> Vec<String> {
    let at = args
        .iter()
        .position(|arg| arg == "--enable-auto-tool-choice");
    at.map(|at| args[at..at + 3].to_vec()).unwrap_or_default()
}

#[test]
fn a_known_family_gets_its_tool_parser_and_an_unknown_one_nothing() {
    let root = TempDir::new("vllm-tools");
    let ask = request("vllm-test", "balanced", None, &[]);
    let built = |config: &crate::config::Config| build_command(config, &ask).unwrap().args;

    // The fixture row names no family (`example/model`): nothing is added.
    let config = catalog(&root);
    assert!(tool_options(&built(&config)).is_empty());

    // The family from the name of the model the row serves.
    let mut config = catalog(&root);
    model_mut(&mut config, "vllm-test").model_ref =
        Some("mistralai/Mistral-7B-Instruct-v0.3".into());
    assert_eq!(
        tool_options(&built(&config)),
        strings(&["--enable-auto-tool-choice", "--tool-call-parser", "mistral"])
    );
    // Plain Qwen is not in the table: its row states the options itself.
    model_mut(&mut config, "vllm-test").model_ref = Some("Qwen/Qwen3-0.6B".into());
    assert!(tool_options(&built(&config)).is_empty());

    // The row's `architecture` wins over the name.
    model_mut(&mut config, "vllm-test").architecture = "llama3".into();
    assert_eq!(
        tool_options(&built(&config)),
        strings(&[
            "--enable-auto-tool-choice",
            "--tool-call-parser",
            "llama3_json"
        ])
    );
    model_mut(&mut config, "vllm-test").architecture = "qwen3-coder".into();
    assert_eq!(
        tool_options(&built(&config))[2],
        "qwen3_coder",
        "the coder family has a parser of its own"
    );

    // A row that states its own tool options keeps them, and gets no second set.
    model_mut(&mut config, "vllm-test").args = strings(&["--tool-call-parser", "pythonic"]);
    let own = built(&config);
    assert!(!own.iter().any(|arg| arg == "--enable-auto-tool-choice"));
    assert_eq!(
        own.iter()
            .filter(|arg| *arg == "--tool-call-parser")
            .count(),
        1
    );
}
