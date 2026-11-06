//! The security review of Task 13 proved, end to end, that a secret left the machine in the
//! diagnostic package: five lines written to `logs/raw/model-stderr.jsonl` in the format the daemon
//! writes (`raw_logs::raw_line_dto`) were all in the archive, because every canary of the first
//! tests sat in the one spelling the scrubber knew. These tests run the real export on the
//! reviewer's lines and on the other sources the package reads, and say what the default package
//! holds and what only an explicit choice adds.
use super::ProductError;
use super::diagnostics_tests::{Asked, Fixture, Setup, answers, home, names, part, whole};
use crate::platform::fs::injection::observe_staged;
use crate::testkit::entry_names;
use serde_json::{Value, json};

/// The reviewer's canaries, one per spelling class.
const GLUED: &str = "ib_probe_glued";
const QUOTED: &str = "ib_probe_quoted";
const USERINFO: &str = "ib_probe_userinfo";
const QUERY: &str = "ib_probe_query";
const TAB: &str = "ib_probe_tab";
const FIVE: [&str; 5] = [GLUED, QUOTED, USERINFO, QUERY, TAB];

/// One record of `raw/model-stderr.jsonl`, written the way the daemon writes it.
fn raw_record(timestamp_ms: u64, text: &str) -> String {
    json!({
        "timestamp_ms": timestamp_ms,
        "role": "model",
        "stream": "stderr",
        "model": "alpha",
        "pid": 7,
        "text": text,
    })
    .to_string()
}

