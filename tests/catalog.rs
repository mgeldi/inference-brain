#![allow(clippy::unwrap_used, clippy::expect_used)] // a failed unwrap is the test failing

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn starter_command(command: &str) -> Output {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    Command::new(env!("CARGO_BIN_EXE_ib"))
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .current_dir(std::env::temp_dir())
        .args([
            "--config",
            root.join("inference-brain.models.toml").to_str().unwrap(),
            command,
        ])
        .args((command == "dry-run").then_some("default"))
        .output()
        .unwrap()
}

fn stdout(output: Output) -> String {
    assert!(
        output.status.success(),
        "starter CLI failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn starter_catalog_loads_without_local_paths_or_installed_weights() {
    let listing = stdout(starter_command("models"));
    assert_eq!(listing.lines().count(), 1);
    assert!(listing.starts_with("example-gguf\texample.gguf\t"));
    assert!(listing.contains("ctx=8192"));
}

#[test]
fn starter_dry_run_resolves_paths_relative_to_catalog_without_spawning() {
    let preview = stdout(starter_command("dry-run"));
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    assert!(
        preview.contains(
            root.join("runtimes/llama-cpp/bin/llama-server")
                .to_str()
                .unwrap()
        )
    );
    assert!(preview.contains(root.join("models").join("example.gguf").to_str().unwrap()));
    assert!(preview.contains("--alias default"));
    assert!(preview.contains("-c 8192"));
    assert!(!preview.contains("--slot-save-path"));
}

#[test]
fn every_optional_backend_example_parses_and_builds_without_launching() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    for (backend, command_marker) in [
        ("vllm", "runtimes/vllm/bin/vllm"),
        ("ninfer", "ninfer-serve"),
        ("freetoken", "freetoken.cli"),
        ("strata", "serve/server.py"),
        ("edge0", "serve --model"),
    ] {
        let catalog = root.join(format!("examples/{backend}.models.toml"));
        let key = format!("example-{backend}");
        for action in ["models", "dry-run"] {
            let output = Command::new(env!("CARGO_BIN_EXE_ib"))
                .env_clear()
                .env("PATH", "/usr/bin:/bin")
                .current_dir(std::env::temp_dir())
                .args(["--config", catalog.to_str().unwrap(), action])
                .args((action == "dry-run").then_some(key.as_str()))
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{backend} {action}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            let text = String::from_utf8(output.stdout).unwrap();
            if action == "models" {
                assert_eq!(text.lines().count(), 1, "{backend}");
                assert!(text.starts_with(&format!("{key}\t")));
            } else {
                assert!(
                    text.contains(command_marker),
                    "{backend}: unexpected backend command"
                );
            }
        }
    }
}
