//! The crash read on a synthetic log directory: the folder rule (a sibling, a `..` walk, the log
//! directory itself, the `crashes` folder itself, a symbolic link planted under `crashes`), the
//! 2 MiB bound on `raw-logs.json`, the line filter and the 20-line cap on a document written by
//! this crate's own log writer and on a hand-built one, and the words for a folder, a file or a
//! document that is not there. Nothing here starts a process: the subject is a file read, so the
//! module is a plain `#[cfg(test)]` and only the symbolic-link case is `#[cfg(unix)]`.

use super::crash::{CrashSummary, LIMIT, LINES, SIGNALS, crash_summary};
use crate::desktop::error::DesktopError;
use crate::raw_logs::{LogRole, LogSource, LogStream, RawLogStore};
use crate::testkit::TempDir;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// The bundle folder's name, in the shape the Supervisor writes.
const BUNDLE: &str = "1762000000000-fixture-model-pid4242";
/// A routine line of a backend's standard error, which must never show.
const ROUTINE: &str = "load_backend: loaded CPU backend from /usr/lib/llama/libggml-cpu.so";
/// The backend's trouble line the rule's ` E ` word is about.
const TROUBLE: &str = " E a line of the backend's standard error";
/// The bound in the bytes a test can count in: the same size as `crash::LIMIT`, which the test that
/// reads a file of exactly the bound checks, so a bound moved in the module shows up as a failure.
const BOUND: usize = 2 * 1024 * 1024;

/// A log directory in a `TempDir`, with one crash folder holding `raw-logs.json` with `body`.
fn logs_with(body: &str) -> (TempDir, PathBuf, PathBuf) {
    let temp = TempDir::new("crash");
    let log_dir = temp.join("logs");
    let folder = log_dir.join("crashes").join(BUNDLE);
    temp.write(format!("logs/crashes/{BUNDLE}/raw-logs.json"), body);
    (temp, log_dir, folder)
}

/// The `/logs` document of the streams `streams`, as `RawLogSnapshot::json` writes it.
fn document(streams: &Value) -> String {
    json!({
        "streams": streams,
        "persistence": { "status": "disabled", "error": null, "failed_writes": 0 },
        "truncated": false,
        "dropped_lines": 0
    })
    .to_string()
}

/// One stream of the document: its role, its stream, and its lines as the writer spells them.
fn stream(role: &str, stream: &str, lines: &[&str]) -> Value {
    json!({
        "role": role,
        "stream": stream,
        "lines": lines
            .iter()
            .map(|text| json!({
                "timestamp_ms": 1_762_000_000_000u64,
                "role": role,
                "stream": stream,
                "model": "fixture-model",
                "pid": 4242,
                "text": text
            }))
            .collect::<Vec<_>>()
    })
}

/// The same document as `body`, padded with a `filler` string to exactly `length` bytes. `body`
/// ends with `}`, which is where the key goes in.
fn padded_to(body: &str, length: usize) -> String {
    let filler = "x".repeat(length - body.len() - 12);
    format!(
        "{},\"filler\":\"{filler}\"}}",
        body.strip_suffix('}').expect("a JSON document ends with }")
    )
}

fn is_refusal(error: &DesktopError, action: &str) -> bool {
    matches!(
        error,
        DesktopError::Refused { action: named, .. } if *named == action
    )
}

#[test]
fn a_folder_that_is_not_below_the_log_directorys_crashes_folder_is_refused() {
    let body = document(&json!([stream("model", "stderr", &[TROUBLE])]));
    let (temp, log_dir, folder) = logs_with(&body);
    let ok = crash_summary(&log_dir, &folder).expect("the folder the log directory names is read");
    assert_eq!(
        ok.lines,
        ["E a line of the backend's standard error"],
        "{ok:?}"
    );

    // A folder of the person's own, with the very same document in it, beside the log directory.
    let sibling = temp.join("elsewhere/crashes").join(BUNDLE);
    temp.write(format!("elsewhere/crashes/{BUNDLE}/raw-logs.json"), &body);
    // A folder of the log directory, beside its `crashes` folder.
    let beside = log_dir.join("bundle").join(BUNDLE);
    temp.write(format!("logs/bundle/{BUNDLE}/raw-logs.json"), &body);
    // The same folder, reached with a `..` out of the `crashes` folder.
    let walk = log_dir.join("crashes/../bundle").join(BUNDLE);

    for (what, path) in [
        ("the log directory itself", log_dir.clone()),
        ("the crashes folder itself", log_dir.join("crashes")),
        ("a folder outside the log directory", sibling),
        ("a folder beside the crashes folder", beside),
        ("a path that walks out with `..`", walk),
        ("a log document, not a folder", folder.join("raw-logs.json")),
    ] {
        let error =
            crash_summary(&log_dir, &path).expect_err(&format!("{what} is refused: {path:?}"));
        assert!(is_refusal(&error, "crash_summary"), "{what}: {error}");
    }

    // A path the window resolved somewhere else is not a crash folder of this install either.
    let relative = Path::new("logs/crashes").join(BUNDLE);
    let error = crash_summary(&log_dir, &relative).expect_err("a relative path is refused");
    assert!(is_refusal(&error, "crash_summary"), "{error}");
}

