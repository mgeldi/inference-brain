//! Strata's option table as knob rows. The rows replace the name lists and the value
//! function the adapter had: every option the old table took is still taken, with the same
//! refusal texts, and `--batch`/`--slots` enter as the slots knob. The old rules stand here as
//! the oracle, word for word, and are compared with the rows over a corpus of values.
//!
//! The Python side of `--batch` is `test_strata_batch.py`.

use super::knob_readings::{take_plans, through_the_readings, written};
use super::{
    Build, Case, EXPECTED, model_mut, pinned_arg, portable, request, strata_cases, strata_config,
    strings,
};
use crate::backend_kind::BackendKind;
use crate::backend_kind::knobs::Knob;
use crate::backends::builds::EngineBuilds;
use crate::backends::common::parse_policy;
use crate::config::Config;
use crate::identity::digest;
use crate::launch::knobs::KnobSource;
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::launch::{ArgSource, LaunchCommand};
use crate::launcher::build_command;
use crate::testkit::TempDir;
use std::collections::BTreeMap;

const CONTEXT: u32 = 262_144;
/// The digest of the embedded Strata adapter before `--batch` entered it.
const SCRIPT_BEFORE_T029: &str = "a023a8bbbbcd23f9";

const OLD_RESERVED: [&str; 20] = [
    "--runtime-dir",
    "--server-script",
    "--engine-exe",
    "--expert-profile",
    "--expert-profile-save",
    "--vision-exe",
    "--model",
    "--native",
    "--ple-gguf",
    "--tokenizer",
    "--mmproj",
    "--served-model-name",
    "--model-name",
    "--host",
    "--port",
    "--max-context",
    "--config",
    "--engine",
    "--slot-save-path",
    "--slot-save-stage-path",
];
const OLD_VALUES: [&str; 24] = [
    "--pack",
    "--mtp",
    "--ple-file",
    "--embd-file",
    "--ple-shard",
    "--expert-cache",
    "--expert-profile-kind",
    "--prefill",
    "--ple-io",
    "--spec",
    "--spec-min-p",
    "--kv",
    "--kv-resident",
    "--rope-scaling",
    "--rope-scale",
    "--yarn-orig-ctx",
    "--vram-reserve-mib",
    "--image-max-tokens",
    "--temperature",
    "--top-p",
    "--top-k",
    "--reasoning-effort",
    "--default-max-tokens",
    "--session-min-free-mib",
];
const OLD_FLAGS: [&str; 3] = ["--vision", "--mmap-experts", "--resident-experts"];

/// The values the oracle and the rows are asked about: the edges of every range, words of every
/// choice list, and the spellings of a number that a parser may take or leave.
const CORPUS: &[&str] = &[
    "",
    "-1",
    "-0.5",
    "0",
    "1",
    "2",
    "4",
    "8",
    "9",
    "64",
    "65",
    "1024",
    "1025",
    "auto",
    "int8",
    "fp16",
    "none",
    "linear",
    "yarn",
    "standard",
    "coder",
    "direct",
    "mmap",
    "ram",
    "low",
    "xhigh",
    "extreme",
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
    "oops",
    "32768",
    "262143",
    "262144",
    "262145",
    "4294967295",
    "4294967296",
    "8796093022207",
    "8796093022208",
    "/some/path",
];

