//! Writing the context into a catalog through `toml_edit`: only the edited value changes, a
//! schema 2 row without a `context` key is edited through its profile, and a file is never
//! converted by the edit.
use super::*;
use crate::testkit::TempDir;

/// One 65-line `args` array, a 3,000-character `hint`, comments and odd spacing around the key
/// that is edited. The rows around it must come out byte for byte.
fn row(key: &str, context_line: &str) -> String {
    let args = (0..59)
        .map(|n| format!("    \"--flag-{n}\", \"${{model_dir}}/part-{n}.gguf\",\n"))
        .collect::<String>();
    let hint = "x".repeat(3_000);
    format!(
        "# {key}: a row with comments\n[[models]]\nkey   =  '{key}'   # the identity\nfile = \"{key}.gguf\"\nalias = \"{key}\"\npurpose = \"test\"\n{context_line}\nquant = \"Q4\"\nkv = \"K=q8_0,V=q8_0\"\nbackend = \"raw llama.cpp\"\nbackend_kind = \"llama-cpp\"\nhint = \"{hint}\"\nargs = [\n    \"--draft\", \"${{model_dir}}/draft.gguf\",\n    \"--chat-template-file\", \"${{config_dir}}/template.jinja\",\n{args}]\n"
    )
}

fn settings() -> &'static str {
    "# the catalog\n[settings]\ndefault_model = \"target\"\ndefault_preset = \"balanced\"\ndefault_port = 8081\nmodel_dir = \"models\"\n\n[backends.llama-cpp]\nkind = \"llama-cpp\"\nprogram = \"bin/llama-server\"\n\n"
}

fn v1_catalog() -> String {
    format!(
        "{}{}\n{}",
        settings(),
        row("other", "context   =   4096   # keep this"),
        row("target", "context    =    8192   # swarm total")
    )
}

fn v2_catalog(profile: &str) -> String {
    format!(
        "schema = 2\n{}{}\n{}{profile}",
        settings(),
        row("other", "context = 4096"),
        row("target", "")
    )
}

fn commit_edit(path: &Path, model: &str, context: u64) -> Result<(), ConfigEditError> {
    PreparedConfigEdit::context(path, model, context)?.commit()
}

#[test]
fn an_edit_changes_only_the_edited_line() {
    let original = v1_catalog();
    assert!(
        original.lines().count() > 150,
        "the fixture is a big catalog"
    );
    let temp = TempDir::new("toml-edit-line");
    let path = temp.write("models.toml", &original);

    commit_edit(&path, "target", 614_400).unwrap();

    let expected = original.replace(
        "context    =    8192   # swarm total",
        "context    =    614400   # swarm total",
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), expected);
    assert!(expected.ends_with("]\n"), "the trailing newline stays");
}

#[test]
fn replacing_a_value_with_itself_changes_nothing() {
    for (original, context) in [
        (
            "[[models]]\r\nkey = 'target'\r\ncontext = 1\r\n# end".to_owned(),
            1,
        ),
        (
            "\n\n  # lead\n[[models]]\n  key = 'target'   \n\n\ncontext=1\n".to_owned(),
            1,
        ),
        (v1_catalog(), 8192),
    ] {
        let edited = replace_context(&original, Path::new("c.toml"), "target", context).unwrap();

        assert_eq!(edited, original);
    }
}

/// The reason the writer splices instead of rendering a document: line endings, a byte order mark
/// and a multi-line string with raw CRLF inside all stay as the file has them, with the value
/// changed.
#[test]
fn a_changed_value_leaves_line_endings_and_a_byte_order_mark_alone() {
    let crlf = "[[models]]\r\nkey = 'target'\r\n# a comment\r\ncontext = 4096 # total\r\nnote = \"\"\"\r\nl1\r\nl2\"\"\"\r\nargs = [\r\n  'a',\r\n]\r\n";
    let lf = crlf.replace("\r\n", "\n");
    for (original, name) in [
        (crlf.to_owned(), "CRLF"),
        (format!("\u{feff}{crlf}"), "BOM and CRLF"),
        (format!("\u{feff}{lf}"), "BOM and LF"),
        (
            lf.replacen("key = 'target'\n", "key = 'target'\r\n", 1),
            "mixed endings",
        ),
        (crlf.trim_end().to_owned(), "no trailing newline"),
    ] {
        let edited = replace_context(&original, Path::new("c.toml"), "target", 8192).unwrap();

        assert_eq!(
            edited,
            original.replace("context = 4096", "context = 8192"),
            "{name}"
        );
    }
}

