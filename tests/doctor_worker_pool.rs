#![allow(clippy::unwrap_used, clippy::expect_used)] // a failed unwrap is the test failing
#![cfg(unix)]
//! The worker-pool rule of `doctor`, checked without a GPU or any weights.
//!
//! The binary is the only public surface (there is no library target for the supervisor), so
//! these tests drive `doctor` against the synthetic `tests/fixtures/slots-catalog.toml` and
//! against small catalogs written to a temporary directory. `/models` rows and request admission
//! are covered by the unit tests in `src/model_slots/mod.rs`.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

mod common;

use common::tempdir::TempDir;

const SLOTS_FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/slots-catalog.toml"
);

fn doctor_with(config: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ib"))
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .args(["--config", config, "doctor"])
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn doctor_inventory_reports_the_slots_of_every_fixture_pool() {
    let output = doctor_with(SLOTS_FIXTURE, &["--inventory"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = |key: &str| {
        stdout
            .lines()
            .find(|line| line.contains(&format!("model {key} worker_pool ")))
            .unwrap_or_else(|| panic!("no worker-pool inventory line for {key}:\n{stdout}"))
            .to_string()
    };
    assert_eq!(
        line("llama-pool-test").trim(),
        "model llama-pool-test worker_pool parallel_slots=4 slot_context=16384 context=65536 worker_pool_rules_valid=true"
    );
    // The shared pool (262,144 over 4 lanes) is capped at the 32,768 request limit.
    assert_eq!(
        line("ninfer-pool-test").trim(),
        "model ninfer-pool-test worker_pool parallel_slots=4 slot_context=32768 context=32768 worker_pool_rules_valid=true"
    );
    // A unified KV pool is a valid pool whose per-slot window is not knowable.
    assert_eq!(
        line("llama-unified-test").trim(),
        "model llama-unified-test worker_pool parallel_slots=4 slot_context=unknown context=65536 worker_pool_rules_valid=true"
    );
    // An entry that is not tagged as a pool gets no worker-pool line.
    assert!(
        !stdout.contains("model strata-single-test worker_pool "),
        "{stdout}"
    );
    assert!(
        !stdout.contains("worker_pool_rules_valid=false"),
        "{stdout}"
    );
    assert!(!stdout.contains("swarm_rules_valid"), "{stdout}");
}

struct Fixture {
    dir: TempDir,
    config_path: PathBuf,
}

impl Fixture {
    /// A small catalog whose default and fallback are healthy, plus the given pool entries.
    fn new(pool_entries: &str) -> Self {
        let dir = TempDir::new("worker-pool");
        fs::write(dir.join("primary.gguf"), b"weights").unwrap();
        let mut input = format!(
            r#"
[settings]
default_model = "primary"
fallback_model = "primary"
default_preset = "balanced"
default_port = 18081
model_dir = {dir:?}

[backends.llama-cpp]
kind = "llama-cpp"
program = "/bin/true"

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
"#,
            dir = dir.path().display()
        );
        input.push_str(pool_entries);
        let config_path = dir.join("catalog.toml");
        fs::write(&config_path, input).unwrap();
        Self { dir, config_path }
    }

    fn doctor(&self, args: &[&str]) -> Output {
        doctor_with(self.config_path.to_str().unwrap(), args)
    }
}

fn pool_entry(key: &str, prompt_cache: &str, args: &str) -> String {
    format!(
        r#"
[[models]]
key = "{key}"
file = "{key}.gguf"
alias = "{key}"
purpose = "test"
context = 65536
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
hint = "test"
preferred_roles = ["swarm"]
{prompt_cache}
args = [{args}]
"#
    )
}

#[test]
fn doctor_accepts_a_well_formed_pool_entry_without_its_weights() {
    let good = pool_entry("good-pool", "prompt_cache = false", "\"--parallel\", \"4\"");
    let fixture = Fixture::new(&good);
    let output = fixture.doctor(&[]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let inventory = fixture.doctor(&["--inventory"]);
    let stdout = String::from_utf8_lossy(&inventory.stdout);
    assert!(
        stdout.contains(
            "model good-pool worker_pool parallel_slots=4 slot_context=16384 context=65536 worker_pool_rules_valid=true"
        ),
        "{stdout}"
    );
}

#[test]
fn doctor_flags_each_way_a_pool_entry_can_go_wrong() {
    let cases = [
        (
            "no-slots",
            pool_entry("bad-pool", "prompt_cache = false", ""),
            "parallel_slots is not explicit",
        ),
        (
            "one-slot",
            pool_entry("bad-pool", "prompt_cache = false", "\"-np\", \"1\""),
            "parallel_slots is 1",
        ),
        (
            "arena",
            pool_entry(
                "bad-pool",
                "prompt_cache = false",
                "\"--parallel\", \"4\", \"--kv-stream-arena-mib\", \"256\"",
            ),
            "--kv-stream-arena-mib",
        ),
        (
            "save-path",
            pool_entry(
                "bad-pool",
                "prompt_cache = false",
                "\"--parallel\", \"4\", \"--slot-save-path\", \"/tmp/slots\"",
            ),
            "--slot-save-path",
        ),
        (
            "cache-on",
            pool_entry("bad-pool", "prompt_cache = true", "\"--parallel\", \"4\""),
            "prompt_cache must be false",
        ),
        (
            "cache-inherited",
            pool_entry("bad-pool", "", "\"--parallel\", \"4\""),
            "prompt_cache must be false",
        ),
    ];
    for (name, entry, expected) in cases {
        let fixture = Fixture::new(&entry);
        for args in [&[][..], &["--strict"][..]] {
            let output = fixture.doctor(args);
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(!output.status.success(), "{name} {args:?} was accepted");
            assert!(
                stderr.contains("bad-pool: worker pool entry:") && stderr.contains(expected),
                "{name} {args:?}: {stderr}"
            );
        }
        // The inventory only reports.
        let inventory = fixture.doctor(&["--inventory"]);
        assert!(inventory.status.success(), "{name}");
        let stdout = String::from_utf8_lossy(&inventory.stdout);
        assert!(
            stdout.contains("worker_pool_rules_valid=false"),
            "{name}: {stdout}"
        );
        assert!(stdout.contains(expected), "{name}: {stdout}");
    }
}

#[test]
fn doctor_holds_only_pool_entries_to_the_worker_pool_rule() {
    // A one-slot entry that is not tagged as a pool is an ordinary worker, not a pool.
    let plain = pool_entry("plain", "prompt_cache = false", "\"--parallel\", \"1\"").replace(
        "preferred_roles = [\"swarm\"]",
        "preferred_roles = [\"scout\"]",
    );
    let fixture = Fixture::new(&plain);
    fs::write(fixture.dir.join("plain.gguf"), b"weights").unwrap();
    assert!(
        fixture.doctor(&["--strict"]).status.success(),
        "a strict doctor checks every weight file, and the worker-pool rule must not apply here"
    );
    let stdout = String::from_utf8_lossy(&fixture.doctor(&["--inventory"]).stdout).into_owned();
    assert!(!stdout.contains(" worker_pool "), "{stdout}");
}
