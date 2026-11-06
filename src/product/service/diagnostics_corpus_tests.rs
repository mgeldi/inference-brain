//! The security review of Task 13 (fix round 1) ran a corpus of planted secrets through the real
//! export and found 29 of 202 free-text canaries, 14 of 55 JSON lines and 20 of 41 typed-source
//! canaries still in the archive, and a catalog error that quoted the line it could not parse.
//! This module is that probe made permanent: the same corpus, the same real `ExportDiagnostics`
//! action, the same fixture (a fake daemon, a product root, the real `InProcessValidator` where
//! the doctor is the subject), run for the default package and for the logs the person chose.
//!
//! A canary is a word that exists only as a planted secret (`qz001k`); a leak is a canary that
//! is in any part of the archive. Every test first checks that what it planted is in the source
//! it reads (a log keeps its 200-line tail, so a corpus is cut into files below that), so no test
//! passes because a source was empty or cut away. The lines the package documents as not covered
//! are not in the corpus; see `cases`.
mod cases;

use self::cases::{Case, JSON_LINES, TEXT};
use super::ProductService;
use super::diagnostics_tests::{Asked, Fixture, Setup, answers, entries, home, part};
use crate::product::types::ToolAvailability;
use crate::sync::LockExt;
use serde_json::{Value, json};
use std::path::PathBuf;

/// The lines of one corpus file: far below the tail the package keeps, so no planted line is cut.
const CHUNK: usize = 100;

/// One record of `raw/*.jsonl` as the daemon writes it.
fn raw_record(at: u64, text: &str) -> String {
    json!({"timestamp_ms": at, "role": "model", "stream": "stderr", "model": "alpha", "pid": 7, "text": text})
        .to_string()
}

/// The parts of the archive that hold `canary`, each with the first line it is on.
fn found_in(bytes: &[u8], canary: &str) -> Vec<(String, String)> {
    entries(bytes)
        .into_iter()
        .filter(|(_, text)| text.contains(canary))
        .map(|(name, text)| {
            let line = text.lines().find(|line| line.contains(canary));
            (name, line.unwrap_or_default().chars().take(200).collect())
        })
        .collect()
}

/// The words of `canaries` that are in a part whose name starts with `prefix` (any part for "").
fn leaks_of(label: &str, bytes: &[u8], canaries: &[&str], prefix: &str) -> Vec<String> {
    let mut found = Vec::new();
    for canary in canaries {
        for (name, line) in found_in(bytes, canary) {
            if name.starts_with(prefix) {
                found.push(format!("[{label}] {canary} in {name}: {line}"));
            }
        }
    }
    found
}

/// The canaries of `cases` that are in a part whose name starts with `prefix` (any part for "").
fn leaks(label: &str, bytes: &[u8], cases: &[Case], prefix: &str) -> Vec<String> {
    cases
        .iter()
        .flat_map(|(id, _, canaries)| leaks_of(&format!("{label} {id}"), bytes, canaries, prefix))
        .collect()
}

fn assert_no_leaks(found: &[String]) {
    assert!(
        found.is_empty(),
        "{} leaks:\n{}",
        found.len(),
        found.join("\n")
    );
}

/// The part `name` holds the `lines` planted in it: the corpus reached the archive.
fn assert_planted(bytes: &[u8], name: &str, lines: usize) {
    let text = part(bytes, name);
    assert_eq!(
        text.lines().count(),
        lines,
        "{name} holds what was planted: {text}"
    );
}

/// `cases` written as plain files `logs/<stem>-<n>.log` and as raw records `logs/raw/<stem>-<n>.jsonl`.
fn plant_text(fixture: &Fixture, stem: &str, cases: &[Case]) {
    for (n, chunk) in cases.chunks(CHUNK).enumerate() {
        let plain: String = chunk
            .iter()
            .map(|(_, line, _)| format!("{line}\n"))
            .collect();
        fixture
            .tmp
            .write(format!("app/logs/{stem}-{n}.log"), &plain);
        let records: String = chunk
            .iter()
            .zip(1..)
            .map(|((_, line, _), at)| raw_record(at, line) + "\n")
            .collect();
        fixture
            .tmp
            .write(format!("app/logs/raw/{stem}-{n}.jsonl"), &records);
    }
}

fn assert_text_planted(bytes: &[u8], stem: &str, cases: &[Case]) {
    for (n, chunk) in cases.chunks(CHUNK).enumerate() {
        assert_planted(bytes, &format!("logs/{stem}-{n}.log"), chunk.len());
        assert_planted(bytes, &format!("logs/raw/{stem}-{n}.jsonl"), chunk.len());
    }
}

