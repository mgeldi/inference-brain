//! The configuration view is held to the catalog twice. Every key the documentation lists for a
//! table (the settings, a backend, a preset, a role, a model row, and each table of a row's
//! profile) and every key of the starter catalog is either kept by the view or left out on purpose,
//! so a key added tomorrow is a decision and not an accident. And the view keeps only what the
//! schema says, at every level: a name below an allowed key is not trusted, a value of the wrong
//! type does not survive, and nothing that was dropped is named.
use super::super::super::scrub::Home;
use super::schema::fields_of;
use super::{configuration_text, is_decided};
use serde_json::Value;

const DOCS: &str = include_str!("../../../../../docs/configuration.md");
const STARTER: &str = include_str!("../../../../../inference-brain.models.toml");

/// The keys in the rows of the table under `heading` (with its `#`s: `### \`[settings]\``), up to
/// the next heading of any level.
fn documented_keys(heading: &str) -> Vec<String> {
    let section = DOCS.split(heading).nth(1).unwrap_or_default();
    let end = ["\n## ", "\n### ", "\n#### "]
        .iter()
        .filter_map(|next| section.find(next))
        .min()
        .unwrap_or(section.len());
    section[..end]
        .lines()
        .filter_map(|line| line.strip_prefix("| `"))
        .filter_map(|row| row.split('`').next())
        .map(str::to_owned)
        .collect()
}

#[test]
fn every_documented_key_of_a_table_is_decided() {
    for (heading, table) in [
        ("### `[settings]`", "settings"),
        ("### `[backends.<id>]`", "backends"),
        ("### `[presets.<name>]`", "presets"),
        ("### `[roles.<name>]`", "roles"),
        ("### `[[models]]`", "models"),
        ("### `[models.profile]`", "profile"),
        ("#### `[models.profile.placement]`", "placement"),
        ("#### `[models.profile.speculative]`", "speculative"),
        ("#### `[models.profile.reasoning]`", "reasoning"),
        ("#### `[models.profile.sampling]`", "sampling"),
        ("#### `[models.profile.vision]`", "vision"),
        ("#### `[models.profile.rope]`", "rope"),
    ] {
        let keys = documented_keys(heading);
        assert!(!keys.is_empty(), "the docs have rows under {heading}");
        for key in keys {
            assert!(
                is_decided(table, &key),
                "{table} key `{key}` is documented, and the package neither keeps it nor leaves it out"
            );
        }
    }
}

#[test]
fn every_key_of_a_table_of_the_schema_is_documented() {
    for (heading, table) in [
        ("### `[settings]`", "settings"),
        ("### `[[models]]`", "models"),
        ("### `[models.profile]`", "profile"),
        ("#### `[models.profile.speculative]`", "speculative"),
        ("#### `[models.profile.sampling]`", "sampling"),
    ] {
        let documented = documented_keys(heading);
        for (key, _) in fields_of(table) {
            assert!(
                documented.iter().any(|found| found == key),
                "{table} key `{key}` is kept by the view and not documented under {heading}"
            );
        }
    }
}

#[test]
fn every_key_of_the_starter_catalog_is_decided() {
    let starter: toml::Table = STARTER.parse().unwrap();
    for (table, value) in &starter {
        let rows: Vec<&toml::Table> = match value {
            toml::Value::Table(settings) if table == "settings" => vec![settings],
            toml::Value::Table(named) => named.values().filter_map(toml::Value::as_table).collect(),
            toml::Value::Array(rows) => rows.iter().filter_map(toml::Value::as_table).collect(),
            _ => Vec::new(),
        };
        for row in rows {
            for key in row.keys() {
                assert!(
                    is_decided(table, key),
                    "{table} key `{key}` of the starter catalog"
                );
            }
        }
    }
}

/// The view of `catalog`, as the part carries it, read back as a document.
fn view_of(catalog: &str) -> (String, Value) {
    let text = configuration_text(catalog, &Home::none());
    let value = serde_json::from_str(&text).unwrap();
    (text, value)
}

/// A catalog that holds a planted word under a name no schema lists, at every level.
const BELOW: &str = r#"
schema = 2

[settings]
default_model = "alpha"
gateway_auth = "qzT02k"
future = "qzT01k"

[[models]]
key = "alpha"
prompt_cache = { token = "qzT03k" }
capabilities = { api_key = "qzT04k" }
task_horizons = { password = "qzT05k" }
traits = ["password qzT06k", 5]

[models.profile]
context_per_slot = 4096
api_key = "qzT07k"

[models.profile.sampling]
api_key = "qzT08k"
temperature = "0.80"

[models.profile.speculative]
token = "qzT09k"
model = "https://u:qzT10k@h.example/d.gguf"
"#;