/// Whatever the number is written as, and wherever the profile is, the number alone changes.
#[test]
fn the_number_is_replaced_whatever_its_spelling_and_wherever_the_profile_is_written() {
    let path = Path::new("c.toml");
    for (original, expected) in [
        (
            "[[models]]\nkey = 'target'\ncontext = 262_144 # x\n",
            "[[models]]\nkey = 'target'\ncontext = 614400 # x\n",
        ),
        (
            "[[models]]\nkey = 'target'\ncontext = 0x40000\n",
            "[[models]]\nkey = 'target'\ncontext = 614400\n",
        ),
        (
            "schema = 2\n[[models]]\nkey = 'target'\nprofile.context_per_slot = 5\nprofile.slots = 8\n",
            "schema = 2\n[[models]]\nkey = 'target'\nprofile.context_per_slot = 76800\nprofile.slots = 8\n",
        ),
        (
            "schema = 2\n[[models]]\nkey = 'target'\nprofile = { slots = 8, context_per_slot = 5 }\n",
            "schema = 2\n[[models]]\nkey = 'target'\nprofile = { slots = 8, context_per_slot = 76800 }\n",
        ),
    ] {
        assert_eq!(
            replace_context(original, path, "target", 614_400).unwrap(),
            expected
        );
    }
}

#[test]
fn placeholders_stay_unexpanded_in_the_written_file() {
    let temp = TempDir::new("toml-edit-placeholders");
    let path = temp.write("models.toml", v1_catalog());

    commit_edit(&path, "target", 614_400).unwrap();

    let written = fs::read_to_string(&path).unwrap();
    assert_eq!(written.matches("${model_dir}/draft.gguf").count(), 2);
    assert_eq!(written.matches("${config_dir}/template.jinja").count(), 2);
    assert!(
        !written.contains(temp.path().to_str().unwrap()),
        "no machine path enters the catalog"
    );
}

#[test]
fn context_probe_writes_context_on_v1_and_per_slot_on_lifted_v2() {
    // An unlifted row keeps its `context` key and gets the total; the file is not converted.
    let v1 = replace_context(&v1_catalog(), Path::new("c.toml"), "target", 614_400).unwrap();
    assert!(v1.contains("context    =    614400   # swarm total"));
    assert!(!v1.contains("schema") && !v1.contains("profile"), "{v1}");

    // A lifted llama.cpp row divides its total by the slots it states.
    let lifted = v2_catalog("[models.profile]\ncontext_per_slot = 8192\nslots = 8\n");
    let edited = replace_context(&lifted, Path::new("c.toml"), "target", 614_400).unwrap();
    assert_eq!(
        edited,
        lifted.replace("context_per_slot = 8192", "context_per_slot = 76800")
    );
    assert!(
        !edited.contains("context = 614400"),
        "no total beside the profile"
    );
}

#[test]
fn a_lifted_row_is_divided_only_where_its_policy_splits_the_context() {
    for (policy, slots, expected) in [
        ("slot_policy = \"split_evenly\"\n", "slots = 8\n", 76_800),
        ("slot_policy = \"shared_pool\"\n", "slots = 8\n", 614_400),
        ("", "", 614_400), // slots unset count as one
        ("", "slots = 4\n", 153_600),
    ] {
        let profile = format!("[models.profile]\ncontext_per_slot = 1000\n{slots}{policy}");
        let edited = replace_context(
            &v2_catalog(&profile),
            Path::new("c.toml"),
            "target",
            614_400,
        )
        .unwrap();

        assert!(
            edited.contains(&format!("context_per_slot = {expected}\n")),
            "{policy}{slots}: {edited}"
        );
    }
    // A backend that does not divide its context never divides.
    let ninfer = v2_catalog("[models.profile]\ncontext_per_slot = 1000\nslots = 8\n").replace(
        "backend_kind = \"llama-cpp\"\nhint = \"x",
        "backend_kind = \"ninfer\"\nhint = \"x",
    );
    let edited = replace_context(&ninfer, Path::new("c.toml"), "target", 614_400).unwrap();
    assert!(edited.contains("context_per_slot = 614400\n"));
}

