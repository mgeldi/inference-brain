#![allow(clippy::unwrap_used, clippy::expect_used)]
// a failed unwrap is the test failing
// The real `ib launch` runs under the host-performance lease; without the feature that lease
// changes nothing on the machine, as for `tests/performance_runner.rs`.
#![cfg(all(unix, not(feature = "host-performance")))]
//! `@credential:` values of a catalog's `env` reach the backend `ib launch` starts as the secret,
//! and `ib dry-run` prints the command as written without reading any. The real binary runs
//! against a fake backend and a fake `secret-tool` that is the only directory on `PATH`; the real
//! keyring is never reached.
//!
//! It is one test so that nothing else forks while a fixture script is being written.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

mod common;

use common::tempdir::TempDir;

const SECRET: &str = "fake-secret-value";

/// What one run of `ib` left behind.
struct Outcome {
    stdout: String,
    stderr: String,
    code: Option<i32>,
}

/// Writes an executable script, replacing a script of the same name.
fn write_script(path: &Path, body: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let staged = path.with_extension("staged");
    fs::write(&staged, body).unwrap();
    fs::set_permissions(&staged, fs::Permissions::from_mode(0o755)).unwrap();
    fs::rename(&staged, path).unwrap();
}

struct Workspace {
    dir: TempDir,
}

impl Workspace {
    /// A catalog with one model whose environment names the credential `hf-token`, a backend that
    /// writes to `seen` whether it got the secret, and a `secret-tool` that has stored nothing.
    fn new() -> Self {
        let dir = TempDir::new("launch-credentials");
        dir.write("primary.gguf", "weights");
        let root = dir.path().display().to_string();
        write_script(
            &dir.join("bin/llama-server"),
            &format!(
                "#!/bin/sh\nif [ \"$HF_TOKEN\" = '{SECRET}' ]; then echo resolved > '{root}/seen'; else echo \"unresolved\" > '{root}/seen'; fi\n"
            ),
        );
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
program = "{root}/bin/llama-server"

[presets.balanced]
args = []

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
args = []
env = ["HF_TOKEN=@credential:hf-token", "CUDA_DEVICE_ORDER=PCI_BUS_ID"]
"#
            ),
        );
        let workspace = Self { dir };
        workspace.install_secret_tool("exit 1");
        workspace
    }

    /// A `secret-tool` that records the name it was asked for and then runs `answer`.
    fn install_secret_tool(&self, answer: &str) {
        let asked = self.dir.join("asked");
        write_script(
            &self.dir.join("bin/secret-tool"),
            &format!(
                "#!/bin/sh\necho \"$5\" >> '{}'\n{answer}\n",
                asked.display()
            ),
        );
    }

    fn asked_for(&self) -> String {
        fs::read_to_string(self.dir.join("asked")).unwrap_or_default()
    }

    fn seen(&self) -> String {
        fs::read_to_string(self.dir.join("seen")).unwrap_or_default()
    }

    /// `ib --config <the catalog> args...`, in an environment that holds nothing but a `PATH`
    /// of the fake directory alone, a home inside the workspace and a control socket path that
    /// nothing listens on. Nothing but the fakes can be found by name, so a fake that cannot be
    /// run (a `noexec` temporary directory) fails the lookup and never reaches the real keyring.
    fn run(&self, args: &[&str]) -> Outcome {
        let path = self.dir.join("bin");
        let output = Command::new(env!("CARGO_BIN_EXE_ib"))
            .env_clear()
            .env("PATH", path)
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
}

#[test]
fn launch_hands_the_backend_the_secret_and_dry_run_prints_the_marker() {
    let workspace = Workspace::new();

    // The credential is not stored: nothing starts and the error names it, not a value.
    let missing = workspace.run(&["launch", "primary"]);
    assert_eq!(missing.code, Some(1), "{}", missing.stderr);
    assert_eq!(
        missing.stderr,
        "error: credential `hf-token` is missing from the Secret Service keyring\n"
    );
    assert_eq!(
        workspace.seen(),
        "",
        "the backend started without its secret"
    );
    assert_eq!(workspace.asked_for(), "hf-token\n");

    // Stored: the backend sees the secret in place of the marker.
    workspace.install_secret_tool(&format!("printf '%s' {SECRET}"));
    let launched = workspace.run(&["launch", "primary"]);
    assert_eq!(launched.code, Some(0), "{}", launched.stderr);
    assert_eq!(workspace.seen(), "resolved\n");
    assert!(!launched.stdout.contains(SECRET) && !launched.stderr.contains(SECRET));
    assert_eq!(workspace.asked_for(), "hf-token\nhf-token\n");

    // A dry run prints the command as the catalog wrote it and asks the keyring for nothing.
    let dry_run = workspace.run(&["dry-run", "primary"]);
    assert_eq!(dry_run.code, Some(0), "{}", dry_run.stderr);
    assert!(
        dry_run
            .stdout
            .starts_with("HF_TOKEN='@credential:hf-token' CUDA_DEVICE_ORDER=PCI_BUS_ID "),
        "{}",
        dry_run.stdout
    );
    assert!(!dry_run.stdout.contains(SECRET));
    assert_eq!(workspace.asked_for(), "hf-token\nhf-token\n");
}
