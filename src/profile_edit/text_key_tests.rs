//! A text key of a row set in the catalog text: the bytes that change and the bytes that stay.

use super::{RewriteError, with_text_key};

fn catalog(row_tail: &str) -> String {
    format!(
        "# a note\nschema = 2\n\n[[models]]\nkey = \"m\" # the key\nfile = \"m.gguf\"\n{row_tail}args = [\"-t\", \"4\"]\n\n[[models]]\nkey = \"n\"\nmmproj = \"other.gguf\"\n"
    )
}

#[test]
fn a_key_the_row_lacks_is_inserted_and_every_comment_stays() {
    let text = catalog("");

    let set = with_text_key(&text, "m", "mmproj", "/models/mm.gguf").unwrap();

    assert!(set.contains("mmproj = \"/models/mm.gguf\""), "{set}");
    assert!(set.starts_with("# a note\nschema = 2\n"), "{set}");
    assert!(set.contains("key = \"m\" # the key\n"), "{set}");
    assert!(
        set.contains("mmproj = \"other.gguf\""),
        "the other row keeps its own: {set}"
    );
    assert_eq!(set.matches("mmproj").count(), 2);
}

#[test]
fn a_key_the_row_states_is_replaced_where_it_stands_with_its_comment() {
    let text = catalog("mmproj = 'old.gguf' # the reader\n");

    let set = with_text_key(&text, "m", "mmproj", "new.gguf").unwrap();

    assert!(
        set.contains("mmproj = \"new.gguf\" # the reader\n"),
        "{set}"
    );
    assert!(!set.contains("old.gguf"), "{set}");
    assert_eq!(
        set.replace("mmproj = \"new.gguf\"", "mmproj = 'old.gguf'"),
        text,
        "only the value changed"
    );
}

#[test]
fn the_value_it_already_has_leaves_the_text_byte_for_byte() {
    let text = catalog("mmproj = 'same.gguf'\n");

    assert_eq!(
        with_text_key(&text, "m", "mmproj", "same.gguf").unwrap(),
        text
    );
}

#[test]
fn the_line_endings_of_the_file_stay_and_a_row_that_is_not_there_is_refused() {
    let text = catalog("").replace('\n', "\r\n");

    let set = with_text_key(&text, "m", "mmproj", "x.gguf").unwrap();

    assert!(set.contains("mmproj = \"x.gguf\"\r\n"), "{set:?}");
    assert_eq!(
        set.matches("\r\n").count(),
        set.matches('\n').count(),
        "{set:?}"
    );
    assert!(matches!(
        with_text_key(&text, "nope", "mmproj", "x"),
        Err(RewriteError::ModelNotUnique { .. })
    ));
}
