#![allow(clippy::unwrap_used, clippy::expect_used)] // a failed unwrap is the test failing
#![cfg_attr(test, allow(clippy::too_many_lines))] // the catalog fixture is one long literal
#![cfg(unix)]
//! `ib dry-run --effective` as the real binary prints it, and `ib dry-run` as it always did: the
//! effective form is the command of a daemon start behind the inference gateway, as far as it is
//! known without a daemon (the private port, the metrics flag, no staging transport option), and
//! plain `dry-run` is the command as the catalog wrote it. Every run is against a temporary
//! catalog, a control socket path nothing listens on and a `PATH` of one fake `secret-tool`; no
//! model, daemon or keyring is touched.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

mod common;

use common::tempdir::TempDir;

/// What one run of `ib` left behind.
struct Outcome {
    stdout: String,
    stderr: String,
    code: Option<i32>,
}

struct Workspace {
    dir: TempDir,
}

impl Workspace {
    /// A catalog with a llama.cpp model that listens on all interfaces and names a credential,
    /// and a vLLM model, plus a `secret-tool` that records what it is asked for. The threads are
    /// pinned in the row so the line does not depend on the machine's CPU count.
    fn new() -> Self {
        let dir = TempDir::new("cli-dry-run-effective");
        dir.write("primary.gguf", "weights");
        let root = dir.path().display().to_string();
        dir.write(
            "catalog.toml",
            format!(
                r#"
[settings]
default_model = "primary"
fallback_model = "primary"
default_preset = "balanced"
default_port = 18081
model_dir = {root:?}
prompt_cache = false

[backends.llama-cpp]
kind = "llama-cpp"
program = "{root}/missing-server"

[backends.vllm]
kind = "vllm"
program = "{root}/missing-vllm"

[presets.balanced]
args = []

[presets.tp]
args = ["--tensor-parallel-size", "2"]

[[models]]
key = "primary"
file = "primary.gguf"
alias = "primary"
purpose = "test"
context = 4096
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
hint = "test"
args = ["--host", "0.0.0.0", "-ngl", "99", "-t", "4", "-tb", "4"]
env = ["HF_TOKEN=@credential:hf-token", "CUDA_DEVICE_ORDER=PCI_BUS_ID"]

[[models]]
key = "served"
file = "unused.gguf"
model_ref = "example/model"
alias = "served"
purpose = "test"
context = 4096
quant = "Q4"
kv = "auto"
backend = "vllm"
backend_kind = "vllm"
hint = "test"
args = []
"#
            ),
        );
        let bin = dir.join("bin");
        fs::create_dir_all(&bin).unwrap();
        let tool = bin.join("secret-tool");
        fs::write(
            &tool,
            format!("#!/bin/sh\necho \"$5\" >> '{root}/asked'\nexit 1\n"),
        )
        .unwrap();
        fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
        Self { dir }
    }

    fn root(&self) -> String {
        self.dir.path().display().to_string()
    }

    /// What the fake `secret-tool` was asked for.
    fn asked_for(&self) -> String {
        fs::read_to_string(self.dir.join("asked")).unwrap_or_default()
    }

    /// `ib --config <the catalog> args...` in an environment that holds nothing but the fake
    /// `PATH`, a home inside the workspace and a control socket path that nothing listens on.
    fn run(&self, args: &[&str]) -> Outcome {
        let output = Command::new(env!("CARGO_BIN_EXE_ib"))
            .env_clear()
            .env("PATH", self.dir.join("bin"))
            .env("HOME", self.dir.path())
            .env("INFERENCE_BRAIN_SOCKET", self.dir.join("none.sock"))
            .current_dir(self.dir.path())
            .arg("--config")
            .arg(self.dir.join("catalog.toml"))
            .args(args)
            .output()
            .unwrap();
        Outcome {
            stdout: String::from_utf8(output.stdout).unwrap(),
            stderr: String::from_utf8(output.stderr).unwrap(),
            code: output.status.code(),
        }
    }

    /// A run that printed one line and nothing else.
    fn line(&self, args: &[&str]) -> String {
        let outcome = self.run(args);
        assert_eq!(outcome.code, Some(0), "{args:?}: {}", outcome.stderr);
        assert_eq!(outcome.stderr, "", "{args:?}");
        outcome.stdout.strip_suffix('\n').unwrap().to_owned()
    }

    /// A refused run: nothing on stdout, `error: <message>` on stderr, exit code 1.
    fn assert_refused(&self, args: &[&str], message: &str) {
        let outcome = self.run(args);
        assert_eq!(outcome.stdout, "", "{args:?}");
        assert_eq!(outcome.stderr, format!("error: {message}\n"), "{args:?}");
        assert_eq!(outcome.code, Some(1), "{args:?}");
    }
}

