//! The `note:` lines a launch leaves for the user. `preview` only resolves the plan and prints
//! nothing; the lines are a pure function of the plan, printed once by the command that asked for
//! the plan (`launch`, `dry-run` and `doctor`), so the text and its order are read here without
//! capturing stderr. The streams themselves are checked against the real binary in
//! `tests/precedence_notes.rs`.
use crate::cli::launch::{note_lines, preview};
use crate::config::{Config, parse_config};
use crate::launch::LaunchRequest;
use crate::testkit::TempDir;
use crate::testkit::isolate_cache_dirs;

fn fixture(temp: &TempDir) -> Config {
    let mut config = parse_config(include_str!("../../../tests/fixtures/catalog.toml")).unwrap();
    config.settings.model_dir = temp.join("models");
    isolate_cache_dirs(&mut config, temp);
    config.presets.insert(
        "tp".into(),
        [
            "--tensor-parallel-size",
            "2",
            "--enforce-eager",
            "-c",
            "6000",
        ]
        .map(String::from)
        .to_vec(),
    );
    config
}

fn ask(model: &str, preset: &str) -> LaunchRequest {
    LaunchRequest {
        model: model.into(),
        preset: preset.into(),
        port: None,
        extra_args: Vec::new(),
    }
}

#[test]
fn a_note_line_is_the_note_after_a_prefix_one_per_note_in_the_order_of_the_preset() {
    let temp = TempDir::new("cli-notes");
    let config = fixture(&temp);
    let plan = preview(&config, &ask("vllm-test", "tp")).unwrap();
    assert_eq!(
        note_lines(&plan),
        [
            "note: preset `tp` argument `--tensor-parallel-size` is ignored by vLLM (set it in the row's `args`)",
            "note: preset `tp` argument `--enforce-eager` is ignored by vLLM (set it in the row's `args`)",
        ]
    );
}

#[test]
fn a_launch_with_nothing_to_report_has_no_lines() {
    let temp = TempDir::new("cli-notes-none");
    let config = fixture(&temp);
    for (model, preset) in [
        ("vllm-test", "balanced"),
        ("llama-test", "fast"),
        ("ninfer-test", "balanced"),
    ] {
        let plan = preview(&config, &ask(model, preset)).unwrap();
        assert!(note_lines(&plan).is_empty(), "{model}");
    }
}