#[test]
fn a_v2_row_without_a_context_key_no_longer_fails_the_probe_write() {
    let lifted = v2_catalog("[models.profile]\ncontext_per_slot = 76800\nslots = 8\n");
    let temp = TempDir::new("toml-edit-v2-neighbour");
    let path = temp.write("models.toml", &lifted);

    // The row that has a `context` key is edited while its neighbour has none.
    commit_edit(&path, "other", 8_192).unwrap();

    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        lifted.replace("context = 4096", "context = 8192")
    );
}

#[test]
fn a_lifted_edit_validates_as_the_context_it_derives() {
    let lifted = v2_catalog("[models.profile]\ncontext_per_slot = 76800\nslots = 8\n");
    let temp = TempDir::new("toml-edit-v2-validate");
    let path = temp.write("models.toml", &lifted);

    let edit = PreparedConfigEdit::context(&path, "target", 307_200).unwrap();
    let config = edit.validated_config().unwrap_or_else(|e| panic!("{e}"));

    assert_eq!(config.model("target").unwrap().context, 307_200);
    let profile = config.model("target").unwrap().profile.as_ref().unwrap();
    assert_eq!(profile.context_per_slot, Some(38_400));
}

/// The row loads as per-slot times slots, so a total that does not divide is rounded down: the
/// context a row loads with is never above the one that was measured.
#[test]
fn a_total_that_does_not_divide_is_rounded_down_so_the_loaded_context_never_exceeds_it() {
    for (total, slots, per_slot, loaded) in [
        (614_401, 8, 76_800, 614_400),
        (73_728, 5, 14_745, 73_725),
        (614_407, 8, 76_800, 614_400),
        (8, 8, 1, 8),
    ] {
        let profile = format!("[models.profile]\ncontext_per_slot = 1000\nslots = {slots}\n");
        let temp = TempDir::new("toml-edit-floor");
        let path = temp.write("models.toml", v2_catalog(&profile));

        let edit = PreparedConfigEdit::context(&path, "target", total).unwrap();
        let config = edit.validated_config().unwrap_or_else(|e| panic!("{e}"));
        edit.commit().unwrap();

        let model = config.model("target").unwrap();
        assert_eq!(model.context, loaded, "{total} over {slots} slots");
        assert!(u64::from(model.context) <= total);
        assert_eq!(
            model.profile.as_ref().unwrap().context_per_slot,
            Some(per_slot)
        );
        assert!(
            fs::read_to_string(&path)
                .unwrap()
                .contains(&format!("context_per_slot = {per_slot}\n"))
        );
    }
}

#[test]
fn zero_slots_are_refused_by_name_and_not_as_a_division() {
    let text = v2_catalog("[models.profile]\ncontext_per_slot = 1000\nslots = 0\n");

    let error = replace_context(&text, Path::new("c.toml"), "target", 1000).unwrap_err();

    assert!(
        matches!(&error, ConfigEditError::ZeroSlots { model } if model == "target"),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        "model target: `slots` must be at least 1"
    );
}

#[cfg(unix)]
#[test]
fn an_external_change_between_stage_and_commit_is_detected_by_file_identity() {
    let temp = TempDir::new("toml-edit-identity");
    let path = temp.write("models.toml", v1_catalog());
    let edit = PreparedConfigEdit::context(&path, "target", 614_400).unwrap();

    // Another writer replaces the file with a new file of the same bytes: the content is what the
    // edit read, only the file (its inode) differs.
    let replacement = temp.write("replacement.toml", v1_catalog());
    fs::rename(&replacement, &path).unwrap();

    let error = edit.commit().unwrap_err();

    assert!(
        matches!(error, ConfigEditError::ChangedDuringEdit),
        "{error:?}"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), v1_catalog());
}

