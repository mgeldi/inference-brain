//! A catalog text read once and loaded from its parse (`ParsedCatalog`, `Config::load_parsed`): the
//! catalog is the one `load_text` of the same text gives, the refusals are the ones a load of the
//! file gives, and the text is parsed the once.

use std::ffi::OsString;
use std::path::Path;

use super::ParsedCatalog;
use crate::config::{Config, ConfigError};
use crate::testkit::TempDir;

/// A catalog of one row, named by its first line, a comment (the name a test counts its parses
/// under).
fn catalog(tag: &str, extra: &str) -> String {
    format!(
        r#"{tag}
schema = 2

[settings]
default_model = "m"
default_preset = "balanced"
default_port = 8081
model_dir = "models"

[backends.engine]
kind = "llama-cpp"
program = "bin/server"

[presets.balanced]
args = []

[[models]]
key = "m"
file = "m.gguf"
alias = "m"
purpose = "test"
context = 4096
quant = "Q4"
kv = "q8_0"
backend = "synthetic"
backend_kind = "llama-cpp"
backend_runtime = "engine"
hint = "test"
args = ["-t", "4"]
{extra}"#
    )
}

fn no_environment(_: &str) -> Option<OsString> {
    None
}

#[test]
fn a_catalog_loaded_from_its_parse_is_the_catalog_loaded_from_its_text() {
    let temp = TempDir::new("host-config-parsed");
    let path = temp.join("catalog.toml");
    for extra in [
        "",
        "\n[models.profile]\nslots = 2\n",
        "\n[models.profile.kv]\nk = \"q8_0\"\nv = \"q8_0\"\n",
    ] {
        let text = catalog("# a catalog loaded from its parse", extra);
        let by_text = Config::load_text_with_env(&path, &text, no_environment).expect("loads");
        let parsed = ParsedCatalog::parse(&text).expect("parses");
        let by_parse =
            Config::load_parsed_with_env(&path, parsed, no_environment).expect("loads from parse");
        assert_eq!(by_parse, by_text, "{extra:?}");
    }
}

#[test]
fn the_rows_of_a_parse_are_the_rows_as_the_file_states_them() {
    let text = catalog("# rows as stated", "").replace("\"-t\", \"4\"", "\"${model_dir}/x\"");
    let parsed = ParsedCatalog::parse(&text).expect("parses");
    let [row] = parsed.models() else {
        panic!("one row");
    };
    assert_eq!(
        row.args,
        ["${model_dir}/x"],
        "the placeholder is not expanded in the parse"
    );
    let temp = TempDir::new("host-config-parsed-rows");
    let loaded = Config::load_parsed_with_env(&temp.join("catalog.toml"), parsed, no_environment)
        .expect("loads");
    assert_ne!(
        loaded.models.first().map(|row| row.args.clone()),
        Some(vec!["${model_dir}/x".to_owned()]),
        "the load expands it"
    );
}

#[test]
fn a_text_the_loader_refuses_is_refused_in_the_loaders_words() {
    let temp = TempDir::new("host-config-parsed-refusal");
    let path = temp.join("catalog.toml");
    for text in [
        "not toml = = =".to_owned(),
        catalog("# an unknown key", "unknown_key = 1\n"),
        catalog("# a newer file", "").replacen("schema = 2", "schema = 3", 1),
    ] {
        let by_text = Config::load_text_with_env(&path, &text, no_environment)
            .expect_err("the text is refused");
        let by_parse = ParsedCatalog::of_file(&path, &text).expect_err("the parse is refused");
        assert_eq!(by_parse.to_string(), by_text.to_string(), "{text}");
        assert!(matches!(by_parse, ConfigError::Parse { .. }), "{by_parse}");
    }
    // the plain parse carries the parser's words, without the file's name
    let plain = ParsedCatalog::parse("not toml = = =").expect_err("refused");
    assert!(!matches!(plain, ConfigError::Parse { .. }), "{plain}");
}

#[test]
fn a_load_from_a_parse_parses_nothing_and_a_load_of_the_text_parses_it_once() {
    let tag = "# parses of a load";
    let temp = TempDir::new("host-config-parsed-count");
    let path = Path::new(temp.path()).join("catalog.toml");
    let text = catalog(tag, "");

    let parsed = ParsedCatalog::parse(&text).expect("parses");
    assert_eq!(ParsedCatalog::parses_of(tag), 1);
    Config::load_parsed_with_env(&path, parsed.clone(), no_environment).expect("loads");
    Config::load_parsed_with_env(&path, parsed, no_environment).expect("loads again");
    assert_eq!(
        ParsedCatalog::parses_of(tag),
        1,
        "two loads from the parse read no text"
    );

    Config::load_text_with_env(&path, &text, no_environment).expect("loads");
    assert_eq!(
        ParsedCatalog::parses_of(tag),
        2,
        "a load of the text parses it, once"
    );
}