/// The five lines of the review, as the backend printed them.
fn the_five_lines() -> String {
    let texts = [
        format!("HF_TOKEN={GLUED}"),
        format!("Authorization: \"Bearer {QUOTED}\""),
        format!("GET https://user:{USERINFO}@example.com/m.gguf"),
        format!("GET https://example.com/m.gguf?token={QUERY}"),
        format!("--api-key\t{TAB}"),
    ];
    texts
        .iter()
        .zip(1..)
        .map(|(text, at)| raw_record(at, text))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

/// A package of `fixture` with the logs the person chose to include.
fn package_with_logs(fixture: &Fixture, name: &str) -> Vec<u8> {
    fixture.package(Asked::LOGS, name).1
}

#[test]
fn the_reviewers_five_log_lines_do_not_reach_the_archive() {
    let fixture = Fixture::new("leak-five");
    fixture
        .tmp
        .write("app/logs/raw/model-stderr.jsonl", the_five_lines());

    let bytes = package_with_logs(&fixture, "out");

    let package = whole(&bytes);
    let raw = String::from_utf8_lossy(&bytes);
    for canary in FIVE {
        assert!(!package.contains(canary), "{canary} is in the package");
        assert!(!raw.contains(canary), "{canary} is in the archive bytes");
    }
    // The removal is the scrubber's work, not an empty source: the records are still there.
    let log = part(&bytes, "logs/raw/model-stderr.jsonl");
    assert_eq!(log.lines().count(), 5, "{log}");
    for line in log.lines() {
        let record: Value = serde_json::from_str(line).expect("a record is still a JSON line");
        assert_eq!(record["pid"], json!(7), "{line}");
        assert_eq!(record["stream"], json!("stderr"), "{line}");
    }
}

/// `routes` with the body of `route` replaced.
fn with_route(mut routes: Vec<(String, String)>, route: &str, body: &str) -> Vec<(String, String)> {
    for entry in &mut routes {
        if entry.0 == route {
            body.clone_into(&mut entry.1);
        }
    }
    routes
}

#[test]
fn the_default_package_holds_typed_data_only() {
    let fixture = Fixture::new("leak-default");
    fixture
        .tmp
        .write("app/logs/raw/model-stderr.jsonl", the_five_lines());

    let (_destination, bytes) = fixture.package(Asked::default(), "out");

    let listed = names(&bytes);
    let expected: Vec<&str> = vec![
        "configuration.json",
        "doctor.json",
        "gateway.json",
        "hardware.json",
        "manifest.json",
        "metadata.json",
        "models.json",
        "status.json",
    ];
    assert_eq!(
        listed.iter().map(String::as_str).collect::<Vec<_>>(),
        expected
    );
    assert!(
        !fixture.routes().contains(&"/requests".into()),
        "the history is not read: {:?}",
        fixture.routes()
    );
    let raw = String::from_utf8_lossy(&bytes);
    for canary in FIVE {
        assert!(!raw.contains(canary), "{canary} is in a default package");
    }
}

#[test]
fn logs_are_included_only_when_asked_and_then_scrubbed() {
    let fixture = Fixture::new("leak-logs-opt-in");
    fixture
        .tmp
        .write("app/logs/raw/model-stderr.jsonl", the_five_lines());

    let (_destination, with_logs) = fixture.package(Asked::LOGS, "out");

    let listed = names(&with_logs);
    assert!(listed.contains("logs/model.log"), "{listed:?}");
    assert!(listed.contains("logs/raw/model-stderr.jsonl"), "{listed:?}");
    let manifest: Value = serde_json::from_str(&part(&with_logs, "manifest.json")).unwrap();
    assert_eq!(manifest["logs"], json!(true));
    let package = whole(&with_logs);
    for canary in FIVE {
        assert!(!package.contains(canary), "{canary} is in the logs part");
    }
    assert!(part(&with_logs, "logs/model.log").contains("HF_TOKEN=[removed]"));
}

#[test]
fn the_message_and_the_manifest_promise_a_best_effort_and_nothing_more() {
    let fixture = Fixture::new("leak-wording");
    let dir = fixture.tmp.join("out");
    std::fs::create_dir(&dir).unwrap();

    let (result, message) = fixture.run(&dir.join("d.zip"), Asked::default()).unwrap();

    assert!(message.contains("best-effort"), "{message}");
    assert!(
        message.contains("Review the package before you share it"),
        "{message}"
    );
    assert!(
        !message.contains("secrets, tokens and the home directory are removed"),
        "no absolute promise: {message}"
    );
    assert_eq!(result["logs"], json!(false));
    let manifest: Value = serde_json::from_str(&part(
        &std::fs::read(dir.join("d.zip")).unwrap(),
        "manifest.json",
    ))
    .unwrap();
    assert!(manifest["notice"].as_str().unwrap().contains("best-effort"));
    assert!(
        !manifest["not_covered"].as_array().unwrap().is_empty(),
        "the manifest says what the scrubber does not cover"
    );
    assert_eq!(manifest["logs"], json!(false));
    assert_eq!(manifest["schema"], json!(3));
}

#[test]
fn a_secret_in_a_typed_source_does_not_reach_the_package() {
    let canary = "ib_typed_source_value";
    let routes = with_route(
        answers(&home()),
        "/status",
        &format!(
            r#"{{"state":"running","model":"alpha","last_event":"launch failed: env HF_TOKEN={canary} rejected","log_dir":"{}/logs"}}"#,
            home()
        ),
    );
    let routes = with_route(
        routes,
        "/requests",
        &format!(
            r#"{{"requests":[{{"id":1,"timestamp_ms":1,"method":"GET","path":"/models?limit=1&token={canary}","status":200,"duration_ms":1}},
               {{"id":2,"timestamp_ms":2,"method":"GET","path":"https://user:{canary}@h.example/x?sig={canary}","status":200,"duration_ms":1}}],"truncated":false}}"#
        ),
    );
    let fixture = Fixture::with_setup(
        "leak-typed",
        Setup {
            answers: Some(routes),
            ..Setup::standard()
        },
    );

    let (_destination, bytes) = fixture.package(Asked::HISTORY, "out");

    let package = whole(&bytes);
    assert!(!package.contains(canary), "{package}");
    assert!(
        part(&bytes, "status.json").contains("launch failed"),
        "the rest of the line stays"
    );
    assert!(part(&bytes, "request-history.json").contains("/models?limit=1"));
}

