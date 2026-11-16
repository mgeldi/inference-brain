//! A home that has not been set up has no catalog yet, or one that holds no model: that is the
//! first run, and the Engines facts say nothing is wrong with the configuration. A catalog that has
//! content and does not load still says why (`EngineFacts::configuration_error`).

use super::*;
use crate::testkit::TempDir;

fn service_with(tmp: &TempDir, text: Option<&str>) -> ProductService {
    let mut paths = ProductPaths::from_root(tmp.join("data"));
    paths.catalog = tmp.join("workdir/inference-brain.models.toml");
    if let Some(text) = text {
        std::fs::create_dir_all(paths.catalog.parent().expect("a parent")).expect("the directory");
        std::fs::write(&paths.catalog, text).expect("a catalog");
    }
    ProductService::open_existing(paths, "unused".into()).expect("a service")
}

fn error_of(text: Option<&str>) -> Option<String> {
    let tmp = TempDir::new("first-run-catalog");
    service_with(&tmp, text)
        .engine_facts()
        .expect("facts")
        .configuration_error
}

#[test]
fn a_home_with_no_catalog_yet_has_no_configuration_error() {
    assert_eq!(error_of(None), None);
}

#[test]
fn an_empty_catalog_file_is_the_same_first_run() {
    assert_eq!(error_of(Some("")), None);
    assert_eq!(error_of(Some("\n  \n")), None);
}

#[test]
fn an_engine_alone_in_the_catalog_is_still_a_setup_to_come() {
    // What the first install of an engine writes on a home that was never set up: no `[settings]`, no model.
    let text = "schema = 2\n\n[backends.edge0]\nkind = \"edge0\"\nprogram = \"/opt/edge0/edge0-infer\"\n\n[presets.balanced]\nargs = []\n";
    assert_eq!(error_of(Some(text)), None);
}

#[test]
fn a_catalog_with_settings_that_does_not_load_still_says_so() {
    // Valid TOML with content, whose default model is none of its models: the daemon refuses it.
    let text = "schema = 2\n\n[settings]\ndefault_model = \"ghost\"\ndefault_preset = \"balanced\"\ndefault_port = 8081\n\n[presets.balanced]\nargs = []\n";
    let error = error_of(Some(text));
    assert!(
        error.is_some_and(|words| words.contains("inference-brain.models.toml")),
        "a catalog that has content and does not load keeps its banner"
    );
}

#[test]
fn a_catalog_with_a_model_but_no_settings_still_says_so() {
    let text = "schema = 2\n\n[[models]]\nkey = \"a\"\nfile = \"a.gguf\"\n";
    assert!(error_of(Some(text)).is_some());
}
