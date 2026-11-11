#![allow(clippy::unwrap_used, clippy::expect_used)] // a failed unwrap is the test failing

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

mod common;

use common::tempdir::TempDir;

fn backend_program() -> &'static str {
    if cfg!(windows) {
        env!("CARGO_BIN_EXE_ib")
    } else {
        "/bin/true"
    }
}

struct Fixture {
    dir: TempDir,
    config_path: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = TempDir::new("doctor");
        fs::write(dir.join("primary.gguf"), b"weights").unwrap();
        fs::write(dir.join("safe.gguf"), b"weights").unwrap();
        let mut input = format!(
            r#"
[settings]
default_model = "primary"
fallback_model = "safe"
default_preset = "balanced"
default_port = 18081
model_dir = {dir:?}

[backends.llama-cpp]
kind = "llama-cpp"
program = {program:?}
"#,
            dir = dir.path().display(),
            program = backend_program(),
        );
        for key in ["primary", "safe", "optional"] {
            input.push_str(&format!(
                r#"
[[models]]
key = "{key}"
file = "{key}.gguf"
alias = "{key}"
purpose = "test"
context = 4096
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
hint = "test"
args = []
"#
            ));
        }
        let config_path = dir.join("catalog.toml");
        fs::write(&config_path, input).unwrap();
        Self { dir, config_path }
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_ib"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .args(["--config", self.config_path.to_str().unwrap(), "doctor"])
            .args(args)
            .output()
            .unwrap()
    }
}

// Native launch calls the real host PPD when enabled. Exercise this unrelated
// cache fallback in the explicitly guard-disabled suite; guarded lifecycle/cache
// behavior uses injected providers in supervisor/tests/host_performance.rs.
#[cfg(all(unix, not(feature = "host-performance")))]
#[test]
fn direct_launch_keeps_serving_when_the_optional_cache_directory_is_invalid() {
    let fixture = Fixture::new();
    let cache = fixture.dir.join("not-a-directory");
    fs::write(&cache, "preserve this file").unwrap();
    let input = fs::read_to_string(&fixture.config_path)
        .unwrap()
        .replace(
            "[settings]",
            &format!("[settings]\nprompt_cache_dir = {:?}", cache.display()),
        )
        .replace("/bin/true", "/bin/echo");
    fs::write(&fixture.config_path, input).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_ib"))
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .arg("--config")
        .arg(&fixture.config_path)
        .args(["launch", "primary", "--temp", "0.5"])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(String::from_utf8_lossy(&result.stderr).contains("prompt cache unavailable"));
    let output = String::from_utf8_lossy(&result.stdout);
    assert!(!output.contains("--slot-save-path"));
    assert!(output.contains("--temp 0.5"));
    assert_eq!(fs::read_to_string(cache).unwrap(), "preserve this file");
}

#[test]
fn doctor_fails_for_unavailable_default_or_independent_fallback() {
    for key in ["primary", "safe"] {
        let fixture = Fixture::new();
        fs::remove_file(fixture.dir.join(format!("{key}.gguf"))).unwrap();
        let result = fixture.run(&[]);
        assert!(!result.status.success(), "doctor accepted missing {key}");
        assert!(String::from_utf8_lossy(&result.stderr).contains(key));
    }
}

#[test]
fn doctor_ignores_uninstalled_optional_projectors_until_strictly_requested() {
    let fixture = Fixture::new();
    let input = fs::read_to_string(&fixture.config_path).unwrap().replace(
        "key = \"optional\"",
        "key = \"optional\"\nmmproj = \"missing-projector.gguf\"",
    );
    fs::write(&fixture.config_path, input).unwrap();
    assert!(fixture.run(&[]).status.success());
    assert!(!fixture.run(&["--strict"]).status.success());
}

#[test]
fn doctor_validates_requested_model_even_when_default_and_fallback_are_available() {
    let fixture = Fixture::new();
    assert!(!fixture.run(&["optional"]).status.success());
    assert!(fixture.run(&["primary"]).status.success());
}

#[test]
fn doctor_inventory_is_informational_even_with_missing_required_weights() {
    let fixture = Fixture::new();
    fs::remove_file(fixture.dir.join("primary.gguf")).unwrap();
    let result = fixture.run(&["--inventory"]);
    assert!(result.status.success());
    assert!(String::from_utf8_lossy(&result.stdout).contains("artifact_available=false"));
}

#[test]
fn doctor_rejects_unknown_or_conflicting_options() {
    let fixture = Fixture::new();
    for args in [
        &["--strcit"][..],
        &["--strict", "--inventory"],
        &["primary", "safe"],
        &["unknown-model"],
    ] {
        assert!(!fixture.run(args).status.success(), "accepted {args:?}");
    }
}

#[test]
fn doctor_rejects_nonexecutable_backend_and_missing_required_projector() {
    let program = format!("program = {:?}", backend_program());
    for replacement in [
        (program.as_str(), "program = \"/definitely-missing/server\""),
        (
            "key = \"primary\"",
            "key = \"primary\"\nmmproj = \"missing.gguf\"",
        ),
    ] {
        let fixture = Fixture::new();
        let input = fs::read_to_string(&fixture.config_path)
            .unwrap()
            .replace(replacement.0, replacement.1);
        fs::write(&fixture.config_path, input).unwrap();
        assert!(!fixture.run(&[]).status.success());
    }
}

#[test]
fn doctor_checks_effective_artifacts_from_model_and_preset_arguments() {
    for option in [
        "--model",
        "--mmproj",
        "--model-draft",
        "--chat-template-file",
    ] {
        for preset in [false, true] {
            let fixture = Fixture::new();
            let missing = fixture.dir.join("missing-asset");
            let args = format!("args = [{option:?}, {:?}]", missing.display().to_string());
            let input = fs::read_to_string(&fixture.config_path).unwrap();
            let input = if preset {
                format!("{input}\n[presets.balanced]\n{args}\n")
            } else {
                input.replacen("args = []", &args, 1)
            };
            fs::write(&fixture.config_path, input).unwrap();
            let result = fixture.run(&[]);
            assert!(
                !result.status.success(),
                "accepted missing {option}, preset={preset}"
            );
            assert!(String::from_utf8_lossy(&result.stderr).contains("missing-asset"));
        }
    }
}
