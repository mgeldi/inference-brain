//! The resolver: the typed knobs of a row rendered into arguments in the order the spec declares
//! them, and the rules of the engine judged over the readings of a launch.

use super::error::LaunchError;
use super::knobs::{Finding, KnobSource, PrecedenceNote, Reading, read_source};
use super::resolve::{cell_of, judge, typed_row};
use crate::backend_kind::BackendKind;
use crate::backend_kind::knobs::{Bound, Cond, Knob, Rule, Subject};
use crate::config::Profile;
use crate::config::schema_v2::{
    ExpertsInRam, GpuLayers, KvPair, KvPool, KvPrecision, Placement, PlacementMode, Reasoning,
    ReasoningBudget, ReasoningMode, Rope, RopeScaling, Sampling, SlotPolicy, Speculative,
    SpeculativeMode, TokenLimit, Vision, VisionProjector,
};

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(ToString::to_string).collect()
}

fn render(profile: &Profile, raw: &[&str]) -> Result<Vec<String>, LaunchError> {
    typed_row(BackendKind::LlamaCpp.spec(), "row", profile, &args(raw)).map(|row| row.args)
}

#[test]
fn an_empty_profile_renders_nothing() {
    assert_eq!(
        render(&Profile::default(), &["-n", "1"]).unwrap(),
        Vec::<String>::new()
    );
}

#[test]
fn typed_knobs_render_in_the_order_the_spec_declares_them() {
    let profile = Profile {
        prefill_chunk: Some(2048),
        max_output_tokens: Some(TokenLimit::Tokens(32_768)),
        rope: Some(Rope {
            scaling: Some(RopeScaling::Off),
            ..Rope::default()
        }),
        sampling: Some(Sampling {
            top_k: Some("40".into()),
            temperature: Some("0.8".into()),
            ..Sampling::default()
        }),
        reasoning: Some(Reasoning {
            mode: Some(ReasoningMode::On),
            budget: Some(ReasoningBudget::Unlimited),
            ..Reasoning::default()
        }),
        speculative: Some(Speculative {
            mode: Some(SpeculativeMode::Mtp),
            depth: Some(3),
            ..Speculative::default()
        }),
        kv: Some(KvPrecision::Pair(KvPair {
            k: Some("q8_0".into()),
            v: Some("q8_0".into()),
        })),
        placement: Some(Placement {
            mode: Some(PlacementMode::Fit),
            gpu_layers: Some(GpuLayers::Count(99)),
            ..Placement::default()
        }),
        ..Profile::default()
    };

    assert_eq!(
        render(&profile, &[]).unwrap(),
        args(&[
            "-ngl",
            "99",
            "-fit",
            "on",
            "-ctk",
            "q8_0",
            "-ctv",
            "q8_0",
            "--spec-type",
            "draft-mtp",
            "--spec-draft-n-max",
            "3",
            "--reasoning",
            "on",
            "--reasoning-budget",
            "-1",
            "--temp",
            "0.8",
            "--top-k",
            "40",
            "-n",
            "32768",
            "-b",
            "2048",
            "--rope-scaling",
            "none",
        ])
    );
}

#[test]
fn a_both_precision_writes_the_same_type_for_k_and_v() {
    let profile = Profile {
        kv: Some(KvPrecision::Both("q4_0".into())),
        ..Profile::default()
    };
    assert_eq!(
        render(&profile, &[]).unwrap(),
        args(&["-ctk", "q4_0", "-ctv", "q4_0"])
    );
}

#[test]
fn the_experts_in_ram_and_the_rules_render_as_the_ordered_list_they_are() {
    let profile = Profile {
        placement: Some(Placement {
            moe_experts_in_ram: Some(ExpertsInRam::All),
            offload_rules: vec!["a=CPU".into(), "b=CPU,c=CPU".into()],
            ..Placement::default()
        }),
        ..Profile::default()
    };
    assert_eq!(
        render(&profile, &[]).unwrap(),
        args(&["-ot", "a=CPU", "-ot", "b=CPU,c=CPU", "--cpu-moe"])
    );
}

