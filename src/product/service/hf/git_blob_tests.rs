//! The git object id of a small file: the vectors are what `git hash-object` prints for the same
//! bytes (checked against git itself), so the id is the one a hub lists as a file's `blobId`.

use super::git_blob::{GIT_KEPT_MAX_BYTES, object_id, plain_object_id};

#[test]
fn the_object_id_is_what_git_hash_object_prints() {
    assert_eq!(object_id(b""), "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391");
    assert_eq!(
        object_id(b"hello\n"),
        "ce013625030ba8dba906f756967f9e9ca394464a"
    );
    assert_eq!(
        object_id(b"test content\n"),
        "d670460b4b4aece5915caf5c68d12f560a9fe3e4"
    );
    // a NUL byte inside the file is a byte of the file, not the end of the header
    assert_eq!(
        object_id(b"a\0b"),
        "20b5be91886d0b6f26dc98a225c0dac05fe2c86e"
    );
}

#[test]
fn the_id_commits_to_the_length_and_to_every_byte() {
    let id = object_id(b"hello\n");
    assert_ne!(object_id(b"hello"), id, "a byte fewer");
    assert_ne!(object_id(b"hello\n\n"), id, "a byte more");
    assert_ne!(object_id(b"hellp\n"), id, "a byte changed");
    assert_eq!(id.len(), 40);
    assert!(
        id.bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    );
}

#[test]
fn a_listed_object_id_is_forty_hex_digits_and_nothing_else() {
    let id = "CE013625030BA8DBA906F756967F9E9CA394464A";
    assert_eq!(
        plain_object_id(id).as_deref(),
        Some("ce013625030ba8dba906f756967f9e9ca394464a")
    );
    for refused in [
        "",
        "ce013625",
        &id[..39],
        &format!("{id}0"),
        &format!("{}g", &id[..39]),
    ] {
        assert_eq!(plain_object_id(refused), None, "{refused}");
    }
}

#[test]
fn only_a_small_file_is_taken_on_its_object_id() {
    // the hub keeps a file in git only up to 10 MB: the cap sits above that, below any weights file
    const { assert!(GIT_KEPT_MAX_BYTES > 10_000_000) };
    const { assert!(GIT_KEPT_MAX_BYTES < 100_000_000) };
}
