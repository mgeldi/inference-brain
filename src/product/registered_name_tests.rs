//! A file the library ships, registered as the window registers a file the person chose, takes the
//! library's name and repository; any other file keeps the name it was given.
//!
//! The installed app showed `Qwen3.5-2B-Q4_K_M` for the small model of the library: the window
//! names a row after its file and sends no repository (`draftOf` in `screens/models/addModel.ts`),
//! and nothing on the way read the file as the candidate it is. The file here has the candidate's
//! size as a sparse file, so the size costs nothing.

use super::catalog;
use super::registered_name::with_library_name;
use super::types::ModelDraft;
use crate::testkit::TempDir;
use serde_json::json;
use std::path::{Path, PathBuf};

/// The library's `qwen3.5-2b` candidate, as `pairs/candidates.toml` states it.
const REPO: &str = "unsloth/Qwen3.5-2B-GGUF";
const FILE: &str = "Qwen3.5-2B-Q4_K_M.gguf";
const SIZE: u64 = 1_280_835_840;

/// A sparse file of `size` bytes at `relative` under `temp`.
fn file_at(temp: &TempDir, relative: &str, size: u64) -> PathBuf {
    let path = temp.join(relative);
    std::fs::create_dir_all(path.parent().unwrap_or(Path::new("."))).unwrap();
    std::fs::File::create(&path).unwrap().set_len(size).unwrap();
    path
}

/// The draft the window sends for a file the person chose: the file's own name, no repository.
fn chosen(artifact: PathBuf) -> ModelDraft {
    ModelDraft {
        key: "qwen3-5-2b-q4-k-m".into(),
        display_name: "Qwen3.5-2B-Q4_K_M".into(),
        backend: "llama-cpp".into(),
        runtime_id: "llama-cpp-b11960".into(),
        artifact,
        model_ref: None,
        context: 4096,
        fields: json!({}),
    }
}

#[test]
fn a_library_file_where_a_download_puts_it_takes_the_candidates_name_and_repository() {
    let temp = TempDir::new("registered-name");
    let artifact = file_at(&temp, &format!("models/{REPO}/{FILE}"), SIZE);

    let draft = with_library_name(chosen(artifact));

    assert_eq!(draft.display_name, "Qwen3.5 2B");
    assert_eq!(draft.model_ref.as_deref(), Some(REPO));
    assert_eq!(
        draft.key, "qwen3-5-2b-q4-k-m",
        "the key the window asked for stands"
    );

    // The row the catalog writes carries both, which is what the recommendation reads as a model
    // that is already here.
    let text =
        catalog::upsert_model(&catalog::empty_catalog(&temp.join("models")), &draft).unwrap();
    assert!(text.contains("display_name = \"Qwen3.5 2B\""), "{text}");
    assert!(text.contains(&format!("model_ref = \"{REPO}\"")), "{text}");
}

#[test]
fn a_download_of_the_repository_names_the_file_alone_and_is_recognised_too() {
    let temp = TempDir::new("registered-name");
    let artifact = file_at(&temp, &format!("elsewhere/{FILE}"), SIZE);
    let draft = with_library_name(ModelDraft {
        model_ref: Some(REPO.into()),
        ..chosen(artifact)
    });
    assert_eq!(draft.display_name, "Qwen3.5 2B");
}

#[test]
fn a_name_the_person_typed_stands_and_another_file_keeps_its_own() {
    let temp = TempDir::new("registered-name");
    let library = file_at(&temp, &format!("models/{REPO}/{FILE}"), SIZE);
    let typed = with_library_name(ModelDraft {
        display_name: "My small model".into(),
        ..chosen(library)
    });
    assert_eq!(typed.display_name, "My small model");
    assert_eq!(
        typed.model_ref.as_deref(),
        Some(REPO),
        "the repository is still the file's"
    );

    for (case, artifact) in [
        (
            "another size",
            file_at(&temp, &format!("short/{REPO}/{FILE}"), SIZE - 1),
        ),
        (
            "not in the repository's folder",
            file_at(&temp, &format!("loose/{FILE}"), SIZE),
        ),
        ("not there", temp.join(format!("absent/{REPO}/{FILE}"))),
    ] {
        let draft = with_library_name(chosen(artifact));
        assert_eq!(draft.display_name, "Qwen3.5-2B-Q4_K_M", "{case}");
        assert_eq!(draft.model_ref, None, "{case}");
    }
}
