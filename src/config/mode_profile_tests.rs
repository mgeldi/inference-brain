//! A runtime mode profile declared as catalog data (`[runtime_mode_profiles.<name>]`): the load,
//! the names and the value rules of its rows. A row carries the fields of a `ModeProfile` row of
//! `runtime_modes`, so a catalog that names its own profile needs no new Rust variant, and the
//! built-in `qwen`, `qwen38` and `qwen40b` stay the default set (T-096, R-T096-1, R-T096-2).
//!
//! Every refusal is a typed `ConfigError` that names the profile and the mode it is about: those
//! words are what a person reads to fix their file, so the tests pin them.

use std::sync::Arc;

use super::*;

/// The fields of the shortest row a catalog can declare: the `coding` mode of the built-in `qwen`
/// table, in the words of the file.
const SHORTEST: [(&str, &str); 6] = [
    ("name", "\"coding\""),
    ("reasoning", "\"on\""),
    ("temperature", "\"0.6\""),
    ("top_p", "\"0.95\""),
    ("presence_penalty", "\"0.0\""),
    ("history", "\"keep\""),
];

/// One `[[runtime_mode_profiles.card.modes]]` row: the shortest row, with each named field set to
/// what the test asks (a field the shortest row does not have is added).
fn row(fields: &[(&str, &str)]) -> String {
    let mut built = SHORTEST.to_vec();
    for (key, value) in fields {
        match built.iter_mut().find(|(known, _)| known == key) {
            Some(slot) => slot.1 = value,
            None => built.push((key, value)),
        }
    }
    let body = built
        .iter()
        .map(|(key, value)| format!("{key} = {value}\n"))
        .collect::<String>();
    format!("[[runtime_mode_profiles.card.modes]]\n{body}")
}

/// The `runtime_mode_profiles` table of the profile `name`, with the rows the test declares.
fn profiles_of(name: &str, rows: &[String]) -> String {
    let header = format!("[runtime_mode_profiles.{name:?}]");
    let body = rows.concat().replace(
        "[[runtime_mode_profiles.card.modes]]",
        &format!("[[runtime_mode_profiles.{name:?}.modes]]"),
    );
    format!(
        "{header}
{body}"
    )
}

/// The `runtime_mode_profiles` table of the profile `card`, with the rows the test declares.
fn profiles(rows: &[String]) -> String {
    profiles_of("card", rows)
}

/// A catalog of one llama.cpp row that names the profile `profile`, with `declared` appended: the
/// shape of a real catalog, one row and the table beside it.
fn catalog(profile: &str, declared: &str) -> String {
    format!(
        r#"
[settings]
default_model = "row"
default_preset = "balanced"
default_port = 8081
model_dir = "/tmp/models"

[backends.llama-cpp]
kind = "llama-cpp"
program = "/opt/llama/llama-server"

[[models]]
key = "row"
file = "row.gguf"
alias = "row"
purpose = "test"
context = 4096
quant = "Q4"
kv = "K=q8_0,V=q8_0"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
runtime_mode_profile = "{profile}"
args = []
{declared}
"#
    )
}

/// A catalog whose row names `card` and whose only declared profile is the one `card` row.
fn data_catalog(rows: &[String]) -> String {
    catalog("card", &profiles(rows))
}

#[test]
fn a_catalog_profile_is_data_and_its_row_names_it() {
    // `coding` reports the label `fast`, which a row of the same profile with the same values
    // answers to: the one alias a table may state (see the label tests below).
    let fast = row(&[("name", "\"fast\""), ("effort", "\"low\"")]);
    let config = parse_config(&data_catalog(&[
        fast,
        row(&[("label", "\"fast\""), ("effort", "\"low\"")]),
    ]))
    .expect("a declared profile loads");
    let card = config
        .runtime_mode_profiles
        .get("card")
        .expect("the catalog's profile is in it");
    assert_eq!(card.name, "card");
    assert_eq!(card.modes.len(), 2);
    assert_eq!(card.modes[1].name, "coding");
    assert_eq!(card.modes[1].label, "fast");
    assert_eq!(card.modes[1].reasoning, ModeReasoning::On);
    assert_eq!(card.modes[1].effort.as_deref(), Some("low"));
    assert_eq!(card.modes[1].temperature, "0.6");
    assert_eq!(card.modes[1].top_p, "0.95");
    assert_eq!(card.modes[1].presence_penalty, "0.0");
    assert_eq!(card.modes[1].history, ModeHistory::Keep);
    assert_eq!(
        config.models[0].runtime_mode_profile,
        Some(RuntimeModeProfile::Declared(card.clone())),
        "the row's key resolves to the catalog's own profile"
    );
}