/// The value check of the allowlist this module replaced, word for word.
fn old_valid_policy_value(name: &str, value: &str, context: u32) -> bool {
    match name {
        "--pack" | "--mtp" | "--ple-file" | "--embd-file" | "--ple-shard" => !value.is_empty(),
        "--expert-profile-kind" => matches!(value, "standard" | "coder"),
        "--expert-cache" | "--prefill" => {
            value == "auto" || value.parse::<u32>().is_ok_and(|v| v > 0)
        }
        "--kv" => value == "int8",
        "--rope-scaling" => matches!(value, "none" | "linear" | "yarn"),
        "--rope-scale" => value
            .parse::<f64>()
            .is_ok_and(|v| v.is_finite() && v >= 1.0),
        "--yarn-orig-ctx" => value.parse::<u32>().is_ok_and(|v| v > 0),
        "--ple-io" => matches!(value, "direct" | "mmap" | "ram"),
        "--reasoning-effort" => matches!(value, "none" | "low" | "medium" | "high" | "xhigh"),
        "--spec" | "--vram-reserve-mib" => value.parse::<u32>().is_ok(),
        "--session-min-free-mib" => value
            .parse::<u64>()
            .is_ok_and(|v| v <= (i64::MAX as u64) / (1024 * 1024)),
        "--kv-resident" => value.parse::<u32>().is_ok_and(|v| v > 0 && v <= context),
        "--image-max-tokens" => value.parse::<u32>().is_ok_and(|v| v > 0 && v <= 1024),
        "--default-max-tokens" => value.parse::<u32>().is_ok_and(|v| v > 0 && v < context),
        "--top-k" => value.parse::<u32>().is_ok_and(|v| (1..=64).contains(&v)),
        "--temperature" => value
            .parse::<f64>()
            .is_ok_and(|v| v.is_finite() && (0.0..=2.0).contains(&v)),
        "--spec-min-p" => value
            .parse::<f64>()
            .is_ok_and(|v| v.is_finite() && (0.0..=1.0).contains(&v)),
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
            "{origin} arguments cannot override reserved Strata option `{name}`"
        ));
    }
    if !OLD_VALUES.contains(&name) {
        return Err(format!(
            "{origin} option `{name}` is not supported by supervised Strata"
        ));
    }
    if value.is_empty() || (value.starts_with('-') && value.parse::<f64>().is_err()) {
        return Err(format!("{origin} Strata option `{name}` requires a value"));
    }
    if !old_valid_policy_value(name, value, CONTEXT) {
        return Err(format!("invalid Strata option `{name}` value `{value}`"));
    }
    Ok(())
}

/// What the rows say of the same arguments: the refusal text, or the value kept for `name`.
fn verdict(origin: ArgSource, args: &[String], name: &str) -> Result<Option<String>, String> {
    let mut values = BTreeMap::new();
    parse_policy(
        BackendKind::Strata.spec(),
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
    // An option with nothing after it is a missing value, and a reserved one is refused before
    // that.
    let expected = old_verdict(text, name, "").map(|()| None);
    assert_eq!(
        verdict(source, &strings(&[name]), name),
        expected,
        "{text} {name}"
    );
}

#[test]
fn every_option_the_old_allowlist_accepted_is_still_accepted_with_the_same_refusal_texts() {
    assert_eq!(BackendKind::Strata.spec().reserved, OLD_RESERVED);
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
            let args = strings(&[flag, "--spec", "4"]);
            let read = parse_policy(BackendKind::Strata.spec(), origin, &args, &mut values, 1);
            assert_eq!(read.unwrap().into_iter().collect::<Vec<_>>(), [flag]);
            assert_eq!(values, BTreeMap::from([("--spec", "4")]));
            let valued = strings(&[&format!("{flag}=1")]);
            assert_eq!(
                verdict(origin, &valued, flag).unwrap_err(),
                format!("{text} option `{flag}` is not supported by supervised Strata")
            );
        }
        for unknown in [
            "--parallel",
            "--max-queue",
            "--bogus",
            "--sp",
            "-np",
            "positional",
        ] {
            let args = strings(&[unknown, "2"]);
            assert_eq!(
                verdict(origin, &args, unknown).unwrap_err(),
                format!("{text} option `{unknown}` is not supported by supervised Strata")
            );
        }
    }
}