#[cfg(unix)]
#[test]
fn a_symbolic_link_planted_under_the_crashes_folder_is_refused() {
    // The door the open of a folder uses: named here, where the link exists, so a build with no
    // symbolic links does not carry an import it never calls.
    use super::crash::crash_folder;

    let body = document(&json!([stream("model", "stderr", &[TROUBLE])]));
    let (temp, log_dir, _) = logs_with(&body);
    // A folder of the person's own, with a crash document in it, reached through a link that the
    // product's own `crashes` folder carries.
    let outside = temp.join("private/crashes").join(BUNDLE);
    temp.write(format!("private/crashes/{BUNDLE}/raw-logs.json"), &body);
    let planted = log_dir.join("crashes/planted-bundle");
    std::os::unix::fs::symlink(&outside, &planted).expect("the test plants a symbolic link");

    let error =
        crash_summary(&log_dir, &planted).expect_err("a link out of the log directory is refused");
    assert!(is_refusal(&error, "crash_summary"), "{error}");
    // The open of a folder goes through the same door, so it refuses the same path.
    let error = crash_folder(&log_dir, &planted, "open_crash_folder")
        .expect_err("the open refuses the link too");
    assert!(is_refusal(&error, "open_crash_folder"), "{error}");
}

#[test]
fn a_raw_logs_document_bigger_than_the_bound_is_refused_and_never_read_in_part() {
    let big = json!({ "streams": [], "filler": "x".repeat(BOUND) }).to_string();
    assert!(
        big.len() > BOUND,
        "the test's document is past the bound: {}",
        big.len()
    );
    let (_temp, log_dir, folder) = logs_with(&big);

    let error = crash_summary(&log_dir, &folder).expect_err("a document past 2 MiB is refused");
    assert!(is_refusal(&error, "crash_summary"), "{error}");
    assert!(
        !error.to_string().contains('x'),
        "the document's content is not in the words: {error}"
    );
}

#[test]
fn a_document_of_exactly_the_bound_is_read() {
    let body = document(&json!([stream("model", "stderr", &[TROUBLE])]));
    assert_eq!(
        u64::try_from(BOUND),
        Ok(LIMIT),
        "the test counts the bound the module sets"
    );
    let padded = padded_to(&body, BOUND);
    assert_eq!(padded.len(), BOUND, "the test hits the bound");
    let (_temp, log_dir, folder) = logs_with(&padded);

    let summary =
        crash_summary(&log_dir, &folder).expect("a file of exactly the bound is within it");
    assert_eq!(
        summary.lines,
        ["E a line of the backend's standard error"],
        "{summary:?}"
    );
}

#[test]
fn the_last_twenty_lines_of_trouble_come_back_in_the_files_order() {
    // Twenty-five trouble lines of the backend's standard error, oldest first, each naming its
    // place, with a routine line between them, which must never show.
    let trouble: Vec<String> = (1..=25)
        .map(|index| format!("2026-11-01T0{index:02}:00:00Z E the trouble of line {index:02}"))
        .collect();
    let mut lines: Vec<&str> = Vec::new();
    for line in &trouble {
        lines.push(ROUTINE);
        lines.push(line);
    }
    let body = document(&json!([stream("model", "stderr", &lines)]));
    let (_temp, log_dir, folder) = logs_with(&body);

    let summary = crash_summary(&log_dir, &folder).expect("the folder is read");
    assert_eq!(summary.lines.len(), LINES, "{:#?}", summary.lines);
    assert_eq!(
        summary.lines.first().map(String::as_str),
        Some(trouble[trouble.len() - LINES].as_str()),
        "the first of the twenty is the oldest of the last twenty, in the file's order"
    );
    assert_eq!(
        summary.lines.last().map(String::as_str),
        Some(trouble[trouble.len() - 1].as_str()),
        "the newest line of the file is the last of the answer"
    );
    assert_eq!(
        summary.path,
        folder.display().to_string(),
        "the folder comes back as the window gave it"
    );
}

