//! A runtime mode profile the catalog declares as data: the launch its rows build, the mode names
//! it offers, and the `<profile>-<mode>` sampling presets of its rows (T-096, R-T096-1, R-T096-2).
//!
//! The built-in tables are the yardstick. A data profile that spells the rows of the `qwen`,
//! `qwen38` or `qwen40b` table in the file must launch exactly what that table launches, because
//! that is the whole point of the shape: the user writes the table they need, and the mode's launch
//! is built from it the same way.

use super::*;
use crate::backend_kind::BackendKind;
use crate::config::{DATA_MODE_WORDS, parse_config};
use crate::runtime_modes::overlay::effective_profile;

/// One `[[runtime_mode_profiles.<profile>.modes]]` row of `fields`.
fn mode_row(profile: &str, fields: &[(&str, &str)]) -> String {
    let body = fields
        .iter()
        .map(|(key, value)| format!("{key} = {value}\n"))
        .collect::<String>();
    format!("[[runtime_mode_profiles.{profile}.modes]]\n{body}")
}

/// A catalog of one llama.cpp row that names the profile `profile`. `declared` is the profile table
/// beside it, `profile` the row's own `[models.profile]` table.
fn catalog(profile: &str, declared: &str, row_profile: &str) -> String {
    format!(
        r#"
schema = 2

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
{row_profile}
{declared}
"#
    )
}

/// The row's typed profile that states the sampling preset `name` and nothing else.
fn sampling_preset_row(name: &str) -> String {
    format!("[models.profile]\nsampling = {{ preset = \"{name}\" }}\n")
}

/// The five rows of the built-in `qwen` table, spelled as catalog data.
fn qwen_rows() -> String {
    vec![
        vec![
            ("name", "\"coding\""),
            ("reasoning", "\"on\""),
            ("temperature", "\"0.6\""),
            ("top_p", "\"0.95\""),
            ("presence_penalty", "\"0.0\""),
            ("history", "\"keep\""),
        ],
        vec![
            ("name", "\"thinking\""),
            ("reasoning", "\"on\""),
            ("temperature", "\"1.0\""),
            ("top_p", "\"0.95\""),
            ("presence_penalty", "\"1.5\""),
            ("history", "\"keep\""),
        ],
        vec![
            ("name", "\"deep\""),
            ("reasoning", "\"on\""),
            ("temperature", "\"1.0\""),
            ("top_p", "\"0.95\""),
            ("presence_penalty", "\"1.5\""),
            ("history", "\"keep\""),
        ],
        vec![
            ("name", "\"instruct\""),
            ("reasoning", "\"off\""),
            ("temperature", "\"0.7\""),
            ("top_p", "\"0.80\""),
            ("presence_penalty", "\"1.5\""),
            ("history", "\"keep\""),
        ],
        vec![
            ("name", "\"fast\""),
            ("reasoning", "\"off\""),
            ("temperature", "\"0.7\""),
            ("top_p", "\"0.80\""),
            ("presence_penalty", "\"1.5\""),
            ("history", "\"keep\""),
        ],
    ]
    .into_iter()
    .map(|fields| mode_row("card", fields.as_slice()))
    .collect::<Vec<_>>()
    .join("\n")
}

