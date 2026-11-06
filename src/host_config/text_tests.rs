//! A catalog loaded from text (`Config::load_text_with_env`): the path names the directory the
//! text resolves in and is not read, so a candidate edit can be checked without a file for it.

use crate::config::Config;
use crate::testkit::TempDir;
use std::fs;

const CATALOG: &str = r#"[settings]
default_model = "m"
default_preset = "balanced"
default_port = 8081
model_dir = "models"

[backends.llama-cpp]
kind = "llama-cpp"
program = "bin/llama-server"

[[models]]
key = "m"
file = "m.gguf"
alias = "m"
purpose = "test"
context = 4096
quant = "Q4"
kv = "q8_0"
backend = "raw llama.cpp"
hint = "test"
args = ["${config_dir}/template"]
"#;

#[test]
fn a_text_loads_as_the_file_at_its_path_without_reading_it() {
    let temp = TempDir::new("host-config-text");
    let catalog = temp.join("models.toml");
    temp.write(
        "inference-brain.local.toml",
        "[settings]\nprompt_cache_dir = \"overlay-cache\"\n",
    );

    let loaded = Config::load_text_with_env(&catalog, CATALOG, |_| None).unwrap();

    // Relative paths, `${config_dir}` and the overlay resolve beside the path.
    assert_eq!(loaded.settings.model_dir, temp.join("models"));
    assert_eq!(loaded.settings.prompt_cache_dir, temp.join("overlay-cache"));
    assert_eq!(
        loaded.models[0].args,
        [format!("{}/template", temp.path().display())]
    );
    assert!(loaded.local_config_loaded);
    assert!(!catalog.exists(), "the path is not read, nor made");
    // And it is what the same text in a file loads as.
    fs::write(&catalog, CATALOG).unwrap();
    assert_eq!(Config::load_with_env(&catalog, |_| None).unwrap(), loaded);
}

#[test]
fn a_text_that_is_not_a_catalog_is_refused_naming_the_path() {
    let temp = TempDir::new("host-config-text");
    let catalog = temp.join("models.toml");

    let error = Config::load_text_with_env(&catalog, "not toml = = =", |_| None).unwrap_err();

    assert!(
        error.to_string().contains(&catalog.display().to_string()),
        "{error}"
    );
}
