//! "Remove … Also delete the model file" and the picture reader: the reader a row names goes with
//! it when it lies in the model folder and no other card names it, and stays when one does, when
//! it is somewhere else, or when the row names none.

use super::remove_files::OwnedFiles;
use crate::testkit::TempDir;
use std::path::Path;

fn catalog(model_dir: &Path, rows: &str) -> String {
    format!("[settings]\nmodel_dir = '{}'\n{rows}", model_dir.display())
}

fn row(key: &str, file: &str, reader: Option<&Path>) -> String {
    let mmproj = reader.map_or(String::new(), |path| {
        format!("mmproj = '{}'\n", path.display())
    });
    format!("[[models]]\nkey = '{key}'\nfile = '{file}'\n{mmproj}")
}

fn removed(text: &str, key: &str) -> serde_json::Value {
    OwnedFiles::of(text, key)
        .expect("the row names a file")
        .delete()
        .expect("the delete")
        .value()
}

#[test]
fn a_reader_only_this_row_names_goes_with_the_model_and_its_empty_folders() {
    let tmp = TempDir::new("remove-reader");
    let models = tmp.join("models");
    let model = tmp.write("models/org/repo/model.gguf", "aaaa");
    let reader = tmp.write("models/org/repo/mmproj-F16.gguf", "bbbbbb");
    let text = catalog(&models, &row("seer", "org/repo/model.gguf", Some(&reader)));

    let value = removed(&text, "seer");

    assert!(!model.exists() && !reader.exists(), "{value}");
    assert_eq!(value["freed_bytes"], 10, "{value}");
    assert!(!models.join("org").exists(), "the empty folders go too");
    assert!(models.is_dir(), "the model folder stays");
}

#[test]
fn a_reader_another_card_names_stays_whether_that_card_is_archived_or_not() {
    for archived in [false, true] {
        let tmp = TempDir::new("remove-reader-shared");
        let models = tmp.join("models");
        let model = tmp.write("models/one.gguf", "aaaa");
        tmp.write("models/two.gguf", "cc");
        let reader = tmp.write("models/other/repo/mmproj-F16.gguf", "bbbbbb");
        let mut second = row("two", "two.gguf", Some(&reader));
        if archived {
            second.push_str("archive = { archived_at = '2026-11-15' }\n");
        }
        let text = catalog(
            &models,
            &format!("{}{second}", row("one", "one.gguf", Some(&reader))),
        );

        let value = removed(&text, "one");

        assert!(!model.exists(), "the model goes");
        assert!(
            reader.exists(),
            "archived {archived}: the shared reader stays: {value}"
        );
        assert_eq!(value["freed_bytes"], 4);
    }
}

#[test]
fn a_reader_outside_the_model_folder_or_missing_is_never_deleted() {
    let tmp = TempDir::new("remove-reader-outside");
    let models = tmp.join("models");
    tmp.write("models/one.gguf", "aaaa");
    let outside = tmp.write("elsewhere/mmproj-F16.gguf", "bbbbbb");
    let text = catalog(&models, &row("one", "one.gguf", Some(&outside)));

    let value = removed(&text, "one");

    assert!(outside.exists(), "{value}");
    assert_eq!(value["freed_bytes"], 4);

    let gone = models.join("gone.gguf");
    tmp.write("models/two.gguf", "cc");
    let text = catalog(&models, &row("two", "two.gguf", Some(&gone)));
    assert_eq!(
        removed(&text, "two")["freed_bytes"],
        2,
        "a reader that is not there is no member"
    );
}

#[test]
fn a_row_with_no_reader_deletes_its_model_alone() {
    let tmp = TempDir::new("remove-reader-none");
    let models = tmp.join("models");
    tmp.write("models/one.gguf", "aaaa");
    let stray = tmp.write("models/mmproj-F16.gguf", "bbbbbb");
    let text = catalog(&models, &row("one", "one.gguf", None));

    removed(&text, "one");

    assert!(
        stray.exists(),
        "a file the row does not name is not the row's"
    );
}
