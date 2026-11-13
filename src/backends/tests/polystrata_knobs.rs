//! PolyStrata's option table as knob rows (T-029, as Strata's in `strata_knobs`): every option
//! the old allowlist took is still taken, with the same refusal texts, `--batch`/`--slots` enter
//! as the slots knob, and PolyStrata is a variant of the Strata family under its own wire id.
//! The old rules stand here as the oracle, word for word. The pinned commands do not move:
//! the Python adapter is untouched and `--batch` is a tail option like the others.

use super::knob_readings::{take_plans, through_the_readings, written};
use super::{Build, Case, polystrata_cases, polystrata_config, request, strings};
use crate::backend_kind::BackendKind;
use crate::backend_kind::capabilities::SlotContext;
use crate::backend_kind::engine::EngineFamily;
use crate::backend_kind::knobs::Knob;
use crate::backends::common::parse_policy;
use crate::config::Config;
use crate::launch::knobs::KnobSource;
use crate::launch::{ArgSource, LaunchCommand};
use crate::launcher::build_command;
use crate::testkit::TempDir;
use std::collections::BTreeMap;
use std::str::FromStr;

const CONTEXT: u32 = 131_072;
const KEY: &str = "polystrata-test";

const OLD_RESERVED: [&str; 16] = [
    "--runtime-dir",
    "--server-script",
    "--engine-exe",
    "--expert-profile",
    "--model",
    "--served-model-name",
    "--model-name",
    "--host",
    "--port",
    "--max-context",
    "--config",
    "--engine",
    "--slot-save-path",
    "--log",
    "--skip-weight",
    "--tail-skip",
];
const OLD_VALUES: [&str; 24] = [
    "--tokenizer",
    "--expert-profile-seed",
    "--draft-model",
    "--threads",
    "--prompt-batch",
    "--vram-reserve-mib",
    "--stage-mib",
    "--stage-ahead",
    "--cpu-share",
    "--expert-swaps",
    "--window",
    "--lookup",
    "--prompt-cache",
    "--prompt-cache-every",
    "--conversation-cache-mib",
    "--conversation-cache-slots",
    "--conversation-cache-min-tokens",
    "--conversation-cache-min-free-mib",
    "--temperature",
    "--top-p",
    "--top-k",
    "--min-p",
    "--reasoning-effort",
    "--default-max-tokens",
];
const OLD_FLAGS: [&str; 3] = ["--no-draft", "--any-node", "--no-graphs"];

/// The values the oracle and the rows are asked about: the edges of every range, the words of
/// every choice list, and the spellings of a number that a parser may take or leave.
const CORPUS: &[&str] = &[
    "",
    "-1",
    "-0.5",
    "0",
    "1",
    "2",
    "3",
    "16",
    "17",
    "20",
    "63",
    "64",
    "65",
    "1023",
    "1024",
    "1025",
    "4095",
    "4096",
    "4097",
    "131071",
    "131072",
    "131073",
    "4294967295",
    "4294967296",
    "0.05",
    "0.25",
    "0.5",
    "0.95",
    "1.0",
    "1.5",
    "2.0",
    "2.5",
    "NaN",
    "inf",
    "-inf",
    "1e3",
    "+5",
    "none",
    "low",
    "medium",
    "high",
    "xhigh",
    "extreme",
    "oops",
    "tokenizer-dir",
    "/some/path",
];

/// The value check of the allowlist this module replaced, word for word.
fn old_valid_value(name: &str, value: &str, context: u32) -> bool {
    let unit = |v: &str| {
        v.parse::<f64>()
            .is_ok_and(|v| v.is_finite() && (0.0..=1.0).contains(&v))
    };
    match name {
        "--tokenizer" | "--expert-profile-seed" | "--draft-model" => !value.is_empty(),
        "--threads" => value.parse::<u32>().is_ok_and(|v| (1..=1024).contains(&v)),
        "--prompt-batch" => value.parse::<u32>().is_ok_and(|v| (1..=4096).contains(&v)),
        "--window" => value.parse::<u32>().is_ok_and(|v| (1..=16).contains(&v)),
        "--expert-swaps" => value.parse::<u32>().is_ok_and(|v| v <= 64),
        "--stage-mib" | "--conversation-cache-slots" => value.parse::<u32>().is_ok_and(|v| v > 0),
        "--vram-reserve-mib"
        | "--stage-ahead"
        | "--lookup"
        | "--prompt-cache"
        | "--prompt-cache-every"
        | "--conversation-cache-mib"
        | "--conversation-cache-min-tokens"
        | "--conversation-cache-min-free-mib" => value.parse::<u32>().is_ok(),
        "--cpu-share" | "--min-p" => unit(value),
        "--reasoning-effort" => matches!(value, "none" | "low" | "medium" | "high" | "xhigh"),
        "--default-max-tokens" => value.parse::<u32>().is_ok_and(|v| v > 0 && v < context),
        "--top-k" => value.parse::<u32>().is_ok_and(|v| (1..=64).contains(&v)),
        "--temperature" => value
            .parse::<f64>()
            .is_ok_and(|v| v.is_finite() && (0.0..=2.0).contains(&v)),
        "--top-p" => value
            .parse::<f64>()
            .is_ok_and(|v| v.is_finite() && v > 0.0 && v <= 1.0),
        _ => false,
    }
}

