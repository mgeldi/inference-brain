//! What the window can set on a Strata or PolyStrata row (md1): the memory of one request
//! (`context_per_slot`, the engine's `--max-context`, which the adapter writes from the row) and the
//! thinking level (`reasoning.mode`, the engine's `--reasoning-effort`). Both go through the typed
//! profile edit that every other knob takes: the same lift, the same render. What stays out is
//! pinned too: the picture reader (`--vision`) has no place in the profile, because
//! `vision.projector = "auto"` states nothing on these engines and must keep doing so, and the
//! thinking budget has no option here.

use super::strata_follow_memory::{catalog_of, load};
use super::{model_mut, polystrata_config, request, strata_config, strings};
use crate::backend_kind::BackendKind;
use crate::backend_kind::knobs::Knob;
use crate::config::schema_v2::{Reasoning, ReasoningMode};
use crate::config::{Config, ModelConfig, Profile};
use crate::launch::knobs::{PrecedenceNote, RowKeys};
use crate::launch::lift::{KnobEdit, LiftError, LiftResult, edit_of, field_names, lift};
use crate::launch::resolve::typed_row;
use crate::launcher::build_command;
use crate::testkit::TempDir;

const STRATA_KEY: &str = "llama-test";
const POLY_KEY: &str = "polystrata-test";

