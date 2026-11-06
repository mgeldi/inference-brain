//! llama.cpp's knob rows against the pinned commands, and the report of what its adapter drops.
//! The pinned commands go through the route of `knob_readings`, which asserts that the readings of
//! the sources, as the adapter passes them on, equal the readings of the command; this module
//! adds the exact readings, the three drops that used to be silent and are now precedence notes
//! (the context option, the row's output length and batch sizes under a preset, the options a
//! mode sets), the projector, the switches that read `on` and `off`, and a differential check
//! that the command is the bytes it always was.
//!
//! `llama-server` takes `--flag value` only; the readings accept `--flag=value` too, as they do
//! for every engine, and the all-rows case uses that form once.

use super::knob_readings::{take_plans, through_the_readings, written};
use super::{Build, Case, catalog, llama_cpp_cases, model_mut, request, strings};
use crate::backend_kind::BackendKind;
use crate::backend_kind::knobs::ValueRule;
use crate::backends::builds::EngineBuilds;
use crate::config::Config;
use crate::launch::knobs::{KnobSource, PrecedenceNote, Reading, read_source};
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::launch::{ArgSource, LaunchCommand, LaunchRequest};
use crate::testkit::TempDir;

const KEY: &str = "llama-test";

fn plan_of(config: &Config, request: &LaunchRequest) -> LaunchPlan {
    LaunchPlan::resolve(
        config,
        &EngineBuilds::static_only(),
        request,
        LaunchRole::Preview,
    )
    .unwrap()
}