/// The `qwen38` table as catalog data: the history is the request's, the mode is set by an effort,
/// and `instruct` reports the label of `fast`. The penalty every one of its rows takes is written out,
/// as the file must: a row states all three sampler values.
fn qwen38_rows() -> String {
    vec![
        vec![
            ("name", "\"fast\""),
            ("reasoning", "\"off\""),
            ("temperature", "\"0.7\""),
            ("top_p", "\"0.80\""),
            ("presence_penalty", "\"0.0\""),
            ("history", "\"request\""),
        ],
        vec![
            ("name", "\"instruct\""),
            ("label", "\"fast\""),
            ("reasoning", "\"off\""),
            ("temperature", "\"0.7\""),
            ("top_p", "\"0.80\""),
            ("presence_penalty", "\"0.0\""),
            ("history", "\"request\""),
        ],
        vec![
            ("name", "\"coding\""),
            ("reasoning", "\"on\""),
            ("effort", "\"low\""),
            ("temperature", "\"0.6\""),
            ("top_p", "\"0.95\""),
            ("presence_penalty", "\"0.0\""),
            ("history", "\"request\""),
        ],
        vec![
            ("name", "\"thinking\""),
            ("reasoning", "\"on\""),
            ("effort", "\"medium\""),
            ("temperature", "\"1.0\""),
            ("top_p", "\"0.95\""),
            ("presence_penalty", "\"0.0\""),
            ("history", "\"request\""),
        ],
        vec![
            ("name", "\"deep\""),
            ("reasoning", "\"on\""),
            ("effort", "\"xhigh\""),
            ("temperature", "\"1.0\""),
            ("top_p", "\"0.95\""),
            ("presence_penalty", "\"0.0\""),
            ("history", "\"request\""),
        ],
    ]
    .into_iter()
    .map(|fields| mode_row("card", fields.as_slice()))
    .collect::<Vec<_>>()
    .join("\n")
}

/// The `qwen40b` table as catalog data: no thinking history, and thinking takes no penalty.
fn qwen40b_rows() -> String {
    vec![
        vec![
            ("name", "\"coding\""),
            ("reasoning", "\"on\""),
            ("temperature", "\"0.6\""),
            ("top_p", "\"0.95\""),
            ("presence_penalty", "\"0.0\""),
            ("history", "\"drop\""),
        ],
        vec![
            ("name", "\"thinking\""),
            ("reasoning", "\"on\""),
            ("temperature", "\"1.0\""),
            ("top_p", "\"0.95\""),
            ("presence_penalty", "\"0.0\""),
            ("history", "\"drop\""),
        ],
        vec![
            ("name", "\"deep\""),
            ("reasoning", "\"on\""),
            ("temperature", "\"1.0\""),
            ("top_p", "\"0.95\""),
            ("presence_penalty", "\"0.0\""),
            ("history", "\"drop\""),
        ],
        vec![
            ("name", "\"instruct\""),
            ("reasoning", "\"off\""),
            ("temperature", "\"0.7\""),
            ("top_p", "\"0.80\""),
            ("presence_penalty", "\"1.5\""),
            ("history", "\"drop\""),
        ],
        vec![
            ("name", "\"fast\""),
            ("reasoning", "\"off\""),
            ("temperature", "\"0.7\""),
            ("top_p", "\"0.80\""),
            ("presence_penalty", "\"1.5\""),
            ("history", "\"drop\""),
        ],
    ]
    .into_iter()
    .map(|fields| mode_row("card", fields.as_slice()))
    .collect::<Vec<_>>()
    .join("\n")
}

/// The row of a catalog on the data profile `card`, whose modes are `rows`.
fn data_model(rows: &str) -> ModelConfig {
    parse_config(&catalog("card", rows, ""))
        .expect("the catalog of a data profile loads")
        .model("row")
        .expect("the row of the catalog")
        .clone()
}

/// The row of a catalog on a built-in profile: the yardstick of the data rows above.
fn built_in_model(profile: BuiltInProfile) -> ModelConfig {
    parse_config(&catalog(profile.as_str(), "", ""))
        .expect("the catalog of a built-in profile loads")
        .model("row")
        .expect("the row of the catalog")
        .clone()
}

#[test]
fn a_data_profile_launches_the_arguments_its_rows_declare() {
    let model = data_model(&qwen_rows());
    assert!(
        supports_runtime_modes(&model),
        "a row on a data profile of a backend that restarts for a mode has modes"
    );
    for mode in PRESET_MODE_LABELS {
        let data =
            preset_mode_launch_for_model(&model, mode).expect("the data profile has the mode");
        let built_in = preset_mode_launch(mode).expect("the built-in table has the mode");
        assert_eq!(data.args, built_in.args, "qwen {mode}: arguments");
        assert_eq!(data.label, built_in.label, "qwen {mode}: label");
        assert_eq!(
            data.preserve_thinking, built_in.preserve_thinking,
            "qwen {mode}: the history policy the row fixes"
        );
    }
}