#[test]
fn a_row_without_a_label_reports_its_own_name() {
    let config = parse_config(&data_catalog(&[row(&[])])).expect("a row with no `label` loads");
    let card = &config.runtime_mode_profiles["card"];
    assert_eq!(
        card.modes[0].label, card.modes[0].name,
        "`label` defaults to `name`"
    );
    assert_eq!(card.modes[0].effort, None, "`effort` is optional");
}

#[test]
fn a_built_in_profile_keeps_its_table() {
    for profile in BuiltInProfile::ALL {
        let name = profile.as_str();
        let config = parse_config(&catalog(name, "")).expect("a built-in name loads");
        assert_eq!(
            config.models[0].runtime_mode_profile,
            Some(RuntimeModeProfile::BuiltIn(profile)),
            "{name}"
        );
        assert!(
            config.runtime_mode_profiles.is_empty(),
            "{name}: a built-in is no catalog data"
        );
    }
}

#[test]
fn a_profile_named_like_a_built_in_is_refused() {
    for profile in BuiltInProfile::ALL {
        let name = profile.as_str();
        let declared = profiles(&[row(&[])]).replace("card", name);
        let error = parse_config(&catalog(name, &declared))
            .expect_err("no catalog profile takes a built-in name")
            .to_string();
        assert!(error.contains(name), "{error}: names the profile");
        assert!(
            error.contains("built-in"),
            "{error}: says which name is taken"
        );
    }
}

#[test]
fn an_unknown_profile_name_is_refused_naming_the_names() {
    let error = parse_config(&catalog("strata-card", ""))
        .expect_err("a name no profile answers is a load error")
        .to_string();
    assert!(
        error.contains("strata-card"),
        "{error}: names the row's word"
    );
    for profile in BuiltInProfile::ALL {
        assert!(
            error.contains(profile.as_str()),
            "{error}: lists the built-in {}",
            profile.as_str()
        );
    }

    let error = parse_config(&catalog("cardd", &profiles(&[row(&[])])))
        .expect_err("a near miss of a catalog profile is refused too")
        .to_string();
    assert!(error.contains("cardd"), "{error}");
    assert!(
        error.contains("card"),
        "{error}: lists the profile the catalog declares"
    );
}

#[test]
fn a_bad_sampler_value_is_refused_naming_profile_and_mode() {
    for (key, value) in [
        ("temperature", "\"hot\""),
        ("top_p", "\"\""),
        ("presence_penalty", "\"1,5\""),
        // A TOML float loses the spelling of the text the server is handed (0.80 is not 0.8).
        ("temperature", "0.80"),
        ("top_p", "true"),
    ] {
        let config = data_catalog(&[row(&[(key, value)])]);
        let error = parse_config(&config)
            .expect_err("a sampler value that is no number is a load error")
            .to_string();
        assert!(
            error.contains("card"),
            "{error}: names the profile of {key}"
        );
        assert!(error.contains("coding"), "{error}: names the mode of {key}");
        assert!(error.contains(key), "{error}: names the {key} key");
    }
}

#[test]
fn a_sampler_count_written_without_quotes_keeps_its_digits() {
    let config = parse_config(&data_catalog(&[row(&[("temperature", "1")])]))
        .expect("a whole number is carried as its digits");
    assert_eq!(
        config.runtime_mode_profiles["card"].modes[0].temperature,
        "1"
    );
}

#[test]
fn a_word_that_is_no_mode_is_refused_naming_profile_and_mode() {
    for (key, value) in [
        ("name", "\"sideways\""),
        ("name", "\"manual\""),
        ("label", "\"sideways\""),
        ("reasoning", "\"maybe\""),
        ("history", "\"sideways\""),
        ("effort", "\"very-high\""),
    ] {
        let error = parse_config(&data_catalog(&[row(&[(key, value)])]))
            .expect_err("a word the built-in tables do not use is refused")
            .to_string();
        assert!(
            error.contains("card"),
            "{error}: names the profile of {key}"
        );
        assert!(
            error.contains("coding") || key == "name",
            "{error}: names the mode of {key}"
        );
        assert!(error.contains(key), "{error}: names the {key} key");
    }
}

