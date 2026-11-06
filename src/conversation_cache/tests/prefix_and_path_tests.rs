//! Two edges of the archive that are its own, in from the size of the module they live beside:
//! a path with no file name is a typed error and not a panic, and an anonymous prefix continues
//! its own prompt and never another one. The fixtures are the parent module's, reached through
//! `use super::*`.

use super::*;

#[test]
fn a_path_without_a_file_name_is_an_error_not_a_panic() {
    assert_eq!(file_name_of(Path::new("a/b.json")).unwrap(), "b.json");
    let error = file_name_of(Path::new("..")).unwrap_err();
    assert!(
        matches!(
            error,
            CacheError::Archive(ConversationArchiveError::NoFileName { .. })
        ),
        "{error:?}"
    );
    assert_eq!(error.to_string(), ".. has no file name");
}

#[test]
fn anonymous_prefix_accepts_continuation_but_never_another_prompt() {
    let a = request(None, serde_json::json!([{"role":"user","content":"A"}]));
    let b = request(None, serde_json::json!([{"role":"user","content":"B"}]));
    let next = request(
        None,
        serde_json::json!([{"role":"user","content":"A"},{"role":"assistant","content":"reply"},{"role":"user","content":"continue"}]),
    );
    assert!(a.is_prefix_of(&next));
    assert!(!a.is_prefix_of(&b));
}