/// A catalog the real doctor accepts, whose model is fetched by a reference that carries a
/// credential in its user info and in its query.
fn reference_catalog() -> String {
    r#"
[settings]
default_model = "alpha"
default_preset = "balanced"
default_port = 8081
model_dir = "/home/someone/models"

[backends.vllm]
kind = "vllm"
program = "/bin/true"

[presets.balanced]
args = []

[[models]]
key = "alpha"
display_name = "Alpha"
file = "alpha"
model_ref = "https://user:ib_ref_userinfo@h.example/alpha?token=ib_ref_query"
alias = "a1"
purpose = "test"
context = 4096
quant = "bf16"
kv = "backend-default"
backend = "vllm"
backend_kind = "vllm"
hint = "note"
args = []
"#
    .to_owned()
}

#[test]
fn the_real_doctor_report_names_no_model_reference() {
    let fixture = Fixture::with_setup(
        "leak-doctor",
        Setup {
            answers: None,
            validator: super::testkit_validator(),
            catalog: reference_catalog(),
        },
    );

    let (_destination, bytes) = fixture.package(Asked::default(), "out");

    let doctor = part(&bytes, "doctor.json");
    assert!(
        doctor.contains("backend=vllm") && doctor.contains("source=[removed]"),
        "the real doctor ran and its source word is closed: {doctor}"
    );
    let package = whole(&bytes);
    for canary in ["ib_ref_userinfo", "ib_ref_query", "h.example/alpha"] {
        assert!(!package.contains(canary), "{canary} is in the package");
    }
}

#[test]
fn the_configuration_part_is_a_typed_view_of_the_catalog_and_not_a_copy_of_it() {
    let catalog = r#"
[settings]
default_model = "alpha"
default_preset = "balanced"
default_port = 8081
model_dir = "/home/someone/models"
gateway_auth = "token"
gateway_allowed_hosts = ["ib-private-host.example"]
future_key = "ib_future_value"

[[settings.pre_start_hooks]]
name = "voice"
url = "http://127.0.0.1:8765/api?ib_hook_value=1"
timeout_ms = 5000

[future_table.inner]
note = "ib_future_table_value"

[backends.llama-cpp]
kind = "llama-cpp"
program = "/home/someone/runtimes/llama/llama-server"
runtime_dir = "/home/someone/runtimes/llama"

[presets.balanced]
args = ["--auth", "ib_preset_value", "-c", "4096"]

[[models]]
key = "alpha"
display_name = "ib display name"
file = "/home/someone/models/alpha.gguf"
alias = "a1"
purpose = "ib purpose text"
context = 4096
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "ib hint text"
args = ["--private-key=ib_arg_value", "-ngl", "99"]
env = ["CUDA_DEVICE_ORDER=PCI_BUS_ID"]
"#;
    let fixture = Fixture::with_setup(
        "leak-catalog",
        Setup {
            answers: None,
            catalog: catalog.to_owned(),
            ..Setup::standard()
        },
    );

    let (_destination, bytes) = fixture.package(Asked::default(), "out");

    let text = part(&bytes, "configuration.json");
    for kept in [
        "\"key\": \"alpha\"",
        "\"context\": 4096",
        "\"model_dir\": \"models\"",
        "\"gateway_auth\": \"token\"",
        "-ngl",
        "\"file\": \"alpha.gguf\"",
    ] {
        assert!(text.contains(kept), "{kept} is kept: {text}");
    }
    for left_out in [
        "ib display name",
        "ib purpose text",
        "ib hint text",
        "ib-private-host",
        "ib_future_value",
        "ib_future_table_value",
        "ib_hook_value",
        "CUDA_DEVICE_ORDER",
        "runtime_dir",
        "ib_preset_value",
        "ib_arg_value",
        "/home/someone",
        "future_key",
        "future_table",
        "pre_start_hooks",
    ] {
        assert!(
            !text.contains(left_out),
            "{left_out} is not in the package: {text}"
        );
    }
    assert!(
        !bytes.is_empty() && !names(&bytes).contains("catalog.toml"),
        "the default package holds no copy of the catalog"
    );
    let view: Value = serde_json::from_str(&text).unwrap();
    assert!(
        view["fields_left_out"]
            .as_u64()
            .is_some_and(|count| count >= 7),
        "the fields it did not copy are counted, never named: {text}"
    );
}