#[test]
fn slot_knobs_state_the_count_only_where_the_profile_does() {
    let slots = |per_slot, count, policy| Profile {
        context_per_slot: per_slot,
        slots: count,
        slot_policy: policy,
        ..Profile::default()
    };
    // A per-slot context alone is the ceiling of the pool the server runs without `-np`.
    assert_eq!(
        render(&slots(Some(4096), None, None), &[]).unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(
        render(
            &slots(Some(4096), Some(4), Some(SlotPolicy::SharedPool)),
            &[]
        )
        .unwrap(),
        args(&["-np", "4", "--kv-unified"])
    );
    assert_eq!(
        render(
            &slots(Some(4096), Some(4), Some(SlotPolicy::SplitEvenly)),
            &[]
        )
        .unwrap(),
        args(&["-np", "4"])
    );
    // A policy that splits needs a count to split by, and the profile counts an unset one as one
    // slot; a pool needs no count, and no switch undoes the pool of a count that is not stated.
    assert_eq!(
        render(&slots(None, None, Some(SlotPolicy::SplitEvenly)), &[]).unwrap(),
        args(&["-np", "1"])
    );
    assert_eq!(
        render(&slots(None, None, Some(SlotPolicy::SharedPool)), &[]).unwrap(),
        args(&["--kv-unified"])
    );
}

#[test]
fn a_pool_as_large_as_the_ceiling_states_nothing() {
    let pool = |tokens| Profile {
        context_per_slot: Some(8192),
        kv_pool: Some(KvPool::Tokens(tokens)),
        ..Profile::default()
    };
    assert_eq!(render(&pool(8192), &[]).unwrap(), Vec::<String>::new());
    assert!(render(&pool(16_384), &[]).is_err());
}

#[test]
fn a_projector_switched_off_contradicts_a_projector_in_args() {
    let off = Profile {
        vision: Some(Vision {
            projector: Some(VisionProjector::Off),
        }),
        ..Profile::default()
    };
    let refused = render(&off, &["--mmproj", "m.gguf"]).unwrap_err();
    assert!(
        matches!(&refused, LaunchError::TypedConflictsWithRaw { model, .. } if model == "row"),
        "{refused:?}"
    );
    assert!(render(&off, &["--jinja"]).is_ok());
}

#[test]
fn a_table_with_nothing_in_it_and_a_projector_left_to_the_server_state_nothing() {
    let nothing = Profile {
        sampling: Some(Sampling::default()),
        vision: Some(Vision {
            projector: Some(VisionProjector::Auto),
        }),
        ..Profile::default()
    };
    assert_eq!(render(&nothing, &[]).unwrap(), Vec::<String>::new());
}

#[test]
fn the_vision_knob_is_the_adapters_and_writes_no_option() {
    let profile = Profile {
        vision: Some(Vision {
            projector: Some(VisionProjector::Off),
        }),
        ..Profile::default()
    };
    assert_eq!(render(&profile, &[]).unwrap(), Vec::<String>::new());
}

#[test]
fn a_knob_the_engine_has_no_option_for_is_refused_by_name() {
    let pool = Profile {
        kv_pool: Some(KvPool::Auto),
        ..Profile::default()
    };
    let refused = render(&pool, &[]).unwrap_err();
    assert!(
        matches!(&refused, LaunchError::TypedKnobUnsupported { model, family: "llama.cpp", field } if model == "row" && field == "kv_pool"),
        "{refused:?}"
    );
    let preset = Profile {
        sampling: Some(Sampling {
            preset: Some("synthetic".into()),
            ..Sampling::default()
        }),
        ..Profile::default()
    };
    let refused = render(&preset, &[]).unwrap_err();
    assert!(
        matches!(&refused, LaunchError::TypedKnobUnsupported { field, .. } if field == "sampling.preset"),
        "{refused:?}"
    );
}

#[test]
fn a_raw_argument_for_a_typed_field_is_noted_once_per_knob() {
    let profile = Profile {
        sampling: Some(Sampling {
            temperature: Some("0.3".into()),
            top_k: Some("20".into()),
            ..Sampling::default()
        }),
        ..Profile::default()
    };
    let row = typed_row(
        BackendKind::LlamaCpp.spec(),
        "row",
        &profile,
        &args(&["--temp", "0.9", "--top-k=10", "--jinja"]),
    )
    .unwrap();
    assert_eq!(
        row.notes,
        [PrecedenceNote::RawOverridesTyped {
            knob: Knob::Sampling
        }]
    );
    // A raw argument for a field the profile does not state is not an override.
    let quiet = typed_row(
        BackendKind::LlamaCpp.spec(),
        "row",
        &profile,
        &args(&["--top-p", "0.9"]),
    )
    .unwrap();
    assert!(quiet.notes.is_empty());
}

/// The readings of `raw` and `typed` as a launch with both would have them, the typed ones first.
fn readings(kind: BackendKind, typed: &[&str], raw: &[&str]) -> (Vec<Reading>, Vec<String>) {
    let spec = kind.spec();
    let mut found = read_source(spec, &args(typed), KnobSource::Row);
    found.extend(read_source(spec, &args(raw), KnobSource::Raw));
    // Later sources win a field that does not accumulate, so the typed reading is dropped when
    // the raw row states the same field.
    let stated: Vec<_> = found.iter().map(|r| (r.knob, r.field, r.source)).collect();
    found.retain(|reading| {
        reading.source != KnobSource::Row
            || !stated
                .iter()
                .any(|s| (s.0, s.1) == (reading.knob, reading.field) && s.2 == KnobSource::Raw)
    });
    let mut built = args(typed);
    built.extend(args(raw));
    (found, built)
}

fn judged(
    kind: BackendKind,
    typed: &[&str],
    raw: &[&str],
    context: u32,
) -> Result<Vec<Finding>, Finding> {
    let (found, built) = readings(kind, typed, raw);
    judge(kind.spec(), &found, &built, context)
}

/// The ids of the findings, or the id of the rule a typed knob breaks.
fn verdict(
    kind: BackendKind,
    typed: &[&str],
    raw: &[&str],
    context: u32,
) -> Result<Vec<&'static str>, &'static str> {
    match judged(kind, typed, raw, context) {
        Ok(findings) => Ok(findings.iter().map(|finding| finding.rule).collect()),
        Err(broken) => Err(broken.rule),
    }
}

const LLAMA: BackendKind = BackendKind::LlamaCpp;
const NINFER: BackendKind = BackendKind::NInfer;
const STRATA: BackendKind = BackendKind::Strata;

#[test]
fn a_finding_on_a_reading_is_a_warning_and_the_same_rule_on_a_typed_knob_refuses() {
    // R-01: a quantised V cache needs flash attention.
    let raw = ["-ctv", "q8_0", "-fa", "off"];
    assert_eq!(verdict(LLAMA, &[], &raw, 4096), Ok(vec!["R-01"]));
    assert_eq!(
        verdict(LLAMA, &[], &["-ctv", "f16", "-fa", "off"], 4096),
        Ok(vec![])
    );
    assert_eq!(
        verdict(LLAMA, &[], &["-ctv", "q8_0", "-fa", "on"], 4096),
        Ok(vec![])
    );
    assert_eq!(verdict(LLAMA, &[], &["-ctv", "q8_0"], 4096), Ok(vec![]));
    assert_eq!(
        verdict(LLAMA, &["-ctv", "q8_0"], &["-fa", "off"], 4096),
        Err("R-01")
    );
    // The finding names the rule's reason and what the launch states.
    let found = judged(LLAMA, &[], &raw, 4096).unwrap();
    assert!(found[0].why.contains("flash attention"), "{found:?}");
    assert!(
        found[0].detail.contains("q8_0") && found[0].detail.contains("off"),
        "{found:?}"
    );
}

#[test]
fn a_typed_value_a_raw_one_replaced_is_not_judged() {
    // The raw `-ctv f16` counts, so the typed `q8_0` breaks nothing.
    assert_eq!(
        verdict(
            LLAMA,
            &["-ctv", "q8_0"],
            &["-ctv", "f16", "-fa", "off"],
            4096
        ),
        Ok(vec![])
    );
}

#[test]
fn auto_fit_and_a_stated_placement_exclude_each_other() {
    for placement in [
        &["-ngl", "99"][..],
        &["--n-cpu-moe", "4"],
        &["--cpu-moe"],
        &["-ot", "a=CPU"],
    ] {
        let mut raw = vec!["-fit", "on"];
        raw.extend(placement);
        assert_eq!(verdict(LLAMA, &[], &raw, 4096), Ok(vec!["R-03"]), "{raw:?}");
        raw[1] = "off";
        assert_eq!(verdict(LLAMA, &[], &raw, 4096), Ok(vec![]), "{raw:?}");
    }
    assert_eq!(verdict(LLAMA, &[], &["-ngl", "99"], 4096), Ok(vec![]));
    assert_eq!(
        verdict(LLAMA, &["-fit", "on"], &["-ngl", "99"], 4096),
        Err("R-03")
    );
}

#[test]
fn the_streaming_arena_needs_one_slot_and_a_rope_scale_needs_its_method() {
    let arena = ["--kv-stream-arena-mib", "512"];
    assert_eq!(verdict(LLAMA, &[], &arena, 4096), Ok(vec!["R-04"]));
    assert_eq!(
        verdict(
            LLAMA,
            &[],
            &["--kv-stream-arena-mib", "512", "-np", "1"],
            4096
        ),
        Ok(vec![])
    );
    assert_eq!(
        verdict(
            LLAMA,
            &[],
            &["--kv-stream-arena-mib", "512", "-np", "2"],
            4096
        ),
        Ok(vec!["R-04"])
    );
    assert_eq!(
        verdict(LLAMA, &[], &["--kv-stream-arena-mib", "0"], 4096),
        Ok(vec![])
    );
    // Auto-fit and an explicit split across GPUs.
    assert_eq!(
        verdict(LLAMA, &[], &["-fit", "on", "-ts", "3,1"], 4096),
        Ok(vec!["R-03"])
    );

    assert_eq!(
        verdict(LLAMA, &[], &["--rope-scale", "4"], 4096),
        Ok(vec!["R-16"])
    );
    assert_eq!(
        verdict(LLAMA, &[], &["--yarn-orig-ctx", "4096"], 4096),
        Ok(vec!["R-16"])
    );
    let set = [
        "--rope-scaling",
        "yarn",
        "--rope-scale",
        "4",
        "--yarn-orig-ctx",
        "4096",
    ];
    assert_eq!(verdict(LLAMA, &[], &set, 4096), Ok(vec![]));
}

#[test]
fn ninfer_pool_concurrency_and_chunk_rules() {
    let pool = |capacity: &'static str| ["--max-context", "4096", "--kv-capacity", capacity];
    assert_eq!(verdict(NINFER, &[], &pool("1000"), 4096), Ok(vec!["R-06"]));
    assert_eq!(verdict(NINFER, &[], &pool("4096"), 4096), Ok(vec![]));
    assert_eq!(verdict(NINFER, &[], &pool("auto"), 4096), Ok(vec![]));
    assert_eq!(
        verdict(NINFER, &[], &["--max-concurrency", "9"], 4096),
        Ok(vec!["R-06"])
    );
    assert_eq!(
        verdict(NINFER, &[], &["--max-concurrency", "8"], 4096),
        Ok(vec![])
    );
    assert_eq!(
        verdict(NINFER, &[], &["--prefill-chunk", "100"], 4096),
        Ok(vec!["R-06"])
    );
    assert_eq!(
        verdict(NINFER, &[], &["--prefill-chunk", "256"], 4096),
        Ok(vec![])
    );
    assert_eq!(
        verdict(NINFER, &["--prefill-chunk", "100"], &[], 4096),
        Err("R-06")
    );
}

#[test]
fn ninfer_draft_depth_follows_its_method() {
    assert_eq!(
        verdict(NINFER, &[], &["--draft-tokens", "3"], 4096),
        Ok(vec!["R-07"])
    );
    assert_eq!(
        verdict(NINFER, &[], &["--lm-head-draft"], 4096),
        Ok(vec!["R-07"])
    );
    assert_eq!(
        verdict(NINFER, &[], &["--spec", "mtp", "--draft-tokens", "5"], 4096),
        Ok(vec![])
    );
    assert_eq!(
        verdict(NINFER, &[], &["--spec", "mtp", "--draft-tokens", "6"], 4096),
        Ok(vec!["R-07"])
    );
    assert_eq!(
        verdict(
            NINFER,
            &[],
            &["--spec", "dflash", "--draft-tokens", "15"],
            4096
        ),
        Ok(vec![])
    );
    assert_eq!(
        verdict(
            NINFER,
            &[],
            &["--spec", "dflash2", "--draft-tokens", "16"],
            4096
        ),
        Ok(vec!["R-07"])
    );
    assert_eq!(
        verdict(NINFER, &["--draft-tokens", "9"], &["--spec", "mtp"], 4096),
        Err("R-07")
    );
    // The n-gram window of the ninfer-all line.
    // One lane is the engine's own count, so a window nobody pairs with a count is fine.
    let window = ["--ngram-draft-tokens", "20"];
    assert_eq!(verdict(NINFER, &[], &window, 4096), Ok(vec![]));
    assert_eq!(
        verdict(
            NINFER,
            &[],
            &["--ngram-draft-tokens", "20", "--max-concurrency", "2"],
            4096
        ),
        Ok(vec!["R-07"])
    );
    assert_eq!(
        verdict(
            NINFER,
            &[],
            &["--ngram-draft-tokens", "20", "--max-concurrency", "1"],
            4096
        ),
        Ok(vec![])
    );
    assert_eq!(
        verdict(NINFER, &[], &["--ngram-draft-tokens", "15"], 4096),
        Ok(vec![])
    );
}

#[test]
fn ninfer_vision_residency_and_headroom_need_what_they_serve() {
    assert_eq!(
        verdict(NINFER, &[], &["--vision-residency", "overlay"], 4096),
        Ok(vec!["R-08"])
    );
    assert_eq!(
        verdict(
            NINFER,
            &[],
            &["--vision-residency", "overlay", "--vision"],
            4096
        ),
        Ok(vec![])
    );
    assert_eq!(
        verdict(NINFER, &[], &["--vision-residency", "resident"], 4096),
        Ok(vec![])
    );
    assert_eq!(
        verdict(NINFER, &[], &["--kv-headroom-mib", "512"], 4096),
        Ok(vec!["R-17"])
    );
    assert_eq!(
        verdict(
            NINFER,
            &[],
            &["--kv-headroom-mib", "512", "--kv-capacity", "auto"],
            4096
        ),
        Ok(vec![])
    );
    assert_eq!(
        verdict(
            NINFER,
            &[],
            &["--vram-headroom-mib", "512", "--kv-capacity", "9000"],
            4096
        ),
        Ok(vec!["R-17"])
    );
}

#[test]
fn strata_vision_context_and_mtp_rules() {
    assert_eq!(
        verdict(STRATA, &[], &["--vision"], 8192),
        Ok(vec!["R-14", "R-14"])
    );
    let vision = [
        "--vision",
        "--image-max-tokens",
        "1024",
        "--vram-reserve-mib",
        "512",
    ];
    assert_eq!(verdict(STRATA, &[], &vision, 8192), Ok(vec![]));
    assert_eq!(
        verdict(STRATA, &[], &["--kv-resident", "9000"], 8192),
        Ok(vec!["R-15"])
    );
    assert_eq!(
        verdict(STRATA, &[], &["--kv-resident", "8192"], 8192),
        Ok(vec![])
    );
    assert_eq!(
        verdict(STRATA, &[], &["--default-max-tokens", "8192"], 8192),
        Ok(vec!["R-15"])
    );
    assert_eq!(
        verdict(STRATA, &[], &["--default-max-tokens", "8191"], 8192),
        Ok(vec![])
    );
    assert_eq!(
        verdict(STRATA, &[], &["--mtp", "d", "--spec", "1"], 8192),
        Ok(vec!["R-18"])
    );
    // Without `--mtp` the engine keeps `--spec` and speculates by prompt lookup.
    assert_eq!(verdict(STRATA, &[], &["--spec", "3"], 8192), Ok(vec![]));
    assert_eq!(
        verdict(STRATA, &[], &["--mtp", "d", "--spec", "3"], 8192),
        Ok(vec![])
    );
    assert_eq!(verdict(STRATA, &[], &["--spec", "0"], 8192), Ok(vec![]));
    assert_eq!(
        verdict(STRATA, &[], &["--rope-scale", "2"], 8192),
        Ok(vec!["R-16"])
    );
    assert_eq!(
        verdict(
            BackendKind::PolyStrata,
            &[],
            &["--default-max-tokens", "9000"],
            8192
        ),
        Ok(vec!["R-15"])
    );
}

#[test]
fn an_engine_without_rules_finds_nothing() {
    for kind in [BackendKind::Vllm, BackendKind::FreeToken] {
        assert!(kind.spec().rules.is_empty(), "{}", kind.as_str());
        assert_eq!(verdict(kind, &[], &["--anything", "1"], 4096), Ok(vec![]));
    }
}

/// The conditions of a rule.
fn conds(rule: &Rule) -> Vec<&Cond> {
    match rule {
        Rule::Requires { when, needs, .. } => vec![when, needs],
        Rule::Excludes { a, b, .. } => vec![a, b],
        Rule::Implies { when, then, .. } => vec![when, then],
        Rule::Range { when, .. } => when.iter().collect(),
        Rule::ObservesRawFlag { with, .. } => vec![with],
    }
}

/// The fields a rule names, each with the knob it belongs to.
fn fields_of(rule: &Rule) -> Vec<(Knob, &'static str)> {
    let mut fields: Vec<(Knob, &'static str)> = conds(rule)
        .into_iter()
        .filter_map(|cond| match cond.subject {
            Subject::Field(knob, field) => Some((knob, field)),
            Subject::Raw(_) => None,
        })
        .collect();
    if let Rule::Range {
        knob,
        field,
        min,
        max,
        ..
    } = rule
    {
        fields.push((*knob, field));
        let bounds = [min, max].into_iter().flatten();
        fields.extend(bounds.filter_map(|bound| match bound {
            Bound::Field(knob, field) => Some((*knob, *field)),
            _ => None,
        }));
    }
    fields
}

/// The options a rule reads that no row of the engine lists.
fn raw_flags_of(rule: &Rule) -> Vec<&'static str> {
    let mut flags: Vec<&'static str> = conds(rule)
        .into_iter()
        .filter_map(|cond| match cond.subject {
            Subject::Raw(flags) => Some(flags),
            Subject::Field(..) => None,
        })
        .flatten()
        .copied()
        .collect();
    if let Rule::ObservesRawFlag { flag, .. } = rule {
        flags.extend(flag.iter().copied());
    }
    flags
}

#[test]
fn every_rule_names_fields_its_engine_declares_and_raw_flags_it_does_not() {
    const KNOWN: [&str; 14] = [
        "R-01", "R-03", "R-04", "R-05", "R-06", "R-07", "R-08", "R-09", "R-11", "R-14", "R-15",
        "R-16", "R-17", "R-18",
    ];
    for kind in BackendKind::ALL {
        let spec = kind.spec();
        for rule in spec.rules {
            let at = format!("{} {}", kind.as_str(), rule.id());
            assert!(KNOWN.contains(&rule.id()), "{at}");
            assert!(!rule.why().is_empty(), "{at}");
            for (knob, field) in fields_of(rule) {
                let declared = spec
                    .knobs
                    .iter()
                    .any(|decl| (decl.knob, decl.field) == (knob, field));
                assert!(declared, "{at}: {knob:?} {field}");
            }
            for flag in raw_flags_of(rule) {
                assert!(
                    spec.row_of(flag).is_none(),
                    "{at}: {flag} is a declared row"
                );
            }
        }
    }
}

#[test]
fn the_words_of_a_field_pair_up_and_the_field_has_a_place_in_the_profile() {
    for kind in BackendKind::ALL {
        for decl in kind
            .spec()
            .knobs
            .iter()
            .filter(|decl| !decl.words.is_empty())
        {
            let at = format!("{} {}", kind.as_str(), decl.field);
            assert!(cell_of(decl.knob, decl.field).is_some(), "{at}");
            for (profile, engine) in decl.words {
                assert_eq!(decl.engine_word(profile), *engine, "{at}");
                assert_eq!(decl.profile_word(engine), *profile, "{at}");
            }
            let mut profile_words: Vec<_> = decl.words.iter().map(|(word, _)| word).collect();
            let mut engine_words: Vec<_> = decl.words.iter().map(|(_, word)| word).collect();
            profile_words.sort_unstable();
            engine_words.sort_unstable();
            profile_words.dedup();
            engine_words.dedup();
            assert_eq!(profile_words.len(), decl.words.len(), "{at}");
            assert_eq!(engine_words.len(), decl.words.len(), "{at}");
        }
    }
}

#[test]
fn the_pool_of_ninfer_takes_a_number_of_tokens_or_auto() {
    let pool = NINFER.spec().row_of("--kv-capacity").unwrap();
    for good in ["auto", "1", "262144"] {
        assert!(pool.value.accepts(good, 0), "{good}");
    }
    for bad in ["", "0", "-1", "big", "Auto", "2147483648"] {
        assert!(!pool.value.accepts(bad, 0), "{bad}");
    }
}

#[test]
fn the_value_check_reads_the_spec_and_covers_strata_and_polystrata_too() {
    use super::resolve::check_values;
    let temperature = |text: &str| Profile {
        sampling: Some(Sampling {
            temperature: Some(text.into()),
            ..Sampling::default()
        }),
        ..Profile::default()
    };
    for kind in BackendKind::ALL {
        let spec = kind.spec();
        let Some(decl) = spec
            .knobs
            .iter()
            .find(|decl| (decl.knob, decl.field) == (Knob::Sampling, "temperature"))
        else {
            continue;
        };
        let low = decl.value.accepts("0.5", 8192);
        assert_eq!(
            check_values(spec, "m", &temperature("0.5"), 8192).is_ok(),
            low
        );
        let refused = check_values(spec, "m", &temperature("9"), 8192).unwrap_err();
        assert!(
            matches!(&refused, LaunchError::TypedValueRefused { value, field, .. } if value == "9" && field == "sampling.temperature"),
            "{}: {refused:?}",
            kind.as_str()
        );
    }
    // A bound that is the context is judged for the launch's own.
    let tokens = |count: u32| Profile {
        max_output_tokens: Some(TokenLimit::Tokens(count)),
        ..Profile::default()
    };
    for kind in [BackendKind::Strata, BackendKind::PolyStrata] {
        let spec = kind.spec();
        assert!(check_values(spec, "m", &tokens(8191), 8192).is_ok());
        let refused = check_values(spec, "m", &tokens(8192), 8192).unwrap_err();
        assert!(
            refused.to_string().contains("below the context"),
            "{refused}"
        );
    }
}