#[test]
fn a_data_profile_leaves_the_history_to_the_request_when_its_row_says_to() {
    let model = data_model(&qwen38_rows());
    for keeps in [true, false] {
        for mode in PRESET_MODE_LABELS {
            let data =
                preset_mode_launch_for_model_with_preserve(&model, mode, keeps).expect("the mode");
            let built_in = qwen38_mode_launch(mode, keeps).expect("the built-in mode");
            assert_eq!(
                data.args, built_in.args,
                "qwen38 {mode} keeps {keeps}: arguments"
            );
            assert_eq!(data.label, built_in.label, "qwen38 {mode}: label");
            assert_eq!(
                data.preserve_thinking, built_in.preserve_thinking,
                "qwen38 {mode}: a row that asks the request answers it"
            );
        }
    }
    let instruct = preset_mode_launch_for_model_with_preserve(&model, "instruct", true)
        .expect("the row of a label of its own");
    assert_eq!(
        instruct.label, "fast",
        "the row's `label` is what the launch reports, as in the built-in table"
    );
}

#[test]
fn a_data_profile_that_drops_the_history_launches_like_the_built_in_that_does() {
    let model = data_model(&qwen40b_rows());
    let yardstick = built_in_model(BuiltInProfile::Qwen40b);
    for mode in PRESET_MODE_LABELS {
        let data = preset_mode_launch_for_model(&model, mode).expect("the mode");
        let built_in = preset_mode_launch_for_model(&yardstick, mode).expect("the built-in mode");
        assert_eq!(data.args, built_in.args, "qwen40b {mode}: arguments");
        assert_eq!(data.label, built_in.label, "qwen40b {mode}: label");
    }
}

#[test]
fn a_mode_the_rows_of_a_data_profile_do_not_have_is_refused() {
    let one = mode_row(
        "card",
        &[
            ("name", "\"coding\""),
            ("reasoning", "\"on\""),
            ("temperature", "\"0.6\""),
            ("top_p", "\"0.95\""),
            ("presence_penalty", "\"0.0\""),
            ("history", "\"keep\""),
        ],
    );
    let model = data_model(&one);
    let error =
        preset_mode_launch_for_model(&model, "deep").expect_err("the profile has no `deep` row");
    assert_eq!(
        error.to_string(),
        "mode `deep` is no mode of this model's profile; its modes are coding",
        "the refusal lists the profile's own row names, not the names of the built-in tables"
    );
    assert!(
        matches!(&error, ModeError::NotInProfile { mode, available } if mode == "deep" && available == "coding"),
        "{error:?}"
    );

    let error = preset_mode_launch_for_model(&model, "bogus")
        .expect_err("a word that is no mode at all is refused as before");
    assert_eq!(
        error.to_string(),
        "unknown mode `bogus`; expected fast, coding, thinking, deep, instruct, or manual",
        "a word no table has is the one refusal every table gives"
    );
}

#[test]
fn a_built_in_profile_refuses_a_mode_as_it_always_did() {
    let model = built_in_model(BuiltInProfile::Qwen);
    let error = preset_mode_launch_for_model(&model, "manual")
        .expect_err("`manual` rides no row of a table");
    assert_eq!(
        error.to_string(),
        "unknown mode `manual`; expected fast, coding, thinking, deep, instruct, or manual",
        "the text of the built-in tables is unchanged"
    );
}

#[test]
fn the_mode_names_of_a_data_profile_are_its_rows() {
    let model = data_model(&qwen38_rows());
    let mut names = applicable_mode_names(&model);
    names.sort();
    assert_eq!(
        names,
        ["coding", "deep", "fast", "instruct", "thinking"],
        "the names `POST /mode` accepts and the names a role's mode is checked against (R-7)"
    );
    let one = data_model(&mode_row(
        "card",
        &[
            ("name", "\"coding\""),
            ("reasoning", "\"on\""),
            ("temperature", "\"0.6\""),
            ("top_p", "\"0.95\""),
            ("presence_penalty", "\"0.0\""),
            ("history", "\"keep\""),
        ],
    ));
    assert_eq!(applicable_mode_names(&one), ["coding"]);
}