fn rows(root: &TempDir) -> [(BackendKind, Config, &'static str); 2] {
    [
        (BackendKind::Strata, strata_config(root), STRATA_KEY),
        (BackendKind::PolyStrata, polystrata_config(root), POLY_KEY),
    ]
}

/// The value after the first `name` of the command the row `key` renders.
fn rendered(config: &Config, key: &str, name: &str) -> Option<String> {
    let command = build_command(config, &request(key, "balanced", None, &[])).unwrap();
    let at = command.args.iter().position(|arg| arg == name)?;
    command.args.get(at + 1).cloned()
}

/// The edit of the profile field `field` to `value`, lifted over the row `key`, and the catalog
/// once it is written the way `profile_edit` writes it: the profile, the arguments that stay and
/// the context the profile works out to.
fn edited(
    (kind, config, key): (BackendKind, &Config, &str),
    field: &str,
    value: &str,
) -> Result<(Config, Profile, LiftResult), LiftError> {
    let spec = kind.spec();
    let edit = edit_of(spec, field, value).unwrap();
    let row = config.resolve_model(key).unwrap();
    let mut profile = row.profile.clone().unwrap_or_default();
    let keys = RowKeys {
        context: Some(row.context),
        ..RowKeys::default()
    };
    let lifted = lift(spec, &row.args, &mut profile, &edit, &keys)?;
    let mut next = config.clone();
    let model = model_mut(&mut next, key);
    *model = lifted.edited_row(model, &profile);
    Ok((next, profile, lifted))
}

#[test]
fn the_memory_of_one_request_is_a_field_both_engines_edit_and_the_command_follows() {
    let root = TempDir::new("md1-memory");
    for (kind, config, key) in rows(&root) {
        let name = kind.as_str();
        assert!(
            field_names(kind.spec()).contains(&"context_per_slot"),
            "{name}"
        );
        let before = config.resolve_model(key).unwrap().context;
        assert_ne!(
            before, 200_000,
            "{name}: the fixture row is not at the new figure"
        );
        assert_eq!(
            rendered(&config, key, "--max-context"),
            Some(before.to_string()),
            "{name}"
        );

        let (next, profile, lifted) = edited((kind, &config, key), "context_per_slot", "200000")
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(profile.context_per_slot, Some(200_000), "{name}");
        // The row's `context` key moves into the profile, which may state it in one place only.
        assert_eq!(lifted.context, Some(before), "{name}");
        assert_eq!(next.resolve_model(key).unwrap().context, 200_000, "{name}");
        assert_eq!(
            rendered(&next, key, "--max-context"),
            Some("200000".to_owned()),
            "{name}"
        );
    }
}

#[test]
fn a_memory_the_option_does_not_take_is_not_an_edit() {
    let root = TempDir::new("md1-memory-refused");
    for (kind, config, key) in rows(&root) {
        for value in ["0", "4294967296", "many"] {
            let refused = edited((kind, &config, key), "context_per_slot", value);
            assert!(
                matches!(refused, Err(LiftError::ValueRefused { .. })),
                "{}: {value}: {refused:?}",
                kind.as_str()
            );
        }
    }
}

#[test]
fn the_memory_is_the_adapters_and_a_raw_option_for_it_is_still_refused() {
    let root = TempDir::new("md1-memory-raw");
    for (kind, mut config, key) in rows(&root) {
        model_mut(&mut config, key)
            .args
            .extend(strings(&["--max-context", "4096"]));
        let refused = build_command(&config, &request(key, "balanced", None, &[]))
            .unwrap_err()
            .to_string();
        assert!(
            refused.contains("--max-context"),
            "{}: {refused}",
            kind.as_str()
        );
    }
}

/// The row without any `--reasoning-effort` and its level.
fn without_effort(model: &mut ModelConfig) {
    while let Some(at) = model
        .args
        .iter()
        .position(|arg| arg == "--reasoning-effort")
    {
        model.args.drain(at..=(at + 1).min(model.args.len() - 1));
    }
}

/// The mode the profile holds for `word`: the three it names, and a level as the engine words it.
fn mode_of(word: &str) -> ReasoningMode {
    match word {
        "auto" => ReasoningMode::Auto,
        "on" => ReasoningMode::On,
        "off" => ReasoningMode::Off,
        level => ReasoningMode::Other(level.to_owned()),
    }
}

fn with_mode(config: &Config, key: &str, mode: ReasoningMode) -> Config {
    let mut next = config.clone();
    model_mut(&mut next, key).profile = Some(Profile {
        reasoning: Some(Reasoning {
            mode: Some(mode),
            ..Reasoning::default()
        }),
        ..Profile::default()
    });
    next
}

#[test]
fn the_thinking_level_is_reasoning_mode_and_the_budget_is_not_an_option_here() {
    let root = TempDir::new("md1-thinking-fields");
    for (kind, ..) in rows(&root) {
        let names = field_names(kind.spec());
        assert!(names.contains(&"reasoning.mode"), "{}", kind.as_str());
        assert!(!names.contains(&"reasoning.budget"), "{}", kind.as_str());
        assert!(!names.contains(&"reasoning.preserve"), "{}", kind.as_str());
    }
    // llama.cpp keeps its mode, its budget and its preserve switch.
    let llama = field_names(BackendKind::LlamaCpp.spec());
    for name in ["reasoning.mode", "reasoning.budget", "reasoning.preserve"] {
        assert!(llama.contains(&name), "{name}");
    }
}

#[test]
fn a_typed_thinking_level_is_the_servers_default_effort() {
    let root = TempDir::new("md1-thinking-render");
    for (kind, config, key) in rows(&root) {
        let name = kind.as_str();
        // The fixture rows state no level of their own to begin with.
        let mut plain = config.clone();
        without_effort(model_mut(&mut plain, key));
        assert_eq!(rendered(&plain, key, "--reasoning-effort"), None, "{name}");

        for (word, engine) in [
            ("off", "none"),
            ("low", "low"),
            ("medium", "medium"),
            ("high", "high"),
            ("xhigh", "xhigh"),
        ] {
            let typed = with_mode(&plain, key, mode_of(word));
            assert_eq!(
                rendered(&typed, key, "--reasoning-effort").as_deref(),
                Some(engine),
                "{name}: {word}"
            );
        }
        // `on` and `auto` name no level: the engine has no word for them, so they are refused
        // rather than ignored, and the thinking stays the model's own default.
        for word in ["on", "auto"] {
            let typed = with_mode(&plain, key, mode_of(word));
            let refused = build_command(&typed, &request(key, "balanced", None, &[]));
            assert!(refused.is_err(), "{name}: {word}");
        }
    }
}

#[test]
fn a_level_in_the_rows_arguments_lifts_to_the_profile_and_back_to_the_same_launch() {
    let root = TempDir::new("md1-thinking-lift");
    for (kind, mut config, key) in rows(&root) {
        let name = kind.as_str();
        let model = model_mut(&mut config, key);
        without_effort(model);
        model.args.extend(strings(&["--reasoning-effort", "xhigh"]));
        assert_eq!(
            rendered(&config, key, "--reasoning-effort").as_deref(),
            Some("xhigh"),
            "{name}"
        );
        // Editing the level moves the argument out of the row and writes it from the profile.
        let (next, profile, lifted) = edited((kind, &config, key), "reasoning.mode", "low")
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert!(
            !lifted.args.iter().any(|arg| arg == "--reasoning-effort"),
            "{name}: {:?}",
            lifted.args
        );
        assert_eq!(
            profile.reasoning.and_then(|reasoning| reasoning.mode),
            Some(mode_of("low")),
            "{name}"
        );
        let command = build_command(&next, &request(key, "balanced", None, &[])).unwrap();
        let count = command
            .args
            .iter()
            .filter(|arg| *arg == "--reasoning-effort")
            .count();
        assert_eq!(count, 1, "{name}");
        assert_eq!(
            rendered(&next, key, "--reasoning-effort").as_deref(),
            Some("low"),
            "{name}"
        );
        // `off` is the level `none`, in either direction.
        let (off, ..) = edited((kind, &config, key), "reasoning.mode", "off").unwrap();
        assert_eq!(
            rendered(&off, key, "--reasoning-effort").as_deref(),
            Some("none"),
            "{name}"
        );
    }
}

#[test]
fn the_picture_reader_has_no_place_in_the_profile_of_these_engines() {
    let root = TempDir::new("md1-vision");
    for (kind, ..) in rows(&root) {
        let name = kind.as_str();
        assert!(
            !field_names(kind.spec()).contains(&"vision.projector"),
            "{name}"
        );
        // Strata's `--vision` is a flag of the row's arguments, and a typed edit of it is refused
        // by name, not written as something the render ignores.
        let spec = kind.spec();
        if let Some(decl) = spec
            .knobs
            .iter()
            .find(|decl| decl.knob == Knob::Vision && decl.field == "enabled")
        {
            let edit = KnobEdit {
                knob: decl.knob,
                field: decl.field,
                value: "on".into(),
            };
            let refused = lift(
                spec,
                &[],
                &mut Profile::default(),
                &edit,
                &RowKeys::default(),
            );
            assert!(
                matches!(refused, Err(LiftError::NoTypedForm { .. })),
                "{name}: {refused:?}"
            );
        }
    }
}

#[test]
fn a_level_that_is_no_level_is_refused_when_the_catalog_loads_in_the_words_of_the_profile() {
    for kind in ["strata", "polystrata"] {
        let family = if kind == "strata" {
            "Strata"
        } else {
            "PolyStrata"
        };
        for word in ["on", "auto"] {
            let profile = format!("[models.profile]\nreasoning = {{ mode = \"{word}\" }}");
            let refused = load(&catalog_of(kind, &profile)).unwrap_err().to_string();
            assert_eq!(
                refused,
                format!(
                    "model `m`: {family} does not accept `{word}` for the typed knob `reasoning.mode`: it takes one of `off`, `low`, `medium`, `high`, `xhigh`"
                ),
                "{kind} {word}"
            );
        }
        // And the words it does take load.
        for word in ["off", "low", "medium", "high", "xhigh"] {
            let profile = format!("[models.profile]\nreasoning = {{ mode = \"{word}\" }}");
            let loaded = load(&catalog_of(kind, &profile));
            assert!(loaded.is_ok(), "{kind} {word}: {:?}", loaded.err());
        }
    }
}

#[test]
fn a_typed_level_next_to_the_rows_own_argument_comes_first_and_the_argument_wins() {
    let root = TempDir::new("md1-thinking-both");
    for (kind, config, key) in rows(&root) {
        let name = kind.as_str();
        let mut both = with_mode(&config, key, mode_of("low"));
        let model = model_mut(&mut both, key);
        without_effort(model);
        model.args.extend(strings(&["--reasoning-effort", "xhigh"]));
        let command = build_command(&both, &request(key, "balanced", None, &[])).unwrap();
        let levels: Vec<&str> = command
            .args
            .windows(2)
            .filter(|pair| pair[0] == "--reasoning-effort")
            .map(|pair| pair[1].as_str())
            .collect();
        // The typed one is written first and the row's own after it: the engine takes the later.
        assert_eq!(levels, ["low", "xhigh"], "{name}");
        // And the render says so: the raw argument overrides what the profile states.
        let row = both.resolve_model(key).unwrap();
        let profile = row.profile.clone().unwrap_or_default();
        let typed = typed_row(kind.spec(), key, &profile, &row.args).unwrap();
        assert!(
            typed.notes.contains(&PrecedenceNote::RawOverridesTyped {
                knob: Knob::Reasoning
            }),
            "{name}: {:?}",
            typed.notes
        );
    }
}
