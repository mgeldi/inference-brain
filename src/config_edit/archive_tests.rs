//! The byte-preserving writes of the archive: `[models.archive]` and `[models.source]` go into one
//! row, and every other byte of the catalog stays where it was. The texts here are the shapes a real
//! catalog file has — a leading comment, a comment inside the row, a blank line between the rows, a
//! row that ends the file with no newline, a `models` array written inline, a file with CRLF — and
//! each write is compared against the text it must produce, not against a re-render.

use super::{ArchiveWrite, SourceWrite, clear_archive, set_archive};
use crate::config_edit::ConfigEditError;

/// A catalog with the comments and the spacing a hand-kept file has.
fn catalog() -> String {
    "# the catalog of this machine\nschema = 2\n\n[settings]\ndefault_model = \"alpha\"\nmodel_dir = \"models\"\n\n[backends.llama-cpp]\nkind = \"llama-cpp\"\nprogram = \"bin/server\"\n\n[presets.balanced]\nargs = []\n\n# the row that runs\n[[models]]\nkey = \"alpha\"\nfile = \"alpha.gguf\"\nalias = \"alpha\"\ncontext = 8192\nbackend_kind = \"llama-cpp\"\nargs = [\"-t\", \"4\"] # keep this comment\n\n[[models]]\nkey = \"beta\"\nfile = \"beta.gguf\"\nalias = \"beta\"\ncontext = 8192\nbackend_kind = \"llama-cpp\"\nargs = []\n"
        .to_owned()
}