#[test]
fn a_typed_edit_on_a_v1_file_is_refused_with_run_ib_migrate() {
    // No `schema` key, so a `[models.profile]` table is not part of the file's format: the edit
    // does not write into it, and the file is left as it was.
    let text = format!(
        "{}\n{}[models.profile]\ncontext_per_slot = 76800\n",
        settings(),
        row("target", "")
    );
    let temp = TempDir::new("toml-edit-v1-typed");
    let path = temp.write("models.toml", &text);

    let error = commit_edit(&path, "target", 614_400).unwrap_err();

    assert!(
        matches!(&error, ConfigEditError::NeedsMigration { path: seen } if seen == &path),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        format!(
            "the catalog {} is schema v1; run `ib migrate`",
            path.display()
        )
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), text);
}

#[test]
fn a_row_with_nothing_to_edit_or_an_odd_value_is_refused_by_name() {
    let path = Path::new("c.toml");
    let neither = format!("schema = 2\n{}", row("target", ""));
    let error = replace_context(&neither, path, "target", 1000).unwrap_err();
    assert!(
        matches!(&error, ConfigEditError::NoContextToEdit { model } if model == "target"),
        "{error:?}"
    );

    let text = format!("{}{}", settings(), row("target", "context = \"big\""));
    let error = replace_context(&text, path, "target", 1000).unwrap_err();
    assert!(
        matches!(&error, ConfigEditError::NotAWholeNumber { model, key: "context" } if model == "target"),
        "{error:?}"
    );

    let few = v2_catalog("[models.profile]\ncontext_per_slot = 8\nslots = 8\n");
    let error = replace_context(&few, path, "target", 7).unwrap_err();
    assert!(
        matches!(
            error,
            ConfigEditError::ContextBelowSlots {
                context: 7,
                slots: 8,
                ..
            }
        ),
        "{error:?}"
    );

    let huge = replace_context(&v1_catalog(), path, "target", u64::MAX).unwrap_err();
    assert!(matches!(huge, ConfigEditError::ContextTooLarge), "{huge:?}");
}

#[test]
fn rows_written_as_an_inline_array_are_edited_too() {
    let original = "models = [\n  { key = 'other', context = 1 },\n  { key = 'target', context = 2 }, # last\n]\n";

    let edited = replace_context(original, Path::new("c.toml"), "target", 99).unwrap();

    assert_eq!(edited, original.replace("context = 2 }", "context = 99 }"));
}

/// The text a catalog with a syntax error gave before the parser changed: `toml_edit` shares the
/// grammar and the wording of `toml`.
#[test]
fn a_syntax_error_keeps_the_parsers_text() {
    let error = replace_context("a = ", Path::new("c.toml"), "target", 1).unwrap_err();

    assert!(
        matches!(error, ConfigEditError::ParseContext(_)),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        "parse context edit: TOML parse error at line 1, column 5\n  |\n1 | a = \n  |     ^\nstring values must be quoted, expected literal string\n"
    );
}

#[test]
fn an_engine_edit_splices_both_quoted_values() {
    let original = format!(
        "{}{}",
        settings(),
        row("target", "context = 8192 # keep").replace(
            "backend_kind = \"llama-cpp\"",
            "backend_kind =  'llama-cpp'   # the kind\nbackend_runtime = \"llama-cpp\""
        )
    );
    let edited = replace_engine(&original, "target", "llama-cpp", "b2003").unwrap();
    assert!(
        edited.contains("backend_kind =  'llama-cpp'   # the kind"),
        "{edited}"
    );
    assert!(edited.contains("backend_runtime = \"b2003\""), "{edited}");
    assert!(
        edited.contains("args = [\n    \"--draft\""),
        "the rows around stay"
    );
    assert!(edited.contains("key   =  'target'   # the identity"));
}

#[test]
fn an_engine_edit_inserts_a_key_the_row_lacks_through_a_rendering_that_reproduces_the_file() {
    let original = format!("{}{}", settings(), row("target", "context = 8192 # keep"));
    let edited = replace_engine(&original, "target", "llama-cpp", "b2003").unwrap();
    assert!(edited.contains("backend_runtime = \"b2003\""), "{edited}");
    assert!(edited.contains("# target: a row with comments"), "{edited}");
    assert!(
        edited.contains("key   =  'target'   # the identity"),
        "{edited}"
    );
}