#[test]
fn a_mode_row_refuses_a_key_it_does_not_have() {
    let error = parse_config(&data_catalog(&[row(&[("nucleus", "\"0.9\"")])]))
        .expect_err("the table of a mode row is strict")
        .to_string();
    assert!(error.contains("nucleus"), "{error}");
}

#[test]
fn a_profile_that_declares_no_mode_is_refused() {
    let empty = parse_config(&catalog("card", "[runtime_mode_profiles.card]\nmodes = []"))
        .expect_err("a profile with no mode is a typo");
    let error = empty.to_string();
    assert!(error.contains("card"), "{error}");

    let missing = parse_config(&catalog("card", "[runtime_mode_profiles.card]"))
        .expect_err("a profile of no `modes` table is a typo")
        .to_string();
    assert!(missing.contains("modes"), "{missing}");
}

#[test]
fn a_mode_named_twice_in_one_profile_is_refused() {
    let error = parse_config(&data_catalog(&[row(&[]), row(&[])]))
        .expect_err("one mode of one profile is one row")
        .to_string();
    assert!(error.contains("card"), "{error}: names the profile");
    assert!(error.contains("coding"), "{error}: names the mode");
}

#[test]
fn a_profile_name_follows_the_rules_of_every_catalog_name() {
    for name in ["card/row", "..", ""] {
        let declared = profiles_of(name, &[row(&[])]);
        let error = parse_config(&catalog(name, &declared))
            .expect_err("a profile name is a name of the catalog")
            .to_string();
        assert!(
            error.contains("runtime mode profile"),
            "{name:?}: {error}: names the table"
        );
        assert!(
            error.contains("ASCII letters, digits"),
            "{name:?}: {error}: says what a name may use"
        );
    }
}

#[test]
fn a_profile_the_no_row_names_is_still_data_and_loads() {
    let config = parse_config(&catalog("qwen", &profiles(&[row(&[])])))
        .expect("a declared profile a row does not name is allowed");
    assert_eq!(config.runtime_mode_profiles.len(), 1);
    assert_eq!(
        config.models[0].runtime_mode_profile,
        Some(RuntimeModeProfile::BuiltIn(BuiltInProfile::Qwen))
    );
}

#[test]
fn a_data_profile_loads_in_a_schema_2_and_in_a_v1_catalog() {
    let declared = profiles(&[row(&[])]);
    let v1 = catalog("card", &declared);
    assert!(parse_config(&v1).is_ok(), "a v1 catalog may declare one");
    let v2 = format!("schema = 2\n{v1}");
    assert!(parse_config(&v2).is_ok(), "and so may a schema 2 catalog");
}

/// A second row of the catalog `catalog` builds, on the profile `profile`: the rows of one catalog
/// that name one profile.
fn second_row(profile: &str) -> String {
    format!(
        r#"
[[models]]
key = "row-two"
file = "row-two.gguf"
alias = "row-two"
purpose = "test"
context = 4096
quant = "Q4"
kv = "K=q8_0,V=q8_0"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
runtime_mode_profile = "{profile}"
args = []
"#
    )
}

#[test]
fn the_rows_that_name_one_profile_share_it() {
    let declared = format!("{}{}", profiles(&[row(&[])]), second_row("card"));
    let config = parse_config(&catalog("card", &declared)).expect("two rows on one profile load");
    let (Some(RuntimeModeProfile::Declared(first)), Some(RuntimeModeProfile::Declared(second))) = (
        &config.models[0].runtime_mode_profile,
        &config.models[1].runtime_mode_profile,
    ) else {
        panic!("both rows name the profile of the catalog");
    };
    assert!(
        Arc::ptr_eq(first, second),
        "one profile, one allocation: a row holds the catalog's profile, not a copy of it"
    );
    assert!(
        Arc::ptr_eq(first, &config.runtime_mode_profiles["card"]),
        "and it is the catalog's own"
    );
}