#[test]
fn every_word_that_makes_a_line_of_trouble_shows_and_a_routine_line_does_not() {
    let shown = [
        "2026-11-01T02:00:00Z E gguf_fill_tensor: layer 12 is not in the file",
        "2026-11-01T02:00:01Z W load_backend: the build has no such symbol",
        "ggml_backend_cuda: the request asks for more memory, error code 2",
        "Error: the model file cannot be mapped",
        "llama_model_load: loading the tensors failed after 12 layers",
        "main: exiting because of error",
        "Traceback (most recent call last): the launcher stopped",
        "thread 'main' panicked at src/lib.rs:42:21",
    ];
    let routine = [
        ROUTINE,
        "init: built with cc 15 for x86_64-linux-gnu",
        "server: listening on 127.0.0.1:8080, 8 slots",
        "slot launch_slot_: id 0 | task 0 | processed prompt",
        "",
    ];
    let mut lines: Vec<&str> = routine.to_vec();
    lines.extend(shown);
    let body = document(&json!([stream("model", "stderr", &lines)]));
    let (_temp, log_dir, folder) = logs_with(&body);

    let summary = crash_summary(&log_dir, &folder).expect("the folder is read");
    assert_eq!(summary.lines, shown.to_vec(), "{:#?}", summary.lines);
    for word in SIGNALS {
        assert!(
            summary.lines.iter().any(|line| line.contains(word)),
            "the word `{word}` of the rule has no case here"
        );
    }
    for line in routine.iter().filter(|line| !line.is_empty()) {
        assert!(
            !summary.lines.iter().any(|kept| kept.as_str() == *line),
            "a routine line shows: {line}"
        );
    }
}

/// Basalt 0.11.0 states why it does not start on its standard output, where 0.4.1 used its standard
/// error: the reason shows whichever stream an engine takes, and the lines of both read in time.
#[test]
fn both_streams_of_the_model_show_in_the_order_of_time_and_the_sidecar_never_does() {
    let reason = "[server] error: qwen did not load: --max-context 32768 needs 4301 MiB, 1057 MiB available; lower --max-context";
    let mut later = stream("model", "stdout", &[reason, "[server] stopped"]);
    later["lines"][0]["timestamp_ms"] = json!(1_762_000_000_002u64);
    let body = document(&json!([
        later,
        stream("model", "stderr", &[" W a line of the standard error"]),
        stream(
            "approval",
            "stderr",
            &["thread 'main' panicked in the sidecar"]
        ),
        stream("approval", "stdout", &["exiting, the sidecar"]),
    ]));
    let (_temp, log_dir, folder) = logs_with(&body);

    let summary = crash_summary(&log_dir, &folder).expect("the folder is read");
    assert_eq!(
        summary.lines,
        ["W a line of the standard error", reason],
        "{summary:?}"
    );
}

#[test]
fn a_document_the_product_wrote_is_read_as_its_own_writer_orders_it() {
    // The crate's own log writer, the one `write_crash_bundle` calls for `raw-logs.json`: the
    // lines of a stream are in the file oldest first, and only the backend's own lines show.
    let mut store = RawLogStore::new(64);
    for (role, stream, text) in [
        (
            LogRole::Model,
            LogStream::Stdout,
            "a routine line of the standard output",
        ),
        (LogRole::Model, LogStream::Stderr, ROUTINE),
        (
            LogRole::Model,
            LogStream::Stderr,
            "2026-11-01T02:00:02Z E gguf_fill_tensor: layer 12 does not contain MTP layers",
        ),
        (LogRole::Model, LogStream::Stderr, TROUBLE),
        (
            LogRole::Model,
            LogStream::Stderr,
            "load_backend: no backend answered",
        ),
        (
            LogRole::Model,
            LogStream::Stderr,
            "main: exiting because of error",
        ),
        (
            LogRole::Approval,
            LogStream::Stderr,
            " W the sidecar's own warning",
        ),
    ] {
        store.record(
            LogSource {
                role,
                stream,
                model: "fixture-model".to_owned(),
                pid: None,
            },
            text,
        );
    }
    let json = store.snapshot().json();
    let temp = TempDir::new("crash-bundle");
    let log_dir = temp.join("logs");
    let folder = log_dir.join("crashes").join(BUNDLE);
    temp.write(format!("logs/crashes/{BUNDLE}/raw-logs.json"), &json);

    let summary = crash_summary(&log_dir, &folder)
        .expect("the bundle of the product's own writer reads back");
    assert_eq!(
        summary.lines,
        [
            "2026-11-01T02:00:02Z E gguf_fill_tensor: layer 12 does not contain MTP layers",
            "E a line of the backend's standard error",
            "main: exiting because of error"
        ],
        "the document, in the order its writer put it: {json}"
    );
}

