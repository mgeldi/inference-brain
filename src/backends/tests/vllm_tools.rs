//! VLLM answers every request that carries `tools` with a 400 unless it was started with
//! `--enable-auto-tool-choice` and a `--tool-call-parser`. The adapter adds both for a model family
//! vLLM has a parser for — read from the row's `architecture`, else the name of its model — and
//! leaves the launch alone for a family it does not know, and for a row or request that already
//! says anything about tool calling. A parser that needs a token the model folder's tokenizer
//! lacks is left out when it is the adapter's choice and refused when the row names it.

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

/// A local copy of `repo` in the models folder whose `tokenizer.json` holds `tokens`.
fn local_copy(config: &crate::config::Config, repo: &str, tokens: &[&str]) {
    let folder = config.settings.model_dir.join(repo);
    std::fs::create_dir_all(&folder).unwrap();
    let added: Vec<_> = tokens
        .iter()
        .map(|token| serde_json::json!({ "content": token }))
        .collect();
    let body = serde_json::json!({ "added_tokens": added });
    std::fs::write(folder.join("tokenizer.json"), body.to_string()).unwrap();
}

#[test]
fn the_adapter_s_parser_is_left_out_when_the_tokenizer_lacks_its_token() {
    // vLLM 0.32 and newer build the parser at their start and stop when the tokenizer lacks the
    // token it needs; a Mistral fine-tune without `[TOOL_CALLS]` then starts without tool calling.
    let root = TempDir::new("vllm-tools-token");
    let ask = request("vllm-test", "balanced", None, &[]);
    let mut config = catalog(&root);
    let repo = "someone/OpenChat-Mistral-7B";
    model_mut(&mut config, "vllm-test").file = repo.into();
    model_mut(&mut config, "vllm-test").model_ref = Some(repo.into());
    // Without a local copy the tokenizer is vLLM's to fetch: the parser stays.
    assert_eq!(
        tool_options(&build_command(&config, &ask).unwrap().args)[2],
        "mistral"
    );
    local_copy(&config, repo, &["<s>", "</s>"]);
    assert!(tool_options(&build_command(&config, &ask).unwrap().args).is_empty());
    local_copy(&config, repo, &["<s>", "[TOOL_CALLS]"]);
    assert_eq!(
        tool_options(&build_command(&config, &ask).unwrap().args)[2],
        "mistral"
    );
}

#[test]
fn a_parser_the_row_names_for_a_tokenizer_without_its_token_is_refused() {
    let root = TempDir::new("vllm-tools-refused");
    let mut config = catalog(&root);
    let repo = "someone/Llama-3-8B-Instruct";
    model_mut(&mut config, "vllm-test").file = repo.into();
    model_mut(&mut config, "vllm-test").model_ref = Some(repo.into());
    model_mut(&mut config, "vllm-test").args = strings(&[
        "--enable-auto-tool-choice",
        "--tool-call-parser",
        "llama3_json",
    ]);
    local_copy(&config, repo, &["<|begin_of_text|>"]);
    let refused = build_command(&config, &request("vllm-test", "balanced", None, &[])).unwrap_err();
    assert!(matches!(
        refused,
        crate::launch::LaunchError::ToolParserToken {
            origin: crate::launch::ArgSource::Model,
            token: "<|python_tag|>",
            ..
        }
    ));
    // The request may name another parser, which vLLM reads last.
    let other = request(
        "vllm-test",
        "balanced",
        None,
        &["--tool-call-parser", "pythonic"],
    );
    assert!(build_command(&config, &other).is_ok());
}

#[test]
fn the_engine_based_llama_parser_accepts_bare_json_on_linux_and_windows() {
    let root = TempDir::new("vllm-llama-bare-json");
    let repo = "someone/Llama-3-8B-Instruct";
    let mut config = catalog(&root);
    let model = model_mut(&mut config, "vllm-test");
    model.file = repo.into();
    model.model_ref = Some(repo.into());
    local_copy(&config, repo, &["<|begin_of_text|>"]);
    for (program, lib) in [
        ("linux/bin/vllm", "linux/lib/python3.14/site-packages"),
        (
            "windows/python/python.exe",
            "windows/python/Lib/site-packages",
        ),
    ] {
        let package = format!("{lib}/vllm/tool_parsers/llama_json_engine_tool_parser.py");
        root.write(&package, b"");
        config.backends.get_mut("vllm").unwrap().program = root.join(program);
        let automatic = request("vllm-test", "balanced", None, &[]);
        assert_eq!(
            tool_options(&build_command(&config, &automatic).unwrap().args)[2],
            "llama3_json"
        );
        for parser in ["llama3_json", "llama4_json"] {
            let explicit = request(
                "vllm-test",
                "balanced",
                None,
                &["--tool-call-parser", parser],
            );
            assert!(build_command(&config, &explicit).is_ok(), "{parser}");
        }
        let mistral = request(
            "vllm-test",
            "balanced",
            None,
            &["--tool-call-parser", "mistral"],
        );
        assert!(build_command(&config, &mistral).is_err());
    }
}