#[test]
fn no_canary_of_the_text_corpus_survives_in_the_logs_the_person_chose() {
    let fixture = Fixture::new("corpus-text");
    plant_text(&fixture, "text", TEXT);

    let (_default, default) = fixture.package(Asked::default(), "out-default");
    let (_logs, opt_in) = fixture.package(Asked::LOGS, "out-logs");

    assert_text_planted(&opt_in, "text", TEXT);
    assert_no_leaks(&leaks("default package", &default, TEXT, ""));
    let mut found = leaks("plain log", &opt_in, TEXT, "logs/text-");
    found.extend(leaks("raw record", &opt_in, TEXT, "logs/raw/text-"));
    assert_no_leaks(&found);
}

#[test]
fn no_canary_of_the_json_line_corpus_survives_in_the_logs_the_person_chose() {
    let fixture = Fixture::new("corpus-json");
    let lines: String = JSON_LINES
        .iter()
        .map(|(_, line, _)| format!("{line}\n"))
        .collect();
    fixture.tmp.write("app/logs/raw/json-0.jsonl", &lines);

    let (_logs, opt_in) = fixture.package(Asked::LOGS, "out-logs");
    let (_default, default) = fixture.package(Asked::default(), "out-default");

    assert_planted(&opt_in, "logs/raw/json-0.jsonl", JSON_LINES.len());
    assert_no_leaks(&leaks("default package", &default, JSON_LINES, ""));
    assert_no_leaks(&leaks("json line", &opt_in, JSON_LINES, "logs/raw/json-"));
}

/// The lines that name the exporting user's home, in the spellings a log writes it, and the words
/// of the home that may not survive.
fn home_lines(home: &str) -> (Vec<String>, Vec<String>) {
    let escaped = home.replace('/', "\\/");
    let lines = vec![
        format!("loading {home}/models/a.gguf"),
        format!("HOME={home}"),
        format!("cwd=\"{home}\""),
        format!("file://{home}/x.gguf"),
        format!("path \"{escaped}\\/x\""),
        format!("dir {home}/"),
        format!("{home}:/usr/bin"),
        json!({ format!("{home}/models/a.gguf"): 1 }).to_string(),
        raw_record(1, &format!("opened {home}/x")),
    ];
    (lines, vec![home.to_owned(), escaped])
}

#[test]
fn the_home_of_the_exporting_user_is_collapsed_in_every_spelling_a_log_writes_it() {
    let home = home();
    if home.len() < 3 {
        return; // no home worth looking for: the check would match every path
    }
    let (lines, words) = home_lines(&home);
    let fixture = Fixture::new("corpus-home");
    fixture
        .tmp
        .write("app/logs/home-0.log", lines.join("\n") + "\n");

    let (_logs, opt_in) = fixture.package(Asked::LOGS, "out-logs");

    assert_planted(&opt_in, "logs/home-0.log", lines.len());
    let text = part(&opt_in, "logs/home-0.log");
    for word in words {
        assert!(!text.contains(&word), "{word} is in:\n{text}");
    }
}

/// A pretty JSON file longer than the tail the package keeps: its secrets are at the end.
fn pretty_long_json() -> String {
    let padding: Vec<Value> = (0..120).map(|at| json!({"n": at})).collect();
    let document = json!({
        "padding": padding,
        "env": [{"name": "OPENAI_API_KEY", "value": "qz901k"}],
        "args": ["llama-server", "--api-key", "qz902k"],
        "headers": [["X-Custom", "v"], ["Authorization", "Bearer qz903k"]],
    });
    serde_json::to_string_pretty(&document).unwrap()
}

fn pretty_short_json() -> String {
    let document = json!({
        "env": [{"name": "OPENAI_API_KEY", "value": "qz911k"}],
        "args": ["llama-server", "--api-key", "qz912k"],
    });
    serde_json::to_string_pretty(&document).unwrap()
}

#[test]
fn a_pretty_json_log_is_scrubbed_as_a_document_however_long_it_is() {
    const PRETTY: &[Case] = &[
        ("PJ1", "", &["qz901k"]),
        ("PJ2", "", &["qz902k"]),
        ("PJ3", "", &["qz903k"]),
        ("PS1", "", &["qz911k"]),
        ("PS2", "", &["qz912k"]),
    ];
    let fixture = Fixture::new("corpus-pretty");
    fixture
        .tmp
        .write("app/logs/crashes/c1/raw-logs.json", pretty_long_json());
    fixture
        .tmp
        .write("app/logs/crashes/c2/events.json", pretty_short_json());

    let (_logs, opt_in) = fixture.package(Asked::LOGS, "out-logs");

    let long = part(&opt_in, "logs/crashes/c1/raw-logs.json");
    assert!(
        long.contains("earlier lines dropped"),
        "the file is longer than the tail: {long}"
    );
    assert!(
        long.contains("llama-server"),
        "the end of the file is there: {long}"
    );
    assert!(part(&opt_in, "logs/crashes/c2/events.json").contains("llama-server"));
    assert_no_leaks(&leaks("pretty json", &opt_in, PRETTY, "logs/"));
}