/// The write of one card, with no origin.
fn write(model: &'static str) -> ArchiveWrite<'static> {
    ArchiveWrite {
        model,
        archived_at: "2026-11-04T09:12:31Z",
        freed_bytes: 1234,
        source: None,
    }
}

#[test]
fn the_archive_of_a_row_keeps_every_byte_of_the_rest_of_the_file() {
    let text = catalog();
    let edited = set_archive(&text, std::slice::from_ref(&write("alpha"))).expect("the write");
    let expected = text.replace(
        "args = [\"-t\", \"4\"] # keep this comment\n",
        "args = [\"-t\", \"4\"] # keep this comment\n\n[models.archive]\narchived_at = \"2026-11-04T09:12:31Z\"\nfreed_bytes = 1234\n",
    );
    assert_eq!(
        edited, expected,
        "the row's table is added at the end of its block"
    );
    assert!(
        edited.contains("# keep this comment"),
        "the row's comment stays"
    );
    assert!(
        edited.contains("# the catalog of this machine\nschema = 2"),
        "the file's first comment stays"
    );
    assert!(
        set_archive(&edited, std::slice::from_ref(&write("beta")))
            .expect("the second card")
            .contains("key = \"beta\"\nfile = \"beta.gguf\"\nalias = \"beta\"\ncontext = 8192\nbackend_kind = \"llama-cpp\"\nargs = []\n\n[models.archive]\narchived_at = \"2026-11-04T09:12:31Z\"\nfreed_bytes = 1234\n"),
        "the second write lands in the second row"
    );
}

#[test]
fn a_second_write_replaces_the_values_and_adds_no_second_table() {
    let text = catalog();
    let once = set_archive(&text, std::slice::from_ref(&write("alpha"))).expect("the first write");
    let twice = set_archive(
        &once,
        std::slice::from_ref(&ArchiveWrite {
            model: "alpha",
            archived_at: "2026-11-05T10:00:00Z",
            freed_bytes: 0,
            source: None,
        }),
    )
    .expect("the second write");
    assert_eq!(twice.matches("[models.archive]").count(), 1, "{twice}");
    assert!(
        twice.contains("archived_at = \"2026-11-05T10:00:00Z\""),
        "{twice}"
    );
    assert!(twice.contains("freed_bytes = 0"), "{twice}");
    assert!(
        !twice.contains("2026-11-04T09:12:31Z"),
        "the older value is replaced, not kept beside it"
    );
}

#[test]
fn one_write_archives_several_rows_and_renders_the_file_once() {
    let text = catalog();
    let writes = [write("alpha"), write("beta")];
    let edited = set_archive(&text, &writes).expect("the bulk write");
    assert_eq!(edited.matches("[models.archive]").count(), 2, "{edited}");
    assert_eq!(edited.matches("[[models]]").count(), 2, "no row was added");
    assert_eq!(edited.matches("key = \"alpha\"").count(), 1);
}

#[test]
fn the_origin_of_a_card_is_a_table_beside_the_archive() {
    let files = ["something-f16.gguf".to_owned()];
    let digests = ["e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855".to_owned()];
    let source = SourceWrite {
        repo: "someone/something",
        revision: Some("aabbcc"),
        files: &files,
        sha256: &digests,
    };
    let write = ArchiveWrite {
        model: "alpha",
        archived_at: "2026-11-04T09:12:31Z",
        freed_bytes: 0,
        source: Some(source),
    };
    let edited = set_archive(&catalog(), std::slice::from_ref(&write)).expect("the write");
    assert!(
        edited.contains("[models.source]\nrepo = \"someone/something\"\nrevision = \"aabbcc\"\nfiles = [\"something-f16.gguf\"]\nsha256 = [\"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\"]"),
        "{edited}"
    );
    assert!(edited.contains("[models.archive]"), "{edited}");
    // A source of no revision and no digest states the two keys it has.
    let bare_files = ["m.gguf".to_owned()];
    let no_digests: Vec<String> = Vec::new();
    let bare = SourceWrite {
        repo: "someone/something",
        revision: None,
        files: &bare_files,
        sha256: &no_digests,
    };
    let edited = set_archive(
        &catalog(),
        std::slice::from_ref(&ArchiveWrite {
            model: "alpha",
            archived_at: "2026-11-04T09:12:31Z",
            freed_bytes: 0,
            source: Some(bare),
        }),
    )
    .expect("the write of a bare origin");
    assert!(
        edited.contains("[models.source]\nrepo = \"someone/something\"\nfiles = [\"m.gguf\"]"),
        "{edited}"
    );
    assert!(!edited.contains("revision"), "no revision, no key");
    assert!(!edited.contains("sha256"), "no digest, no key");
}

#[test]
fn taking_the_archive_off_leaves_the_origin_and_everything_else() {
    let files = ["m.gguf".to_owned()];
    let no_digests: Vec<String> = Vec::new();
    let source = SourceWrite {
        repo: "someone/something",
        revision: Some("aabbcc"),
        files: &files,
        sha256: &no_digests,
    };
    let archived = set_archive(
        &catalog(),
        std::slice::from_ref(&ArchiveWrite {
            model: "alpha",
            archived_at: "2026-11-04T09:12:31Z",
            freed_bytes: 7,
            source: Some(source),
        }),
    )
    .expect("the archive");
    let live = clear_archive(&archived, "alpha").expect("the unarchive");
    assert!(!live.contains("[models.archive]"), "{live}");
    assert!(!live.contains("archived_at"), "the state is gone whole");
    assert!(
        live.contains("[models.source]\nrepo = \"someone/something\""),
        "{live}"
    );
    assert!(live.contains("# keep this comment"), "{live}");
    assert!(
        live.contains("# the catalog of this machine\nschema = 2"),
        "{live}"
    );
    assert_eq!(
        clear_archive(&live, "alpha").expect("a second one is the same file"),
        live,
        "taking the table off a row that has none writes the same text"
    );
}

#[test]
fn a_row_of_an_inline_models_array_takes_the_table_inline() {
    // The root key of the catalog in its inline spelling: a `models` array written *after* a table
    // header would be that table's key, so it goes above every table.
    let text = "schema = 2\nmodels = [ { key = \"alpha\", file = \"alpha.gguf\", alias = \"alpha\", context = 8192, backend_kind = \"llama-cpp\", args = [] } ]\n\n[settings]\ndefault_model = \"alpha\"\nmodel_dir = \"models\"\n\n[backends.llama-cpp]\nkind = \"llama-cpp\"\nprogram = \"bin/server\"\n\n[presets.balanced]\nargs = []\n";
    let edited = set_archive(text, std::slice::from_ref(&write("alpha"))).expect("the write");
    assert!(
        edited.contains("archive = { archived_at = \"2026-11-04T09:12:31Z\", freed_bytes = 1234 }"),
        "{edited}"
    );
    let live = clear_archive(&edited, "alpha").expect("the unarchive");
    assert_eq!(live, text, "the inline row is put back as it was");
}

#[test]
fn a_file_the_render_cannot_reproduce_is_refused_and_written_nowhere() {
    // Mixed line endings: the render would normalise them, and a writer that cannot state what the
    // file will look like writes nothing.
    let text = catalog().replace("alias = \"beta\"\n", "alias = \"beta\"\r\n");
    let error = set_archive(&text, std::slice::from_ref(&write("alpha")))
        .expect_err("the file is refused, not rewritten");
    assert!(
        matches!(error, ConfigEditError::RenderNotReproducible),
        "{error}"
    );
    assert!(
        matches!(
            clear_archive(&text, "alpha").expect_err("the same refusal for the removal"),
            ConfigEditError::RenderNotReproducible
        ),
        "the removal is guarded the same way"
    );
    // A file with one line ending throughout is fine, and keeps that ending.
    let crlf = catalog().replace('\n', "\r\n");
    let edited = set_archive(&crlf, std::slice::from_ref(&write("alpha"))).expect("a CRLF file");
    assert!(edited.contains("\r\n[models.archive]\r\n"), "{edited}");
    assert!(!edited.contains("[models.archive]\n\r"), "{edited}");
}

#[test]
fn a_key_no_row_carries_and_a_key_two_rows_carry_are_both_refused() {
    for (model, twice) in [("gamma", false), ("alpha", true)] {
        let text = if twice {
            format!(
                "{}[[models]]\nkey = \"alpha\"\nfile = \"a.gguf\"\nalias = \"alpha\"\ncontext = 8192\nbackend_kind = \"llama-cpp\"\nargs = []\n",
                catalog()
            )
        } else {
            catalog()
        };
        let error = set_archive(&text, std::slice::from_ref(&write(model)))
            .expect_err("one row per key, exactly");
        assert!(
            matches!(error, ConfigEditError::ModelNotUnique { model: ref key } if key == model),
            "{model}: {error}"
        );
    }
}

#[test]
fn a_write_of_no_rows_is_the_same_text() {
    let text = catalog();
    assert_eq!(set_archive(&text, &[]).expect("no write"), text);
}

#[test]
fn a_file_that_ends_without_a_newline_keeps_that_ending() {
    let text = catalog().trim_end().to_owned();
    let edited = set_archive(&text, std::slice::from_ref(&write("beta"))).expect("the write");
    assert!(
        edited.ends_with("freed_bytes = 1234"),
        "the file's last line stays open: {edited}"
    );
}
