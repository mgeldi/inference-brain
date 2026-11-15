//! The images switch written into catalog text (`product::vision_edit`): what changes and what
//! stays, byte for byte, in a file a person wrote by hand — its comments, its order, its spacing,
//! its other rows and its line endings.

use super::catalog::row_table;
use super::vision::Change;
use super::vision_edit::{Edit, edit_text};
use crate::backend_kind::BackendKind;
use crate::profile_edit::ProfileEditError;
use std::path::PathBuf;

const RESERVE: u64 = 2_717;

const HAND_WRITTEN: &str = r#"# my catalog, written by hand
schema = 2

[settings]
default_model = "owner"
default_preset = "balanced"
default_port = 18081
model_dir = "/models"
prompt_cache = false

[backends.strata]
kind = "strata"
program = "/runtimes/strata/python/bin/python3"
runtime_dir = "/runtimes/strata"

[backends.llama-cpp]
kind = "llama-cpp"
program = "/runtimes/llama/llama-server"

[presets.balanced]
args = []

# the Swift row, switched on by hand
[[models]]
key = "owner"
file = "swift.gguf"
alias = "owner"
purpose = "test"
context = 262144
quant = "IQ3_S"
kv = "int8"
backend = "Strata"
backend_kind = "strata"
backend_runtime = "strata"
hint = "mine"
mmproj = "vision/mm.gguf" # the reader
args = [
    "--pack", "/p",          # the pack
    "--vision",              # images on
    "--image-max-tokens", "1024",
    "--vram-reserve-mib", "2717",
    "--batch", "1",
]

# a llama.cpp row with the reader raw in its arguments
[[models]]
key = "raw"
file = "raw.gguf"
alias = "raw"
purpose = "test"
context = 8192
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "mine"
args = ["-t", "6", "--mmproj", "/models/mm.gguf", "-ngl", "99"] # keep this

# a row with no images at all
[[models]]
key = "plain"
file = "plain.gguf"
alias = "plain"
purpose = "test"
context = 8192
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "mine"
args = ["-t", "2"]
"#;

fn run(
    text: &str,
    key: &str,
    kind: BackendKind,
    change: &Change,
) -> Result<Option<String>, ProfileEditError> {
    let before = row_table(text, key).expect("the row");
    let edit = Edit {
        switch: kind.capabilities().vision,
        change,
        reserve_mib: RESERVE,
    };
    edit_text(text, key, &before, &edit)
}

fn lines(text: &str) -> Vec<&str> {
    text.lines().collect()
}

#[test]
fn off_takes_the_flag_of_a_hand_written_strata_row_and_keeps_every_other_line_and_comment() {
    let out = run(HAND_WRITTEN, "owner", BackendKind::Strata, &Change::Off)
        .expect("off")
        .expect("the row changed");

    let (before, after) = (lines(HAND_WRITTEN), lines(&out));
    let gone: Vec<_> = before.iter().filter(|line| !after.contains(line)).collect();
    let new: Vec<_> = after.iter().filter(|line| !before.contains(line)).collect();
    assert_eq!(
        gone,
        [&"    \"--vision\",              # images on"],
        "{out}"
    );
    assert_eq!(
        new,
        [&"    # images on"],
        "the comment that stood beside it stays: {out}"
    );
    assert!(
        out.contains("mmproj = \"vision/mm.gguf\" # the reader"),
        "{out}"
    );
    assert!(out.contains("\"--image-max-tokens\", \"1024\","), "{out}");
}

#[test]
fn on_appends_what_a_strata_row_lacks_and_leaves_the_rest_as_it_is() {
    let off = run(HAND_WRITTEN, "owner", BackendKind::Strata, &Change::Off)
        .expect("off")
        .expect("changed");

    let on = run(
        &off,
        "owner",
        BackendKind::Strata,
        &Change::On { reader: None },
    )
    .expect("on")
    .expect("changed");

    let row = row_table(&on, "owner").expect("the row");
    let args: Vec<&str> = row["args"]
        .as_array()
        .expect("a list")
        .iter()
        .filter_map(|arg| arg.as_str())
        .collect();
    assert_eq!(
        args,
        [
            "--pack",
            "/p",
            "--image-max-tokens",
            "1024",
            "--vram-reserve-mib",
            "2717",
            "--batch",
            "1",
            "--vision"
        ]
    );
    assert!(on.starts_with("# my catalog, written by hand\nschema = 2\n"));
    assert!(on.contains("# the pack"), "{on}");
    assert!(on.contains("# the Swift row, switched on by hand"));
    assert_eq!(
        run(
            &on,
            "owner",
            BackendKind::Strata,
            &Change::On { reader: None }
        )
        .expect("on again"),
        None,
        "on twice writes nothing"
    );
}

