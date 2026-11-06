//! `[settings].gateway_routing`: `route` (the default) lets a request that names another model
//! switch to it, `fixed` serves the model that runs and refuses the rest. The word is read at the
//! load, and an unknown word is refused there, by name.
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
fn a_catalog_that_says_nothing_routes() {
    let config = parse_config(&catalog("")).unwrap();

    assert_eq!(config.settings.gateway_routing, GatewayRouting::Route);
}

#[test]
fn the_routing_word_is_the_catalogs() {
    for (word, expected) in [
        ("route", GatewayRouting::Route),
        ("fixed", GatewayRouting::Fixed),
    ] {
        let config = parse_config(&catalog(&format!("gateway_routing = \"{word}\""))).unwrap();

        assert_eq!(config.settings.gateway_routing, expected, "{word}");
        assert_eq!(config.settings.gateway_routing.to_string(), word);
    }
}

#[test]
fn an_unknown_routing_word_is_refused_by_name() {
    for word in ["pinned", "Fixed", "ROUTE", ""] {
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
fn a_routing_word_that_is_not_text_is_refused() {
    assert!(parse_config(&catalog("gateway_routing = true")).is_err());
}