type Seen = Vec<(&'static str, String, KnobSource)>;

fn readings(plan: &LaunchPlan) -> Seen {
    plan.knobs()
        .readings
        .iter()
        .map(|reading| (reading.field, reading.value.clone(), reading.source))
        .collect()
}

fn args(command: &LaunchCommand) -> Vec<&str> {
    command.args.iter().map(String::as_str).collect()
}

/// The row of the fixture without the options the tests below state themselves.
fn bare(root: &TempDir) -> Config {
    let mut config = catalog(root);
    model_mut(&mut config, KEY).args = Vec::new();
    config
}

fn with_row(root: &TempDir, row: &[&str]) -> Config {
    let mut config = catalog(root);
    model_mut(&mut config, KEY).args = strings(row);
    config
}

#[test]
fn llama_readings_cover_the_pinned_commands_with_written_spelling() {
    let root = TempDir::new("llama-knobs-pinned");
    take_plans();
    let route: Build = through_the_readings;
    let cases: Vec<Case> = llama_cpp_cases(&root, route);
    assert_eq!(cases.len(), 6);
    assert!(cases.iter().all(|(_, command)| command.is_ok()));
    let projector = root
        .join("models")
        .join("vision/mmproj.gguf")
        .display()
        .to_string();
    let raw = KnobSource::Raw;
    let preset = KnobSource::Preset;
    let request = KnobSource::Request;
    // The row of the fixture: output length, two batch sizes and the two cache types.
    let row = |context: &str| {
        vec![
            written("context", context, raw),
            written("k", "q8_0", raw),
            written("v", "q8_0", raw),
            written("tokens", "32768", raw),
            written("tokens", "2048", raw),
            written("physical_tokens", "1024", raw),
        ]
    };
    assert_eq!(
        take_plans(),
        [
            // The row's `context`, and every option of the row.
            row("153600"),
            // The request's `-c`; the preset takes the row's three; the request's mode options.
            vec![
                written("context", "4096", request),
                written("k", "q8_0", raw),
                written("v", "q8_0", raw),
                written("mode", "off", request),
                written("temperature", "0.3", request),
                written("tokens", "32768", preset),
                written("tokens", "1024", preset),
                written("physical_tokens", "1024", preset),
            ],
            // Port and slot path in the row are no rows.
            row("153600"),
            // The preset's `-c`, the request's slot count.
            vec![
                written("context", "65536", preset),
                written("count", "2", request),
                written("k", "q8_0", raw),
                written("v", "q8_0", raw),
                written("tokens", "32768", preset),
                written("tokens", "1024", preset),
                written("physical_tokens", "1024", preset),
            ],
            // The preset's `--ctx-size=32768` and `-ngl 99`; the projector as the command names it.
            vec![
                written("context", "32768", preset),
                written("gpu_layers", "99", preset),
                written("k", "q8_0", raw),
                written("v", "q8_0", raw),
                written("projector", &projector, raw),
            ],
            row("153600"),
        ]
    );
}

#[test]
fn a_sampling_only_preset_drops_the_rows_n_b_ub_and_reports_all_three() {
    let root = TempDir::new("llama-knobs-sampling-preset");
    let mut config = catalog(&root);
    config
        .presets
        .insert("sampler".into(), strings(&["--temp", "0.5"]));

    let plan = plan_of(&config, &request(KEY, "sampler", Some(18080), &[]));

    // The outcome is what it always was: the preset sets none of the three and the row loses them.
    let command = plan.built();
    let tail = &args(command)[4..];
    assert_eq!(
        &tail[..9],
        [
            "-c", "153600", "-ctk", "q8_0", "-ctv", "q8_0", "--temp", "0.5", "-t"
        ]
    );
    assert!(
        !command
            .args
            .iter()
            .any(|a| a == "-n" || a == "-b" || a == "-ub")
    );
    let shadowed = |option: &str| PrecedenceNote::PresetShadowsRowOption {
        preset: "sampler".into(),
        option: option.into(),
    };
    assert_eq!(
        plan.precedence(),
        [shadowed("-n"), shadowed("-b"), shadowed("-ub")]
    );
    // Nothing is stated by the preset, and the row's values are gone: no reading, nothing dropped.
    let fields: Vec<&str> = plan.knobs().readings.iter().map(|r| r.field).collect();
    assert_eq!(fields, ["context", "k", "v", "temperature"]);
    assert!(plan.knobs().dropped.is_empty());
    // A sentence the user could read, not printed: the register has no row for it.
    assert_eq!(
        plan.precedence()[1].to_string(),
        "the row's `-b` is not used: preset `sampler` has arguments, which replace the row's output length and batch sizes"
    );
    assert_eq!(plan.printed_precedence().count(), 0);

    // The empty preset takes nothing from the row.
    let kept = plan_of(&config, &request(KEY, "balanced", Some(18080), &[]));
    assert!(kept.precedence().is_empty());
    assert!(args(kept.built()).contains(&"-ub"));
}

#[test]
fn a_preset_that_only_sets_the_context_still_replaces_the_rows_batch_sizes() {
    let root = TempDir::new("llama-knobs-context-preset");
    let mut config = catalog(&root);
    config
        .presets
        .insert("ctx".into(), strings(&["--ctx-size", "8192"]));

    let plan = plan_of(&config, &request(KEY, "ctx", None, &[]));

    assert!(!plan.built().args.iter().any(|a| a == "-b"));
    let notes: Vec<String> = plan.precedence().iter().map(ToString::to_string).collect();
    assert_eq!(notes.len(), 3, "{notes:?}");
    assert!(notes.iter().all(|note| note.contains("preset `ctx`")));
    // The preset's context counts, and is the preset's reading.
    assert_eq!(
        readings(&plan)[0],
        written("context", "8192", KnobSource::Preset)
    );
}

fn context_drop(source: ArgSource, option: &str) -> PrecedenceNote {
    PrecedenceNote::ContextOptionDropped {
        source,
        option: option.into(),
    }
}

#[test]
fn only_the_context_option_that_counts_is_used_and_every_other_is_reported_with_its_source() {
    let root = TempDir::new("llama-knobs-context");
    let mut config = with_row(&root, &["-c", "100", "-ngl", "99"]);
    config
        .presets
        .insert("wide".into(), strings(&["-c", "200", "--ctx-size=300"]));
    let ask = |preset: &str, extra: &[&str]| plan_of(&config, &request(KEY, preset, None, extra));

    // The request's first counts, and it is the first of the command.
    let plan = ask("wide", &["-c", "400", "-c", "500"]);
    assert_eq!(&args(plan.built())[4..6], ["-c", "400"]);
    assert_eq!(
        plan.precedence(),
        [
            context_drop(ArgSource::Model, "-c"),
            context_drop(ArgSource::Preset, "-c"),
            context_drop(ArgSource::Preset, "--ctx-size"),
            context_drop(ArgSource::Request, "-c"),
        ]
    );
    assert_eq!(
        readings(&plan),
        [
            written("context", "400", KnobSource::Request),
            written("gpu_layers", "99", KnobSource::Raw),
        ]
    );
    assert!(plan.knobs().dropped.is_empty());

    // Without a request one, the preset's first counts.
    let plan = ask("wide", &[]);
    assert_eq!(&args(plan.built())[4..6], ["-c", "200"]);
    assert_eq!(
        plan.precedence(),
        [
            context_drop(ArgSource::Model, "-c"),
            context_drop(ArgSource::Preset, "--ctx-size"),
        ]
    );
    assert_eq!(
        readings(&plan)[0],
        written("context", "200", KnobSource::Preset)
    );

    // Neither: the row's `context`, and its own `-c` is the only drop.
    let plan = ask("balanced", &[]);
    assert_eq!(&args(plan.built())[4..6], ["-c", "153600"]);
    assert_eq!(plan.precedence(), [context_drop(ArgSource::Model, "-c")]);
    assert_eq!(
        readings(&plan)[0],
        written("context", "153600", KnobSource::Raw)
    );
}

#[test]
fn a_context_that_is_not_a_number_falls_back_to_the_row_even_when_the_preset_has_one() {
    let root = TempDir::new("llama-knobs-context-fallback");
    let mut config = bare(&root);
    config
        .presets
        .insert("wide".into(), strings(&["-c", "200"]));

    let plan = plan_of(&config, &request(KEY, "wide", None, &["-c", "many"]));

    assert_eq!(&args(plan.built())[4..6], ["-c", "153600"]);
    assert_eq!(
        plan.precedence(),
        [
            context_drop(ArgSource::Preset, "-c"),
            context_drop(ArgSource::Request, "-c"),
        ]
    );
    assert_eq!(
        readings(&plan),
        [written("context", "153600", KnobSource::Raw)]
    );
    assert!(plan.knobs().dropped.is_empty());
}

#[test]
fn a_mode_in_the_request_takes_its_options_out_of_the_row_and_the_preset_and_says_so() {
    let root = TempDir::new("llama-knobs-mode");
    let mut config = with_row(
        &root,
        &["--temp", "0.7", "--top-k", "20", "--reasoning-preserve"],
    );
    config.presets.insert(
        "hot".into(),
        strings(&["--temp", "0.9", "--reasoning", "on"]),
    );
    let extra = [
        "--temp",
        "0.3",
        "--reasoning",
        "off",
        "--no-reasoning-preserve",
    ];

    let plan = plan_of(&config, &request(KEY, "hot", None, &extra));

    // The row keeps its `--top-k`, the mode's own come last, the rest is gone.
    assert_eq!(
        &args(plan.built())[6..13],
        ["--top-k", "20", "-t", "15", "-tb", "15", "--port"]
    );
    assert!(plan.built().args.ends_with(&strings(&extra)));
    let mode = |option: &str| PrecedenceNote::ModeShadowsOption {
        option: option.into(),
    };
    let notes = plan.precedence();
    assert!(notes.contains(&mode("--temp")));
    assert!(notes.contains(&mode("--reasoning")));
    assert!(notes.contains(&mode("--reasoning-preserve")));
    let temp_notes = notes.iter().filter(|note| **note == mode("--temp")).count();
    assert_eq!(temp_notes, 1, "once, though row and preset both set it");
    // Only the mode's values are read.
    let read = readings(&plan);
    let temperature = read.iter().find(|r| r.0 == "temperature").unwrap();
    assert_eq!(
        temperature,
        &written("temperature", "0.3", KnobSource::Request)
    );
    let mode_of = read.iter().find(|r| r.0 == "mode").unwrap();
    assert_eq!(mode_of, &written("mode", "off", KnobSource::Request));
    let preserve = read.iter().find(|r| r.0 == "preserve").unwrap();
    assert_eq!(preserve, &written("preserve", "off", KnobSource::Request));
    assert!(plan.knobs().dropped.is_empty());
    assert_eq!(plan.printed_precedence().count(), 0);
}

#[test]
fn a_launch_that_drops_nothing_reports_nothing() {
    let root = TempDir::new("llama-knobs-quiet");
    let config = with_row(&root, &["-ngl", "99", "--temp", "0.7"]);

    let plan = plan_of(
        &config,
        &request(KEY, "balanced", None, &["--port", "9000"]),
    );

    assert!(plan.precedence().is_empty());
    assert!(plan.knobs().dropped.is_empty());
    assert!(plan.knobs().unverified.is_empty());
}

#[test]
fn vision_reading_maps_mmproj_no_mmproj_and_neither() {
    let root = TempDir::new("llama-knobs-vision");
    let projector = root
        .join("models")
        .join("vision/mmproj.gguf")
        .display()
        .to_string();
    let read = |mmproj: Option<&str>, row: &[&str], extra: &[&str]| {
        let mut config = with_row(&root, row);
        model_mut(&mut config, KEY).mmproj = mmproj.map(Into::into);
        let command = through_the_readings(&config, &request(KEY, "balanced", None, extra));
        assert!(command.is_ok());
        take_plans()
            .pop()
            .unwrap()
            .into_iter()
            .filter(|(field, ..)| *field == "projector" || *field == "offload")
            .collect::<Seen>()
    };
    take_plans();
    let raw = KnobSource::Raw;
    // The row's `mmproj` is the path the command names.
    assert_eq!(
        read(Some("vision/mmproj.gguf"), &[], &[]),
        [written("projector", &projector, raw)]
    );
    // `--no-mmproj` only stops `-hf` from downloading a projector: the server loads any path it
    // is given, so it is no reading, and a projector next to it is still the projector.
    assert!(read(None, &["--no-mmproj"], &[]).is_empty());
    assert!(read(None, &["--no-mmproj-auto"], &[]).is_empty());
    assert!(read(None, &["--mmproj-auto"], &[]).is_empty());
    assert_eq!(
        read(Some("vision/mmproj.gguf"), &["--no-mmproj"], &[]),
        [written("projector", &projector, raw)]
    );
    assert_eq!(
        read(None, &["--mmproj", "/m/a.gguf", "--no-mmproj"], &[]),
        [written("projector", "/m/a.gguf", raw)]
    );
    // Neither: no reading at all.
    assert!(read(None, &[], &[]).is_empty());
    // A raw `--mmproj` is the projector too, and the request's beats the row's.
    assert_eq!(
        read(None, &["-mm", "/m/a.gguf"], &["--mmproj", "/m/b.gguf"]),
        [written("projector", "/m/b.gguf", KnobSource::Request)]
    );
    // The offload is its own field and reads on or off.
    assert_eq!(
        read(None, &["--no-mmproj-offload"], &[]),
        [written("offload", "off", raw)]
    );
    assert_eq!(
        read(None, &["--mmproj-offload"], &[]),
        [written("offload", "on", raw)]
    );
}

#[test]
fn switches_read_on_and_off_through_the_plan() {
    let root = TempDir::new("llama-knobs-switches");
    let config = with_row(
        &root,
        &[
            "-kvu",
            "--cpu-moe",
            "--reasoning-preserve",
            "--prefill-assistant",
        ],
    );
    take_plans();
    let route = |extra: &[&str]| {
        assert!(through_the_readings(&config, &request(KEY, "balanced", None, extra)).is_ok());
        take_plans().pop().unwrap()
    };
    let flags = |plan: Seen| -> Seen {
        plan.into_iter()
            .filter(|(field, ..)| {
                ["unified", "cpu_moe", "preserve", "prefill_assistant"].contains(field)
            })
            .collect()
    };
    let raw = KnobSource::Raw;
    assert_eq!(
        flags(route(&[])),
        [
            written("unified", "on", raw),
            written("cpu_moe", "on", raw),
            written("preserve", "on", raw),
            written("prefill_assistant", "on", raw),
        ]
    );
    // The negative spellings read `off`, and the request's beats the row's.
    let request_source = KnobSource::Request;
    assert_eq!(
        flags(route(&["--no-kv-unified", "--no-prefill-assistant"])),
        [
            written("unified", "off", request_source),
            written("cpu_moe", "on", raw),
            written("preserve", "on", raw),
            written("prefill_assistant", "off", request_source),
        ]
    );
    let preserve_off = flags(route(&["--no-reasoning-preserve"]));
    assert_eq!(preserve_off[2], written("preserve", "off", request_source));
    // `-no-kvu` is the short negative.
    assert_eq!(
        flags(route(&["-no-kvu"]))[0],
        written("unified", "off", request_source)
    );
}

#[test]
fn overrides_and_expert_layers_accumulate_in_the_order_of_the_sources() {
    let root = TempDir::new("llama-knobs-accumulate");
    let mut config = with_row(
        &root,
        &[
            "-ot",
            "A=CPU",
            "--n-cpu-moe",
            "30",
            "--chat-template-kwargs",
            r#"{"preserve_thinking":true}"#,
        ],
    );
    config.presets.insert(
        "more".into(),
        strings(&[
            "--override-tensor",
            "B=CPU",
            "-ncmoe",
            "31",
            "--chat-template-kwargs",
            r#"{"enable_thinking":false}"#,
        ]),
    );
    take_plans();

    let command = through_the_readings(
        &config,
        &request(
            KEY,
            "more",
            None,
            &["-ot", "C=CPU", "--spec-type", "ngram-mod"],
        ),
    );

    assert!(command.is_ok());
    let plan = take_plans().pop().unwrap();
    let of = |field: &str| -> Vec<(String, KnobSource)> {
        plan.iter()
            .filter(|(name, ..)| *name == field)
            .map(|(_, value, source)| (value.clone(), *source))
            .collect()
    };
    assert_eq!(
        of("tensor_overrides"),
        [
            ("A=CPU".to_owned(), KnobSource::Raw),
            ("B=CPU".to_owned(), KnobSource::Preset),
            ("C=CPU".to_owned(), KnobSource::Request),
        ]
    );
    assert_eq!(
        of("cpu_moe_layers"),
        [
            ("30".to_owned(), KnobSource::Raw),
            ("31".to_owned(), KnobSource::Preset),
        ]
    );
    // The server merges the keys of every blob, so both are readings, and the command keeps both.
    assert_eq!(
        of("template_kwargs"),
        [
            (r#"{"preserve_thinking":true}"#.to_owned(), KnobSource::Raw),
            (
                r#"{"enable_thinking":false}"#.to_owned(),
                KnobSource::Preset
            ),
        ]
    );
    let blobs = plan_of(&config, &request(KEY, "more", None, &[]));
    let carried: Vec<&str> = blobs
        .built()
        .args
        .windows(2)
        .filter(|pair| pair[0] == "--chat-template-kwargs")
        .map(|pair| pair[1].as_str())
        .collect();
    assert_eq!(
        carried,
        [
            r#"{"preserve_thinking":true}"#,
            r#"{"enable_thinking":false}"#
        ]
    );
    // `--spec-type` adds the types of every occurrence.
    assert_eq!(
        of("method"),
        [("ngram-mod".to_owned(), KnobSource::Request)]
    );
}

/// A row, a preset and a request that between them state every row of llama.cpp, in the spelling
/// of the catalog, one field twice (the request's value wins) and one in the inline form.
fn all_rows_case(root: &TempDir) -> (Config, LaunchRequest) {
    let kwargs = r#"{"enable_thinking":true,"preserve_thinking":true}"#;
    let mut config = with_row(
        root,
        &[
            "--parallel",
            "2",
            "--kv-unified",
            "-ngl",
            "99",
            "-fit",
            "off",
            "--n-cpu-moe",
            "30",
            "--cpu-moe",
            "-ot",
            "blk.1.ffn=CPU",
            "--load-mode",
            "mmap",
            "--moe-expert-cache-size",
            "128",
            "-ctk",
            "q8_0",
            "-ctv",
            "turbo4",
            "--spec-type",
            "draft-mtp",
            "--spec-draft-n-max",
            "4",
            "--spec-draft-n-min",
            "1",
            "--spec-draft-p-min",
            "0.88",
            "-md",
            "${model_dir}/draft.gguf",
            "--spec-draft-type-k",
            "q8_0",
            "--spec-draft-type-v",
            "turbo3",
            "--spec-ngram-mod-n-match",
            "24",
            "--spec-ngram-mod-n-min",
            "16",
            "--spec-ngram-mod-n-max",
            "32",
            "--reasoning",
            "on",
            "--reasoning-budget",
            "4096",
            "--reasoning-budget-message",
            "Wrap up.",
            "--reasoning-format",
            "auto",
            "--reasoning-preserve",
            "--chat-template-kwargs",
            kwargs,
            "--no-prefill-assistant",
            "--temp",
            "0.80",
            "--top-k",
            "20",
            "--top-p",
            "0.95",
            "--min-p",
            "0.0",
            "--repeat-penalty",
            "1.0",
            "--presence-penalty",
            "1.5",
            "--frequency-penalty",
            "0.0",
            "--dry-multiplier",
            "0.0",
            "--mirostat",
            "0",
            "--no-mmproj-offload",
            "-n",
            "256",
            "-b",
            "512",
            "-ub",
            "256",
            "--rope-scaling",
            "yarn",
            "--rope-scale",
            "4",
            "--yarn-orig-ctx",
            "32768",
        ],
    );
    model_mut(&mut config, KEY).mmproj = Some("vision/mmproj.gguf".into());
    (
        config,
        request(
            KEY,
            "balanced",
            None,
            &["--parallel=3", "--mmproj", "/m/other.gguf"],
        ),
    )
}

#[test]
fn a_launch_that_states_every_row_reads_every_field_and_the_request_wins() {
    let root = TempDir::new("llama-knobs-all");
    let (config, ask) = all_rows_case(&root);
    take_plans();

    assert!(through_the_readings(&config, &ask).is_ok());

    let plan = take_plans().pop().unwrap();
    let spec = BackendKind::LlamaCpp.spec();
    for decl in spec.knobs {
        assert!(
            plan.iter().any(|(field, ..)| *field == decl.field),
            "{:?} {} is never read",
            decl.knob,
            decl.field
        );
    }
    let of = |field: &str| {
        plan.iter()
            .find(|(name, ..)| *name == field)
            .unwrap()
            .clone()
    };
    assert_eq!(of("count"), written("count", "3", KnobSource::Request));
    assert_eq!(
        of("draft_model"),
        written("draft_model", "${model_dir}/draft.gguf", KnobSource::Raw)
    );
    assert_eq!(
        of("temperature"),
        written("temperature", "0.80", KnobSource::Raw)
    );
    assert_eq!(
        of("projector"),
        written("projector", "/m/other.gguf", KnobSource::Request)
    );
    assert_eq!(
        of("template_kwargs"),
        written(
            "template_kwargs",
            r#"{"enable_thinking":true,"preserve_thinking":true}"#,
            KnobSource::Raw
        )
    );
}

#[test]
fn every_spelling_of_every_row_reads_its_own_field() {
    let spec = BackendKind::LlamaCpp.spec();
    for decl in spec.knobs {
        let read = |list: &[&str]| -> Vec<Reading> {
            read_source(spec, &strings(list), KnobSource::Raw)
                .into_iter()
                .filter(|r| (r.knob, r.field) == (decl.knob, decl.field))
                .collect()
        };
        for flag in decl.flags {
            if decl.value == ValueRule::Flag {
                assert_eq!(read(&[flag])[0].value, "on", "{flag}");
            } else {
                assert_eq!(read(&[flag, "x"])[0].value, "x", "{flag}");
                assert_eq!(read(&[&format!("{flag}=y")])[0].value, "y", "{flag}");
            }
        }
        for flag in decl.off {
            assert_eq!(read(&[flag])[0].value, "off", "{flag}");
        }
    }
}

/// `args` without the options named by `names` (a flag takes its value along, `--flag=value` is
/// one argument): the rule of the adapter, written down again from the catalog analysis rather
/// than reached through its code.
fn without(args: &[String], names: &[&str]) -> Vec<String> {
    let mut kept = Vec::new();
    let mut index = 0;
    while let Some(arg) = args.get(index) {
        let name = arg.split('=').next().unwrap_or(arg);
        if names.contains(&name) {
            index += if arg.contains('=') { 1 } else { 2 };
        } else {
            kept.push(arg.clone());
            index += 1;
        }
    }
    kept
}

const CONTEXT: [&str; 3] = ["-c", "--ctx-size", "--ctx_size"];
const OUTPUT_AND_BATCH: [&str; 7] = [
    "-n",
    "--predict",
    "--n-predict",
    "-b",
    "--batch-size",
    "-ub",
    "--ubatch-size",
];
const MODE: [&str; 13] = [
    "--reasoning",
    "--reasoning-budget",
    "--reasoning-budget-message",
    "--chat-template-kwargs",
    "--temp",
    "--top-k",
    "--top-p",
    "--min-p",
    "--repeat-penalty",
    "--presence-penalty",
    "--frequency-penalty",
    "--dry-multiplier",
    "--mirostat",
];

/// What the three sources become in the command, by the rules the adapter has always had, worked
/// out here by hand: the head up to the row and the preset, and the tail with the request's.
fn expected_parts(
    row: &[String],
    preset: &[String],
    extra: &[String],
    row_context: u32,
) -> (Vec<String>, Vec<String>) {
    let first = |list: &[String]| -> Option<String> {
        let at = list
            .iter()
            .position(|arg| CONTEXT.contains(&arg.split('=').next().unwrap_or(arg)))?;
        match list[at].split_once('=') {
            Some((_, value)) => Some(value.to_owned()),
            None => list.get(at + 1).cloned(),
        }
    };
    let context = first(extra)
        .or_else(|| first(preset))
        .and_then(|value| value.parse::<u32>().ok())
        .unwrap_or(row_context);
    let mode: Vec<&str> = MODE
        .iter()
        .copied()
        .filter(|option| {
            extra
                .iter()
                .any(|arg| arg.split('=').next() == Some(*option))
        })
        .collect();
    let preserve = extra
        .iter()
        .any(|arg| arg == "--reasoning-preserve" || arg == "--no-reasoning-preserve");
    let by_mode = |list: Vec<String>| -> Vec<String> {
        let mut list = without(&list, &mode);
        if preserve {
            list.retain(|arg| arg != "--reasoning-preserve" && arg != "--no-reasoning-preserve");
        }
        list
    };
    let (row, preset) = if preset.is_empty() {
        (by_mode(without(row, &CONTEXT)), Vec::new())
    } else {
        let mut taken = CONTEXT.to_vec();
        taken.extend(OUTPUT_AND_BATCH);
        (
            by_mode(without(row, &taken)),
            by_mode(without(preset, &CONTEXT)),
        )
    };
    let mut head = vec!["-c".to_owned(), context.to_string()];
    head.extend(row);
    head.extend(preset);
    (head, without(extra, &CONTEXT))
}

#[test]
fn the_command_is_the_bytes_it_always_was_whatever_the_sources_say() {
    let root = TempDir::new("llama-knobs-differential");
    let rows = [
        strings(&[]),
        strings(&["-c", "100", "-n", "1", "-b", "2", "-ub", "3"]),
        strings(&[
            "--ctx-size=7",
            "--predict=9",
            "--temp",
            "0.7",
            "--reasoning-preserve",
        ]),
        strings(&[
            "-ngl",
            "99",
            "-ctk",
            "q8_0",
            "--top-k",
            "20",
            "--n-predict",
            "5",
        ]),
    ];
    let presets = [
        strings(&[]),
        strings(&["-c", "200", "-n", "5"]),
        strings(&["--ctx_size=300", "--temp", "0.9", "-c", "301"]),
        strings(&["--reasoning", "on", "-ub", "4"]),
    ];
    let extras = [
        strings(&[]),
        strings(&["-c", "400"]),
        strings(&["-c", "notnum", "--temp", "0.3"]),
        strings(&["--no-reasoning-preserve", "--parallel", "2"]),
        strings(&["--ctx-size=500", "-c", "501", "--reasoning", "off"]),
        strings(&["-c"]),
    ];
    let mut checked = 0;
    for row in &rows {
        for preset in &presets {
            for extra in &extras {
                let mut config = catalog(&root);
                model_mut(&mut config, KEY).args.clone_from(row);
                config.presets.insert("probe".into(), preset.clone());
                let ask = LaunchRequest {
                    model: KEY.into(),
                    preset: "probe".into(),
                    port: Some(crate::units::Port::from(18080)),
                    extra_args: extra.clone(),
                };
                let command = crate::launcher::build_command(&config, &ask).unwrap();
                let (head, tail) = expected_parts(row, preset, extra, 153_600);
                let identity = [
                    "-m".to_owned(),
                    root.join("models").join("test.gguf").display().to_string(),
                    "--alias".to_owned(),
                    "llama-test".to_owned(),
                ];
                let at = format!("row {row:?} preset {preset:?} request {extra:?}");
                assert!(command.args.starts_with(&identity), "{at}");
                let body = &command.args[identity.len()..];
                assert!(
                    body.starts_with(&head),
                    "{at}: {:?} vs {head:?}",
                    command.args
                );
                assert!(
                    body.ends_with(&tail),
                    "{at}: {:?} vs {tail:?}",
                    command.args
                );
                // Between them only the defaults the adapter adds when nothing sets them.
                assert!(body.len() >= head.len() + tail.len(), "{at}");
                let defaults = &body[head.len()..body.len() - tail.len()];
                let allowed = ["-t", "-tb", "15", "--port", "18080", "--slot-save-path"];
                let slot_dir = config.settings.prompt_cache_dir.display().to_string();
                assert!(
                    defaults
                        .iter()
                        .all(|arg| allowed.contains(&arg.as_str()) || *arg == slot_dir),
                    "{at}: {defaults:?}"
                );
                checked += 1;
            }
        }
    }
    assert_eq!(checked, rows.len() * presets.len() * extras.len());
}
