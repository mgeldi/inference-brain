//! A file the library ships, registered as the window registers a file the person chose, takes the
//! library's name and repository; any other file keeps the name it was given.
//!
//! The installed app showed `Qwen3.5-2B-Q4_K_M` for the small model of the library: the window
//! names a row after its file and sends no repository (`draftOf` in `screens/models/addModel.ts`),
//! and nothing on the way read the file as the candidate it is. The file here has the candidate's
//! size as a sparse file, so the size costs nothing.

use super::catalog;
use super::registered_name::{proposed_name, with_library_name};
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
        // Not the library's file: still named readably, without the quantisation.
        assert_eq!(draft.display_name, "Qwen3.5-2B", "{case}");
        assert_eq!(draft.model_ref, None, "{case}");
    }
}

#[test]
fn a_file_or_folder_that_is_no_library_model_is_named_readably() {
    let temp = TempDir::new("registered-name-readable");
    let named = |artifact: PathBuf, display: &str, model_ref: Option<&str>| {
        with_library_name(ModelDraft {
            display_name: display.into(),
            model_ref: model_ref.map(str::to_owned),
            ..chosen(artifact)
        })
        .display_name
    };
    // The file's own name, less the words of how it is stored.
    let gguf = file_at(&temp, "loose/gpt-oss-20b-MXFP4.gguf", 1);
    assert_eq!(named(gguf, "gpt-oss-20b-MXFP4", None), "gpt-oss-20b");
    let shard = file_at(&temp, "loose/Model-UD-IQ4_XS-00001-of-00004.gguf", 1);
    assert_eq!(
        named(shard, "Model-UD-IQ4_XS-00001-of-00004", None),
        "Model"
    );
    // A folder keeps the dot of its name, and a repository the row names speaks for it.
    let folder = temp.join("hf/qwen3-0.6b");
    std::fs::create_dir_all(&folder).unwrap();
    assert_eq!(named(folder.clone(), "qwen3-0.6b", None), "qwen3-0.6b");
    assert_eq!(
        named(folder, "qwen3-0.6b", Some("Qwen/Qwen3-0.6B")),
        "Qwen3-0.6B"
    );
    // A name that is only such words, and a name somebody typed, stand.
    let odd = file_at(&temp, "loose/Q8_0.gguf", 1);
    assert_eq!(named(odd, "Q8_0", None), "Q8_0");
    let typed = file_at(&temp, "loose/x-Q4_K_M.gguf", 1);
    assert_eq!(named(typed, "Mein Modell", None), "Mein Modell");
}

#[test]
fn the_name_a_gguf_header_states_comes_first() {
    let temp = TempDir::new("registered-name-header");
    let path = temp.join("loose/qwen3_8_27b-Q4_K_M.gguf");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let bytes = crate::testkit::Gguf::new()
        .string("general.architecture", "llama")
        .string("general.name", "Qwen3.8 27B")
        .bytes();
    std::fs::write(&path, bytes).unwrap();
    let draft = with_library_name(ModelDraft {
        display_name: "qwen3_8_27b-Q4_K_M".into(),
        ..chosen(path)
    });
    assert_eq!(draft.display_name, "Qwen3.8 27B");
}

#[test]
fn an_edited_edition_is_named_as_one_when_its_header_keeps_the_original_title() {
    let temp = TempDir::new("registered-name-edition");
    let named = |file: &str, title: &str| {
        let path = temp.join(file);
        let bytes = crate::testkit::Gguf::new()
            .string("general.architecture", "llama")
            .string("general.name", title)
            .bytes();
        std::fs::write(&path, bytes).unwrap();
        proposed_name(&path)
    };
    assert_eq!(
        named("Seer-7B-abliterated-Q4_K_M.gguf", "Seer 7B"),
        "Seer 7B Abliterated"
    );
    assert_eq!(
        named("Seer-7B-Uncensored-IQ4_XS.gguf", "Seer 7B uncensored"),
        "Seer 7B uncensored",
        "a title that says it stays as it is"
    );
}

#[test]
fn the_dialog_proposes_the_name_the_card_gets() {
    // The add dialog proposed "Qwen3-0.6B-Q8_0" and the card became "Qwen3 0.6B Instruct".
    let temp = TempDir::new("registered-name-proposed");
    let path = temp.join("own/Qwen3-0.6B-Q8_0.gguf");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let bytes = crate::testkit::Gguf::new()
        .string("general.architecture", "qwen3")
        .string("general.name", "Qwen3 0.6B Instruct")
        .bytes();
    std::fs::write(&path, bytes).unwrap();
    let proposed = proposed_name(&path);
    assert_eq!(proposed, "Qwen3 0.6B Instruct");
    let kept = with_library_name(ModelDraft {
        display_name: proposed.clone(),
        ..chosen(path)
    });
    assert_eq!(kept.display_name, proposed);
    // A library file is proposed by its label, any other by its name less the words of storage.
    let library = file_at(&temp, &format!("models/{REPO}/{FILE}"), SIZE);
    assert_eq!(proposed_name(&library), "Qwen3.5 2B");
    let loose = file_at(&temp, "loose/gpt-oss-20b-MXFP4.gguf", 1);
    assert_eq!(proposed_name(&loose), "gpt-oss-20b");
}
