//! What each engine's adapter passes of the context and of the thinking, against what its knob
//! table declares of them: a window offers a control for exactly the settings the table declares,
//! so a setting the adapter writes that the table leaves out is a control the page greys out while
//! the engine takes it (Edge0's `--context`, FreeToken's `--max-seq-len-override`).
//!
//! Three tables are walked over `BackendKind::ALL`. The first renders each kind's own launch with a
//! context no other number of the command equals and asks which options carry it: every one is a
//! flag of the kind's context knob (`row_key = Context`), and the knob takes a typed edit with
//! limits. The second names, for each kind, the launch-time setting of the thinking the engine has
//! (and the reason, for the one that has none) and asks the table for it. The third edits the
//! context, and the thinking where the engine has a switch for it, of a row that already states
//! the same setting in one of the spellings its engine reads, and asks the rendered launch for
//! exactly one effective value of it, the one that was typed, in no option written twice.
//! Synthetic: the programs are placeholders and nothing is started.

use super::{
    basalt_command, catalog, edge0_command, model_mut, polystrata_config, request, strata_config,
};
use crate::backend_kind::BackendKind;
use crate::backend_kind::knobs::{Knob, KnobDecl, RowKey, ValueRule};
use crate::config::{Config, ModelConfig};
use crate::launch::argv::{matches_option, wrapped_occurrences};
use crate::launch::knobs::{KnobSource, read_source};
use crate::launch::lift::LiftError;
use crate::launch::resolve::profile_name;
use crate::launcher::build_command;
use crate::profile_edit::{KnobEdit, ProfileEditError, lift_all};
use crate::testkit::TempDir;

/// A context that no other number of any launch equals.
const SENTINEL: u32 = 777_777;
/// The context a person types.
const TYPED: &str = "131072";

/// One catalog row of `kind`, in a catalog whose programs and runtimes are fixtures.
fn config_of(kind: BackendKind, root: &TempDir) -> (Config, &'static str) {
    match kind {
        BackendKind::LlamaCpp => (catalog(root), "llama-test"),
        BackendKind::Vllm => (catalog(root), "vllm-test"),
        BackendKind::NInfer => (catalog(root), "ninfer-test"),
        BackendKind::FreeToken => (catalog(root), "freetoken-test"),
        BackendKind::Strata => (strata_config(root), "llama-test"),
        BackendKind::PolyStrata => (polystrata_config(root), "polystrata-test"),
        BackendKind::Edge0 => (edge0_command::catalog(root), "edge0-test"),
        BackendKind::Basalt => (basalt_command::catalog(root), "basalt-test"),
    }
}

/// The declaration of the context of `kind`: the one the row's `context` key states.
fn context_knob(kind: BackendKind) -> &'static KnobDecl {
    kind.spec()
        .knobs
        .iter()
        .find(|decl| decl.row_key == Some(RowKey::Context))
        .unwrap_or_else(|| {
            panic!(
                "{}: the adapter writes the row's context and no knob declares it",
                kind.as_str()
            )
        })
}

fn launch_args(config: &Config, key: &str) -> Vec<String> {
    let command = build_command(config, &request(key, "balanced", None, &[]));
    command
        .unwrap_or_else(|error| panic!("{key} does not launch: {error}"))
        .args
}

/// The options of `args` whose value is `number`, spelled as the command writes them.
fn options_carrying(args: &[String], number: u32) -> Vec<String> {
    let text = number.to_string();
    let mut found = Vec::new();
    for (index, arg) in args.iter().enumerate() {
        if let Some((option, value)) = arg.split_once('=')
            && value == text
            && option.starts_with('-')
        {
            found.push(option.to_owned());
        } else if *arg == text && index > 0 && args[index - 1].starts_with('-') {
            found.push(args[index - 1].clone());
        }
    }
    found
}

