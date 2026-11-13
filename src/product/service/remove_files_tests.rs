//! WIN-227: "Remove … Also delete the model file" deletes every member the row owns — all shards of
//! a split GGUF, the prepared folder its arguments name, the folders of a download left empty — and
//! nothing the row cannot prove is its own.

use super::remove_files::OwnedFiles;
use crate::testkit::TempDir;
use std::path::Path;

fn catalog(model_dir: &Path, rows: &str) -> String {
    format!("[settings]\nmodel_dir = '{}'\n{rows}", model_dir.display())
}

#[test]
fn a_split_model_loses_every_shard_its_prepared_folder_and_its_empty_download_folders() {
    let temp = TempDir::new("remove-files");
    let models = temp.join("models");
    let repo = "unsloth/Big-GGUF";
    let one = temp.write(format!("models/{repo}/big-00001-of-00002.gguf"), "aaaa");
    let two = temp.write(format!("models/{repo}/big-00002-of-00002.gguf"), "bbbbbb");
    let pack = one.with_extension("prepared").join("pack");
    temp.write(
        format!("models/{repo}/big-00001-of-00002.prepared/pack/native_experts.txt"),
        "cc",
    );
    // Not the row's: another model of the same folder, and a prepared folder no argument names.
    let unrelated = temp.write("models/unsloth/other.gguf", "dd");
    let stray = temp.write("models/stray.prepared/x", "ee");
    let rows = format!(
        "[[models]]\nkey = 'big'\nfile = '{repo}/big-00001-of-00002.gguf'\nargs = ['--pack', '{}', '--spec', '4']\n",
        pack.display()
    );
    let text = catalog(&models, &rows);
    let removed = OwnedFiles::of(&text, "big")
        .expect("the row names a file")
        .delete()
        .expect("the delete");
    let value = removed.value();
    assert_eq!(value["freed_bytes"], 12, "{value}");
    assert!(!one.exists() && !two.exists(), "every shard goes");
    assert!(
        !one.with_extension("prepared").exists(),
        "the prepared folder goes"
    );
    assert!(
        !models.join(repo).exists(),
        "the empty repository folder goes"
    );
    assert!(unrelated.exists(), "a file of another model stays");
    assert!(
        models.join("unsloth").is_dir(),
        "a folder that still holds a file stays"
    );
    assert!(
        stray.exists(),
        "a prepared folder the row does not name stays"
    );
    assert!(models.is_dir(), "the model folder itself stays");
}

#[test]
fn a_file_or_prepared_folder_another_card_names_stays() {
    let temp = TempDir::new("remove-files-shared");
    let models = temp.join("models");
    let file = temp.write("models/shared.gguf", "aaaa");
    let pack = models.join("shared.prepared").join("pack");
    temp.write("models/shared.prepared/pack/a", "bb");
    let rows = format!(
        "[[models]]\nkey = 'one'\nfile = 'shared.gguf'\nargs = ['--pack', '{pack}']\n\n[[models]]\nkey = 'two'\nfile = 'shared.gguf'\nargs = ['--pack', '{pack}']\n",
        pack = pack.display()
    );
    let removed = OwnedFiles::of(&catalog(&models, &rows), "one")
        .expect("the row names a file")
        .delete()
        .expect("nothing to delete is no failure");
    assert_eq!(removed.value()["freed_bytes"], 0);
    assert!(file.exists() && pack.exists());
}

#[test]
fn a_model_outside_the_model_folder_keeps_its_folders() {
    let temp = TempDir::new("remove-files-own");
    let models = temp.join("models");
    std::fs::create_dir_all(&models).expect("the model folder");
    let own = temp.write("own/split/qwen-00001-of-00003.gguf", "a");
    temp.write("own/split/qwen-00002-of-00003.gguf", "b");
    // The third shard is not there: no member, no failure.
    let rows = format!("[[models]]\nkey = 'qwen'\nfile = '{}'\n", own.display());
    let removed = OwnedFiles::of(&catalog(&models, &rows), "qwen")
        .expect("the row names a file")
        .delete()
        .expect("the delete");
    assert_eq!(removed.value()["freed_bytes"], 2);
    assert!(
        temp.join("own/split").is_dir(),
        "a folder the person chose stays"
    );
}