/// The body of `GET /status` with free text planted in the fields a person reads.
fn status_body(home: &str) -> String {
    json!({
        "state": "running",
        "model": "alpha",
        "log_dir": format!("{home}/logs"),
        "last_event": "launch: llama-server --api-key qzD01k",
        "lease": {"holders": [{"id": "l1", "holder": "bench", "pid": 1, "reason": "run by curl -u admin:qzD03k", "since_ms": 1}]},
        "configuration": {"generation": 3, "last_error": "TOML parse error at line 7, column 3\n  |\n7 |   qzD04k,\n  |   ^\ninvalid array\nexpected `]`", "pending": false},
        "transition": {"generation": 1, "error": "backend exited: Config { token: Some(\"qzD05k\") }"},
        "degraded": {"lifecycle_worker_panics": 1, "last_panic": "called `Result::unwrap()` on an `Err` value: Error { url: \"https://u:qzD06k@h.example/x\", password: \"qzD07k\" }"},
        "hibernation": {"blocked_reason": "DB_PASSWORD=qzD10k#qzD11k"},
        "approval": {"model": "alpha", "backend": "x"},
    })
    .to_string()
}

/// A catalog with a credential in every place its typed fields could hold one, at every level.
fn typed_catalog() -> String {
    r#"
schema = 2

[settings]
default_model = "alpha"
default_preset = "balanced"
default_port = 8081
model_dir = "/home/someone/models"
gateway_auth = "qzC24k"

[backends.llama-cpp]
kind = "llama-cpp"
program = "/opt/x/llama-server --api-key qzC25k"

[presets.balanced]
args = ["-hft", "qzC03k", "--header", "Authorization: Bearer qzC05k", "--model-url", "https://u:qzC06k@h.example/m.gguf", "-H", "X-Api-Key: qzC09k", "-u", "user:qzC14k", "--api-key-file", "/home/someone/k.txt"]

[roles.coder]
model = "alpha"

[[models]]
key = "alpha"
file = "/home/someone/models/alpha.gguf"
alias = "a1"
served_model_id = "https://u:qzC27k@h.example/srv"
backend = "llama-cpp"
backend_kind = "llama-cpp"
args = ["--draft-url", "https://h.example/d?token=qzC07k", "--hf-token", "qzC04k", "HF_TOKEN=qzC12k", "--api-key", "qzC10k", "--secret", "qzC15k"]
prompt_cache = { token = "qzC30k", pw = "qzC31k" }
capabilities = { api_key = "qzC32k" }
traits = ["password qzC33k"]
task_horizons = { password = "qzC34k" }

[models.profile]
context_per_slot = 4096
api_key = "qzC20k"
pw = "qzC23k"

[models.profile.placement]
offload_rules = ["HF_TOKEN=qzC35k", "blk.0.ffn=CPU"]

[models.profile.speculative]
model = "https://u:qzC21k@h.example/d.gguf"
token = "qzC36k"

[models.profile.sampling]
api_key = "qzC22k"
"#
    .to_owned()
}

/// The routes of the fake daemon with the status, and the gateway, replaced by documents that
/// carry a credential.
fn planted_routes(home: &str) -> Vec<(String, String)> {
    let gateway = r#"{"listening":true,"address":"https://u:qzG01k@0.0.0.0","port":8081,"auth":"qzG02k","lan_exposed":false,"token":"qzG03k"}"#;
    answers(home)
        .into_iter()
        .map(|(route, body)| match route.as_str() {
            "/status" => (route, status_body(home)),
            "/gateway" => (route, gateway.to_owned()),
            _ => (route, body),
        })
        .collect()
}

