//! A typed path reaches the engine as the path the catalog's placeholders name: a draft model of
//! `${model_dir}/draft.gguf` in the profile is a `-md` argument without the placeholder, as the
//! same text in `args` is (the loader expands both, so no adapter has to; the other engines have no
//! path knob to render yet, so `host_config::typed_path_tests` runs the expansion for one).

use super::request;
use crate::config::Config;
use crate::launch::argv::last_option_value;
use crate::launcher::build_command;
use crate::testkit::TempDir;

const DRAFT: &[&str] = &["-md", "--spec-draft-model", "--model-draft"];

/// A schema 2 llama.cpp catalog whose row names the draft model in the profile.
const CATALOG: &str = r#"schema = 2
[settings]
default_model = "m"
default_preset = "balanced"
default_port = 8081
model_dir = "models"

[backends.engine]
kind = "llama-cpp"
program = "/bin/true"

[presets.balanced]
args = []

[[models]]
key = "m"
file = "m.gguf"
alias = "m"
purpose = "test"
context = 4096
quant = "Q4"
kv = "K=q8_0,V=q8_0"
backend = "synthetic"
backend_kind = "llama-cpp"
backend_runtime = "engine"
hint = "test"
args = []

[models.profile]
speculative = { mode = "draft", model = "${model_dir}/draft.gguf" }
"#;

#[test]
fn llama_cpp_gets_the_draft_model_path_the_placeholder_names() {
    let temp = TempDir::new("typed-paths-llama");
    let path = temp.write("inference-brain.models.toml", CATALOG);
    let config = Config::load_with_env(&path, |_| None).unwrap();
    let command = build_command(&config, &request("m", "balanced", None, &[])).unwrap();
    let written = last_option_value(&command.args, DRAFT).unwrap();
    assert!(!written.contains("${"), "{written}");
    assert_eq!(
        std::path::Path::new(&written),
        config.settings.model_dir.join("draft.gguf")
    );
}
