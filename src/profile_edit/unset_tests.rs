//! Fields that leave the row, in the catalog text (`lift_all_with`, then `candidate_text`): the key
//! is gone and a table left empty goes with it, every other byte of the file stays (the other keys,
//! the comments, the other rows, the byte order mark, the line endings), and a raw occurrence in
//! `args` leaves as it does in a lift. The text is what the preview loads and shows; nothing is
//! written to disk here.

use super::{KnobEdit, Lifted, ProfileEditError, candidate_text, lift_all_with};
use crate::config::parse_config;

const ROPE: [&str; 3] = ["rope.scale", "rope.original_context", "rope.scaling"];

/// A schema-2 llama.cpp catalog of one row, `tail` after the row's keys (profile tables) and
/// `args` as the row's raw arguments.
fn catalog(args: &str, tail: &str) -> String {
    format!(
        r#"# the catalog
schema = 2

[settings]
default_model = "alpha"
default_preset = "balanced"
default_port = 18081
model_dir = "models"
prompt_cache = false

[backends.llama-cpp]
kind = "llama-cpp"
program = "bin/server"

[presets.balanced]
args = []

# the row
[[models]]
key = "alpha"
file = "alpha.gguf"
alias = "alpha"
purpose = "test"
context = 524288
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = [{args}] # keep this comment
{tail}
# the next row
[[models]]
key = "beta"
file = "beta.gguf"
alias = "beta"
purpose = "test"
context = 4096
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = ["--rope-scale", "4"]
"#
    )
}

const TYPED: &str = r#"
[models.profile]
slots = 2

# the long memory
[models.profile.rope]
scaling = "yarn"
scale = "2"
original_context = 262144
"#;

fn leave(text: &str, unset: &[&str], set: &[(&str, &str)]) -> Result<String, ProfileEditError> {
    let config = parse_config(text).expect("the fixture loads");
    let file = config
        .models
        .iter()
        .find(|row| row.key == "alpha")
        .expect("the row");
    let unset: Vec<String> = unset.iter().map(ToString::to_string).collect();
    let set: Vec<KnobEdit> = set
        .iter()
        .map(|(field, value)| KnobEdit::new(*field, *value))
        .collect();
    let lifted: Lifted = lift_all_with(file.backend_kind().spec(), file, &unset, &set)?;
    candidate_text(text, file, &lifted)
}

fn row_of(text: &str) -> crate::config::ModelConfig {
    parse_config(text)
        .expect("the text loads")
        .models
        .into_iter()
        .find(|row| row.key == "alpha")
        .expect("the row")
}

#[test]
fn the_typed_rope_table_goes_and_everything_else_stays() {
    let text = catalog(r#""-t", "4""#, TYPED);
    let after = leave(&text, &ROPE, &[]).expect("the fields leave");
    let expected = text.replace(
        "\n# the long memory\n[models.profile.rope]\nscaling = \"yarn\"\nscale = \"2\"\noriginal_context = 262144\n",
        "",
    );
    assert_eq!(
        after, expected,
        "the table and the comment above it went; slots, the arguments, the other row stayed"
    );
    let row = row_of(&after);
    assert_eq!(row.profile.as_ref().and_then(|p| p.rope.as_ref()), None);
    assert_eq!(row.profile.and_then(|p| p.slots), Some(2));
}

#[test]
fn a_profile_that_held_only_the_rope_fields_goes_with_them() {
    let only = "\n[models.profile.rope]\nscaling = \"yarn\"\nscale = \"4\"\n";
    let text = catalog(r#""-t", "4""#, only);
    let after = leave(&text, &ROPE, &[]).expect("the fields leave");
    assert!(!after.contains("profile"), "{after}");
    assert_eq!(row_of(&after).profile, None);
    assert_eq!(after.matches("# keep this comment").count(), 1);
}

#[test]
fn raw_rope_words_leave_args_and_no_profile_is_made_for_them() {
    let text = catalog(
        r#""-t", "4", "--rope-scaling", "yarn", "--rope-scale", "2", "--yarn-orig-ctx", "262144""#,
        "",
    );
    let after = leave(&text, &ROPE, &[]).expect("the words leave");
    assert!(
        after.contains(r#"args = ["-t", "4"] # keep this comment"#),
        "{after}"
    );
    assert!(!after.contains("[models.profile"), "{after}");
    assert!(
        after.contains(r#"args = ["--rope-scale", "4"]"#),
        "the other row keeps its own words"
    );
    assert_eq!(row_of(&after).args, ["-t", "4"]);
}

#[test]
fn one_raw_and_two_typed_fields_leave_together() {
    let mixed = "\n[models.profile.rope]\nscaling = \"yarn\"\noriginal_context = 262144\n";
    let text = catalog(r#""-t", "4", "--rope-scale=2""#, mixed);
    let after = leave(&text, &ROPE, &[]).expect("all three leave");
    assert!(
        after.contains(r#"args = ["-t", "4"] # keep this comment"#),
        "{after}"
    );
    assert!(!after.contains("profile"), "{after}");
}

#[test]
fn the_memory_can_come_back_in_the_same_edit() {
    // The slider's way back: the memory below the trained length and the three fields out.
    let text = catalog(r#""-t", "4""#, TYPED);
    let after = leave(&text, &ROPE, &[("context_per_slot", "262144")]).expect("both apply");
    let row = row_of(&after);
    let profile = row
        .profile
        .as_ref()
        .expect("the profile states the memory now");
    assert_eq!(profile.context_per_slot, Some(262_144));
    assert_eq!(row.context, 524_288, "two slots of it, as the row had");
    assert_eq!(profile.rope, None);
    assert!(!after.contains("profile.rope"), "{after}");
}

#[test]
fn a_file_with_windows_line_endings_and_a_byte_order_mark_keeps_both() {
    let text = format!("\u{feff}{}", catalog(r#""-t", "4""#, TYPED)).replace('\n', "\r\n");
    let after = leave(&text, &ROPE, &[]).expect("the fields leave");
    assert!(after.starts_with('\u{feff}'), "the mark stays");
    assert_eq!(
        after.matches('\n').count(),
        after.matches("\r\n").count(),
        "every line still ends as it did"
    );
    assert!(!after.contains("profile.rope"), "{after}");
    assert!(after.contains("slots = 2\r\n"), "{after:?}");
    let _ = row_of(after.trim_start_matches('\u{feff}'));
}

#[test]
fn the_other_bytes_are_the_files_own_whatever_the_edit_does_to_the_arguments() {
    let text = catalog(r#""-t", "4", "--rope-scale", "2""#, "");
    let after = leave(&text, &["rope.scale"], &[]).expect("the word leaves");
    assert_eq!(
        after,
        text.replace(
            r#"args = ["-t", "4", "--rope-scale", "2"]"#,
            r#"args = ["-t", "4"]"#
        )
    );
}

#[test]
fn a_field_the_row_does_not_state_changes_nothing() {
    let text = catalog(r#""-t", "4""#, "");
    let after = leave(&text, &ROPE, &[]).expect("a no-op");
    assert_eq!(after, text, "not even a profile table appears");
}

#[test]
fn the_memory_and_unknown_fields_are_refused_like_an_unknown_edit() {
    let text = catalog(r#""-t", "4""#, TYPED);
    for field in ["context_per_slot", "nonsense.field"] {
        match leave(&text, &[field], &[]) {
            Err(ProfileEditError::UnknownField { field: named, .. }) => assert_eq!(named, field),
            other => panic!("{field}: {:?}", other.map(|_| ())),
        }
    }
}
