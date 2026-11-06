//! The raw arguments of a row replaced in the catalog text, for a preview of what is still being
//! typed: which bytes change (the `args` list, and a key when the row had none) and which stay.

use super::{RewriteError, with_args};
use toml_edit::DocumentMut;

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(ToString::to_string).collect()
}

fn catalog(args: &str, tail: &str) -> String {
    format!(
        "# a note\nschema = 2\n\n[[models]]\nkey = \"m\"\nfile = \"m.gguf\"\ncontext = 4096\nargs = {args} # raw\n{tail}"
    )
}

fn args_of(text: &str) -> Vec<String> {
    let document = text.parse::<DocumentMut>().expect("the text is TOML");
    document["models"][0]["args"]
        .as_array()
        .expect("the row has an args list")
        .iter()
        .map(|item| item.as_str().expect("a string").to_owned())
        .collect()
}

#[test]
fn typed_arguments_replace_the_saved_ones_and_add_what_the_row_never_had() {
    let text = catalog(r#"["--jinja"]"#, "");

    let staged = with_args(
        &text,
        "m",
        &strings(&["--jinja", "-ngl", "99", "--no-mmap"]),
    )
    .unwrap();

    assert_eq!(
        args_of(&staged),
        strings(&["--jinja", "-ngl", "99", "--no-mmap"])
    );
    assert!(staged.starts_with("# a note\nschema = 2\n"), "{staged}");
    assert!(
        staged.contains("# raw"),
        "the comment beside the list stays: {staged}"
    );
}

#[test]
fn the_same_arguments_leave_the_text_byte_for_byte() {
    let text = catalog(
        r#"[ "--jinja" , "-ngl", "99" ]"#,
        "\n[[models]]\nkey = \"n\"\n",
    );

    let staged = with_args(&text, "m", &strings(&["--jinja", "-ngl", "99"])).unwrap();

    assert_eq!(staged, text);
}

#[test]
fn a_row_without_args_gets_the_key_and_an_empty_list_changes_nothing() {
    // The loader asks for the key, so a row without it is not a catalog; the rewrite still copes.
    let text = "schema = 2\n\n[[models]]\nkey = \"m\"\nfile = \"m.gguf\"\ncontext = 4096\n";

    assert_eq!(with_args(text, "m", &[]).unwrap(), text);
    let staged = with_args(text, "m", &strings(&["--jinja"])).unwrap();
    assert_eq!(args_of(&staged), strings(&["--jinja"]));
}

#[test]
fn another_row_keeps_its_arguments() {
    let text = format!(
        "{}\n[[models]]\nkey = \"n\"\nfile = \"n.gguf\"\ncontext = 4096\nargs = [\"-x\"]\n",
        catalog("[]", "")
    );

    let staged = with_args(&text, "m", &strings(&["--jinja"])).unwrap();

    let document = staged.parse::<DocumentMut>().unwrap();
    assert_eq!(document["models"][1]["args"][0].as_str(), Some("-x"));
    assert_eq!(args_of(&staged), strings(&["--jinja"]));
}

#[test]
fn a_quote_and_a_backslash_in_an_argument_read_back_as_typed() {
    let typed = strings(&["--chat-template", r#"he said "hi""#, r"C:\models\m.gguf"]);

    let staged = with_args(&catalog("[]", ""), "m", &typed).unwrap();

    assert_eq!(args_of(&staged), typed);
}

#[test]
fn a_model_the_catalog_lacks_and_a_list_that_is_not_one_are_refused() {
    let text = catalog(r#"["--jinja"]"#, "");
    assert!(matches!(
        with_args(&text, "absent", &strings(&["-x"])),
        Err(RewriteError::ModelNotUnique { .. })
    ));
    let shaped = catalog(r#""--jinja""#, "");
    assert!(matches!(
        with_args(&shaped, "m", &strings(&["-x"])),
        Err(RewriteError::WrongShape { key: "args", .. })
    ));
}

#[test]
fn a_file_with_mixed_line_endings_is_refused_and_nothing_is_changed() {
    let mixed = "schema = 2\r\n\n[[models]]\nkey = \"m\"\nfile = \"m.gguf\"\nargs = []\n";

    assert!(matches!(
        with_args(mixed, "m", &strings(&["-x"])),
        Err(RewriteError::Unreproducible)
    ));
}
