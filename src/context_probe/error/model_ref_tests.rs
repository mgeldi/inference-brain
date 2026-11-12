//! WIN-18 on every platform: a GGUF downloaded from a repository keeps its `model_ref` and is
//! probed by its file; only a row that names the repository and no file is refused as a
//! reference. The probe's own tests (`estimate_tests`) stand on Unix fake backends; this one reads
//! a catalog and starts nothing.
use crate::config::parse_config;
use crate::context_probe::error::ProbeError;
use crate::context_probe::probe_target_model;

const CATALOG: &str = include_str!("../../../tests/fixtures/catalog.toml");

fn catalog_with(file: &str) -> crate::config::Config {
    let row = format!(
        r#"
[[models]]
key = "downloaded"
file = "{file}"
model_ref = "example-org/Model-GGUF"
alias = "downloaded"
purpose = "test"
context = 4096
quant = "Q4"
kv = "auto"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "Synthetic fixture"
args = []
"#
    );
    parse_config(&format!("{CATALOG}{row}")).unwrap()
}

#[test]
fn a_downloaded_gguf_keeps_its_repository_reference_and_can_be_probed() {
    let config = catalog_with("Model-Q4_K_M.gguf");
    let model = probe_target_model(&config, "downloaded").unwrap();
    assert_eq!(model.file, "Model-Q4_K_M.gguf");
    assert_eq!(model.model_ref.as_deref(), Some("example-org/Model-GGUF"));
}

#[test]
fn a_row_that_names_only_the_repository_is_refused_as_a_reference() {
    let config = catalog_with("");
    let error = probe_target_model(&config, "downloaded").unwrap_err();
    assert!(matches!(error, ProbeError::ModelRef { .. }), "{error}");
}
