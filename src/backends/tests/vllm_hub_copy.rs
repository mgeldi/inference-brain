//! A vLLM row that names a hub id and has its downloaded copy in the models folder (a pair set up
//! by button, WIN-252) runs from the copy and is a local model: vLLM is not sent to fetch the id
//! again, and the model list weighs the folder instead of calling the model remote.

use super::{catalog, model_mut, request};
use crate::launcher::build_command;
use crate::testkit::TempDir;

const KEY: &str = "vllm-test";

#[test]
fn a_hub_id_with_its_copy_runs_from_the_copy() {
    let root = TempDir::new("vllm-hub-copy");
    let mut config = catalog(&root);
    model_mut(&mut config, KEY).file = "Qwen/Qwen3-4B".into();
    model_mut(&mut config, KEY).model_ref = Some("Qwen/Qwen3-4B".into());
    let copy = config.settings.model_dir.join("Qwen/Qwen3-4B");
    let row = config.models.iter().find(|model| model.key == KEY).unwrap();
    assert_eq!(row.local_artifact(&config.settings.model_dir), None);
    let fetched = build_command(&config, &request(KEY, "balanced", None, &[])).unwrap();
    assert_eq!(fetched.args[1], "Qwen/Qwen3-4B");

    std::fs::create_dir_all(&copy).unwrap();
    let row = config.models.iter().find(|model| model.key == KEY).unwrap();
    assert_eq!(
        row.local_artifact(&config.settings.model_dir),
        Some(copy.clone())
    );
    let command = build_command(&config, &request(KEY, "balanced", None, &[])).unwrap();
    assert_eq!(std::path::Path::new(&command.args[1]), copy);
}

#[test]
fn a_hub_id_without_a_file_stays_the_engine_s_to_fetch() {
    // An empty `file` would name the models folder itself, which is always there.
    let root = TempDir::new("vllm-hub-no-file");
    let mut config = catalog(&root);
    model_mut(&mut config, KEY).file = String::new();
    std::fs::create_dir_all(&config.settings.model_dir).unwrap();
    let row = config.models.iter().find(|model| model.key == KEY).unwrap();
    assert_eq!(row.hub_copy(&config.settings.model_dir), None);
    assert_eq!(row.local_artifact(&config.settings.model_dir), None);
}