#[test]
fn every_option_that_carries_the_rows_context_is_a_flag_of_a_declared_editable_knob() {
    let root = TempDir::new("every-engine-context");
    for kind in BackendKind::ALL {
        let (mut config, key) = config_of(kind, &root);
        model_mut(&mut config, key).context = SENTINEL;
        let args = launch_args(&config, key);
        let carriers = options_carrying(&args, SENTINEL);
        assert!(
            !carriers.is_empty(),
            "{}: the launch does not carry the row's context: {args:?}",
            kind.as_str()
        );
        let decl = context_knob(kind);
        // The fields of the slots that the context sizes (NInfer's cache pool defaults to it) are
        // flags of the same knob.
        let slots = kind
            .spec()
            .knobs
            .iter()
            .filter(|other| other.knob == Knob::Slots);
        let flags: Vec<&str> = slots
            .flat_map(|other| other.flags.iter().copied())
            .collect();
        for option in &carriers {
            assert!(
                flags.contains(&option.as_str())
                    && decl.flags.iter().any(|flag| flags.contains(flag)),
                "{}: `{option}` carries the context and is no flag of its knob {:?}",
                kind.as_str(),
                decl.flags
            );
        }
        // A knob with a typed cell is one the window can edit, and it states what it takes.
        assert_eq!(
            profile_name(decl.knob, decl.field),
            Some("context_per_slot"),
            "{}: the context knob has no place in the typed profile",
            kind.as_str()
        );
        assert!(
            decl.value.accepts(TYPED, SENTINEL),
            "{}: the context knob refuses a context of {TYPED}",
            kind.as_str()
        );
        assert!(
            !matches!(decl.value, ValueRule::Flag | ValueRule::Text),
            "{}: the context knob states no limit",
            kind.as_str()
        );
    }
}

/// What the table says of the launch-time thinking of each engine: the knob that sets it, or the
/// reason the engine has none. The reasons are the engines' own words.
fn thinking_of(kind: BackendKind) -> Result<(Knob, &'static str), &'static str> {
    match kind {
        BackendKind::LlamaCpp => Ok((Knob::Reasoning, "mode")),
        BackendKind::Vllm => Ok((Knob::Reasoning, "mode")),
        BackendKind::NInfer => Ok((Knob::Reasoning, "mode")),
        BackendKind::Strata
        | BackendKind::PolyStrata
        | BackendKind::Edge0
        | BackendKind::Basalt => Ok((Knob::Reasoning, "effort")),
        BackendKind::FreeToken => Err(
            "FreeToken's `ft serve` has no option for the thinking (docs/cli.md lists none): its \
             thinking comes with each request, in `chat_template_kwargs`",
        ),
    }
}

#[test]
fn every_engine_with_a_launch_time_thinking_switch_declares_it_and_the_others_say_why_not() {
    for kind in BackendKind::ALL {
        let declared =
            kind.spec().knobs.iter().find(|decl| {
                decl.knob == Knob::Reasoning && matches!(decl.field, "mode" | "effort")
            });
        match (thinking_of(kind), declared) {
            (Ok((knob, field)), Some(decl)) => {
                assert_eq!((decl.knob, decl.field), (knob, field), "{}", kind.as_str());
                assert!(
                    profile_name(knob, field).is_some(),
                    "{}: the thinking has no place in the typed profile",
                    kind.as_str()
                );
            }
            (Ok(_), None) => panic!(
                "{}: the engine has a thinking switch the table leaves out",
                kind.as_str()
            ),
            (Err(reason), Some(decl)) => {
                panic!(
                    "{}: declares {} but is said to have none: {reason}",
                    kind.as_str(),
                    decl.field
                )
            }
            (Err(_), None) => {}
        }
    }
}

/// The rows of one engine that state the context in a spelling its engine reads: as arguments, with
/// or without the row's own `context` key (which every row has), as the options are written.
fn spellings(kind: BackendKind) -> Vec<Vec<&'static str>> {
    match kind {
        BackendKind::LlamaCpp => vec![
            vec![],
            vec!["-c", "8192"],
            vec!["--ctx-size=8192"],
            vec!["--ctx_size", "8192"],
            vec!["-c", "8192", "--ctx-size", "4096"],
        ],
        BackendKind::Vllm => vec![
            vec![],
            vec!["--max-model-len", "8192"],
            vec!["--max_model_len=8192"],
        ],
        BackendKind::NInfer => vec![
            vec![],
            vec!["--max-context", "8192"],
            vec!["--max-context=8192", "--kv-capacity", "262144"],
        ],
        BackendKind::FreeToken => vec![
            vec![],
            vec!["--max-seq-len-override", "8192"],
            vec!["--num-tokens=8192", "--max-seq-len-override=4096"],
        ],
        BackendKind::Strata | BackendKind::PolyStrata => {
            vec![
                vec![],
                vec!["--max-context", "8192"],
                vec!["--max-context=8192"],
            ]
        }
        BackendKind::Edge0 => vec![vec![], vec!["--context", "8192"]],
        BackendKind::Basalt => vec![
            vec![],
            vec!["--max-context", "8192"],
            vec!["--max-context=8192"],
        ],
    }
}

