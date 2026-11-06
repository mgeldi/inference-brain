//! The profile `GET /models` publishes with each model: the catalog's own word, and only where
//! `ib mode` works on the model.
use super::*;
use crate::config::{BuiltInProfile, parse_config};
use serde_json::json;

const CATALOG: &str = include_str!("../../tests/fixtures/supervisor-catalog.toml");

#[test]
fn every_published_word_is_a_catalog_word_and_back() {
    for published in models::RuntimeModeProfile::KNOWN {
        let word = published.as_str();
        let built_in: BuiltInProfile = serde_json::from_value(json!(word))
            .unwrap_or_else(|error| panic!("`{word}` is not a catalog profile: {error}"));

        assert_eq!(known_profile(*published), Some(built_in), "{word}");
        assert_eq!(
            models::RuntimeModeProfile::from(built_in),
            *published,
            "{word}"
        );
        assert_eq!(
            models::RuntimeModeProfile::from_word(word),
            *published,
            "the name the daemon writes for a built-in profile reads back as that profile: {word}"
        );
    }
    assert_eq!(known_profile(models::RuntimeModeProfile::Unknown), None);
    assert_eq!(
        models::RuntimeModeProfile::from_word("qwen50"),
        models::RuntimeModeProfile::Unknown,
        "a name this build holds no table of its own for — a profile of a catalog among them — is \
         no built-in word"
    );
}

#[test]
fn a_model_publishes_the_name_of_its_profile_when_its_backend_restarts_to_change_mode() {
    let config = parse_config(CATALOG).unwrap();
    let mut published = Vec::new();
    for model in &config.models {
        let profile = runtime_mode_profile(model);
        assert_eq!(
            profile.is_some(),
            supports_runtime_modes(model),
            "{}",
            model.key
        );
        if let Some(profile) = profile {
            assert_eq!(
                Some(profile),
                model.runtime_mode_profile.as_ref(),
                "{}",
                model.key
            );
            published.push(profile.word().to_owned());
        }
    }
    published.sort_unstable();
    published.dedup();
    assert_eq!(
        published,
        ["qwen", "qwen38", "qwen40b"],
        "a fixture of built-in profiles publishes the words it always did"
    );
}

#[test]
fn a_profile_on_a_backend_that_cannot_restart_for_a_mode_is_not_published() {
    let config = parse_config(CATALOG).unwrap();
    let mut model = config
        .models
        .iter()
        .find(|model| supports_runtime_modes(model))
        .expect("the catalog has a model with runtime modes")
        .clone();
    assert!(runtime_mode_profile(&model).is_some());

    model.runtime_mode_profile = None;
    assert_eq!(runtime_mode_profile(&model), None);

    model.runtime_mode_profile = Some(RuntimeModeProfile::BuiltIn(BuiltInProfile::Qwen));
    model.backend_kind = BackendKind::NInfer;
    assert!(!model.backend_kind().capabilities().restart_modes);
    assert_eq!(runtime_mode_profile(&model), None);
}
