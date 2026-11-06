//! The text edit of `ib profile set`, on small catalogs: which bytes it changes (the tokens of
//! `args`, the keys it adds) and which it keeps (comments, spacing, the framing of the file).

use super::{RewriteError, RowEdit, Spelling, cell_word, rewrite};
use crate::launch::lift::ProfileWrite;
use toml_edit::DocumentMut;

/// A catalog of one row with `args` as written, and `tail` after it.
fn catalog(args: &str, tail: &str) -> String {
    format!(
        "schema = 2\n\n[[models]]\nkey = \"m\"\nfile = \"m.gguf\"\ncontext = 4096\nargs = {args}\n{tail}"
    )
}

fn write(field: &'static str, words: &[&str], list: bool) -> ProfileWrite {
    ProfileWrite {
        field,
        words: words.iter().map(ToString::to_string).collect(),
        list,
    }
}

fn edit<'a>(args: &'a [String], writes: &'a [ProfileWrite]) -> RowEdit<'a> {
    RowEdit {
        model: "m",
        args,
        drop_context: false,
        writes,
        spelling: Spelling::Plain,
    }
}

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(ToString::to_string).collect()
}

fn removed(args: &str, keep: &[&str]) -> String {
    rewrite(&catalog(args, ""), &edit(&strings(keep), &[])).unwrap()
}

