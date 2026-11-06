#![allow(clippy::unwrap_used, clippy::expect_used)] // a failed unwrap is the test failing
#![cfg(unix)]
//! llama.cpp drops arguments of its sources (a context option, the row's output length and batch
//! sizes under a preset, the options a mode sets) and its adapter knows each drop as a precedence
//! note. None of them is output: the behaviour register lists only vLLM's ignored preset
//! arguments, so `ib dry-run`, `ib launch` and `ib doctor` print what they always printed and
//! nothing on stderr. Nothing starts a model or a daemon.

use std::fs;
use std::process::{Command, Output};

mod common;

use common::tempdir::TempDir;

struct Workspace {
    dir: TempDir,
}

impl Workspace {
    fn new() -> Self {
        let dir = TempDir::new("llama-notes");
        fs::write(dir.join("test.gguf"), b"weights").unwrap();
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
args = ["--temp", "0.5", "-c", "6000"]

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
args = ["-c", "100", "-n", "1", "-b", "2", "-ub", "3", "--top-k", "20"]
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

#[test]
fn dry_run_prints_the_command_it_always_printed_and_nothing_on_stderr() {
    let workspace = Workspace::new();
    // The row's `-c`, `-n`, `-b` and `-ub` go (a preset has arguments), the preset's `--temp`
    // and `-c` go (the request sets its own), and the request's `-c` is the one that counts.
    let output = workspace.run(&[
        "dry-run",
        "llama-test",
        "--preset",
        "fast",
        "--port",
        "8081",
        "--temp",
        "0.2",
        "-c",
        "8192",
    ]);

    assert!(output.status.success(), "{}", text(&output.stderr));
    let dir = workspace.dir.path().display();
    assert_eq!(
        text(&output.stdout),
        format!(
            "/bin/true -m {dir}/test.gguf --alias llama-test -c 8192 --top-k 20 \
             -t 15 -tb 15 --port 8081 --temp 0.2\n"
        )
    );
    assert_eq!(text(&output.stderr), "");
}

#[test]
fn doctor_validates_the_launch_and_prints_no_note_for_llama_cpp() {
    let workspace = Workspace::new();

    let output = workspace.run(&["doctor"]);

    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(text(&output.stdout).contains("  required_launches_valid=true\n"));
    assert_eq!(text(&output.stderr), "");
}
