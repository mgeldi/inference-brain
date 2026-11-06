#![allow(clippy::unwrap_used, clippy::expect_used)] // a failed unwrap is the test failing
#![cfg(unix)]
//! The rules that need a fact of the model file (R-02, R-10), as the real binary reports them:
//! `ib dry-run`, `ib dry-run --effective` and `ib doctor` put one `note:` on stderr for each rule
//! the launch breaks, naming the numbers of the file, and leave stdout (the command line) as it
//! was. A launch whose file says nothing, or whose rules cannot fire, prints no note. The model
//! files are synthetic GGUF documents; nothing starts a model or a daemon.

use std::fs;
use std::process::{Command, Output};

mod common;

use common::tempdir::TempDir;

/// A GGUF document of unsigned 64-bit integers, one per key, and no tensors.
fn gguf(fields: &[(&str, u64)]) -> Vec<u8> {
    let mut bytes = b"GGUF".to_vec();
    bytes.extend_from_slice(&3u32.to_le_bytes());
    bytes.extend_from_slice(&0u64.to_le_bytes());
    bytes.extend_from_slice(&u64::try_from(fields.len()).unwrap().to_le_bytes());
    for (key, value) in fields {
        bytes.extend_from_slice(&u64::try_from(key.len()).unwrap().to_le_bytes());
        bytes.extend_from_slice(key.as_bytes());
        bytes.extend_from_slice(&10u32.to_le_bytes());
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

struct Workspace {
    dir: TempDir,
}

impl Workspace {
    /// A catalog of one llama.cpp row whose artifact is the document `weights` and whose raw
    /// arguments are `args`.
    fn new(weights: &[u8], args: &str) -> Self {
        let dir = TempDir::new("file-rule-notes");
        fs::write(dir.join("test.gguf"), weights).unwrap();
        fs::write(
            dir.join("mtp-head.gguf"),
            gguf(&[("qwen35.nextn_predict_layers", 4)]),
        )
        .unwrap();
        let catalog = format!(
            r#"
[settings]
default_model = "llama-test"
fallback_model = "llama-test"
default_preset = "fast"
default_port = 18081
model_dir = {dir:?}
prompt_cache = false

[backends.llama-cpp]
kind = "llama-cpp"
program = "/bin/true"

[presets.fast]
args = []

[[models]]
key = "llama-test"
file = "test.gguf"
alias = "llama-test"
purpose = "test"
context = 4096
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = {args}
"#,
            dir = dir.path().display()
        );
        fs::write(dir.join("catalog.toml"), catalog).unwrap();
        // The thread counts are host settings; pinned, the command does not depend on the cores
        // of the machine that runs the test.
        fs::write(
            dir.join("inference-brain.local.toml"),
            "[settings]\nthreads = 15\nthreads_batch = 15\n",
        )
        .unwrap();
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

const OFFENDING_HEAD: &[(&str, u64)] = &[
    ("qwen35.attention.key_length", 80),
    ("qwen35.attention.value_length", 128),
];
const R02: &str = "note: R-02: head size 80 is not a multiple of q8_0's block of 32\n";
const R10: &str = "note: R-10: the file states no `nextn_predict_layers` and its tensors hold no `blk.N.nextn.*` head\n";

#[test]
fn dry_run_notes_a_head_the_cache_block_does_not_divide_and_prints_the_same_command() {
    let workspace = Workspace::new(&gguf(OFFENDING_HEAD), r#"["-ctk", "q8_0"]"#);

    let output = workspace.run(&["dry-run", "llama-test", "--port", "8081"]);

    assert!(output.status.success(), "{}", text(&output.stderr));
    let dir = workspace.dir.path().display();
    assert_eq!(
        text(&output.stdout),
        format!(
            "/bin/true -m {dir}/test.gguf --alias llama-test -c 4096 -ctk q8_0 \
             -t 15 -tb 15 --port 8081\n"
        )
    );
    assert_eq!(text(&output.stderr), R02);
}

#[test]
fn dry_run_effective_notes_it_too_once() {
    let workspace = Workspace::new(&gguf(OFFENDING_HEAD), r#"["-ctk", "q8_0"]"#);

    let output = workspace.run(&["dry-run", "--effective", "llama-test", "--port", "8081"]);

    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(text(&output.stderr), R02);
}

#[test]
fn a_head_that_fits_prints_nothing_on_stderr() {
    let fitting = gguf(&[
        ("qwen35.attention.key_length", 128),
        ("qwen35.attention.value_length", 128),
    ]);
    let workspace = Workspace::new(&fitting, r#"["-ctk", "q8_0"]"#);

    let output = workspace.run(&["dry-run", "llama-test", "--port", "8081"]);

    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(text(&output.stderr), "");
}

#[test]
fn a_file_that_is_not_a_gguf_prints_nothing_on_stderr() {
    let workspace = Workspace::new(
        b"weights",
        r#"["-ctk", "q8_0", "--spec-type", "draft-mtp"]"#,
    );

    let output = workspace.run(&["dry-run", "llama-test", "--port", "8081"]);

    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(text(&output.stderr), "");
}

#[test]
fn a_launch_of_mtp_notes_a_main_file_without_the_head_unless_a_draft_file_brings_it() {
    let main = gguf(&[("qwen35.attention.key_length", 128)]);
    let workspace = Workspace::new(&main, r#"["--spec-type", "ngram-mod,draft-mtp"]"#);
    let output = workspace.run(&["dry-run", "llama-test", "--port", "8081"]);
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(text(&output.stderr), R10);

    // The head file beside the main file: the head is loaded from it.
    let dir = workspace.dir.path().display();
    let output = workspace.run(&[
        "dry-run",
        "llama-test",
        "--port",
        "8081",
        "-md",
        &format!("{dir}/mtp-head.gguf"),
    ]);
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(text(&output.stderr), "");
}

#[test]
fn doctor_notes_the_row_by_its_model() {
    let workspace = Workspace::new(&gguf(OFFENDING_HEAD), r#"["-ctk", "q8_0"]"#);

    let output = workspace.run(&["doctor", "--inventory"]);

    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stderr),
        "note: model llama-test: R-02: head size 80 is not a multiple of q8_0's block of 32\n"
    );
}
