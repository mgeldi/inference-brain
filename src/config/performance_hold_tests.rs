//! `[settings].performance_hold`: `best_effort` unless the catalog says `required`, and only
//! those two words.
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
fn a_catalog_that_says_nothing_starts_models_the_pc_cannot_hold_a_profile_for() {
    assert_eq!(
        parse_config(&catalog(""))
            .unwrap()
            .settings
            .performance_hold,
        HoldPolicy::BestEffort
    );
}

#[test]
fn the_two_words_are_read() {
    for (line, expected) in [
        ("performance_hold = \"best_effort\"", HoldPolicy::BestEffort),
        ("performance_hold = \"required\"", HoldPolicy::Required),
    ] {
        let config = parse_config(&catalog(line)).unwrap();

        assert_eq!(config.settings.performance_hold, expected, "{line}");
    }
}

#[test]
fn another_word_is_refused() {
    for line in [
        "performance_hold = \"Required\"",
        "performance_hold = \"on\"",
        "performance_hold = true",
        "performance_hold = \"\"",
    ] {
        assert!(parse_config(&catalog(line)).is_err(), "{line}");
    }
}