#[test]
fn the_profile_of_a_data_row_publishes_the_name_the_catalog_wrote() {
    let model = data_model(&qwen_rows());
    let profile = runtime_mode_profile(&model).expect("the row has a profile");
    assert_eq!(profile.word(), "card");
    assert_eq!(
        models::RuntimeModeProfile::from_word(profile.word()),
        models::RuntimeModeProfile::Unknown,
        "a name this build has no table of its own for is no built-in word on the wire"
    );
    assert_eq!(
        runtime_mode_profile(&built_in_model(BuiltInProfile::Qwen38)).map(|row| row.word()),
        Some("qwen38"),
        "a built-in row publishes the word it always did"
    );
}

#[test]
fn a_sampling_preset_of_a_data_profile_expands_to_its_row() {
    let text = catalog("card", &qwen_rows(), &sampling_preset_row("card-thinking"));
    let config = parse_config(&text).expect("the preset of the row's own profile expands");
    let model = config.model("row").expect("the row");
    let declared = model.profile.clone().expect("the row's typed profile");
    let effective = effective_profile(
        BackendKind::LlamaCpp.spec(),
        &model.key,
        &declared,
        model.runtime_mode_profile.as_ref(),
    )
    .expect("the row's own profile is in the preset namespace");
    let sampling = effective.sampling.clone().expect("the preset is expanded");
    assert_eq!(
        sampling.preset, None,
        "the name is gone once it is expanded"
    );
    assert_eq!(sampling.temperature.as_deref(), Some("1.0"));
    assert_eq!(sampling.top_p.as_deref(), Some("0.95"));
    assert_eq!(sampling.presence_penalty.as_deref(), Some("1.5"));
    assert_eq!(sampling.top_k.as_deref(), Some("20"));
    assert_eq!(sampling.min_p.as_deref(), Some("0.0"));
    assert_eq!(sampling.repeat_penalty.as_deref(), Some("1.0"));
    assert_eq!(sampling.frequency_penalty.as_deref(), Some("0.0"));
}

#[test]
fn a_built_in_sampling_preset_still_expands_for_a_row_of_a_data_profile() {
    let text = catalog("card", &qwen_rows(), &sampling_preset_row("qwen40b-coding"));
    let config = parse_config(&text).expect("the built-in namespace stays open");
    let model = config.model("row").expect("the row");
    let declared = model.profile.clone().expect("the row's typed profile");
    let effective = effective_profile(
        BackendKind::LlamaCpp.spec(),
        &model.key,
        &declared,
        model.runtime_mode_profile.as_ref(),
    )
    .expect("a row of a data profile may name a built-in preset");
    assert_eq!(
        effective
            .sampling
            .clone()
            .expect("expanded")
            .temperature
            .as_deref(),
        Some("0.6")
    );
}

#[test]
fn an_unknown_sampling_preset_of_a_data_profile_lists_its_names() {
    let text = catalog("card", &qwen38_rows(), &sampling_preset_row("card-nothing"));
    let config =
        parse_config(&text).expect("the catalog loads; the preset is refused at the launch");
    let model = config.model("row").expect("the row");
    let declared = model.profile.clone().expect("the row's typed profile");
    let error = effective_profile(
        BackendKind::LlamaCpp.spec(),
        &model.key,
        &declared,
        model.runtime_mode_profile.as_ref(),
    )
    .expect_err("a name no row of any profile has is refused");
    let text = error.to_string();
    for name in DATA_MODE_WORDS {
        assert!(
            text.contains(&format!("card-{name}")),
            "{text}: the known names include the data profile's card-{name}"
        );
    }
    assert!(
        text.contains("qwen-coding"),
        "{text}: and the built-in names it always listed"
    );
}

#[test]
fn the_mode_words_a_catalog_row_may_name_are_the_names_of_the_tables() {
    let words = ModeName::ALL
        .into_iter()
        .filter(|name| *name != ModeName::Manual)
        .map(|name| name.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        words, DATA_MODE_WORDS,
        "the words a data row may name are the names of the built-in tables: one list, checked \
         against the enum it stands for"
    );
}