#[test]
fn a_name_below_an_allowed_key_is_judged_by_the_schema_and_not_trusted() {
    let (text, view) = view_of(BELOW);

    for planted in [
        "qzT01k", "qzT02k", "qzT03k", "qzT04k", "qzT05k", "qzT06k", "qzT07k", "qzT08k", "qzT09k",
        "qzT10k",
    ] {
        assert!(!text.contains(planted), "{planted} is in the view: {text}");
    }
    let row = &view["models"][0];
    assert_eq!(row["key"], "alpha", "{text}");
    assert_eq!(row["profile"]["context_per_slot"], 4096);
    assert_eq!(row["profile"]["sampling"]["temperature"], "0.80");
    assert_eq!(
        view["settings"]["gateway_auth"], "[removed]",
        "a word that is not a mode"
    );
    assert_eq!(
        row["traits"][0], "[removed]",
        "a tag with a space is not a tag"
    );
    assert_eq!(
        row["profile"]["speculative"]["model"], "https://[removed]@h.example/d.gguf",
        "a URL keeps its host and path and loses its user info: {text}"
    );
}

#[test]
fn what_the_view_leaves_out_is_counted_and_never_named() {
    let (text, view) = view_of(BELOW);

    // future; prompt_cache, capabilities and task_horizons (not their types); the number in
    // `traits`; and the unknown keys of the profile, its sampling and its speculative tables.
    assert_eq!(view["fields_left_out"], 8, "{text}");
    for named in ["future", "api_key", "token", "password"] {
        assert!(
            !text.contains(named),
            "{named} names a field that was left out: {text}"
        );
    }
}

#[test]
fn a_value_of_the_wrong_type_does_not_survive() {
    let (text, view) = view_of(
        "[settings]\ndefault_port = \"8081\"\nprompt_cache = \"qzT11k\"\nreadiness_timeout_ms = 1.5\n\n[[models]]\nkey = 7\ncontext = \"qzT12k\"\n",
    );

    assert!(!text.contains("qzT1"), "{text}");
    assert_eq!(
        view["settings"]
            .as_object()
            .map(|keys| keys.keys().map(String::as_str).collect::<Vec<_>>()),
        Some(vec!["model_dir"]),
        "the portable export names the weights directory in any case: {text}"
    );
    assert_eq!(
        view["models"][0].as_object().map(serde_json::Map::len),
        Some(0),
        "{text}"
    );
    assert_eq!(view["fields_left_out"], 5);
}

#[test]
fn a_name_that_is_not_an_identifier_is_replaced_and_two_stay_two() {
    let (text, view) = view_of(
        "[presets.balanced]\nargs = []\n\n[presets.\"p@ss word\"]\nargs = []\n\n[presets.\"q@ss\"]\nargs = [\"-c\", \"4096\"]\n",
    );

    let presets = view["presets"].as_object().unwrap();
    assert_eq!(presets.len(), 3, "{text}");
    assert!(presets.contains_key("balanced"));
    assert!(
        presets.contains_key("[removed]") && presets.contains_key("[removed]#2"),
        "{text}"
    );
    assert!(!text.contains("ss"), "{text}");
}

#[test]
fn a_catalog_that_does_not_parse_is_a_fault_and_never_its_words() {
    let (text, view) = view_of("[settings]\nargs = [\n  qzT13k,\n]\n");

    assert!(!text.contains("qzT13k") && !text.contains('|'), "{text}");
    assert_eq!(view["error"]["kind"], "syntax", "{text}");
    assert_eq!(view["error"]["line"], 3, "{text}");
    assert_eq!(view["error"]["file"], "catalog");
    assert!(view.get("settings").is_none());
}

#[test]
fn no_catalog_yet_is_an_empty_view() {
    let (text, view) = view_of("");

    assert_eq!(view["fields_left_out"], 0, "{text}");
    assert_eq!(view.as_object().map(serde_json::Map::len), Some(1));
}

#[test]
fn an_argument_list_hides_the_value_after_a_credential_flag_and_pairs_a_header_with_itself() {
    let (text, view) = view_of(
        "[presets.balanced]\nargs = [\"-hft\", \"qzT20k\", \"--header\", \"Authorization: Bearer qzT21k\", \"--model-url\", \"https://u:qzT22k@h.example/m.gguf\", \"-H\", \"X-Api-Key: qzT23k\", \"-u\", \"user:qzT24k\", \"-ngl\", \"99\"]\n",
    );

    assert!(!text.contains("qzT2"), "{text}");
    let args = view["presets"]["balanced"]["args"].as_array().unwrap();
    assert!(
        args.iter().any(|arg| arg == "-ngl") && args.iter().any(|arg| arg == "99"),
        "{text}"
    );
}
