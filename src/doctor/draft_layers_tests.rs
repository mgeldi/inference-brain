//! A Strata row whose `--mtp` folder is not complete is a doctor note that names the folder and
//! the file (`backends::strata_mtp`): the launch it validates runs without its draft layers.

use super::*;
use crate::backends::strata::install_test_runtime;
use crate::testkit::{TempDir, isolate_cache_dirs};

/// The notes of validating the launch of the catalog's one model.
fn notes_of(config: &Config) -> Vec<String> {
    let model = config.model("llama-test").unwrap();
    let mut notes = Vec::new();
    let findings = Findings {
        notes: &mut notes,
        machine: None,
        reads_files: false,
    };
    validate_model(config, model, findings).unwrap();
    notes
}

#[test]
fn an_incomplete_mtp_folder_is_a_note_and_a_complete_one_is_none() {
    let root = TempDir::new("doctor-mtp");
    let mut config =
        crate::config::parse_config(include_str!("../../tests/fixtures/catalog.toml")).unwrap();
    config.settings.model_dir = root.join("models");
    isolate_cache_dirs(&mut config, &root);
    config.backends.get_mut("llama-cpp").unwrap().program = "/usr/bin/python3".into();
    install_test_runtime(&mut config, "llama-test", &root.join("runtime"));
    assert_eq!(notes_of(&config), Vec::<String>::new());
    let folder = root.join("runtime/mtp");
    std::fs::remove_file(folder.join("dense.bin")).unwrap();
    assert_eq!(
        notes_of(&config),
        [format!(
            "model llama-test: the --mtp folder {} has no dense.bin, so the model starts without \
             its draft layers and runs slower",
            folder.display()
        )]
    );
}
