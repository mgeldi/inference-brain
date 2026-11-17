//! A catalog text that reads strictly is parsed once, and every text is still refused as it was:
//! the version is read on its own first only when the strict read refuses the text, and the answer
//! is the one the two reads gave in the other order (the version first, always).

use super::*;

/// The two stages of `parse_config` that read the text, in the order they were made before the
/// strict read stated the version: the version alone, then the strict read.
fn read_in_the_old_order(input: &str) -> Result<(), String> {
    schema_v2::check_version(input).map_err(|error| error.to_string())?;
    toml::from_str::<RawConfig>(input)
        .map(|_| ())
        .map_err(|error| schema_v2::explain_layout(error).to_string())
}

/// A catalog of one llama.cpp row, `head` before the first table and `row` after the row's keys.
fn catalog(head: &str, row: &str) -> String {
    format!(
        r#"{head}
[settings]
default_model = "row"
default_preset = "balanced"
default_port = 8081
llama_cpp_dir = "/tmp/llama.cpp"
model_dir = "/tmp/models"

[presets.balanced]
args = []

[[models]]
key = "row"
file = "row.gguf"
alias = "row"
purpose = "test"
context = 4096
quant = "Q4"
kv = "K=q8_0,V=q8_0"
backend = "raw llama.cpp"
hint = "test"
args = []
{row}
"#
    )
}

#[test]
fn a_text_is_refused_as_it_was_whichever_stage_refuses_it() {
    let texts = [
        // reads strictly and states its version, or none: loads
        catalog("schema = 2", ""),
        catalog("", ""),
        // a version this build does not read, in a file that reads strictly
        catalog("schema = 1", ""),
        catalog("schema = 3", ""),
        // a newer file adds keys: it is refused by its number, not by the first unknown key
        catalog("schema = 3", "future_key = true"),
        catalog("schema = 3\nfuture_table = 1", ""),
        // a version that is not a number, and a text that is no TOML at all
        catalog("schema = \"two\"", ""),
        catalog("schema = 2", "key = = ="),
        "not toml = = =".to_owned(),
        String::new(),
        // the strict read's own refusals: an unknown key, a key below the wrong header
        catalog("schema = 2", "unknown_key = 1"),
        catalog("schema = 2", "[models.profile]\nunknown_knob = 1"),
        catalog("", "").replace("[settings]\n", "[settings]\nschema = 2\n"),
        catalog("schema = 2", "[models.profile]\ncontext = 4096"),
    ];
    for text in &texts {
        let read = parse_config(text)
            .map(|_| ())
            .map_err(|error| error.to_string());
        match (read_in_the_old_order(text), read) {
            // the text passed both reads: whatever the later stages say of it is theirs
            (Ok(()), _) => {}
            (old, new) => assert_eq!(new, old, "{text}"),
        }
    }
}

#[test]
fn a_text_that_reads_strictly_and_states_the_wrong_version_is_refused_by_its_number() {
    for (head, found) in [("schema = 1", 1), ("schema = 3", 3), ("schema = 0", 0)] {
        let refusal = parse_config(&catalog(head, "")).expect_err("the version is refused");
        assert!(
            matches!(refusal, ConfigError::UnsupportedSchema { found: number } if number == found),
            "{head}: {refusal}"
        );
    }
    assert!(parse_config(&catalog("schema = 2", "")).is_ok());
}

/// The times `parse_config` read the text of `head` and `row` for its version alone. The first line
/// of `head` names the text for the tally, and no other test uses it.
fn probes_of(head: &str, row: &str) -> usize {
    let text = catalog(head, row);
    let _ = parse_config(&text); // best effort: the count is the subject, not the answer
    schema_v2::probes_of(crate::testkit::first_line(&text))
}

#[test]
fn a_text_that_reads_strictly_is_not_read_again_for_its_version() {
    // loads, and a version that is refused by the number the strict read states: no second read
    assert_eq!(probes_of("# probes: a text that loads\nschema = 2", ""), 0);
    assert_eq!(probes_of("# probes: no version\n", ""), 0);
    assert_eq!(
        probes_of(
            "# probes: a version this build does not read\nschema = 3",
            ""
        ),
        0
    );
}

#[test]
fn a_text_the_strict_read_refuses_is_read_once_for_its_version() {
    // the strict read refuses these, so the version is what decides whether it is refused by its number
    assert_eq!(
        probes_of(
            "# probes: a newer file that adds a key\nschema = 3",
            "future_key = true"
        ),
        1
    );
    assert_eq!(
        probes_of("# probes: an unknown key\nschema = 2", "unknown_key = 1"),
        1
    );
    assert_eq!(
        probes_of(
            "# probes: a version that is no number\nschema = \"two\"",
            ""
        ),
        1
    );
}

#[test]
fn a_newer_file_that_adds_keys_is_refused_by_its_number() {
    let refusal = parse_config(&catalog("schema = 3", "future_key = true")).expect_err("refused");
    assert!(
        matches!(refusal, ConfigError::UnsupportedSchema { found: 3 }),
        "the number, not the first key this build does not know: {refusal}"
    );
}