#[test]
fn every_old_option_is_one_row_and_the_rows_add_only_the_slots() {
    let rows = BackendKind::Strata.spec().knobs;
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

/// A Strata launch of the fixture with `args` added to the request.
fn launch(config: &Config, args: &[&str]) -> Result<LaunchCommand, String> {
    let asked = request("llama-test", "balanced", Some(18082), args);
    build_command(config, &asked).map_err(|error| error.to_string())
}

fn tail_has(command: &LaunchCommand, option: &str, value: &str) -> bool {
    command
        .args
        .windows(2)
        .any(|pair| pair[0] == option && pair[1] == value)
}

#[test]
fn strata_accepts_batch_and_slots_from_zero_to_eight_and_refuses_nine() {
    let root = TempDir::new("strata-batch");
    let config = strata_config(&root);
    for flag in ["--batch", "--slots"] {
        for slots in 0..=8 {
            let count = slots.to_string();
            let command = launch(&config, &[flag, &count]).unwrap();
            assert!(tail_has(&command, flag, &count), "{flag} {slots}");
            let inline = launch(&config, &[&format!("{flag}={slots}")]).unwrap();
            assert!(inline.args.contains(&format!("{flag}={slots}")));
        }
        for (value, error) in [
            ("9", format!("invalid Strata option `{flag}` value `9`")),
            ("-1", format!("invalid Strata option `{flag}` value `-1`")),
            ("1.5", format!("invalid Strata option `{flag}` value `1.5`")),
            (
                "many",
                format!("invalid Strata option `{flag}` value `many`"),
            ),
            (
                "",
                format!("request Strata option `{flag}` requires a value"),
            ),
        ] {
            assert_eq!(
                launch(&config, &[flag, value]).unwrap_err(),
                error,
                "{flag} {value}"
            );
        }
        let bare = launch(&config, &[flag]).unwrap_err();
        assert_eq!(
            bare,
            format!("request Strata option `{flag}` requires a value")
        );
    }
    // Either row, preset or request may state it, and the last statement is the one the engine
    // reads (the adapter's parser keeps the last).
    let mut row = strata_config(&root);
    model_mut(&mut row, "llama-test")
        .args
        .extend(strings(&["--batch", "4"]));
    assert!(tail_has(&launch(&row, &[]).unwrap(), "--batch", "4"));
}

fn plan_of(config: &Config, args: &[&str]) -> LaunchPlan {
    let asked = request("llama-test", "balanced", Some(18082), args);
    LaunchPlan::resolve(
        config,
        &EngineBuilds::static_only(),
        &asked,
        LaunchRole::Preview,
    )
    .unwrap()
}

#[test]
fn batch_is_read_as_the_slots_knob() {
    let root = TempDir::new("strata-batch-knob");
    let config = strata_config(&root);
    let slots = |plan: &LaunchPlan| {
        let reading = plan
            .knobs()
            .readings
            .iter()
            .find(|reading| (reading.knob, reading.field) == (Knob::Slots, "count"))
            .map(|reading| (reading.value.clone(), reading.source));
        (reading, plan.facts().slots.parallel_slots)
    };
    let four = ("4".to_owned(), KnobSource::Request);
    assert_eq!(
        slots(&plan_of(&config, &["--batch", "4"])),
        (Some(four.clone()), Some(4))
    );
    assert_eq!(
        slots(&plan_of(&config, &["--slots=4"])),
        (Some(four), Some(4))
    );
    // Zero and one both mean one request at a time.
    for one in ["0", "1"] {
        let (reading, published) = slots(&plan_of(&config, &["--batch", one]));
        assert_eq!(reading.map(|(value, _)| value), Some(one.to_owned()));
        assert_eq!(published, Some(1), "--batch {one}");
    }
    // Nothing stated, nothing read and nothing published (the engine's default is not declared).
    assert_eq!(slots(&plan_of(&config, &[])), (None, None));
    // Strata gives every slot the whole context: so does one slot, and so do several.
    let context = |count: &str| {
        plan_of(&config, &["--batch", count])
            .facts()
            .slots
            .slot_context
    };
    for count in ["0", "1", "2", "8"] {
        assert_eq!(context(count), Some(CONTEXT), "--batch {count}");
    }
}

/// The kinds that declare `--batch`-like flags build a launch with each flag and a count of two.
fn config_and_key(kind: BackendKind, root: &TempDir) -> (Config, &'static str) {
    match kind {
        BackendKind::Strata => (strata_config(root), "llama-test"),
        BackendKind::PolyStrata => (super::polystrata_config(root), "polystrata-test"),
        BackendKind::LlamaCpp => (super::catalog(root), "llama-test"),
        BackendKind::Vllm => (super::catalog(root), "vllm-test"),
        BackendKind::NInfer => (super::catalog(root), "ninfer-test"),
        BackendKind::FreeToken => (super::catalog(root), "freetoken-test"),
        BackendKind::Edge0 => (super::edge0_command::catalog(root), "edge0-test"),
        BackendKind::Basalt => (super::basalt_command::catalog(root), "basalt-test"),
    }
}

#[test]
fn capability_flags_and_the_adapter_cannot_disagree() {
    let root = TempDir::new("strata-flags");
    let mut checked = Vec::new();
    for kind in BackendKind::ALL {
        let Some(slots) = kind.capabilities().parallel_slots else {
            continue;
        };
        let (config, key) = config_and_key(kind, &root);
        for flag in slots.flags {
            let asked = request(key, "balanced", Some(18090), &[*flag, "2"]);
            let built = build_command(&config, &asked);
            assert!(
                built.is_ok(),
                "{} refuses its own slot flag {flag}: {built:?}",
                kind.as_str()
            );
            checked.push((kind, *flag));
        }
    }
    assert!(checked.contains(&(BackendKind::Strata, "--batch")));
    assert!(checked.contains(&(BackendKind::Strata, "--slots")));
}

#[test]
fn strata_command_never_contains_the_server_parallel_option() {
    let root = TempDir::new("strata-no-parallel");
    let config = strata_config(&root);
    for args in [&[][..], &["--batch", "4"], &["--slots=3"]] {
        let command = launch(&config, args).unwrap();
        assert!(
            command
                .args
                .iter()
                .all(|arg| !arg.starts_with("--parallel")),
            "{args:?}: {:?}",
            command.args
        );
    }
    for args in [&["--parallel", "4"][..], &["--parallel=4"]] {
        assert_eq!(
            launch(&config, args).unwrap_err(),
            "request option `--parallel` is not supported by supervised Strata"
        );
    }
}

#[test]
fn strata_argv1_is_the_only_difference_for_the_three_pinned_commands() {
    let root = TempDir::new("strata-argv1");
    let root_text = root.path().display().to_string();
    let cases: Vec<Case> = strata_cases(&root, build_command);
    let pinned = EXPECTED
        .iter()
        .filter(|(_, expected)| expected.backend == BackendKind::Strata);
    assert_eq!(cases.len(), 3);
    for ((name, built), (pinned_name, expected)) in cases.into_iter().zip(pinned) {
        assert_eq!(name, *pinned_name);
        let command = built.unwrap();
        assert_eq!(command.args.len(), expected.args.len(), "{name}");
        assert_eq!(command.args[0], "-c");
        // The script is the visible change: it knows `--batch` and is no longer the one the
        // pinned identities were taken with.
        assert!(command.args[1].contains("--batch"), "{name}");
        assert_ne!(
            digest(&[command.args[1].clone()]),
            SCRIPT_BEFORE_T029,
            "{name}"
        );
        // Every other argument is the one the pin lists.
        for (index, arg) in expected.args.iter().enumerate().skip(2) {
            let pinned = portable(expected, index, pinned_arg(&root_text, arg));
            let actual = portable(expected, index, command.args[index].clone());
            assert_eq!(actual, pinned, "{name}: argument {index}");
        }
    }
}

/// A row that states every option but the profile kind (the adapter writes `coder` and leaves out
/// `standard`, which reads nothing of the command) and the vision pair, in the spellings
/// `argparse` reads, with a preset and a request that state some of them again. The slots are
/// stated by all three sources.
fn all_rows_case(root: &TempDir, build: Build) -> Case {
    let mut config = strata_config(root);
    let pack = root.join("runtime/pack").display().to_string();
    let mtp = root.join("runtime/mtp").display().to_string();
    let mut row = strings(&["--pack", &pack, "--mtp", &mtp]);
    row.extend(strings(&[
        "--ple-file=/models/ple.gguf",
        "--embd-file",
        "/models/embd.gguf",
        "--ple-io=mmap",
        "--rope-scaling",
        "yarn",
        "--rope-scale=2",
        "--yarn-orig-ctx",
        "262144",
        "--session-min-free-mib",
        "2048",
        "--mmap-experts",
        "--resident-experts",
        "--slots=3",
        "--expert-cache",
        "8",
        "--prefill",
        "4096",
        "--spec",
        "4",
        "--spec-min-p",
        "0.5",
        "--kv",
        "int8",
        "--kv-resident",
        "32768",
        "--vram-reserve-mib",
        "700",
        "--temperature",
        "1.0",
        "--top-p=0.95",
        "--top-k",
        "20",
        "--reasoning-effort",
        "high",
        "--default-max-tokens",
        "100000",
    ]));
    let model = model_mut(&mut config, "llama-test");
    model.args = row;
    model.mmproj = None;
    config
        .presets
        .insert("all".into(), strings(&["--batch", "5", "--spec=2"]));
    let extra = ["--batch=6", "--top-k", "32"];
    (
        "strata all rows",
        build(&config, &request("llama-test", "all", None, &extra)),
    )
}

#[test]
#[cfg_attr(
    windows,
    ignore = "Windows: the expected bytes are Unix paths; on Windows such a path is not absolute and joins with a backslash"
)]
fn strata_readings_equal_built_readings_for_the_pinned_commands_and_a_row_of_every_option() {
    let root = TempDir::new("strata-readings");
    take_plans();
    let route: Build = through_the_readings;
    let mut cases: Vec<Case> = strata_cases(&root, route);
    assert_eq!(cases.len(), 3);
    cases.push(all_rows_case(&root, route));
    assert!(
        cases.iter().all(|(_, command)| command.is_ok()),
        "{cases:?}"
    );
    let dir = root.join("runtime").display().to_string();
    let raw = |field, value: &str| written(field, value, KnobSource::Raw);
    let model = [
        raw("ceiling", "262144"),
        raw("pack", &format!("{dir}/pack")),
        raw("mtp", &format!("{dir}/mtp")),
        raw("expert_cache", "auto"),
        raw("tokens", "auto"),
        raw("draft_tokens", "4"),
        raw("draft_p_min", "0.5"),
        raw("dtype", "int8"),
        raw("resident_tokens", "32768"),
        raw("vram_reserve_mib", "700"),
        raw("image_max_tokens", "1024"),
        raw("temperature", "1.0"),
        raw("top_p", "0.95"),
        raw("top_k", "20"),
        raw("effort", "xhigh"),
        raw("tokens", "100000"),
        raw("enabled", "on"),
    ];
    let plans = take_plans();
    assert_eq!(plans.len(), 4);
    assert_eq!(plans[0], model);
    // The coder profile, the preset's temperature and spec, the request's top-k.
    assert!(plans[1].contains(&written("temperature", "0.5", KnobSource::Preset)));
    assert!(plans[1].contains(&written("draft_tokens", "2", KnobSource::Preset)));
    assert!(plans[1].contains(&written("top_k", "32", KnobSource::Request)));
    assert!(plans[1].contains(&written(
        "expert_profile_kind",
        "coder",
        KnobSource::Request
    )));
    // No vision: neither the flag nor the image cap is read, and the request's reserve counts.
    assert!(
        plans[2]
            .iter()
            .all(|(field, ..)| *field != "enabled" && *field != "image_max_tokens")
    );
    assert!(plans[2].contains(&written("vram_reserve_mib", "512", KnobSource::Request)));
    // Every option once, the slots from the highest source that states them.
    let all = &plans[3];
    assert_eq!(all.len(), 25);
    assert!(all.contains(&written("count", "6", KnobSource::Request)));
    assert!(all.contains(&written("draft_tokens", "2", KnobSource::Preset)));
    assert!(all.contains(&written("top_k", "32", KnobSource::Request)));
    assert!(all.contains(&raw("ple_file", "/models/ple.gguf")));
    assert!(all.contains(&raw("scale", "2")));
    assert!(all.contains(&raw("mmap_experts", "on")));
    assert!(all.contains(&raw("resident_experts", "on")));
}
