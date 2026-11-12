//! The wrappers against the real Credential Manager of the Windows user running the tests. Every
//! test uses a name of its own and removes it again. The three answers of `read` (N-1) are what
//! these pin: a value, the store's own `ERROR_NOT_FOUND` as `Ok(None)`, and every other refusal
//! as `Err`.
use super::*;

/// A credential name no other test or user shares, removed when the guard goes.
struct Scratch(String);

impl Scratch {
    fn new(label: &str) -> Self {
        let name = format!("platform-test-{label}-{}", std::process::id());
        delete(&name).unwrap();
        Self(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // best effort: a leftover test credential is harmless and the next run replaces it
        let _ = delete(&self.0);
    }
}

/// What `read` answered, for a failure message: `None`, `Some` with the value's length, or the
/// error. Never the value's bytes, which stand for a secret.
fn shown(answer: &io::Result<Option<String>>) -> String {
    match answer {
        Ok(None) => "Ok(None)".to_owned(),
        Ok(Some(value)) => format!("Ok(Some(<{} bytes>))", value.len()),
        Err(error) => format!("Err({error})"),
    }
}

#[test]
fn the_target_is_the_product_prefix_and_the_name_ending_in_nul() {
    let expected: Vec<u16> = "InferenceBrain/HF_TOKEN\0".encode_utf16().collect();
    assert_eq!(target("HF_TOKEN"), expected);
}

#[test]
fn a_credential_round_trips_and_the_second_write_replaces_the_first() {
    let scratch = Scratch::new("round-trip");

    write(&scratch.0, b"first").unwrap();
    assert_eq!(read(&scratch.0).unwrap().as_deref(), Some("first"));
    write(&scratch.0, b"second, longer").unwrap();

    assert_eq!(read(&scratch.0).unwrap().as_deref(), Some("second, longer"));
}

#[test]
fn a_credential_that_is_not_there_reads_as_the_stores_own_none() {
    let scratch = Scratch::new("missing");

    // N-1: this is the answer that is the first start. `CredReadW` failing with `ERROR_NOT_FOUND`
    // is the store saying "there is no credential of that name", and nothing else says it.
    let answer = read(&scratch.0);
    assert!(
        matches!(answer, Ok(None)),
        "the store's own \"there is none\": {}",
        shown(&answer)
    );
}

#[test]
fn a_credential_with_no_value_is_no_value_and_no_miss() {
    let scratch = Scratch::new("empty-blob");

    write(&scratch.0, b"").unwrap();
    // A credential that carries no bytes is a read the caller must not answer with `""`: an empty
    // token is a guarded port that 401s everyone and says nothing. It is never `Ok(None)` either,
    // which would start a fresh token over a store that did answer.
    let answer = read(&scratch.0);
    assert!(answer.is_err(), "no value is a refusal: {}", shown(&answer));
}

#[test]
fn bytes_that_are_no_text_are_a_refusal_that_names_no_bytes() {
    let scratch = Scratch::new("not-utf8");

    write(&scratch.0, &[0xff, 0xfe]).unwrap();
    let answer = read(&scratch.0);
    let words = match &answer {
        Err(refused) => refused.to_string(),
        Ok(_) => panic!(
            "bytes that are no text are a read error, never a value: {}",
            shown(&answer)
        ),
    };
    assert!(
        !words.contains("\u{fffd}"),
        "the bytes of the secret are not in the words: {words}"
    );
}

#[test]
fn the_longest_value_is_stored_and_one_byte_more_is_refused_before_any_write() {
    let scratch = Scratch::new("limit");

    write(&scratch.0, &vec![b'x'; MAX_BLOB_BYTES]).unwrap();
    assert_eq!(
        read(&scratch.0).unwrap().map(|value| value.len()),
        Some(MAX_BLOB_BYTES)
    );
    delete(&scratch.0).unwrap();
    let error = write(&scratch.0, &vec![b'x'; MAX_BLOB_BYTES + 1]).unwrap_err();

    assert!(matches!(error, WriteError::TooLong), "{error}");
    let answer = read(&scratch.0);
    assert!(
        matches!(answer, Ok(None)),
        "one byte more was refused before any write: {}",
        shown(&answer)
    );
}

#[test]
fn delete_removes_a_credential_and_a_second_delete_still_succeeds() {
    let scratch = Scratch::new("delete");
    write(&scratch.0, b"value").unwrap();

    delete(&scratch.0).unwrap();
    let answer = read(&scratch.0);
    assert!(
        matches!(answer, Ok(None)),
        "a deleted credential is the store's own none: {}",
        shown(&answer)
    );

    delete(&scratch.0).unwrap();
}

#[test]
fn non_ascii_names_and_values_survive() {
    let scratch = Scratch::new("unicode-\u{e9}\u{4e16}");
    let value = "\u{e9}\u{4e16}\u{754c}";

    write(&scratch.0, value.as_bytes()).unwrap();

    assert_eq!(read(&scratch.0).unwrap().as_deref(), Some(value));
}