/// What the typed sources hold that no typed field may carry into the default package.
const TYPED: &[Case] = &[
    ("D01 status.last_event flag", "", &["qzD01k"]),
    ("D03 lease.reason curl -u", "", &["qzD03k"]),
    ("D04 configuration.last_error snippet", "", &["qzD04k"]),
    ("D05 transition.error Some()", "", &["qzD05k"]),
    ("D06 last_panic url", "", &["qzD06k"]),
    ("D07 last_panic Debug password", "", &["qzD07k"]),
    ("D10 blocked_reason DB_PASSWORD", "", &["qzD10k"]),
    ("D11 blocked_reason after #", "", &["qzD11k"]),
    ("G01 gateway address userinfo", "", &["qzG01k"]),
    ("G02 gateway auth value", "", &["qzG02k"]),
    ("G03 gateway token key", "", &["qzG03k"]),
    ("H01 hardware note", "", &["qzH01k"]),
    ("C03 preset -hft", "", &["qzC03k"]),
    ("C04 model --hf-token", "", &["qzC04k"]),
    ("C05 preset header", "", &["qzC05k"]),
    ("C06 preset url userinfo", "", &["qzC06k"]),
    ("C07 model url query", "", &["qzC07k"]),
    ("C09 preset X-Api-Key", "", &["qzC09k"]),
    ("C10 model --api-key", "", &["qzC10k"]),
    ("C12 HF_TOKEN= arg", "", &["qzC12k"]),
    ("C14 -u user:pass", "", &["qzC14k"]),
    ("C15 --secret", "", &["qzC15k"]),
    ("C20 profile.api_key", "", &["qzC20k"]),
    ("C21 profile.speculative.model url", "", &["qzC21k"]),
    ("C22 profile.sampling.api_key", "", &["qzC22k"]),
    ("C23 profile.pw", "", &["qzC23k"]),
    ("C24 settings.gateway_auth value", "", &["qzC24k"]),
    ("C25 backend program", "", &["qzC25k"]),
    ("C27 served_model_id url", "", &["qzC27k"]),
    ("C30 prompt_cache.token", "", &["qzC30k"]),
    ("C31 prompt_cache.pw", "", &["qzC31k"]),
    ("C32 capabilities.api_key", "", &["qzC32k"]),
    ("C33 traits prose", "", &["qzC33k"]),
    ("C34 task_horizons.password", "", &["qzC34k"]),
    ("C35 placement.offload_rules", "", &["qzC35k"]),
    ("C36 profile.speculative.token", "", &["qzC36k"]),
];

/// The service of `fixture` with a hardware note and a tool path that name a credential and the
/// exporting user's home.
fn plant_hardware(service: &ProductService, home: &str) {
    let mut snapshot = service.inner.snapshot.lock_recover();
    snapshot
        .hardware
        .notes
        .push("nvidia-smi: HF_TOKEN qzH01k".into());
    snapshot.hardware.tools.push(ToolAvailability {
        name: "llama-server".into(),
        path: Some(PathBuf::from(format!("{home}/bin/llama-server"))),
    });
}

#[test]
fn no_planted_secret_in_a_typed_source_reaches_the_default_package() {
    let home = home();
    let fixture = Fixture::with_setup(
        "corpus-typed",
        Setup {
            answers: Some(planted_routes(&home)),
            catalog: typed_catalog(),
            ..Setup::standard()
        },
    );
    plant_hardware(&fixture.service, &home);

    let (_default, default) = fixture.package(Asked::default(), "out-default");

    let configuration: Value = serde_json::from_str(&part(&default, "configuration.json")).unwrap();
    assert_eq!(
        configuration["models"][0]["key"],
        json!("alpha"),
        "the typed view is there: {configuration}"
    );
    assert_eq!(
        configuration["models"][0]["profile"]["context_per_slot"],
        json!(4096)
    );
    assert!(part(&default, "status.json").contains("launch: llama-server"));
    assert_no_leaks(&leaks("default package", &default, TYPED, ""));
    if home.len() >= 3 {
        assert_no_leaks(&leaks_of("home", &default, &[home.as_str()], ""));
    }
}

/// A catalog that does not parse: a key pasted without quotes into a multi-line argument list.
const BROKEN: &str = r#"
[settings]
default_model = "alpha"
default_preset = "balanced"
default_port = 8081
model_dir = "/home/someone/models"

[presets.balanced]
args = [
  "--api-key",
  qzB01k,
]
"#;

/// A catalog that parses but is refused by the typed loader: a secret-named unknown key.
const REFUSED: &str = r#"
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
alias = "a1"
purpose = "test"
context = 4096
quant = "bf16"
kv = "backend-default"
backend = "vllm"
backend_kind = "vllm"
hint = "note"
args = []
pw = "qzB02k"
"#;

/// A catalog the loader accepts: the starting point, before a test writes a worse file over it.
const VALID: &str = r#"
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
alias = "a1"
purpose = "test"
context = 4096
quant = "bf16"
kv = "backend-default"
backend = "vllm"
backend_kind = "vllm"
hint = "note"
args = []
"#;