#[test]
fn a_missing_folder_a_missing_file_and_a_document_that_is_not_one_are_words() {
    let temp = TempDir::new("crash");
    let log_dir = temp.join("logs");
    temp.write("logs/keep", b"x");
    temp.write("logs/crashes/empty-bundle/metadata.json", b"{}");
    let folder = log_dir.join("crashes").join(BUNDLE);

    for (what, path) in [
        ("a folder that is not there", folder.clone()),
        (
            "a folder with no raw-logs.json",
            temp.join("logs/crashes/empty-bundle"),
        ),
        ("nothing at the path at all", temp.join("nowhere")),
    ] {
        let error = crash_summary(&log_dir, &path).expect_err(&format!("{what} is refused"));
        assert!(is_refusal(&error, "crash_summary"), "{what}: {error}");
    }

    for (what, body) in [
        ("not JSON at all", "{ not a document".to_owned()),
        ("a document with no streams", json!({ "persistence": null }).to_string()),
        ("streams that is not a list", json!({ "streams": "stderr" }).to_string()),
        (
            "lines that are not objects with text",
            json!({ "streams": [{ "role": "model", "stream": "stderr", "lines": ["a bare string"] }] }).to_string(),
        ),
        (
            "a stream whose line has no text",
            document(&json!([stream("model", "stderr", &[TROUBLE])])).replace("\"text\":", "\"words\":"),
        ),
        (
            "a stream the product does not name",
            json!({ "streams": [{ "lines": [] }] }).to_string(),
        ),
    ] {
        temp.write(format!("logs/crashes/{BUNDLE}/raw-logs.json"), &body);
        let error = crash_summary(&log_dir, &folder).expect_err(&format!("{what} is refused"));
        assert!(is_refusal(&error, "crash_summary"), "{what}: {error}");
    }
}

#[test]
fn a_log_document_of_the_person_that_is_not_the_products_is_refused() {
    // A plain file where a crash folder belongs: the rule reads a folder, not any file.
    let body = document(&json!([stream("model", "stderr", &[TROUBLE])]));
    let (temp, log_dir, _) = logs_with(&body);
    let file_of_a_folder = temp.join("logs/crashes/a-file");
    temp.write("logs/crashes/a-file", &body);

    let error =
        crash_summary(&log_dir, &file_of_a_folder).expect_err("a file is not a crash folder");
    assert!(is_refusal(&error, "crash_summary"), "{error}");
}

#[test]
fn a_control_character_of_a_line_stays_on_that_line() {
    let body = document(&json!([stream(
        "model",
        "stderr",
        &[
            " E the first line\r\nand its second",
            " W the sidecar\texited",
            "\u{1b}[0m panicked: the worker died \u{7}",
            "main: exiting\u{0}",
            "\u{1b}[0m a routine line \u{7}",
        ]
    )]));
    let (_temp, log_dir, folder) = logs_with(&body);

    let summary = crash_summary(&log_dir, &folder).expect("the folder is read");
    assert_eq!(
        summary.lines,
        [
            "E the first line and its second",
            "W the sidecar exited",
            "[0m panicked: the worker died",
            "main: exiting"
        ],
        "{:#?}",
        summary.lines
    );
    for line in &summary.lines {
        assert!(
            !line.chars().any(char::is_control),
            "a control character is forwarded: {line:?}"
        );
        assert_eq!(
            line.lines().count(),
            1,
            "one line of the file became more than one: {line:?}"
        );
    }
}

#[test]
fn the_answer_is_the_folder_and_its_lines_and_nothing_else() {
    let body = document(&json!([stream("model", "stderr", &[TROUBLE, ROUTINE])]));
    let (_temp, log_dir, folder) = logs_with(&body);

    let summary: CrashSummary = crash_summary(&log_dir, &folder).expect("the folder is read");
    let sent = serde_json::to_value(&summary).expect("the summary serializes");
    assert_eq!(
        sent,
        json!({ "path": folder.display().to_string(), "lines": ["E a line of the backend's standard error"] }),
        "the reply is the folder as given and its lines, in that order"
    );
    let keys: Vec<&str> = sent
        .as_object()
        .expect("a JSON object")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys, ["path", "lines"], "{keys:?}");
}

#[test]
fn only_the_lines_of_the_process_that_stopped_show() {
    // "Warum?" for a vLLM that died after 174 ms showed the lines of the Strata and
    // llama.cpp models that ran before it, since the log ring holds them all.
    let line = |pid: u32, text: &str| {
        json!({
            "timestamp_ms": 1_762_000_000_000u64, "role": "model", "stream": "stderr",
            "model": "other", "pid": pid, "text": text
        })
    };
    let body = document(&json!([{
        "role": "model",
        "stream": "stderr",
        "lines": [line(1111, "E an error of another model"), line(4242, "E the error of this one")]
    }]));
    let (_temp, log_dir, folder) = logs_with(&body);
    let summary = crash_summary(&log_dir, &folder).expect("the folder is read");
    assert_eq!(summary.lines, vec!["E the error of this one".to_owned()]);
}