/// How many times the launch states each flag of `decl`, in any form the engine reads.
fn flag_counts(decl: &KnobDecl, args: &[String]) -> Vec<(&'static str, usize)> {
    decl.flags
        .iter()
        .map(|flag| {
            let count = args.iter().filter(|arg| matches_option(arg, flag)).count();
            (*flag, count)
        })
        .collect()
}

/// The values the launch's own command states for `decl`, by the reading a launch gets.
fn stated_values(kind: BackendKind, decl: &KnobDecl, args: &[String]) -> Vec<String> {
    read_source(kind.spec(), args, KnobSource::Raw)
        .into_iter()
        .filter(|reading| (reading.knob, reading.field) == (decl.knob, decl.field))
        .map(|reading| reading.value)
        .collect()
}

fn row_with(config: &mut Config, key: &str, spelling: &[&str]) -> ModelConfig {
    let row = model_mut(config, key);
    row.args.extend(spelling.iter().map(ToString::to_string));
    row.clone()
}

#[test]
fn a_typed_context_ends_as_the_one_value_of_the_launch_whatever_the_row_stated_before() {
    let root = TempDir::new("every-engine-context-edit");
    for kind in BackendKind::ALL {
        let decl = context_knob(kind);
        for spelling in spellings(kind) {
            let (mut config, key) = config_of(kind, &root);
            let before = row_with(&mut config, key, &spelling);
            let label = format!("{} with {spelling:?}", kind.as_str());
            let edit = [KnobEdit::new("context_per_slot", TYPED)];
            let lifted = match lift_all(kind.spec(), &before, &edit) {
                Ok(lifted) => lifted,
                // A raw option of vLLM outranks the preset's context where the profile's figure
                // would not: the edit is refused, naming the option, and the row keeps its one value.
                Err(ProfileEditError::Lift {
                    source: LiftError::RawOutranksKey { .. },
                    ..
                }) if kind == BackendKind::Vllm => continue,
                Err(error) => panic!("{label}: {error}"),
            };
            *model_mut(&mut config, key) = lifted.row;
            let args = launch_args(&config, key);
            // The Basalt fixture has four split slots: the engine's flag names their sum.
            let carried = if kind == BackendKind::Basalt {
                "524288"
            } else {
                TYPED
            };
            assert_eq!(
                stated_values(kind, decl, &args),
                [carried],
                "{label}: {args:?}"
            );
            for (flag, count) in flag_counts(decl, &args) {
                assert!(
                    count <= 1,
                    "{label}: `{flag}` is written {count} times: {args:?}"
                );
            }
            let carriers = options_carrying(&args, 8192);
            assert!(
                carriers.is_empty(),
                "{label}: the old context is still in {args:?}"
            );
        }
    }
}

/// The word that turns the thinking off in the catalog, and the options that render it.
fn thinking_off(kind: BackendKind) -> Option<(&'static str, Vec<&'static str>)> {
    match kind {
        BackendKind::LlamaCpp => Some(("off", vec!["--reasoning", "off"])),
        BackendKind::Vllm => Some((
            "off",
            vec![
                "--default-chat-template-kwargs",
                r#"{"enable_thinking": false}"#,
            ],
        )),
        BackendKind::NInfer => Some(("off", vec!["--no-thinking"])),
        BackendKind::Strata | BackendKind::PolyStrata => {
            Some(("off", vec!["--reasoning-effort", "none"]))
        }
        BackendKind::Edge0 => Some((
            "off",
            vec!["--strata-arg", "--reasoning-effort", "--strata-arg", "none"],
        )),
        // The engine's word for no thinking, which the catalog word `off` stands for
        // (`KnobDecl::words`): `none`, `low`, `medium`, `high`, `xhigh` and `max` are its levels.
        BackendKind::Basalt => Some(("off", vec!["--reasoning-effort", "none"])),
        BackendKind::FreeToken => None,
    }
}