#[test]
fn a_raw_projector_moves_into_the_key_off_states_the_typed_word_and_no_other_row_moves() {
    let out = run(HAND_WRITTEN, "raw", BackendKind::LlamaCpp, &Change::Off)
        .expect("off")
        .expect("changed");

    let row = row_table(&out, "raw").expect("the row");
    assert_eq!(row["mmproj"].as_str(), Some("/models/mm.gguf"));
    assert_eq!(row["profile"]["vision"]["projector"].as_str(), Some("off"));
    assert!(
        out.contains("args = [\"-t\", \"6\", \"-ngl\", \"99\"] # keep this"),
        "the list keeps its shape and its comment: {out}"
    );
    for key in ["owner", "plain"] {
        let (a, b) = (row_table(HAND_WRITTEN, key), row_table(&out, key));
        assert_eq!(a.expect("before"), b.expect("after"), "{key}");
    }
    assert!(out.starts_with("# my catalog, written by hand\n"));
    assert!(out.contains("# a row with no images at all\n[[models]]\nkey = \"plain\""));
}

#[test]
fn a_row_already_as_asked_writes_nothing() {
    assert_eq!(
        run(HAND_WRITTEN, "plain", BackendKind::LlamaCpp, &Change::Off).expect("off"),
        None,
        "no reader, nothing to turn off"
    );
    assert_eq!(
        run(
            HAND_WRITTEN,
            "owner",
            BackendKind::Strata,
            &Change::On { reader: None }
        )
        .expect("on"),
        None
    );
}

#[test]
fn a_reader_the_row_lacks_is_added_as_a_key_beside_the_row() {
    let reader = Some(PathBuf::from("/models/org/repo/mmproj-F16.gguf"));

    let out = run(
        HAND_WRITTEN,
        "plain",
        BackendKind::LlamaCpp,
        &Change::On { reader },
    )
    .expect("on")
    .expect("changed");

    let row = row_table(&out, "plain").expect("the row");
    assert_eq!(
        row["mmproj"].as_str(),
        Some("/models/org/repo/mmproj-F16.gguf")
    );
    assert!(row.get("profile").is_none(), "no typed word is invented");
    assert!(out.contains("args = [\"-t\", \"2\"]"), "{out}");
}

#[test]
fn line_endings_stay_and_a_file_that_cannot_be_rewritten_byte_for_byte_is_refused() {
    let crlf = HAND_WRITTEN.replace('\n', "\r\n");
    let out = run(&crlf, "raw", BackendKind::LlamaCpp, &Change::Off)
        .expect("off")
        .expect("changed");
    assert_eq!(
        out.matches("\r\n").count(),
        out.matches('\n').count(),
        "{out:?}"
    );

    let mixed = HAND_WRITTEN.replacen('\n', "\r\n", 1);
    let refused = run(&mixed, "raw", BackendKind::LlamaCpp, &Change::Off).unwrap_err();
    assert!(
        matches!(refused, ProfileEditError::Text { .. }),
        "{refused}"
    );
}

#[test]
fn a_catalog_without_schema_2_has_the_key_taken_out_and_nothing_typed_written() {
    let v1 = HAND_WRITTEN.replacen("schema = 2\n", "", 1);
    // A reader named in the key, with a comment on its line and another row after it.
    let with_key = v1.replace(
        "args = [\"-t\", \"6\", \"--mmproj\", \"/models/mm.gguf\", \"-ngl\", \"99\"] # keep this\n",
        "mmproj = \"/models/mm.gguf\" # the reader\nargs = [\"-t\", \"6\", \"-ngl\", \"99\"] # keep this\n",
    );
    assert!(with_key.contains("# the reader"));

    let out = run(&with_key, "raw", BackendKind::LlamaCpp, &Change::Off)
        .expect("off")
        .expect("changed");

    assert_eq!(
        out,
        with_key.replace("mmproj = \"/models/mm.gguf\" # the reader\n", ""),
        "only the key's line went, its comment with it"
    );
    assert!(!out.contains("profile"), "{out}");
    // A raw `--mmproj` goes the same way: its path is the key's, and the key leaves.
    let raw = run(&v1, "raw", BackendKind::LlamaCpp, &Change::Off)
        .expect("off")
        .expect("changed");
    let row = row_table(&raw, "raw").expect("the row");
    assert!(
        row.get("mmproj").is_none() && row.get("profile").is_none(),
        "{raw}"
    );
    assert!(
        raw.contains("args = [\"-t\", \"6\", \"-ngl\", \"99\"] # keep this"),
        "{raw}"
    );
    // The flag engines state nothing typed: a v1 file is switched all the same.
    assert!(
        run(&v1, "owner", BackendKind::Strata, &Change::Off)
            .expect("off")
            .is_some()
    );
}

#[test]
fn a_reader_named_by_url_leaves_the_arguments_and_nothing_else_moves() {
    let by_url = HAND_WRITTEN.replace(
        "args = [\"-t\", \"6\", \"--mmproj\", \"/models/mm.gguf\", \"-ngl\", \"99\"] # keep this",
        "args = [\"-t\", \"6\", \"--mmproj-url\", \"https://example.invalid/mm.gguf\", \"-ngl\", \"99\"] # keep this",
    );

    let out = run(&by_url, "raw", BackendKind::LlamaCpp, &Change::Off)
        .expect("off")
        .expect("changed");

    assert_eq!(
        out,
        by_url.replace(
            "\"--mmproj-url\", \"https://example.invalid/mm.gguf\", ",
            ""
        )
    );
    assert!(
        !out.contains("profile"),
        "the row names no reader file: nothing typed to write"
    );
}
