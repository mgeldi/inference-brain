//! `[settings].load_last_model`: off unless the catalog says so, and only a boolean.
use super::*;

fn catalog(setting: &str) -> String {
    format!(
        r#"
[settings]
default_model = "minimal"
default_preset = "balanced"
default_port = 8081
llama_cpp_dir = "/tmp/llama.cpp"
model_dir = "/tmp/models"
{setting}

[[models]]
key = "minimal"
file = "minimal.gguf"
alias = "minimal"
purpose = "test"
context = 4096
quant = "Q4"
kv = "K=q8_0,V=q8_0"
backend = "raw llama.cpp"
hint = "test"
args = []
"#
    )
}

#[test]
fn a_catalog_that_says_nothing_does_not_load_the_last_model() {
    assert!(!parse_config(&catalog("")).unwrap().settings.load_last_model);
}

#[test]
fn the_setting_turns_it_on_and_off() {
    for (line, expected) in [
        ("load_last_model = true", true),
        ("load_last_model = false", false),
    ] {
        let config = parse_config(&catalog(line)).unwrap();

        assert_eq!(config.settings.load_last_model, expected, "{line}");
    }
}

#[test]
fn a_value_that_is_not_a_boolean_is_refused() {
    for line in [
        "load_last_model = 1",
        "load_last_model = \"yes\"",
        "load_last_model = \"true\"",
    ] {
        assert!(parse_config(&catalog(line)).is_err(), "{line}");
    }
}