/// The row's thinking in the spellings of each engine, which a typed edit replaces.
fn thinking_spellings(kind: BackendKind) -> Vec<Vec<&'static str>> {
    match kind {
        BackendKind::LlamaCpp => vec![vec![], vec!["--reasoning", "on"]],
        BackendKind::Vllm => vec![
            vec![],
            vec![
                "--default-chat-template-kwargs",
                r#"{"enable_thinking": true}"#,
            ],
            vec![
                "--default_chat_template_kwargs",
                r#"{"enable_thinking":false}"#,
            ],
        ],
        BackendKind::NInfer => vec![vec![], vec!["--no-thinking"]],
        BackendKind::Strata | BackendKind::PolyStrata => {
            vec![vec![], vec!["--reasoning-effort", "high"]]
        }
        BackendKind::Edge0 => vec![
            vec![],
            vec!["--strata-arg", "--reasoning-effort", "--strata-arg", "low"],
        ],
        BackendKind::Basalt => vec![vec![], vec!["--reasoning-effort", "high"]],
        BackendKind::FreeToken => vec![vec![]],
    }
}

fn thinking_decl(kind: BackendKind) -> &'static KnobDecl {
    let (knob, field) = thinking_of(kind).expect("an engine with a thinking switch");
    kind.spec()
        .knobs
        .iter()
        .find(|decl| (decl.knob, decl.field) == (knob, field))
        .expect("the declared thinking knob")
}

#[test]
fn a_typed_thinking_ends_as_the_one_value_of_the_launch_whatever_the_row_stated_before() {
    let root = TempDir::new("every-engine-thinking-edit");
    for kind in BackendKind::ALL {
        let Some((word, rendered)) = thinking_off(kind) else {
            continue;
        };
        let decl = thinking_decl(kind);
        for spelling in thinking_spellings(kind) {
            let (mut config, key) = config_of(kind, &root);
            let before = row_with(&mut config, key, &spelling);
            let label = format!("{} with {spelling:?}", kind.as_str());
            let lifted = lift_all(
                kind.spec(),
                &before,
                &[KnobEdit::new("reasoning.mode", word)],
            )
            .unwrap_or_else(|error| panic!("{label}: {error}"));
            *model_mut(&mut config, key) = lifted.row;
            let args = launch_args(&config, key);
            let states = stated_values(kind, decl, &args);
            assert_eq!(states.len(), 1, "{label}: {states:?} in {args:?}");
            let want = decl.engine_word(word);
            let engine_word = if want.is_empty() { "off" } else { want };
            assert_eq!(states[0], engine_word, "{label}: {args:?}");
            let at = args
                .windows(rendered.len())
                .position(|window| window == rendered.as_slice());
            assert!(at.is_some(), "{label}: {rendered:?} is not in {args:?}");
            let again = decl.wrapper.map_or_else(
                || {
                    flag_counts(decl, &args)
                        .iter()
                        .map(|(_, count)| *count)
                        .sum()
                },
                |wrapper| wrapped_occurrences(&args, wrapper, decl.flags).len(),
            );
            assert!(
                again <= 1,
                "{label}: the thinking is written {again} times: {args:?}"
            );
        }
    }
}

#[test]
fn edge0_keeps_the_rows_other_engine_words_when_its_thinking_is_edited() {
    let root = TempDir::new("edge0-thinking-keeps-words");
    let (mut config, key) = config_of(BackendKind::Edge0, &root);
    let before = row_with(
        &mut config,
        key,
        &["--strata-arg", "--reasoning-effort", "--strata-arg", "low"],
    );
    let lifted = lift_all(
        BackendKind::Edge0.spec(),
        &before,
        &[KnobEdit::new("reasoning.mode", "xhigh")],
    )
    .unwrap();
    assert!(
        !lifted
            .row
            .args
            .iter()
            .any(|arg| arg == "--reasoning-effort"),
        "{:?}",
        lifted.row.args
    );
    for word in ["du=q8", "ple-io=direct", "--vram-reserve-mib", "2048"] {
        assert!(
            lifted.row.args.iter().any(|arg| arg == word),
            "{word}: {:?}",
            lifted.row.args
        );
    }
    *model_mut(&mut config, key) = lifted.row;
    let args = launch_args(&config, key);
    let at = args
        .iter()
        .position(|arg| arg == "--reasoning-effort")
        .unwrap();
    assert_eq!(args[at - 1], "--strata-arg");
    assert_eq!(args[at + 1], "--strata-arg");
    assert_eq!(
        args[at + 2],
        "high",
        "the page's highest level is the engine's `high`"
    );
}
