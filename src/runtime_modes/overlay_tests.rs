//! Typed mode overlays, the sampling presets that expand from them and `reasoning.preserve`
//! (O-3): the overlay of a mode row says in the words of the typed profile what the row's
//! arguments say, `sampling.preset` names the sampling half of one overlay, and the thinking
//! history is one knob whose carriers agree.
use super::overlay::{ModeOverlay, effective_profile};
use super::*;
use crate::backend_kind::BackendKind;
use crate::backend_kind::knobs::Knob;
use crate::config::{BuiltInProfile, Config, ConfigError, Profile, RuntimeModeProfile};
use crate::launch::argv::option_occurrences;
use crate::launch::knobs::RowKeys;
use crate::launch::lift::{KnobEdit, LiftError, lift};
use crate::launch::resolve::typed_row;
use crate::launch::{LaunchCommand, LaunchRequest};
use crate::launcher::build_command;
use crate::testkit::{TempDir, isolate_cache_dirs, mode_launch_from_body};

const MODES: [&str; 5] = ["fast", "coding", "thinking", "deep", "instruct"];

/// The three tables, with the profile each one is for.
fn tables() -> [(BuiltInProfile, &'static [ModeProfile]); 3] {
    [
        (BuiltInProfile::Qwen, QWEN),
        (BuiltInProfile::Qwen38, QWEN38),
        (BuiltInProfile::Qwen40b, QWEN40B),
    ]
}

/// The launch of `mode` from a built-in profile's table.
fn built_in_launch(profile: BuiltInProfile, mode: &str, preserve: bool) -> ModeLaunch {
    profile_mode_launch(&RuntimeModeProfile::BuiltIn(profile), mode, preserve).unwrap()
}

/// The options of a mode that the typed profile has a field for.
const TYPED_OPTIONS: [&str; 9] = [
    "--reasoning",
    "--reasoning-budget",
    "--temp",
    "--top-k",
    "--top-p",
    "--min-p",
    "--repeat-penalty",
    "--presence-penalty",
    "--frequency-penalty",
];

fn typed_profile(overlay: &ModeOverlay) -> Profile {
    Profile {
        reasoning: Some(overlay.reasoning.clone()),
        sampling: Some(overlay.sampling.clone()),
        ..Profile::default()
    }
}

/// What the llama.cpp adapter writes for the typed profile `profile`, without any raw tail.
fn typed_args(profile: &Profile) -> Vec<String> {
    typed_row(BackendKind::LlamaCpp.spec(), "m", profile, &[])
        .unwrap()
        .args
}

fn values(args: &[String], option: &str) -> Vec<String> {
    option_occurrences(args, &[option])
        .into_iter()
        .filter_map(|(_, value)| value.map(str::to_owned))
        .collect()
}

fn count(args: &[String], flag: &str) -> usize {
    args.iter().filter(|arg| *arg == flag).count()
}

/// A schema 2 catalog of one row `m` on `kind` with `profile` after the row. The launch preset
/// `qwen-thinking` is there to show that the names of `sampling.preset` are not looked up in it.
fn catalog(kind: &str, profile: &str) -> String {
    format!(
        r#"schema = 2
[settings]
default_model = "m"
default_preset = "balanced"
default_port = 8081
model_dir = "/srv/models"

[backends.engine]
kind = "{kind}"
program = "/bin/true"

[presets.balanced]
args = []

[presets.qwen-thinking]
args = ["--top-k", "99"]

[[models]]
key = "m"
file = "m.gguf"
alias = "m"
purpose = "test"
context = 4096
quant = "Q4"
kv = "K=q8_0,V=q8_0"
backend = "synthetic"
backend_kind = "{kind}"
backend_runtime = "engine"
hint = "test"
args = []
{profile}
"#
    )
}

fn load(kind: &str, profile: &str) -> (TempDir, Result<Config, ConfigError>) {
    let temp = TempDir::new("overlay");
    let path = temp.write("inference-brain.models.toml", catalog(kind, profile));
    let loaded = Config::load_with_env(&path, |_| None);
    (temp, loaded)
}

/// The text of the refusal, or `None` when the catalog loads.
fn refusal(kind: &str, profile: &str) -> Option<String> {
    load(kind, profile).1.err().map(|error| error.to_string())
}

/// The command of the row `m` with the launch preset `preset`.
fn launch(kind: &str, profile: &str, preset: &str) -> LaunchCommand {
    launch_with(kind, profile, preset, &[])
}

/// [`launch`] with the arguments of a request (a runtime mode's, say).
fn launch_with(kind: &str, profile: &str, preset: &str, extra: &[String]) -> LaunchCommand {
    let (temp, loaded) = load(kind, profile);
    let mut config = loaded.unwrap();
    isolate_cache_dirs(&mut config, &temp);
    let request = LaunchRequest {
        model: "m".into(),
        preset: preset.into(),
        port: None,
        extra_args: extra.to_vec(),
    };
    build_command(&config, &request).unwrap()
}

#[test]
fn mode_overlays_render_the_same_arguments_as_the_tables_for_3_profiles_x_5_modes() {
    let mut checked = 0;
    for (profile, table) in tables() {
        assert_eq!(table.len(), MODES.len(), "{}", profile.as_str());
        for mode in MODES {
            let at = format!("{} {mode}", profile.as_str());
            let launch = built_in_launch(profile, mode, true);
            let row = table.iter().find(|row| row.name.as_str() == mode);
            let row = row.unwrap_or_else(|| panic!("{at}: no row"));
            let typed = typed_args(&typed_profile(&ModeOverlay::of(
                Mode::built_in(row),
                Some(true),
            )));

            for option in TYPED_OPTIONS {
                assert_eq!(
                    values(&typed, option),
                    values(&launch.args, option),
                    "{at} {option}"
                );
            }
            // Nothing else is written but the thinking history, which the next test compares.
            let written = |arg: &&String| arg.starts_with("--");
            for option in typed.iter().filter(written) {
                let known = TYPED_OPTIONS.contains(&option.as_str())
                    || REASONING_PRESERVE_FLAGS.contains(&option.as_str());
                assert!(known, "{at}: {option}");
            }
            checked += 1;
        }
    }
    assert_eq!(checked, 15);
}

#[test]
fn sampling_preset_expands_from_the_mode_tables_and_typed_fields_override() {
    let preset = "[models.profile]\nsampling = { preset = \"qwen-thinking\" }";
    let args = launch("llama-cpp", preset, "balanced").args;
    for (option, value) in [
        ("--temp", "1.0"),
        ("--top-k", "20"),
        ("--top-p", "0.95"),
        ("--min-p", "0.0"),
        ("--repeat-penalty", "1.0"),
        ("--presence-penalty", "1.5"),
        ("--frequency-penalty", "0.0"),
    ] {
        assert_eq!(values(&args, option), [value], "{option}");
    }
    // The sampling half only: the preset does not switch thinking on.
    assert!(values(&args, "--reasoning").is_empty());

    // A typed field next to the preset overrides the expanded value, field by field.
    let overridden =
        "[models.profile]\nsampling = { preset = \"qwen-thinking\", temperature = \"0.8\" }";
    let args = launch("llama-cpp", overridden, "balanced").args;
    assert_eq!(values(&args, "--temp"), ["0.8"]);
    assert_eq!(values(&args, "--top-p"), ["0.95"]);
    assert_eq!(values(&args, "--presence-penalty"), ["1.5"]);

    // The names are a namespace of their own: the launch preset that happens to be called
    // `qwen-thinking` is the request's, and is neither read for the expansion nor changed by it.
    let fast = "[models.profile]\nsampling = { preset = \"qwen-fast\" }";
    let args = launch("llama-cpp", fast, "qwen-thinking").args;
    assert_eq!(values(&args, "--temp"), ["0.7"]);
    assert_eq!(values(&args, "--top-k"), ["20", "99"]);
}

/// The value of `key` in the `--chat-template-kwargs` of `args`.
fn kwargs_flag(args: &[String], key: &str) -> Option<bool> {
    let blob = values(args, "--chat-template-kwargs").pop()?;
    serde_json::from_str::<Value>(&blob)
        .ok()?
        .get(key)?
        .as_bool()
}

#[test]
fn preserve_thinking_renders_each_carrier_and_the_flag_and_kwargs_agree() {
    // llama.cpp: the flag pair; NInfer: its own flag, which has no off spelling.
    for (word, flag) in [
        ("true", "--reasoning-preserve"),
        ("false", "--no-reasoning-preserve"),
    ] {
        let profile = format!("[models.profile]\nreasoning = {{ preserve = {word} }}");
        let args = launch("llama-cpp", &profile, "balanced").args;
        let other = if word == "true" {
            "--no-reasoning-preserve"
        } else {
            "--reasoning-preserve"
        };
        assert_eq!((count(&args, flag), count(&args, other)), (1, 0), "{word}");
    }
    let unset = launch(
        "llama-cpp",
        "[models.profile]\nreasoning = { mode = \"on\" }",
        "balanced",
    );
    assert_eq!(preserve_thinking_from_args(&unset.args), None);
    let on = "[models.profile]\nreasoning = { preserve = true }";
    assert_eq!(
        count(
            &launch("ninfer", on, "balanced").args,
            "--preserve-thinking"
        ),
        1
    );
    let off = "[models.profile]\nreasoning = { preserve = false }";
    assert_eq!(
        count(
            &launch("ninfer", off, "balanced").args,
            "--preserve-thinking"
        ),
        0
    );
    // An engine with no such option refuses the knob by name.
    let text = refusal("vllm", on).unwrap();
    assert_eq!(
        text,
        "model `m`: vLLM has no option for the typed knob `reasoning.preserve`"
    );

    // The key of the template kwargs is a carrier of the same knob: the lift of the flag refuses
    // while the row's tail holds it, because moving the flag ahead of the key would change which
    // wins. A flag alone lifts into the profile, in both spellings.
    let spec = BackendKind::LlamaCpp.spec();
    let edit = |value: &str| KnobEdit {
        knob: Knob::Reasoning,
        field: "preserve",
        value: value.into(),
    };
    let tail = |items: &[&str]| items.iter().map(ToString::to_string).collect::<Vec<_>>();
    let row = tail(&[
        "--chat-template-kwargs",
        r#"{"preserve_thinking":false}"#,
        "--reasoning-preserve",
    ]);
    let refused = lift(
        spec,
        &row,
        &mut Profile::default(),
        &edit("on"),
        &RowKeys::default(),
    );
    assert!(
        matches!(
            refused,
            Err(LiftError::CarrierInTail {
                field: "preserve",
                option: "--chat-template-kwargs"
            })
        ),
        "{refused:?}"
    );
    for (flag, expected) in [
        ("--reasoning-preserve", true),
        ("--no-reasoning-preserve", false),
    ] {
        let mut profile = Profile::default();
        let word = if expected { "on" } else { "off" };
        let row = tail(&[flag]);
        let lifted = lift(spec, &row, &mut profile, &edit(word), &RowKeys::default()).unwrap();
        assert!(lifted.args.is_empty(), "{flag}");
        assert_eq!(
            profile.reasoning.and_then(|r| r.preserve),
            Some(expected),
            "{flag}"
        );
    }

    // The mode tables are the fourth carrier. Their arguments never disagree with themselves,
    // the overlay says what they say, and the typed flag it renders to says it too.
    for (profile, table) in tables() {
        for row in table {
            for preserve in [true, false] {
                let at = format!("{} {} {preserve}", profile.as_str(), row.name);
                let launch = built_in_launch(profile, row.name.as_str(), preserve);
                let in_kwargs = kwargs_flag(&launch.args, "preserve_thinking");
                let in_flag = preserve_thinking_from_args(&launch.args);
                assert!(in_kwargs.is_some(), "{at}");
                assert!(in_flag.is_none() || in_flag == in_kwargs, "{at}");
                let overlay = ModeOverlay::of(Mode::built_in(row), Some(preserve));
                assert_eq!(overlay.reasoning.preserve, in_kwargs, "{at}");
                let rendered = typed_args(&typed_profile(&overlay));
                assert_eq!(preserve_thinking_from_args(&rendered), in_kwargs, "{at}");
            }
        }
    }
    let manual = r#"{"mode":"manual","params":{"preserve_thinking":false}}"#;
    let launch = mode_launch_from_body(manual).unwrap();
    assert_eq!(preserve_thinking_from_args(&launch.args), Some(false));
    assert_eq!(kwargs_flag(&launch.args, "preserve_thinking"), Some(false));
}

#[test]
fn an_unknown_sampling_preset_is_refused_naming_the_known_ones() {
    let known: Vec<String> = BuiltInProfile::ALL
        .iter()
        .flat_map(|profile| MODES.map(|mode| format!("{}-{mode}", profile.as_str())))
        .collect();
    assert_eq!(known.len(), 15);
    // A name of the launch presets (`balanced`) is not one of these; neither is a name that only
    // looks like one.
    for name in ["qwen-slow", "balanced", "qwen", "Qwen-coding"] {
        let profile = format!("[models.profile]\nsampling = {{ preset = \"{name}\" }}");
        let text = refusal("llama-cpp", &profile).unwrap();
        assert!(
            text.starts_with(&format!(
                "model `m`: unknown sampling preset `{name}`; the known ones are "
            )),
            "{text}"
        );
        for known in &known {
            assert!(text.contains(known.as_str()), "{known} in {text}");
        }
    }
    // The name is judged before the engine: the same refusal where the engine has no option.
    let text = refusal(
        "vllm",
        "[models.profile]\nsampling = { preset = \"qwen-slow\" }",
    )
    .unwrap();
    assert!(
        text.contains("unknown sampling preset `qwen-slow`"),
        "{text}"
    );
    // Every known name loads.
    for name in &known {
        let profile = format!("[models.profile]\nsampling = {{ preset = \"{name}\" }}");
        assert_eq!(refusal("llama-cpp", &profile), None, "{name}");
    }
}

#[test]
fn a_sampling_preset_writes_the_options_the_engine_has_and_refuses_an_engine_with_none() {
    let preset = "[models.profile]\nsampling = { preset = \"qwen-coding\" }";
    // NInfer has no repeat penalty: the preset writes the six options it does have.
    let args = launch("ninfer", preset, "balanced").args;
    for (option, value) in [
        ("--temperature", "0.6"),
        ("--top-k", "20"),
        ("--top-p", "0.95"),
        ("--min-p", "0.0"),
        ("--presence-penalty", "0.0"),
        ("--frequency-penalty", "0.0"),
    ] {
        assert_eq!(values(&args, option), [value], "{option}");
    }
    assert!(values(&args, "--repeat-penalty").is_empty());
    // vLLM and FreeToken have no sampling option at all, so there is nothing for it to write.
    for (kind, family) in [("vllm", "vLLM"), ("freetoken", "FreeToken")] {
        assert_eq!(
            refusal(kind, preset).unwrap(),
            format!("model `m`: {family} has no option for the typed knob `sampling.preset`"),
            "{kind}"
        );
    }
    // A typed value outside what the option takes is judged after the expansion, too.
    let hot = "[models.profile]\nsampling = { preset = \"qwen-coding\", temperature = \"9\" }";
    let text = refusal("llama-cpp", hot).unwrap();
    assert!(
        text.contains("does not accept `9` for the typed knob `sampling.temperature`"),
        "{text}"
    );
}

/// The presets whose `presence_penalty` is `1.5`, the one non-neutral value Strata's and
/// PolyStrata's engines have no option for. Written out, not read from the tables.
const PRESENCE_PENALTY_PRESETS: [&str; 6] = [
    "qwen-thinking",
    "qwen-deep",
    "qwen-instruct",
    "qwen-fast",
    "qwen40b-instruct",
    "qwen40b-fast",
];

/// A catalog with the preset `name` on `kind`.
fn preset_profile(name: &str) -> String {
    format!("[models.profile]\nsampling = {{ preset = \"{name}\" }}")
}

/// The preset `name` states a value the engine has no option for, and the row is refused.
fn assert_refused(kind: &str, family: &str, name: &str) {
    assert_eq!(
        refusal(kind, &preset_profile(name)).unwrap(),
        format!(
            "model `m`: sampling preset `{name}` states `sampling.presence_penalty` = 1.5, which {family} has no option for"
        ),
        "{kind} {name}"
    );
}

/// The preset `name` states only neutral values for the options the engine lacks: the row loads
/// and the preset is the fields the engine has.
fn assert_neutral_dropped(kind: &str, backend: BackendKind, name: &str) {
    let at = format!("{kind} {name}");
    let loaded = load(kind, &preset_profile(name)).1;
    let config = loaded.unwrap_or_else(|error| panic!("{at}: {error}"));
    let declared = config.models[0].profile.as_ref().unwrap();
    let effective = effective_profile(backend.spec(), "m", declared, None).unwrap();
    let sampling = effective.sampling.as_ref().unwrap();
    assert_eq!(sampling.preset, None, "{at}");
    assert!(
        sampling.temperature.is_some() && sampling.top_k.is_some(),
        "{at}"
    );
    assert!(sampling.top_p.is_some(), "{at}");
    assert_eq!(sampling.min_p.is_some(), kind == "polystrata", "{at}");
    assert_eq!(sampling.repeat_penalty, None, "{at}");
    assert_eq!(sampling.presence_penalty, None, "{at}");
    assert_eq!(sampling.frequency_penalty, None, "{at}");
}

#[test]
fn a_preset_value_the_engine_cannot_write_is_refused_unless_it_is_neutral() {
    let engines = [
        ("strata", "Strata", BackendKind::Strata),
        ("polystrata", "PolyStrata", BackendKind::PolyStrata),
    ];
    let names: Vec<String> = BuiltInProfile::ALL
        .iter()
        .flat_map(|profile| MODES.map(|mode| format!("{}-{mode}", profile.as_str())))
        .collect();
    for (kind, family, backend) in engines {
        for name in &names {
            if PRESENCE_PENALTY_PRESETS.contains(&name.as_str()) {
                assert_refused(kind, family, name);
            } else {
                assert_neutral_dropped(kind, backend, name);
            }
        }
    }
    // The same value written by the row itself is refused too, by its field.
    let explicit = "[models.profile]\nsampling = { presence_penalty = \"1.5\" }";
    let text = refusal("strata", explicit).unwrap();
    assert!(
        text.ends_with("the typed knob `sampling.presence_penalty`"),
        "{text}"
    );
}

#[test]
fn a_typed_preserve_next_to_a_mode_is_overridden_by_it_and_the_command_says_so() {
    let typed = |word: &str| format!("[models.profile]\nreasoning = {{ preserve = {word} }}");
    let flags = |args: &[String]| {
        count(args, "--reasoning-preserve") + count(args, "--no-reasoning-preserve")
    };

    // No mode applied: the typed value is written as its flag, and so it is next to a request
    // that does not state the thinking history (an option, or a kwargs object without the key).
    let others: [&[&str]; 3] = [
        &[],
        &["--temp", "0.3"],
        &["--chat-template-kwargs", r#"{"enable_thinking":true}"#],
    ];
    for (word, flag) in [
        ("true", "--reasoning-preserve"),
        ("false", "--no-reasoning-preserve"),
    ] {
        for extra in others {
            let extra: Vec<String> = extra.iter().map(ToString::to_string).collect();
            let args = launch_with("llama-cpp", &typed(word), "balanced", &extra).args;
            let at = format!("row {word}, request {extra:?}");
            assert_eq!((flags(&args), count(&args, flag)), (1, 1), "{at}");
            assert_eq!(kwargs_flag(&args, "preserve_thinking"), None, "{at}");
        }
    }

    // The qwen38 table writes the flag as well as the key, and so does a manual mode: the row's
    // flag is deleted, the mode's flag and its key are the only statements and they agree.
    let manual = r#"{"mode":"manual","params":{"preserve_thinking":false}}"#;
    let manual = mode_launch_from_body(manual).unwrap();
    let qwen38 = |keeps| built_in_launch(BuiltInProfile::Qwen38, "deep", keeps);
    for (mode, keeps, row_word) in [
        (qwen38(true), true, "false"),
        (qwen38(false), false, "true"),
        (manual, false, "true"),
    ] {
        let args = launch_with("llama-cpp", &typed(row_word), "balanced", &mode.args).args;
        let at = format!("{} mode keeps {keeps}, row {row_word}", mode.label);
        assert_eq!(flags(&args), 1, "{at}");
        assert_eq!(preserve_thinking_from_args(&args), Some(keeps), "{at}");
        assert_eq!(kwargs_flag(&args, "preserve_thinking"), Some(keeps), "{at}");
        assert!(args.ends_with(&mode.args), "{at}");
    }

    // The qwen and qwen40b tables write the key alone. The request beats the row, so the typed
    // flag is not written either: the command carries the mode's key and no flag, whichever
    // value the row states and whichever the mode sets (qwen keeps the history, qwen40b drops it).
    for (profile, keeps) in [
        (BuiltInProfile::Qwen, true),
        (BuiltInProfile::Qwen40b, false),
    ] {
        let mode = built_in_launch(profile, "thinking", true);
        assert_eq!(kwargs_flag(&mode.args, "preserve_thinking"), Some(keeps));
        assert_eq!(preserve_thinking_from_args(&mode.args), None);
        for row_word in ["true", "false"] {
            let args = launch_with("llama-cpp", &typed(row_word), "balanced", &mode.args).args;
            let at = format!("{} mode, row {row_word}", profile.as_str());
            assert_eq!(flags(&args), 0, "{at}");
            assert_eq!(kwargs_flag(&args, "preserve_thinking"), Some(keeps), "{at}");
            assert_eq!(values(&args, "--chat-template-kwargs").len(), 1, "{at}");
            assert!(args.ends_with(&mode.args), "{at}");
        }
    }
}

#[test]
fn a_request_that_states_a_carrier_of_a_typed_knob_leaves_that_knob_out_and_nothing_else() {
    let profile = "[models.profile]\nreasoning = { mode = \"on\", preserve = true }\nsampling = { temperature = \"0.4\" }";
    let key = |key: &str| {
        [
            "--chat-template-kwargs".to_owned(),
            format!("{{\"{key}\":false}}"),
        ]
    };

    // `enable_thinking` is the carrier of `reasoning.mode`: the typed mode is left out, the
    // typed history and temperature are not.
    let args = launch_with("llama-cpp", profile, "balanced", &key("enable_thinking")).args;
    assert!(values(&args, "--reasoning").is_empty());
    assert_eq!(count(&args, "--reasoning-preserve"), 1);
    assert_eq!(values(&args, "--temp"), ["0.4"]);

    // A key that is no carrier of a typed knob changes nothing, and neither does an object that
    // cannot be read (the render cannot see what it says).
    for request in [key("other"), ["--chat-template-kwargs".into(), "{".into()]] {
        let args = launch_with("llama-cpp", profile, "balanced", &request).args;
        assert_eq!(values(&args, "--reasoning"), ["on"], "{request:?}");
        assert_eq!(count(&args, "--reasoning-preserve"), 1, "{request:?}");
    }
}