/// What the allowlist said of `name` with `value` from `origin`, in the texts it said it in.
fn old_verdict(origin: &str, name: &str, value: &str) -> Result<(), String> {
    if OLD_RESERVED.contains(&name) {
        return Err(format!(
            "{origin} arguments cannot override reserved PolyStrata option `{name}`"
        ));
    }
    if !OLD_VALUES.contains(&name) {
        return Err(format!(
            "{origin} option `{name}` is not supported by supervised PolyStrata"
        ));
    }
    if value.is_empty() || (value.starts_with('-') && value.parse::<f64>().is_err()) {
        return Err(format!(
            "{origin} PolyStrata option `{name}` requires a value"
        ));
    }
    if !old_valid_value(name, value, CONTEXT) {
        return Err(format!(
            "invalid PolyStrata option `{name}` value `{value}`"
        ));
    }
    Ok(())
}

/// What the rows say of the same arguments: the refusal text, or the value kept for `name`.
fn verdict(origin: ArgSource, args: &[String], name: &str) -> Result<Option<String>, String> {
    let mut values = BTreeMap::new();
    parse_policy(
        BackendKind::PolyStrata.spec(),
        origin,
        args,
        &mut values,
        CONTEXT,
    )
    .map(|_| values.get(name).map(|value| (*value).to_owned()))
    .map_err(|error| error.to_string())
}

