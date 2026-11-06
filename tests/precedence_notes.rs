#![allow(clippy::unwrap_used, clippy::expect_used)] // a failed unwrap is the test failing
#![cfg(unix)]
//! The notes a launch leaves for the user, as the real binary prints them: `ib dry-run` keeps the
//! command line alone on stdout and puts each `note:` on stderr, and `ib doctor` leaves its text
//! as it was and adds the notes of the launches it validated on stderr. A preset argument that the
//! vLLM adapter ignores is the note under test. Nothing starts a model or a daemon.

use std::fs;
use std::process::{Command, Output};

mod common;

use common::tempdir::TempDir;

const NOTE: &str = "preset `fast` argument `--tensor-parallel-size` is ignored by vLLM (set it in the row's `args`)";

struct Workspace {
    dir: TempDir,
}

impl Workspace {
    fn new() -> Self {
        let dir = TempDir::new("precedence-notes");
        let catalog = format!(
            r#"
[settings]
default_model = "vllm-test"
fallback_model = "vllm-test"
default_preset = "fast"
default_port = 18081
model_dir = {dir:?}
prompt_cache = false

[backends.vllm]
kind = "vllm"
program = "/bin/true"

[presets.fast]
args = ["--tensor-parallel-size", "2", "-c", "6000"]

[presets.plain]
args = ["-c", "6000"]

[[models]]
key = "vllm-test"
file = "unused.gguf"
model_ref = "example/model"
alias = "vllm-test"
purpose = "test"
context = 4096
quant = "Q4"
kv = "auto"
backend = "vllm"
backend_kind = "vllm"
hint = "test"
args = []
"#,
            dir = dir.path().display()
        );
        fs::write(dir.join("catalog.toml"), catalog).unwrap();
        Self { dir }
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_ib"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .arg("--config")
            .arg(self.dir.join("catalog.toml"))
            .args(args)
            .output()
            .unwrap()
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

const LINE: &str = "/bin/true serve example/model --host 127.0.0.1 --port 8081 \
                    --served-model-name vllm-test --max-model-len 6000\n";

#[test]
fn dry_run_prints_notes_on_stderr_and_the_command_on_stdout() {
    let workspace = Workspace::new();
    let output = workspace.run(&["dry-run", "vllm-test", "--preset", "fast", "--port", "8081"]);
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), LINE);
    assert_eq!(text(&output.stderr), format!("note: {NOTE}\n"));
}

#[test]
fn a_request_that_sets_the_context_itself_is_named_in_the_note_with_its_spelling() {
    let workspace = Workspace::new();
    let output = workspace.run(&[
        "dry-run",
        "vllm-test",
        "--preset",
        "fast",
        "--port",
        "8081",
        "--max_model_len",
        "512",
    ]);
    assert!(output.status.success(), "{}", text(&output.stderr));
    // The adapter's default comes first, the request's own value is the last and the one used.
    assert_eq!(
        text(&output.stdout),
        format!("{} --max_model_len 512\n", LINE.trim_end())
    );
    assert_eq!(
        text(&output.stderr),
        format!(
            "note: {NOTE}\nnote: preset `fast` argument `-c` is not used: \
             the row or the request sets `--max_model_len` itself\n"
        )
    );
}

#[test]
fn a_preset_with_nothing_to_ignore_prints_no_note() {
    let workspace = Workspace::new();
    let output = workspace.run(&[
        "dry-run",
        "vllm-test",
        "--preset",
        "plain",
        "--port",
        "8081",
    ]);
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), LINE);
    assert_eq!(text(&output.stderr), "");
}

#[test]
fn doctor_keeps_its_text_and_prints_the_notes_of_the_validated_launches_on_stderr() {
    let workspace = Workspace::new();
    let output = workspace.run(&["doctor"]);
    assert!(output.status.success(), "{}", text(&output.stderr));
    let report = text(&output.stdout);
    assert!(
        report.contains("  required_launches_valid=true\n"),
        "{report}"
    );
    assert!(!report.contains("note:"), "{report}");
    assert_eq!(
        text(&output.stderr),
        format!("note: model vllm-test: {NOTE}\n")
    );
}

#[test]
fn doctor_inventory_validates_no_launch_and_prints_no_note() {
    let workspace = Workspace::new();
    let output = workspace.run(&["doctor", "--inventory"]);
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(!text(&output.stdout).contains("required_launches_valid"));
    assert_eq!(text(&output.stderr), "");
}
