#![allow(clippy::unwrap_used, clippy::expect_used)] // a failed unwrap is the test failing

use std::fs;
use std::process::Command;

mod common;

use common::tempdir::TempDir;

fn write_config(temp: &TempDir) -> (std::path::PathBuf, std::path::PathBuf) {
    let model_dir = temp.join("models");
    let artifact = model_dir.join("model.ftw");
    fs::create_dir_all(&artifact).unwrap();
    let config_path = temp.join("models.toml");
    fs::write(
        &config_path,
        format!(
            r#"
[settings]
default_model = "freetoken-test"
default_preset = "balanced"
default_port = 18081
model_dir = {model_dir:?}

[backends.freetoken]
kind = "freetoken"
program = "/bin/true"

[presets.balanced]
args = []

[[models]]
key = "freetoken-test"
file = "model.ftw"
alias = "freetoken-test"
served_model_id = "inference-brain"
purpose = "test"
context = 262144
quant = "NVFP4 FTW b12x"
kv = "native"
backend = "FreeToken"
backend_kind = "freetoken"
backend_runtime = "freetoken"
hint = "test"
prompt_cache = false
args = []
"#,
            model_dir = model_dir.display()
        ),
    )
    .unwrap();
    (config_path, artifact)
}

fn doctor(config_path: &std::path::Path) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_ib"))
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .args([
            "--config",
            config_path.to_str().unwrap(),
            "doctor",
            "--inventory",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "doctor failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn doctor_reports_freetoken_directory_artifact_truthfully() {
    let temp = TempDir::new("freetoken-integration");
    let (config_path, artifact) = write_config(&temp);

    let directory_output = doctor(&config_path);
    assert!(directory_output.contains("artifact_kind=directory"));
    assert!(directory_output.contains("artifact_available=true"));
    assert!(directory_output.contains("local_directory=true"));

    fs::remove_dir(&artifact).unwrap();
    fs::write(&artifact, b"wrong artifact shape").unwrap();
    let file_output = doctor(&config_path);
    assert!(file_output.contains("artifact_kind=directory"));
    assert!(file_output.contains("artifact_available=false"));
    assert!(file_output.contains("local_directory=false"));
}