#[test]
fn a_profile_named_like_a_built_in_in_another_case_is_refused() {
    for name in ["Qwen", "QWEN38", "qWeN40b", "Qwen40B"] {
        let error = parse_config(&catalog(name, &profiles_of(name, &[row(&[])])))
            .expect_err("a case of a built-in name is a near collision, not a name of its own")
            .to_string();
        assert!(error.contains(name), "{error}: names the profile");
        assert!(
            error.contains("built-in"),
            "{error}: says which name it is taken for"
        );
    }
    let error = parse_config(&catalog("Cards", &profiles_of("Cards", &[row(&[])])));
    assert!(error.is_ok(), "a capital letter alone is no collision");
}

#[test]
fn the_refusal_of_a_built_in_name_lists_the_built_in_names() {
    let error = parse_config(&catalog("qwen", &profiles_of("qwen", &[row(&[])])))
        .expect_err("a built-in name")
        .to_string();
    for profile in BuiltInProfile::ALL {
        assert!(
            error.contains(&format!("`{}`", profile.as_str())),
            "{error}: lists {}, from the list the build has",
            profile.as_str()
        );
    }
}

/// The rows of a profile in which `coding` reports the label `label` and a row `deep` is declared
/// with the fields `other` changed from the shortest row: the label names `deep`.
fn labelled(label: &str, other: &[(&str, &str)]) -> Vec<String> {
    let coding = row(&[("label", label)]);
    let mut other = other.to_vec();
    other.push(("name", "\"deep\""));
    vec![coding, row(&other)]
}

#[test]
fn a_label_that_names_a_different_row_is_refused() {
    // `coding` reports `deep`, and `deep` is a row of its own with other values: the launch of
    // `coding` would be known as `deep`, and a role that asks `deep` would be answered by it.
    for different in [
        ("temperature", "\"0.7\""),
        ("top_p", "\"0.80\""),
        ("presence_penalty", "\"1.5\""),
        ("reasoning", "\"off\""),
        ("history", "\"drop\""),
        ("effort", "\"low\""),
    ] {
        let error = parse_config(&data_catalog(&labelled("\"deep\"", &[different])))
            .expect_err("a label names a row that launches the same, or nothing")
            .to_string();
        let key = different.0;
        for word in ["card", "coding", "deep", "label"] {
            assert!(
                error.contains(word),
                "{error}: names {word} (the rows differ in {key})"
            );
        }
    }
}

#[test]
fn a_refused_label_is_a_typed_error_of_the_row() {
    let error = parse_config(&data_catalog(&labelled(
        "\"deep\"",
        &[("temperature", "\"0.7\"")],
    )))
    .expect_err("the rows differ");
    assert!(
        matches!(
            &error,
            ConfigError::ModeProfileLabel { profile, mode, label, .. }
                if profile == "card" && mode == "coding" && label == "deep"
        ),
        "{error:?}"
    );
}

#[test]
fn a_label_that_names_no_row_of_the_profile_is_refused() {
    // A one-row `coding` profile that reports `fast` reports a mode it does not have.
    let error = parse_config(&data_catalog(&[row(&[("label", "\"fast\"")])]))
        .expect_err("the profile has no `fast` row");
    assert!(
        matches!(
            &error,
            ConfigError::ModeProfileLabel { profile, mode, label, .. }
                if profile == "card" && mode == "coding" && label == "fast"
        ),
        "{error:?}"
    );
    let text = error.to_string();
    assert!(
        text.contains("no mode of the profile"),
        "{text}: says the label names no row"
    );
}

#[test]
fn a_label_that_names_a_row_with_the_same_values_loads() {
    // The alias a built-in table has (`qwen38` `instruct` reports `fast`), in either order.
    for rows in [
        labelled("\"deep\"", &[]),
        labelled("\"deep\"", &[]).into_iter().rev().collect(),
    ] {
        let config = parse_config(&data_catalog(&rows)).expect("the rows launch the same");
        let card = &config.runtime_mode_profiles["card"];
        let coding = card.modes.iter().find(|mode| mode.name == "coding");
        assert_eq!(coding.map(|mode| mode.label.as_str()), Some("deep"));
    }
    let own = parse_config(&data_catalog(&[row(&[("label", "\"coding\"")])]))
        .expect("a label that is the row's own name is no alias");
    assert_eq!(own.runtime_mode_profiles["card"].modes[0].label, "coding");
}