/// The default package of a product root whose catalog file is `text`, checked by the real doctor.
fn package_of_catalog(label: &str, text: &str) -> Vec<u8> {
    let fixture = Fixture::with_setup(
        label,
        Setup {
            answers: None,
            validator: super::testkit_validator(),
            catalog: VALID.to_owned(),
        },
    );
    std::fs::write(&fixture.paths.catalog, text).unwrap();
    fixture.package(Asked::default(), "out-default").1
}

#[test]
fn a_catalog_that_does_not_load_is_never_quoted_in_the_default_package() {
    for (label, text, canary, kind) in [
        ("broken", BROKEN, "qzB01k", "syntax"),
        ("refused", REFUSED, "qzB02k", "schema"),
    ] {
        let bytes = package_of_catalog(&format!("corpus-{label}"), text);

        assert_no_leaks(&leaks_of(label, &bytes, &[canary], ""));
        let doctor: Value = serde_json::from_str(&part(&bytes, "doctor.json")).unwrap();
        assert_eq!(doctor["valid"], json!(false), "{label}: {doctor}");
        assert_eq!(doctor["error"]["kind"], json!(kind), "{label}: {doctor}");
        assert_eq!(
            doctor["error"]["file"],
            json!("catalog"),
            "{label}: {doctor}"
        );
        assert!(
            doctor["error"]["line"]
                .as_u64()
                .is_some_and(|line| line > 0),
            "{label}: {doctor}"
        );
        assert!(
            doctor["error"]["column"]
                .as_u64()
                .is_some_and(|column| column > 0),
            "{label}: {doctor}"
        );
        assert!(
            !part(&bytes, "configuration.json").contains("|"),
            "{label}: no source snippet"
        );
    }
}

/// Words that only look like a plural secret name: the plural of a harmless word (`monkeys`,
/// `keyboards`, `tokenizers`), a count of tokens (`max_tokens`, `prompt_tokens`,
/// `tokens_per_second`), and a `key` that a benign qualifier names (`model_keys`, `public_keys`).
/// A plural rule that redacts these leaves a package nobody can read, so every line here is
/// written to a log and expected back unchanged, in the plain file and in a raw record.
const HARMLESS: &[&str] = &[
    "keyboard = logitech",
    "keyboards: 2",
    "keypad: 0",
    "keyring: default",
    "keyspaces: 12",
    "keystrokes: 4",
    "keys_per_table: 3",
    "tokenizer: tokenizer.json",
    "tokenizers: [llama, gpt2]",
    "tokenization: slow",
    "monkeys: 3",
    "donkeys: 1",
    "turkeys: 0",
    "valleys: green",
    "passages: 5",
    "signers: 6",
    "max_tokens = 4096",
    "max_output_tokens: 2048",
    "prompt_tokens = 800",
    "completion_tokens = 12",
    "output_tokens 512",
    "generated_tokens 900",
    "cached_tokens = 7",
    "n_ctx 4096 and n_tokens 300",
    "tokens_per_second: 31.5",
    "token_count = 12",
    "token_counts: 3",
    "token_id: 7",
    "token_ids: [1, 2]",
    "model_keys: [alpha, beta]",
    "primary_keys = [id]",
    "cache_keys: [k1]",
    "public_keys: [pub]",
    "foreign_keys = [owner]",
    "sort_keys: true",
    "default_keys: [balanced]",
];

#[test]
fn a_harmless_word_that_ends_like_a_plural_secret_name_is_kept_in_the_logs() {
    let fixture = Fixture::new("corpus-harmless");
    let lines: String = HARMLESS.iter().map(|line| format!("{line}\n")).collect();
    fixture.tmp.write("app/logs/harmless-0.log", &lines);
    let records: String = HARMLESS
        .iter()
        .zip(1..)
        .map(|(line, at)| format!("{}\n", raw_record(at, line)))
        .collect();
    fixture.tmp.write("app/logs/raw/harmless-0.jsonl", &records);

    let (_logs, opt_in) = fixture.package(Asked::LOGS, "out-logs");

    assert_planted(&opt_in, "logs/harmless-0.log", HARMLESS.len());
    assert_planted(&opt_in, "logs/raw/harmless-0.jsonl", HARMLESS.len());
    let plain = part(&opt_in, "logs/harmless-0.log");
    let raw = part(&opt_in, "logs/raw/harmless-0.jsonl");
    for line in HARMLESS {
        assert!(
            plain.contains(line),
            "the plain log changed {line}:\n{plain}"
        );
        assert!(raw.contains(line), "the record changed {line}:\n{raw}");
    }
}