#[test]
fn a_removed_token_takes_its_own_whitespace_and_nothing_else() {
    assert_eq!(
        removed(r#"["-ngl", "99", "--jinja"]"#, &["--jinja"]),
        catalog(r#"["--jinja"]"#, "")
    );
    assert_eq!(
        removed(r#"["--jinja", "-ngl", "99"]"#, &["--jinja"]),
        catalog(r#"["--jinja"]"#, "")
    );
    assert_eq!(
        removed(r#"[ "-a", "-b" , "-c" ]"#, &["-a", "-c"]),
        catalog(r#"[ "-a", "-c" ]"#, "")
    );
    assert_eq!(
        removed("[\n  \"-ngl\", \"99\",\n  \"--jinja\",\n]", &["--jinja"]),
        catalog("[\n  \"--jinja\",\n]", "")
    );
}

#[test]
fn a_comment_stays_where_it_is_read_when_the_token_beside_it_goes() {
    // The comment after `--jinja` belongs to its line, whatever follows.
    let args = "[\n  \"--jinja\",   # needed\n  \"-ngl\", \"99\",\n  \"-n\", \"5\",\n]";
    assert_eq!(
        removed(args, &["--jinja", "-n", "5"]),
        catalog("[\n  \"--jinja\",   # needed\n  \"-n\", \"5\",\n]", "")
    );
    // A comment that ended the line of a removed pair moves to a line of its own.
    let args = "[\n  \"-ngl\", \"99\",   # all layers\n  \"-n\", \"5\",\n]";
    assert_eq!(
        removed(args, &["-n", "5"]),
        catalog("[\n  # all layers\n  \"-n\", \"5\",\n]", "")
    );
    // A comment above a removed token stays above the next one.
    let args = "[\n  # offload\n  \"-ngl\", \"99\",\n  \"-n\", \"5\",\n]";
    assert_eq!(
        removed(args, &["-n", "5"]),
        catalog("[\n  # offload\n  \"-n\", \"5\",\n]", "")
    );
    // Nothing follows: the comment closes the list.
    let args = "[\n  \"-n\", \"5\",   # long\n  \"-ngl\", \"99\",   # all\n]";
    let text = removed(args, &["-n", "5"]);
    assert!(text.contains("# long") && text.contains("# all"), "{text}");
    assert!(text.parse::<DocumentMut>().is_ok(), "{text}");
}

/// `args` as written, the tokens that stay, and `args` after the others are taken out.
fn assert_removal(args: &str, keep: &[&str], expected: &str) {
    assert_eq!(
        removed(args, keep),
        catalog(expected, ""),
        "taking the others out of {args:?}"
    );
}

#[test]
fn the_last_item_goes_with_its_comment_kept_and_the_bracket_where_it_was() {
    // No trailing comma: the comment that ended the removed line stays, on a line of its own, and
    // the bracket keeps its line.
    assert_removal(
        "[\n  \"-t\", \"4\",\n  \"-ngl\", \"99\"   # all\n]",
        &["-t", "4"],
        "[\n  \"-t\", \"4\"\n  # all\n]",
    );
    // No comment either: the line goes and the bracket stays on its own line.
    assert_removal(
        "[\n  \"-t\", \"4\",\n  \"-ngl\", \"99\"\n]",
        &["-t", "4"],
        "[\n  \"-t\", \"4\"\n]",
    );
    // A comment after each of the two tokens: both stay, in order.
    assert_removal(
        "[\n  \"-t\", \"4\",\n  \"-ngl\",   # c1\n  \"99\",   # c2\n]",
        &["-t", "4"],
        "[\n  \"-t\", \"4\",\n  # c1\n  # c2\n]",
    );
    // With a trailing comma the comma stays with the item before.
    assert_removal(
        "[\n  \"-t\", \"4\",\n  \"-ngl\", \"99\",   # all\n]",
        &["-t", "4"],
        "[\n  \"-t\", \"4\",\n  # all\n]",
    );
    // The pair ends a line that goes on before it: its comment still ends that line.
    assert_removal(
        "[\n  \"-t\", \"4\", \"-ngl\", \"99\"   # sizes\n]",
        &["-t", "4"],
        "[\n  \"-t\", \"4\"   # sizes\n]",
    );
}

#[test]
fn a_middle_item_with_a_trailing_comment_leaves_the_comment_on_its_own_line() {
    assert_removal(
        "[\n  \"-a\",\n  \"-ngl\",   # all layers\n  \"-b\",\n]",
        &["-a", "-b"],
        "[\n  \"-a\",\n  # all layers\n  \"-b\",\n]",
    );
    // A comment above it and one beside it both stay, in order.
    assert_removal(
        "[\n  \"-a\",   # first\n  # about layers\n  \"-ngl\",   # all layers\n  \"-b\",\n]",
        &["-a", "-b"],
        "[\n  \"-a\",   # first\n  # about layers\n  # all layers\n  \"-b\",\n]",
    );
}

#[test]
fn an_item_followed_by_a_kept_item_on_the_next_line_leaves_that_item_on_its_line() {
    assert_removal(
        "[\n  \"-t\", \"4\", \"-ngl\", \"99\",\n  \"--jinja\",\n]",
        &["-t", "4", "--jinja"],
        "[\n  \"-t\", \"4\",\n  \"--jinja\",\n]",
    );
    // The comment that ended the shared line keeps ending it.
    assert_removal(
        "[\n  \"-t\", \"4\", \"-ngl\", \"99\",   # sizes\n  \"--jinja\",\n]",
        &["-t", "4", "--jinja"],
        "[\n  \"-t\", \"4\",   # sizes\n  \"--jinja\",\n]",
    );
    // The first of a shared line goes: the next one takes its place on the line.
    assert_removal(
        "[\n  \"-ngl\", \"99\", \"-t\", \"4\",\n  \"--jinja\",\n]",
        &["-t", "4", "--jinja"],
        "[\n  \"-t\", \"4\",\n  \"--jinja\",\n]",
    );
}

#[test]
fn items_of_a_single_line_array_leave_it_a_single_line() {
    let line = "[\"-t\", \"4\", \"-ngl\", \"99\", \"--jinja\"]";
    assert_removal(
        line,
        &["-t", "4", "--jinja"],
        "[\"-t\", \"4\", \"--jinja\"]",
    );
    assert_removal(
        line,
        &["-ngl", "99", "--jinja"],
        "[\"-ngl\", \"99\", \"--jinja\"]",
    );
    assert_removal(
        line,
        &["-t", "4", "-ngl", "99"],
        "[\"-t\", \"4\", \"-ngl\", \"99\"]",
    );
    assert_removal(line, &[], "[]");
    assert_removal("[ \"-a\", \"-b\" ]", &["-a"], "[ \"-a\" ]");
    assert_removal("[ \"-a\", \"-b\" ]", &["-b"], "[ \"-b\" ]");
}

#[test]
fn every_item_of_a_list_can_go_and_it_stays_a_list() {
    assert_removal("[\n  \"-ngl\", \"99\",\n]", &[], "[\n]");
    assert_removal("[\n  \"-ngl\", \"99\"  # all\n]", &[], "[\n  # all\n]");
}

#[test]
fn profile_keys_are_inserted_after_the_rows_own_and_values_replaced_in_place() {
    let writes = [write("sampling.top_k", &["20"], false)];
    let tail = "\n[[models]]\nkey = \"n\"\nfile = \"n.gguf\"\ncontext = 1\nargs = []\n";
    let text = rewrite(&catalog("[]", tail), &edit(&[], &writes)).unwrap();
    assert_eq!(
        text,
        catalog(
            "[]",
            &format!("\n[models.profile.sampling]\ntop_k = 20\n{tail}")
        )
    );

    // A value that is there is replaced and keeps its spacing and its comment; one that already
    // says the same is not touched.
    let with = |value: &str| {
        catalog(
            "[]",
            &format!("\n[models.profile.sampling]\ntop_k = {value}   # why\n"),
        )
    };
    assert_eq!(
        rewrite(&with("40"), &edit(&[], &writes)).unwrap(),
        with("20")
    );
    assert_eq!(
        rewrite(&with("20"), &edit(&[], &writes)).unwrap(),
        with("20")
    );
}

#[test]
fn a_value_the_file_states_is_replaced_where_it_stands_in_any_file() {
    // Mixed line endings: a render would be refused, a replacement by position is not.
    let with = |temperature: &str, top_k: &str| {
        catalog(
            "[]",
            &format!(
                "\n[models.profile.sampling]\r\ntemperature = {temperature}   # why\ntop_k = {top_k}\n"
            ),
        )
    };
    let writes = [
        write("sampling.temperature", &["0.6"], false),
        write("sampling.top_k", &["20"], false),
    ];
    let edit = edit(&[], &writes);
    assert_eq!(
        rewrite(&with("'0.80'", "40"), &edit).unwrap(),
        with("'0.6'", "20"),
        "a literal string stays literal and a number stays a number"
    );
    assert_eq!(
        rewrite(&with("\"0.80\"", "40"), &edit).unwrap(),
        with("\"0.6\"", "20")
    );
    // The same values: nothing to change, nothing changed.
    assert_eq!(
        rewrite(&with("\"0.6\"", "20"), &edit).unwrap(),
        with("\"0.6\"", "20")
    );
    // A number that becomes text, and text that becomes a number.
    let writes = [write("sampling.top_k", &["0.5"], false)];
    assert_eq!(
        rewrite(
            &with("'1'", "40"),
            &RowEdit {
                writes: &writes,
                ..edit
            }
        )
        .unwrap(),
        with("'1'", "\"0.5\"")
    );
}

#[test]
fn an_edit_that_is_more_than_a_replacement_is_a_render() {
    let mixed = |tail: &str| catalog("[]", tail).replacen("key = \"m\"\n", "key = \"m\"\r\n", 1);
    let top_k = [write("sampling.top_k", &["20"], false)];
    // A key the file does not have, a list, a table where the value goes, and an argument that
    // leaves: each needs the render, which a file with mixed line endings does not allow.
    let cases = [
        (mixed(""), edit(&[], &top_k)),
        (
            mixed("\n[models.profile.placement]\noffload_rules = [\"a\"]\n"),
            RowEdit {
                writes: &[write("placement.offload_rules", &["b"], true)],
                ..edit(&[], &[])
            },
        ),
        (
            mixed("\n[models.profile]\nkv = { k = \"a\" }\n"),
            RowEdit {
                writes: &[write("kv", &["q8_0"], false)],
                ..edit(&[], &[])
            },
        ),
    ];
    for (text, edit) in cases {
        assert!(matches!(
            rewrite(&text, &edit),
            Err(RewriteError::Unreproducible)
        ));
    }
    let args = strings(&["-n"]);
    let removed = RowEdit {
        args: &args,
        ..edit(&[], &top_k)
    };
    let text = mixed("\n[models.profile.sampling]\ntop_k = 40\n")
        .replace("args = []", "args = [\"-n\", \"5\"]");
    assert!(matches!(
        rewrite(&text, &removed),
        Err(RewriteError::Unreproducible)
    ));
}

#[test]
fn words_are_written_as_numbers_where_they_are_whole_numbers_and_as_text_otherwise() {
    let cases = [
        (write("slots", &["4"], false), "slots = 4"),
        (
            write("max_output_tokens", &["-1"], false),
            "max_output_tokens = -1",
        ),
        (
            write("max_output_tokens", &["unlimited"], false),
            "max_output_tokens = \"unlimited\"",
        ),
        (
            write("slot_policy", &["shared_pool"], false),
            "slot_policy = \"shared_pool\"",
        ),
        (
            write("placement.gpu_layers", &["007"], false),
            "gpu_layers = \"007\"",
        ),
        (
            write("sampling.temperature", &["0.60"], false),
            "temperature = \"0.60\"",
        ),
        (
            write("placement.offload_rules", &["a=CPU", "b=CPU"], true),
            "offload_rules = [\"a=CPU\", \"b=CPU\"]",
        ),
        (
            write("placement.offload_rules", &["a=CPU"], true),
            "offload_rules = [\"a=CPU\"]",
        ),
        // The flag that keeps every layer's experts in memory is `on` to the cell, `all` in the file.
        (
            write("placement.moe_experts_in_ram", &["on"], false),
            "moe_experts_in_ram = \"all\"",
        ),
    ];
    for (write, line) in cases {
        let text = rewrite(&catalog("[]", ""), &edit(&[], &[write])).unwrap();
        assert!(text.contains(&format!("\n{line}\n")), "{line} in:\n{text}");
    }
    assert_eq!(cell_word("placement.moe_experts_in_ram", "all"), "on");
    assert_eq!(cell_word("placement.moe_experts_in_ram", "12"), "12");
    assert_eq!(cell_word("sampling.top_k", "all"), "all");
}

#[test]
fn a_switch_is_written_as_text_or_as_a_boolean_by_the_spelling() {
    let writes = [write("reasoning.preserve", &["on"], false)];
    let spelled = |spelling| {
        let edit = RowEdit {
            spelling,
            ..edit(&[], &writes)
        };
        rewrite(&catalog("[]", ""), &edit).unwrap()
    };
    assert!(spelled(Spelling::Plain).contains("\npreserve = \"on\"\n"));
    assert!(spelled(Spelling::Switch).contains("\npreserve = true\n"));
    // A switch the file states as a boolean already says it: nothing is touched.
    let says = catalog(
        "[]",
        "\n[models.profile.reasoning]\npreserve = true   # kept\n",
    );
    let edit = RowEdit {
        spelling: Spelling::Switch,
        ..edit(&[], &writes)
    };
    assert_eq!(rewrite(&says, &edit).unwrap(), says);
    // The second spelling is only worth trying when a word of the edit can be a switch.
    assert!(Spelling::Plain.matters(&[write("slots", &["4"], false)]));
    assert!(!Spelling::Switch.matters(&[write("slots", &["4"], false)]));
    assert!(Spelling::Switch.matters(&writes));
    assert!(Spelling::Switch.matters(&[write("x", &["false"], false)]));
}

#[test]
fn the_context_key_leaves_when_the_lift_moved_its_figure_and_not_otherwise() {
    let text = catalog("[]", "");
    let writes = [write("context_per_slot", &["4096"], false)];

    let kept = rewrite(&text, &edit(&[], &writes)).unwrap();
    assert!(kept.contains("context = 4096\n"), "{kept}");

    let dropped = rewrite(
        &text,
        &RowEdit {
            drop_context: true,
            ..edit(&[], &writes)
        },
    )
    .unwrap();
    assert!(!dropped.contains("context = 4096"), "{dropped}");
    assert!(dropped.contains("context_per_slot = 4096"), "{dropped}");
    assert!(dropped.parse::<DocumentMut>().is_ok(), "{dropped}");
}

#[test]
fn a_file_the_render_does_not_reproduce_is_refused_before_anything_is_edited() {
    let mixed = catalog("[]", "").replacen("key = \"m\"\n", "key = \"m\"\r\n", 1);
    assert!(matches!(
        rewrite(&mixed, &edit(&[], &[])),
        Err(RewriteError::Unreproducible)
    ));
    assert!(matches!(
        rewrite("not toml = = =", &edit(&[], &[])),
        Err(RewriteError::Parse(_))
    ));
}

#[test]
fn a_model_that_is_not_in_the_file_exactly_once_is_refused() {
    let twice = format!(
        "{}\n{}",
        catalog("[]", ""),
        "[[models]]\nkey = \"m\"\nfile = \"x\"\ncontext = 1\nargs = []\n"
    );
    for text in [
        twice,
        catalog("[]", "").replace("key = \"m\"", "key = \"other\""),
    ] {
        assert!(matches!(
            rewrite(&text, &edit(&[], &[])),
            Err(RewriteError::ModelNotUnique { .. })
        ));
    }
}

#[test]
fn a_profile_that_is_not_a_table_and_a_scalar_where_a_table_goes_are_refused() {
    let writes = [write("sampling.top_k", &["20"], false)];
    let scalar = catalog("[]", "").replace("args = []", "args = []\nprofile = 3");
    assert!(matches!(
        rewrite(&scalar, &edit(&[], &writes)),
        Err(RewriteError::WrongShape { key: "profile", .. })
    ));
    let in_the_way = catalog("[]", "\n[models.profile]\nsampling = 3\n");
    assert!(matches!(
        rewrite(&in_the_way, &edit(&[], &writes)),
        Err(RewriteError::FieldInTheWay { .. })
    ));
}

#[test]
fn error_text_is_unchanged() {
    let cases = [
        (
            RewriteError::Unreproducible,
            "the catalog cannot be rewritten byte for byte (mixed line endings are the usual cause; make them uniform first); nothing was changed",
        ),
        (
            RewriteError::ModelNotUnique {
                model: "m".to_owned(),
            },
            "model m must occur exactly once in the catalog",
        ),
        (
            RewriteError::WrongShape {
                model: "m".to_owned(),
                key: "args",
                shape: "a list",
            },
            "the `args` of model m is not a list",
        ),
        (
            RewriteError::FieldInTheWay {
                model: "m".to_owned(),
                field: "kv.v",
            },
            "the profile of model m states `kv.v` in a form that cannot take the edit; edit the file",
        ),
    ];
    for (error, text) in cases {
        assert_eq!(error.to_string(), text);
    }
}