#[test]
fn a_long_log_is_read_by_its_tail_and_invalid_bytes_do_not_drop_it() {
    let fixture = Fixture::new("leak-big-log");
    let mut big: Vec<u8> = Vec::new();
    for line in 0..300_000u32 {
        big.extend_from_slice(format!("line {line}\n").as_bytes());
        if line == 5 || line == 299_990 {
            big.extend_from_slice(b"bad \xff byte\n");
        }
    }
    big.extend_from_slice(b"HF_TOKEN=ib_big_log_value\n");
    fixture.tmp.write("app/logs/big.log", &big);
    fixture.tmp.write(
        "app/logs/binary.log",
        b"before \xff after HF_TOKEN=ib_binary_value\n",
    );

    let (_destination, bytes) = fixture.package(Asked::LOGS, "out");

    let big = part(&bytes, "logs/big.log");
    assert!(
        big.starts_with("... the earlier part of this file was not read ..."),
        "{}",
        &big[..80]
    );
    assert!(big.contains("line 299999"), "the end of the file is there");
    assert!(!big.contains("line 5\n"), "the beginning is not");
    assert!(
        big.len() < 600 * 1024,
        "a part stays under its cap: {}",
        big.len()
    );
    let binary = part(&bytes, "logs/binary.log");
    assert!(
        binary.contains("before"),
        "a file with an invalid byte is kept: {binary:?}"
    );
    let package = whole(&bytes);
    assert!(!package.contains("ib_big_log_value") && !package.contains("ib_binary_value"));
}

#[test]
fn a_file_that_appears_while_the_archive_is_staged_is_not_replaced() {
    let fixture = Fixture::new("leak-race");
    let dir = fixture.tmp.join("out");
    std::fs::create_dir(&dir).unwrap();
    let destination = dir.join("diagnostics.zip");
    let target = destination.clone();
    let folder = dir.clone();
    // Only the archive's own temporary file is staged beside the destination; the job's state is
    // written elsewhere and must not trigger the late file.
    let _injection = observe_staged(move |staged| {
        if staged.parent() == Some(folder.as_path()) {
            std::fs::write(&target, b"someone else's file").unwrap();
        }
    });

    let error = fixture.run(&destination, Asked::default()).unwrap_err();

    assert!(
        matches!(error, ProductError::ExportExists { .. }),
        "{error}"
    );
    assert_eq!(std::fs::read(&destination).unwrap(), b"someone else's file");
    assert_eq!(
        entry_names(&dir),
        ["diagnostics.zip"],
        "no temporary file is left"
    );
}

#[test]
fn a_destination_that_is_not_a_zip_file_is_refused_before_anything_is_written() {
    let fixture = Fixture::new("leak-zip");
    let dir = fixture.tmp.join("out");
    std::fs::create_dir(&dir).unwrap();

    for name in [
        "diagnostics",
        "diagnostics.txt",
        "diagnostics.zip.bak",
        ".bashrc",
    ] {
        let error = fixture.run(&dir.join(name), Asked::default()).unwrap_err();
        assert!(
            matches!(error, ProductError::DiagnosticsNeedZip { .. }),
            "{name}: {error}"
        );
    }
    assert!(entry_names(&dir).is_empty(), "nothing was written");
    fixture
        .run(&dir.join("UPPER.ZIP"), Asked::default())
        .unwrap();
}

#[test]
fn the_window_says_the_same_sentence_as_the_package() {
    const WINDOW: &str = include_str!("../../../desktop/ui/src/api/diagnostics.ts");
    assert!(
        WINDOW.contains(super::diagnostics::NOTICE),
        "desktop/ui/src/api/diagnostics.ts holds the notice word for word"
    );
}