/// The marker and the other variable of the llama.cpp model, as the line starts.
const ENV_WORDS: &str = "HF_TOKEN='@credential:hf-token' CUDA_DEVICE_ORDER=PCI_BUS_ID";

#[test]
fn dry_run_without_effective_is_unchanged() {
    let workspace = Workspace::new();
    let root = workspace.root();

    assert_eq!(
        workspace.line(&["dry-run", "primary"]),
        format!(
            "{ENV_WORDS} {root}/missing-server -m {root}/primary.gguf --alias primary -c 4096 \
             --host 0.0.0.0 -ngl 99 -t 4 -tb 4 --port 18081"
        )
    );
    assert_eq!(
        workspace.line(&["dry-run", "--port", "9000", "served"]),
        format!(
            "{root}/missing-vllm serve example/model --host 127.0.0.1 --port 9000 \
             --served-model-name served --max-model-len 4096"
        )
    );
}

#[test]
fn dry_run_effective_prints_the_gateway_form() {
    let workspace = Workspace::new();
    let root = workspace.root();

    // The gateway gives the engine the port `(public - 1 + 10000) mod 65535 + 1`: the row's
    // `--host 0.0.0.0` is gone, the host is the loopback and `--metrics` stands once before them.
    assert_eq!(
        workspace.line(&["dry-run", "--effective", "primary"]),
        format!(
            "{ENV_WORDS} {root}/missing-server -m {root}/primary.gguf --alias primary -c 4096 \
             -ngl 99 -t 4 -tb 4 --metrics --host 127.0.0.1 --port 28081"
        )
    );
    // The flag is read wherever it stands, like the other options of the command.
    assert_eq!(
        workspace.line(&["dry-run", "--port", "9000", "primary", "--effective"]),
        format!(
            "{ENV_WORDS} {root}/missing-server -m {root}/primary.gguf --alias primary -c 4096 \
             -ngl 99 -t 4 -tb 4 --metrics --host 127.0.0.1 --port 19000"
        )
    );
    // An engine without a metrics flag only gets its private port.
    assert_eq!(
        workspace.line(&["dry-run", "--effective", "--port", "9000", "served"]),
        format!(
            "{root}/missing-vllm serve example/model --served-model-name served \
             --max-model-len 4096 --host 127.0.0.1 --port 19000"
        )
    );
}

#[test]
fn effective_without_dry_run_is_refused_with_a_typed_error() {
    let workspace = Workspace::new();

    // Before anything is looked up, resolved or started: even a missing model comes second.
    for args in [
        &["launch", "--effective", "primary"][..],
        &["launch", "primary", "--effective"],
        &["launch", "--effective"],
    ] {
        workspace.assert_refused(args, "--effective only applies to dry-run");
    }
    // A port the gateway cannot publish has its own refusal.
    workspace.assert_refused(
        &["dry-run", "--effective", "--port", "0", "primary"],
        "public inference port must be nonzero",
    );
    // What a plain dry run refuses, the effective one refuses in the same words.
    workspace.assert_refused(
        &["dry-run", "--effective", "nothere"],
        "unknown model: nothere",
    );
}

#[test]
fn effective_leaves_credential_markers_unresolved() {
    let workspace = Workspace::new();

    let line = workspace.line(&["dry-run", "--effective", "primary"]);

    assert!(line.starts_with(&format!("{ENV_WORDS} ")), "{line}");
    assert_eq!(workspace.asked_for(), "", "no credential is read");
}

#[test]
fn effective_prints_the_notes_of_the_launch_once_on_stderr() {
    let workspace = Workspace::new();
    let root = workspace.root();

    // vLLM does not pass a preset's argument on: the note is the dry run's, once, and stdout stays
    // the command line.
    let output = workspace.run(&[
        "dry-run",
        "--effective",
        "--preset",
        "tp",
        "--port",
        "9000",
        "served",
    ]);
    assert_eq!(output.code, Some(0), "{}", output.stderr);
    assert_eq!(
        output.stdout,
        format!(
            "{root}/missing-vllm serve example/model --served-model-name served \
             --max-model-len 4096 --host 127.0.0.1 --port 19000\n"
        )
    );
    assert_eq!(
        output.stderr,
        "note: preset `tp` argument `--tensor-parallel-size` is ignored by vLLM \
         (set it in the row's `args`)\n"
    );
    let plain = workspace.run(&["dry-run", "--preset", "tp", "--port", "9000", "served"]);
    assert_eq!(
        plain.stderr, output.stderr,
        "the same note as the plain dry run"
    );
}