fn origins() -> [(ArgSource, &'static str); 3] {
    [
        (ArgSource::Model, "model"),
        (ArgSource::Preset, "preset"),
        (ArgSource::Request, "request"),
    ]
}

/// The rows and the oracle agree on `name` with `value`, written apart (`name value`) and inline
/// (`name=value`), and on `name` alone.
fn assert_same_verdicts(origin: (ArgSource, &str), name: &str) {
    let (source, text) = origin;
    for value in CORPUS {
        let kept = old_verdict(text, name, value).map(|()| Some((*value).to_owned()));
        for args in [
            strings(&[name, value]),
            strings(&[&format!("{name}={value}")]),
        ] {
            assert_eq!(verdict(source, &args, name), kept, "{text} {args:?}");
        }
    }
    let expected = old_verdict(text, name, "").map(|()| None);
    assert_eq!(
        verdict(source, &strings(&[name]), name),
        expected,
        "{text} {name}"
    );
}

#[test]
fn every_option_the_old_allowlist_accepted_is_still_accepted_with_the_same_refusal_texts() {
    assert_eq!(BackendKind::PolyStrata.spec().reserved, OLD_RESERVED);
    for origin in origins() {
        for name in OLD_RESERVED.iter().chain(&OLD_VALUES) {
            assert_same_verdicts(origin, name);
        }
    }
}

#[test]
fn the_flags_and_the_unknown_options_are_refused_as_the_allowlist_refused_them() {
    for (origin, text) in origins() {
        for flag in OLD_FLAGS {
            let mut values = BTreeMap::new();
            let args = strings(&[flag, "--threads", "8"]);
            let spec = BackendKind::PolyStrata.spec();
            let read = parse_policy(spec, origin, &args, &mut values, 1);
            assert_eq!(read.unwrap().into_iter().collect::<Vec<_>>(), [flag]);
            assert_eq!(values, BTreeMap::from([("--threads", "8")]));
            let valued = strings(&[&format!("{flag}=1")]);
            assert_eq!(
                verdict(origin, &valued, flag).unwrap_err(),
                format!("{text} option `{flag}` is not supported by supervised PolyStrata")
            );
        }
        // Strata's options are not PolyStrata's, and the server's own `--parallel` is nobody's.
        for unknown in [
            "--spec",
            "--kv",
            "--parallel",
            "--max-queue",
            "--bogus",
            "-np",
        ] {
            let args = strings(&[unknown, "2"]);
            assert_eq!(
                verdict(origin, &args, unknown).unwrap_err(),
                format!("{text} option `{unknown}` is not supported by supervised PolyStrata")
            );
        }
    }
}

#[test]
fn every_old_option_is_one_row_and_the_rows_add_only_the_slots() {
    let rows = BackendKind::PolyStrata.spec().knobs;
    let spellings: Vec<&str> = rows
        .iter()
        .flat_map(|row| row.flags.iter().copied())
        .collect();
    let old: Vec<&str> = OLD_VALUES.iter().chain(&OLD_FLAGS).copied().collect();
    for name in &old {
        let count = spellings
            .iter()
            .filter(|spelling| *spelling == name)
            .count();
        assert_eq!(count, 1, "{name}");
    }
    let mut added: Vec<&str> = spellings
        .iter()
        .filter(|name| !old.contains(name))
        .copied()
        .collect();
    added.sort_unstable();
    // The slots, and the memory of one request: the option the adapter writes from the row's
    // `context` and refuses in every source (a row with a key and no flag of its own to state).
    assert_eq!(added, ["--batch", "--max-context", "--slots"]);
    assert_eq!(rows.len(), OLD_VALUES.len() + OLD_FLAGS.len() + 2);
    let slots = rows
        .iter()
        .find(|row| (row.knob, row.field) == (Knob::Slots, "count"))
        .unwrap();
    assert_eq!(slots.flags, &["--batch", "--slots"][..]);
    let memory = rows
        .iter()
        .find(|row| (row.knob, row.field) == (Knob::Slots, "ceiling"))
        .unwrap();
    assert_eq!(memory.flags, &["--max-context"][..]);
}

/// A PolyStrata launch of the fixture with `args` added to the request.
fn launch(config: &Config, args: &[&str]) -> Result<LaunchCommand, String> {
    let asked = request(KEY, "balanced", Some(18083), args);
    build_command(config, &asked).map_err(|error| error.to_string())
}

fn tail_has(command: &LaunchCommand, option: &str, value: &str) -> bool {
    command
        .args
        .windows(2)
        .any(|pair| pair[0] == option && pair[1] == value)
}

#[test]
fn polystrata_accepts_batch_zero_to_eight_and_refuses_nine() {
    let root = TempDir::new("polystrata-batch");
    let config = polystrata_config(&root);
    for flag in ["--batch", "--slots"] {
        for slots in 0..=8 {
            let count = slots.to_string();
            let command = launch(&config, &[flag, &count]).unwrap();
            assert!(tail_has(&command, flag, &count), "{flag} {slots}");
            assert!(
                launch(&config, &[&format!("{flag}={slots}")])
                    .unwrap()
                    .args
                    .contains(&format!("{flag}={slots}"))
            );
        }
        for (value, error) in [
            ("9", format!("invalid PolyStrata option `{flag}` value `9`")),
            (
                "-1",
                format!("invalid PolyStrata option `{flag}` value `-1`"),
            ),
            (
                "many",
                format!("invalid PolyStrata option `{flag}` value `many`"),
            ),
            (
                "",
                format!("request PolyStrata option `{flag}` requires a value"),
            ),
        ] {
            assert_eq!(
                launch(&config, &[flag, value]).unwrap_err(),
                error,
                "{flag} {value}"
            );
        }
    }
}

#[test]
fn polystrata_parallel_capability_declares_batch_and_slots() {
    let capability = BackendKind::PolyStrata
        .capabilities()
        .parallel_slots
        .unwrap();
    assert_eq!(capability.flags, ["--batch", "--slots"]);
    assert_eq!(capability.single_slot_value, 0);
    assert_eq!(capability.max_slots, Some(8));
    assert_eq!(capability.default_when_absent, None);
    assert_eq!(
        BackendKind::PolyStrata.capabilities().slot_context,
        SlotContext::Replicated
    );
    // The prompt cache and the conversation cache stay off: the capability names no snapshot.
    assert!(!BackendKind::PolyStrata.capabilities().conversation_cache);
}

#[test]
fn the_slot_flags_of_the_capability_and_of_the_slots_row_are_the_same_set() {
    for kind in BackendKind::ALL {
        let (spec, capability) = (kind.spec(), kind.capabilities().parallel_slots);
        let row = spec
            .knobs
            .iter()
            .find(|row| (row.knob, row.field) == (Knob::Slots, "count"));
        let (Some(capability), Some(row)) = (capability, row) else {
            continue;
        };
        let mut declared = capability.flags.to_vec();
        let mut read = row.flags.to_vec();
        declared.sort_unstable();
        read.sort_unstable();
        assert_eq!(declared, read, "{}", kind.as_str());
    }
    // The ones this must cover: both Strata kinds and the other two engines that state a count.
    for kind in [
        BackendKind::Strata,
        BackendKind::PolyStrata,
        BackendKind::LlamaCpp,
        BackendKind::NInfer,
    ] {
        assert!(
            kind.capabilities().parallel_slots.is_some()
                && kind
                    .spec()
                    .knobs
                    .iter()
                    .any(|row| (row.knob, row.field) == (Knob::Slots, "count")),
            "{}",
            kind.as_str()
        );
    }
}

#[test]
fn polystrata_is_a_strata_variant_with_unchanged_wire_ids() {
    let spec = BackendKind::PolyStrata.spec();
    assert_eq!(
        (spec.family, spec.variant),
        (EngineFamily::Strata, Some("poly"))
    );
    assert_eq!(spec.label, "PolyStrata");
    assert_eq!(BackendKind::Strata.spec().family, EngineFamily::Strata);
    assert_eq!(BackendKind::Strata.spec().variant, None);
    // The catalog and wire ids are what they were.
    assert_eq!(BackendKind::PolyStrata.as_str(), "polystrata");
    assert_eq!(
        BackendKind::from_str("polystrata").unwrap(),
        BackendKind::PolyStrata
    );
    assert_eq!(BackendKind::PolyStrata.default_runtime_id(), "polystrata");
    assert_eq!(
        serde_json::to_string(&BackendKind::PolyStrata).unwrap(),
        "\"polystrata\""
    );
    // The family word on the wire is the same for both.
    assert_eq!(spec.family.as_str(), "strata");
    assert_eq!(BackendKind::Strata.spec().family.as_str(), "strata");
}

/// A row, a preset and a request that between them state every option but the reserved ones, in
/// the spellings the engine reads, with the seed absolute (the adapter resolves a relative one,
/// which the readings then show as the path the command names) and some options stated twice.
fn all_rows_case(root: &TempDir, build: Build) -> Case {
    let mut config = polystrata_config(root);
    let model_dir = config.settings.model_dir.display().to_string();
    let seed = root
        .join("runtime/data/other-seed.txt")
        .display()
        .to_string();
    let model = config.models.iter_mut().find(|m| m.key == KEY).unwrap();
    model.args = strings(&[
        "--tokenizer",
        &format!("{model_dir}/polystrata-test/tokenizer"),
        "--expert-profile-seed",
        &seed,
        "--draft-model",
        "draft.gguf",
        "--threads=8",
        "--prompt-batch",
        "1024",
        "--vram-reserve-mib",
        "512",
        "--stage-mib",
        "256",
        "--stage-ahead",
        "2",
        "--cpu-share",
        "0.25",
        "--expert-swaps",
        "8",
        "--window",
        "4",
        "--lookup",
        "3",
        "--prompt-cache",
        "4",
        "--prompt-cache-every",
        "2048",
        "--conversation-cache-mib",
        "1024",
        "--conversation-cache-slots",
        "2",
        "--conversation-cache-min-tokens",
        "512",
        "--conversation-cache-min-free-mib",
        "2048",
        "--min-p",
        "0.05",
        "--default-max-tokens",
        "4096",
        "--no-draft",
        "--any-node",
        "--no-graphs",
        "--slots=3",
    ]);
    config.presets.insert(
        "all".into(),
        strings(&["--batch", "5", "--temperature", "0.7"]),
    );
    let extra = [
        "--batch=6",
        "--top-p",
        "0.9",
        "--top-k",
        "20",
        "--reasoning-effort",
        "high",
    ];
    (
        "polystrata all rows",
        build(&config, &request(KEY, "all", None, &extra)),
    )
}

#[test]
#[cfg_attr(
    windows,
    ignore = "Windows: the expected bytes are Unix paths; on Windows such a path is not absolute and joins with a backslash"
)]
fn polystrata_readings_equal_built_readings_for_the_pinned_commands_and_a_row_of_every_option() {
    let root = TempDir::new("polystrata-readings");
    take_plans();
    let route: Build = through_the_readings;
    let mut cases: Vec<Case> = polystrata_cases(&root, route);
    assert_eq!(cases.len(), 2);
    cases.push(all_rows_case(&root, route));
    assert!(
        cases.iter().all(|(_, command)| command.is_ok()),
        "{cases:?}"
    );
    let plans = take_plans();
    assert_eq!(plans.len(), 3);
    let seed = |plan: usize| {
        plans[plan]
            .iter()
            .find(|(field, ..)| *field == "expert_profile_seed")
            .map(|(_, value, _)| value.clone())
    };
    // The relative seed of the row reads as the path the command names, under the runtime.
    assert!(seed(0).is_some_and(|path| path.ends_with("/runtime/data/expert-profile-test.txt")));
    assert_eq!(seed(1).as_deref(), Some("/synthetic/seed.txt"));
    let all = &plans[2];
    // Every row states one reading: the 24 value options, the three flags, the slots and the memory.
    assert_eq!(all.len(), 29);
    assert!(all.contains(&written("count", "6", KnobSource::Request)));
    assert!(all.contains(&written("temperature", "0.7", KnobSource::Preset)));
    assert!(all.contains(&written("top_p", "0.9", KnobSource::Request)));
    assert!(all.contains(&written("effort", "high", KnobSource::Request)));
    assert!(all.contains(&written("threads", "8", KnobSource::Raw)));
    assert!(all.contains(&written("no_draft", "on", KnobSource::Raw)));
}
