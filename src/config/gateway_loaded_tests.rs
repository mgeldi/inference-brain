//! `[settings].gateway_routing = "loaded"`: the third word of the routing setting. It loads like
//! the other two, round-trips through its display, and the words that are none of the three are
//! still refused at the load, by name, now naming all three.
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
fn a_catalog_that_says_loaded_serves_the_model_that_runs_under_any_name() {
    let config = parse_config(&catalog("gateway_routing = \"loaded\"")).unwrap();

    assert_eq!(config.settings.gateway_routing, GatewayRouting::Loaded);
    assert_eq!(config.settings.gateway_routing.to_string(), "loaded");
}

#[test]
fn a_word_beside_the_three_is_refused_in_the_words_that_name_all_three() {
    for word in ["Loaded", "LOADED", "load", "loaded ", "any", "pinned"] {
        let error = parse_config(&catalog(&format!("gateway_routing = \"{word}\""))).unwrap_err();

        assert!(
            matches!(error, ConfigError::SettingsGatewayRouting { .. }),
            "{word:?}: {error}"
        );
        assert_eq!(
            error.to_string(),
            format!("settings.gateway_routing is `{word}`, not `route`, `fixed` or `loaded`")
        );
    }
}

#[test]
fn the_default_is_still_route_and_the_words_of_the_other_two_still_load() {
    let silent = parse_config(&catalog("")).unwrap();
    assert_eq!(silent.settings.gateway_routing, GatewayRouting::Route);
    for (word, expected) in [
        ("route", GatewayRouting::Route),
        ("fixed", GatewayRouting::Fixed),
    ] {
        let config = parse_config(&catalog(&format!("gateway_routing = \"{word}\""))).unwrap();
        assert_eq!(config.settings.gateway_routing, expected, "{word}");
    }
}
