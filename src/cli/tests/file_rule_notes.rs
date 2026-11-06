//! The `note:` lines of the rules that need a fact of the model file (R-02, R-10): `ib dry-run`,
//! `ib dry-run --effective` and `ib launch` print them from the plan they resolved, after the
//! notes of its precedence, each naming the numbers of the file, and the plan keeps the finding.
//! The lines are a pure function of the plan and the artifact; the streams themselves are checked
//! against the real binary in `tests/file_rule_notes.rs`.
use crate::cli::launch::{effective_plan, file_rule_lines, note_lines, preview};
use crate::config::{Config, parse_config};
use crate::launch::LaunchRequest;
use crate::testkit::gguf::Gguf;
use crate::testkit::{TempDir, isolate_cache_dirs};

fn fixture(temp: &TempDir, head: u64, args: &[&str]) -> Config {
    let mut config = parse_config(include_str!("../../../tests/fixtures/catalog.toml")).unwrap();
    config.settings.model_dir = temp.join("models");
    isolate_cache_dirs(&mut config, temp);
    let model = config
        .models
        .iter_mut()
        .find(|model| model.key == "llama-test")
        .unwrap();
    model.args = args.iter().map(ToString::to_string).collect();
    temp.write(
        std::path::Path::new("models").join(&model.file),
        Gguf::new()
            .number("qwen35.attention.key_length", head)
            .number("qwen35.attention.value_length", head)
            .bytes(),
    );
    config
}

fn ask() -> LaunchRequest {
    LaunchRequest {
        model: "llama-test".into(),
        preset: "balanced".into(),
        port: None,
        extra_args: Vec::new(),
    }
}

#[test]
fn a_dry_run_plan_notes_the_head_its_cache_block_does_not_divide() {
    let temp = TempDir::new("cli-file-rule-notes");
    let config = fixture(&temp, 80, &["-ctk", "q8_0"]);
    let mut plan = preview(&config, &ask()).unwrap();

    assert!(note_lines(&plan).is_empty(), "no precedence note here");
    assert_eq!(
        file_rule_lines(&mut plan),
        ["note: R-02: head size 80 is not a multiple of q8_0's block of 32"]
    );
    assert_eq!(plan.knobs().findings.len(), 1, "the plan keeps the finding");
}

#[test]
fn the_effective_plan_of_a_dry_run_notes_it_too() {
    let temp = TempDir::new("cli-file-rule-notes-effective");
    let config = fixture(&temp, 80, &["-ctv", "q4_0"]);
    let mut plan = effective_plan(&config, &ask()).unwrap();

    assert_eq!(
        file_rule_lines(&mut plan),
        ["note: R-02: head size 80 is not a multiple of q4_0's block of 32"]
    );
}

#[test]
fn a_plan_whose_file_says_nothing_has_no_file_rule_line() {
    let temp = TempDir::new("cli-file-rule-notes-quiet");
    // The head fits its block; and a launch that states no cache type is not read at all.
    let fitting = fixture(&temp, 128, &["-ctk", "q8_0"]);
    assert!(file_rule_lines(&mut preview(&fitting, &ask()).unwrap()).is_empty());
    let quiet = fixture(&temp, 80, &[]);
    assert!(file_rule_lines(&mut preview(&quiet, &ask()).unwrap()).is_empty());
}
