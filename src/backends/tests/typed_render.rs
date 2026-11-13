//! NInfer, FreeToken and vLLM render the typed knobs of a row (Task 32): an unedited v1 row renders
//! the bytes it always did, a lifted row renders the same launch (up to the spelling the typed
//! form fixes), a stated slot count is the only way a count gets written, and the knobs these
//! engines have no option for are refused by name. The harness of Task 31 does the lifting for
//! every liftable field of a synthetic row of each engine, against four requests.

use super::llama_render::{
    assert_harness_unchanged, assert_same_launch, harness_config, liftable, plan_of, with_lift,
};
use super::{catalog, model_mut, request, strings};
use crate::backend_kind::BackendKind;
use crate::backend_kind::knobs::Knob;
use crate::config::schema_v2::{
    KvPair, KvPool, KvPrecision, Reasoning, ReasoningBudget, ReasoningMode, Rope, RopeScaling,
    Sampling, SlotPolicy, Speculative, SpeculativeMode, TokenLimit,
};
use crate::config::{Config, Profile};
use crate::launch::argv::{last_option_value, option_occurrences};
use crate::launch::knobs::RowKeys;
use crate::launch::lift::{KnobEdit, LiftError, lift};
use crate::launch::{LaunchCommand, LaunchError};
use crate::launcher::build_command;
use crate::testkit::TempDir;
use std::collections::BTreeSet;

pub(super) const NINFER: &str = "ninfer-test";
pub(super) const VLLM: &str = "vllm-test";
pub(super) const FREETOKEN: &str = "freetoken-test";

/// A row of the fixture catalog given `args`, `profile` and `context`.
pub(super) fn row(
    root: &TempDir,
    key: &str,
    args: &[&str],
    profile: Option<Profile>,
    context: u32,
) -> Config {
    let mut config = catalog(root);
    let model = model_mut(&mut config, key);
    model.args = strings(args);
    model.profile = profile;
    model.context = context;
    config
}

pub(super) fn launch(
    config: &Config,
    key: &str,
    preset: &str,
    extra: &[&str],
) -> Result<LaunchCommand, LaunchError> {
    build_command(config, &request(key, preset, None, extra))
}

pub(super) fn last(command: &LaunchCommand, name: &str) -> Option<String> {
    last_option_value(&command.args, &[name])
}

pub(super) fn count(command: &LaunchCommand, name: &str) -> usize {
    option_occurrences(&command.args, &[name]).len()
}

/// A request to launch with and the arguments of a preset it names, for the comparison of a row
/// with its lifted self.
struct Ask {
    preset: &'static str,
    extra: &'static [&'static str],
}

/// What a lift of every liftable field of one synthetic row has to show.
struct Lifts {
    key: &'static str,
    args: &'static [&'static str],
    context: u32,
    presets: &'static [(&'static str, &'static [&'static str])],
    asks: &'static [Ask],
    /// The knobs the row states, which every one of the lifts has to cover.
    knobs: &'static [&'static str],
    /// Spellings the typed form writes differently (an alias, a twin with underscores): such a row
    /// is the same launch but not the same multiset of tokens.
    respelled: bool,
}

/// Lifts every liftable field of the row, one field at a time, and checks that the lifted row is
/// the same launch under each request: level 2 (the same readings, the same tokens that no knob
/// reads, and the same multiset of tokens unless the row is respelled) and level 3 (the profile
/// id moves exactly when the arguments the speed history reads move).
fn lift_every_group(lifts: &Lifts) -> usize {
    let root = TempDir::new("typed-render-lifts");
    let mut config = row(&root, lifts.key, lifts.args, None, lifts.context);
    for (name, args) in lifts.presets {
        config.presets.insert((*name).to_owned(), strings(args));
    }
    let model = config.resolve_model(lifts.key).unwrap().clone();
    let spec = model.backend_kind().spec();
    let keys = RowKeys {
        context: Some(model.context),
        ..RowKeys::default()
    };
    let mut done = 0;
    let mut covered = BTreeSet::new();
    for (knob, field, value) in liftable(spec, &model) {
        let mut profile = Profile::default();
        let edit = KnobEdit { knob, field, value };
        let lifted = match lift(spec, &model.args, &mut profile, &edit, &keys) {
            Ok(lifted) => lifted,
            // No place in the profile, or a figure the profile could not rank as the row does.
            Err(LiftError::NoTypedForm { .. } | LiftError::RawOutranksKey { .. }) => continue,
            Err(other) => panic!("{} {field}: {other}", lifts.key),
        };
        done += 1;
        covered.insert(knob.name());
        let edited = with_lift(&config, lifts.key, &profile, &lifted);
        for ask in lifts.asks {
            let asked = request(lifts.key, ask.preset, None, ask.extra);
            let raw = plan_of(&config, &asked).unwrap();
            let typed = plan_of(&edited, &asked).unwrap_or_else(|error| {
                panic!(
                    "{} {field} {} {:?}: {error}",
                    lifts.key, ask.preset, ask.extra
                )
            });
            let at = format!("{} {field} {} {:?}", lifts.key, ask.preset, ask.extra);
            assert_same_launch((&config, &raw), (&edited, &typed), !lifts.respelled, &at);
        }
    }
    let knobs: Vec<&str> = covered.into_iter().collect();
    assert_eq!(knobs, lifts.knobs, "{}", lifts.key);
    done
}

const NINFER_ROW: &[&str] = &[
    "--max-context",
    "8192",
    "--kv-capacity",
    "16384",
    "--max-concurrency",
    "2",
    "--kv-dtype",
    "int8",
    "--spec",
    "mtp",
    "--draft-tokens",
    "3",
    "--no-thinking",
    "--default-thinking-budget",
    "2048",
    "--temperature",
    "0.6",
    "--top-p",
    "0.95",
    "--top-k",
    "20",
    "--min-p",
    "0.0",
    "--presence-penalty",
    "1.5",
    "--frequency-penalty",
    "0.0",
    "--default-max-tokens",
    "4096",
    "--prefill-chunk",
    "1024",
    "--vision",
    "--profile",
    "fast",
];

#[test]
#[cfg_attr(
    windows,
    ignore = "Windows: the expected bytes are Unix paths; on Windows such a path is not absolute and joins with a backslash"
)]
fn unedited_rows_of_the_three_engines_render_the_harness_bytes() {
    // The 22 pinned commands of every engine are checked once, in `llama_render`; here the harness
    // rows of these three engines against the snapshot taken before they rendered the profile,
    // each engine's cases counted exactly.
    let harness = TempDir::new("typed-render-harness");
    let config = harness_config(&harness);
    for (kind, cases) in [
        (BackendKind::NInfer, 2),
        (BackendKind::Vllm, 1),
        (BackendKind::FreeToken, 1),
    ] {
        assert_harness_unchanged(&config, kind, cases);
    }
}

#[test]
fn ninfer_lifting_each_group_meets_level_2_and_level_3_or_shows_the_identity_diff() {
    let done = lift_every_group(&Lifts {
        key: NINFER,
        args: NINFER_ROW,
        context: 4096,
        presets: &[("tuned", &["--kv-capacity", "auto", "--temperature", "0.2"])],
        asks: &[
            Ask {
                preset: "balanced",
                extra: &[],
            },
            Ask {
                preset: "tuned",
                extra: &[],
            },
            Ask {
                preset: "tuned",
                extra: &["--max-context=3072", "--verbose"],
            },
        ],
        knobs: &[
            "kv",
            "max_output_tokens",
            "prefill_chunk",
            "reasoning",
            "sampling",
            "slots",
            "speculative",
        ],
        respelled: false,
    });
    assert!(done >= 14, "{done}");
}

#[test]
fn ninfer_kv_pool_unset_keeps_the_capacity_equal_to_the_ceiling() {
    let root = TempDir::new("typed-render-ninfer-pool");
    let profile = Profile {
        context_per_slot: Some(8192),
        slots: Some(4),
        slot_policy: Some(SlotPolicy::SharedPool),
        ..Profile::default()
    };
    let config = row(&root, NINFER, &[], Some(profile), 8192);
    let command = launch(&config, NINFER, "balanced", &[]).unwrap();
    // The pool is the ceiling, never the per-slot context times the slots.
    assert_eq!(last(&command, "--max-context").as_deref(), Some("8192"));
    assert_eq!(last(&command, "--kv-capacity").as_deref(), Some("8192"));
    assert_eq!(last(&command, "--max-concurrency").as_deref(), Some("4"));

    for (pool, written) in [(KvPool::Tokens(65_536), "65536"), (KvPool::Auto, "auto")] {
        let profile = Profile {
            context_per_slot: Some(8192),
            kv_pool: Some(pool),
            ..Profile::default()
        };
        let config = row(&root, NINFER, &[], Some(profile), 8192);
        let command = launch(&config, NINFER, "balanced", &[]).unwrap();
        assert_eq!(last(&command, "--kv-capacity").as_deref(), Some(written));
        assert_eq!(count(&command, "--kv-capacity"), 1);
    }
    // Smaller than the ceiling is the server's refusal, as for a raw row.
    let profile = Profile {
        context_per_slot: Some(8192),
        kv_pool: Some(KvPool::Tokens(4096)),
        ..Profile::default()
    };
    let config = row(&root, NINFER, &[], Some(profile), 8192);
    let refused = launch(&config, NINFER, "balanced", &[]).unwrap_err();
    assert!(
        matches!(
            refused,
            LaunchError::NInferKvTooSmall {
                capacity: 4096,
                context: 8192
            }
        ),
        "{refused:?}"
    );
}

#[test]
fn ninfer_editing_slots_does_not_multiply_the_pool() {
    let root = TempDir::new("typed-render-ninfer-slots");
    let row_args = ["--max-context", "262144", "--kv-capacity", "262144"];
    let config = row(&root, NINFER, &row_args, None, 4096);
    let model = config.resolve_model(NINFER).unwrap();
    let keys = RowKeys {
        context: Some(model.context),
        ..RowKeys::default()
    };
    let mut profile = Profile::default();
    let edit = KnobEdit {
        knob: Knob::Slots,
        field: "count",
        value: "6".into(),
    };
    let lifted = lift(
        model.backend_kind().spec(),
        &model.args,
        &mut profile,
        &edit,
        &keys,
    )
    .unwrap();
    let edited = with_lift(&config, NINFER, &profile, &lifted);
    let command = launch(&edited, NINFER, "balanced", &[]).unwrap();
    assert_eq!(last(&command, "--max-concurrency").as_deref(), Some("6"));
    assert_eq!(last(&command, "--max-context").as_deref(), Some("262144"));
    assert_eq!(last(&command, "--kv-capacity").as_deref(), Some("262144"));

    // The same on a typed row: the figure of the ceiling is what the context works out to.
    let profile = Profile {
        context_per_slot: Some(65_536),
        slots: Some(2),
        ..Profile::default()
    };
    let config = row(&root, NINFER, &[], Some(profile.clone()), 65_536);
    let model = config.resolve_model(NINFER).unwrap();
    let mut profile = profile;
    let edit = KnobEdit {
        knob: Knob::Slots,
        field: "count",
        value: "6".into(),
    };
    let keys = RowKeys {
        context: Some(model.context),
        ..RowKeys::default()
    };
    let lifted = lift(
        model.backend_kind().spec(),
        &model.args,
        &mut profile,
        &edit,
        &keys,
    )
    .unwrap();
    assert_eq!(profile.v1_context(BackendKind::NInfer), Some(65_536));
    let edited = with_lift(&config, NINFER, &profile, &lifted);
    let command = launch(&edited, NINFER, "balanced", &[]).unwrap();
    assert_eq!(last(&command, "--max-context").as_deref(), Some("65536"));
    assert_eq!(last(&command, "--kv-capacity").as_deref(), Some("65536"));
    assert_eq!(last(&command, "--max-concurrency").as_deref(), Some("6"));
}

#[test]
fn ninfer_lifting_the_ceiling_takes_the_context_key_with_it() {
    let root = TempDir::new("typed-render-ninfer-key");
    let config = row(&root, NINFER, &["--kv-capacity", "16384"], None, 4096);
    let model = config.resolve_model(NINFER).unwrap();
    let keys = RowKeys {
        context: Some(4096),
        ..RowKeys::default()
    };
    let mut profile = Profile::default();
    let edit = KnobEdit {
        knob: Knob::Slots,
        field: "kv_pool",
        value: "16384".into(),
    };
    let spec = model.backend_kind().spec();
    let lifted = lift(spec, &model.args, &mut profile, &edit, &keys).unwrap();
    // The ceiling is the row's key; it moves into the profile with the pool, and the key goes.
    assert_eq!(profile.context_per_slot, Some(4096));
    assert_eq!(profile.kv_pool, Some(KvPool::Tokens(16_384)));
    assert_eq!(lifted.context, Some(4096));
    assert!(lifted.args.is_empty());
    let edited = with_lift(&config, NINFER, &profile, &lifted);
    let before = launch(&config, NINFER, "balanced", &[]).unwrap();
    let after = launch(&edited, NINFER, "balanced", &[]).unwrap();
    assert_eq!(before.args, after.args);
}

#[test]
fn ninfer_refuses_the_typed_knobs_it_has_no_option_for_and_the_words_it_cannot_spell() {
    let root = TempDir::new("typed-render-ninfer-refusals");
    let refused = |profile: Profile| {
        let config = row(&root, NINFER, &[], Some(profile), 4096);
        launch(&config, NINFER, "balanced", &[])
            .unwrap_err()
            .to_string()
    };
    let rope = Profile {
        rope: Some(Rope {
            scaling: Some(RopeScaling::Yarn),
            ..Rope::default()
        }),
        ..Profile::default()
    };
    assert_eq!(
        refused(rope),
        "model `ninfer-test`: NInfer has no option for the typed knob `rope.scaling`"
    );
    // One type for K and V.
    let pair = Profile {
        kv: Some(KvPrecision::Pair(KvPair {
            k: Some("int8".into()),
            v: Some("fp8".into()),
        })),
        ..Profile::default()
    };
    assert!(refused(pair).ends_with("the typed knob `kv.k`"));
    // No word for them.
    let unlimited = Profile {
        max_output_tokens: Some(TokenLimit::Unlimited),
        ..Profile::default()
    };
    assert!(refused(unlimited).ends_with("the typed knob `max_output_tokens`"));
    let ngram = Profile {
        speculative: Some(Speculative {
            mode: Some(SpeculativeMode::Ngram),
            ..Speculative::default()
        }),
        ..Profile::default()
    };
    assert!(refused(ngram).ends_with("the typed knob `speculative.mode`"));
}

#[test]
fn ninfer_renders_what_it_has_an_option_for() {
    let root = TempDir::new("typed-render-ninfer-typed");
    let profile = Profile {
        kv: Some(KvPrecision::Both("int8".into())),
        speculative: Some(Speculative {
            mode: Some(SpeculativeMode::Mtp),
            depth: Some(3),
            ..Speculative::default()
        }),
        reasoning: Some(Reasoning {
            mode: Some(ReasoningMode::Off),
            budget: Some(ReasoningBudget::Tokens(2048)),
            ..Reasoning::default()
        }),
        sampling: Some(Sampling {
            temperature: Some("0.60".into()),
            ..Sampling::default()
        }),
        max_output_tokens: Some(TokenLimit::Tokens(4096)),
        prefill_chunk: Some(1024),
        ..Profile::default()
    };
    let config = row(&root, NINFER, &["--profile", "fast"], Some(profile), 4096);
    let command = launch(&config, NINFER, "balanced", &[]).unwrap();
    for (option, value) in [
        ("--kv-dtype", "int8"),
        ("--spec", "mtp"),
        ("--draft-tokens", "3"),
        ("--default-thinking-budget", "2048"),
        ("--temperature", "0.60"),
        ("--default-max-tokens", "4096"),
        ("--prefill-chunk", "1024"),
        ("--profile", "fast"),
    ] {
        assert_eq!(last(&command, option).as_deref(), Some(value), "{option}");
    }
    assert!(command.args.iter().any(|arg| arg == "--no-thinking"));
    // An off method is no `--spec`; a depth without a method is the server's rule R-07.
    let off = Profile {
        speculative: Some(Speculative {
            mode: Some(SpeculativeMode::Off),
            ..Speculative::default()
        }),
        ..Profile::default()
    };
    let config = row(&root, NINFER, &[], Some(off), 4096);
    let command = launch(&config, NINFER, "balanced", &[]).unwrap();
    assert_eq!(count(&command, "--spec"), 0);
}

#[test]
fn ninfer_still_refuses_a_value_that_starts_with_a_dash() {
    let root = TempDir::new("typed-render-ninfer-dash");
    let config = row(&root, NINFER, &["--max-context", "-5"], None, 4096);
    let refused = launch(&config, NINFER, "balanced", &[]).unwrap_err();
    assert!(
        matches!(refused, LaunchError::NInferOptionNeedsValue { .. }),
        "{refused:?}"
    );
}

const VLLM_ROW: &[&str] = &[
    "--max-num-seqs",
    "16",
    "--kv-cache-dtype",
    "fp8",
    "--max-num-batched-tokens",
    "8192",
    "--dtype",
    "bfloat16",
    "--tensor-parallel-size",
    "2",
];

#[test]
fn vllm_lifting_each_group_meets_level_2_and_level_3_or_shows_the_identity_diff() {
    let done = lift_every_group(&Lifts {
        key: VLLM,
        args: VLLM_ROW,
        context: 4096,
        presets: &[("tuned", &["--ctx-size=8192", "--temp", "0.5"])],
        asks: &[
            Ask {
                preset: "balanced",
                extra: &[],
            },
            Ask {
                preset: "tuned",
                extra: &[],
            },
            Ask {
                preset: "tuned",
                extra: &["--max-model-len", "2048"],
            },
        ],
        knobs: &["kv", "prefill_chunk", "slots"],
        respelled: false,
    });
    assert!(done >= 3, "{done}");
    // The twins with underscores are the same options; the typed form writes the first spelling.
    let done = lift_every_group(&Lifts {
        key: VLLM,
        args: &["--max_num_seqs", "8", "--kv_cache_dtype", "fp8"],
        context: 4096,
        presets: &[],
        asks: &[Ask {
            preset: "balanced",
            extra: &[],
        }],
        knobs: &["kv", "slots"],
        respelled: true,
    });
    assert!(done >= 2, "{done}");
    // A ceiling the row states outranks the preset's context option: only its neighbour lifts.
    let done = lift_every_group(&Lifts {
        key: VLLM,
        args: &["--max-model-len", "8192", "--max-num-seqs", "4"],
        context: 4096,
        presets: &[("tuned", &["--ctx-size=16384"])],
        asks: &[
            Ask {
                preset: "balanced",
                extra: &[],
            },
            Ask {
                preset: "tuned",
                extra: &[],
            },
            Ask {
                preset: "tuned",
                extra: &["--max-model-len", "2048"],
            },
        ],
        knobs: &["slots"],
        respelled: false,
    });
    assert_eq!(done, 1);
}

#[test]
fn vllm_json_value_is_carried_unchanged() {
    let speculative = "{\"method\": \"mtp\",\n  \"num_speculative_tokens\":3 }";
    let generation = "{\"temperature\":0.80,   \"top_p\": 0.95}";
    let row_args = [
        "--speculative-config",
        speculative,
        "--generation-config",
        generation,
        "--kv-cache-dtype",
        "fp8",
    ];
    let root = TempDir::new("typed-render-vllm-json");
    let config = row(&root, VLLM, &row_args, None, 4096);
    let model = config.resolve_model(VLLM).unwrap();
    let keys = RowKeys {
        context: Some(model.context),
        ..RowKeys::default()
    };
    let mut profile = Profile::default();
    let edit = KnobEdit {
        knob: Knob::Kv,
        field: "dtype",
        value: "fp8".into(),
    };
    let lifted = lift(
        model.backend_kind().spec(),
        &model.args,
        &mut profile,
        &edit,
        &keys,
    )
    .unwrap();
    assert_eq!(
        lifted.args,
        strings(&[
            "--speculative-config",
            speculative,
            "--generation-config",
            generation
        ])
    );
    let edited = with_lift(&config, VLLM, &profile, &lifted);
    let command = launch(&edited, VLLM, "balanced", &[]).unwrap();
    assert_eq!(
        last(&command, "--speculative-config").as_deref(),
        Some(speculative)
    );
    assert_eq!(
        last(&command, "--generation-config").as_deref(),
        Some(generation)
    );
    assert_eq!(last(&command, "--kv-cache-dtype").as_deref(), Some("fp8"));
    // And an edit of a knob that has no place in the profile does not touch them either.
    let refused = lift(
        model.backend_kind().spec(),
        &model.args,
        &mut Profile::default(),
        &KnobEdit {
            knob: Knob::Speculative,
            field: "config",
            value: "{}".into(),
        },
        &keys,
    );
    assert!(
        matches!(refused, Err(LiftError::NoTypedForm { .. })),
        "{refused:?}"
    );
}

#[test]
fn vllm_renders_what_it_has_an_option_for_and_refuses_the_rest() {
    let root = TempDir::new("typed-render-vllm-typed");
    let profile = Profile {
        context_per_slot: Some(16_384),
        slots: Some(8),
        kv: Some(KvPrecision::Pair(KvPair {
            k: Some("fp8".into()),
            v: Some("fp8".into()),
        })),
        prefill_chunk: Some(4096),
        ..Profile::default()
    };
    let config = row(&root, VLLM, &["--dtype", "auto"], Some(profile), 16_384);
    let command = launch(&config, VLLM, "balanced", &[]).unwrap();
    for (option, value) in [
        ("--max-model-len", "16384"),
        ("--max-num-seqs", "8"),
        ("--kv-cache-dtype", "fp8"),
        ("--max-num-batched-tokens", "4096"),
        ("--dtype", "auto"),
    ] {
        assert_eq!(last(&command, option).as_deref(), Some(value), "{option}");
    }
    assert_eq!(count(&command, "--max-model-len"), 1);

    let sampling = Profile {
        sampling: Some(Sampling {
            temperature: Some("0.8".into()),
            ..Sampling::default()
        }),
        ..Profile::default()
    };
    let config = row(&root, VLLM, &[], Some(sampling), 4096);
    let refused = launch(&config, VLLM, "balanced", &[]).unwrap_err();
    assert_eq!(
        refused.to_string(),
        "model `vllm-test`: vLLM has no option for the typed knob `sampling.temperature`"
    );
}

const FREETOKEN_ROW: &[&str] = &[
    "--max-running-requests",
    "8",
    "--max-output-tokens",
    "2048",
    "--max-prefill-length",
    "4096",
    "--seed",
    "1",
];

#[test]
fn freetoken_lifting_each_group_meets_level_2_and_level_3_or_shows_the_identity_diff() {
    let done = lift_every_group(&Lifts {
        key: FREETOKEN,
        args: FREETOKEN_ROW,
        context: 4096,
        presets: &[("tuned", &["--max-batch=4"])],
        asks: &[
            Ask {
                preset: "balanced",
                extra: &[],
            },
            Ask {
                preset: "tuned",
                extra: &["--log-level", "debug"],
            },
        ],
        knobs: &["max_output_tokens", "prefill_chunk", "slots"],
        respelled: false,
    });
    assert!(done >= 3, "{done}");
    // The alias of the prefill length is the same option; the typed form writes the first name.
    let done = lift_every_group(&Lifts {
        key: FREETOKEN,
        args: &["--max-extend-length", "2048"],
        context: 4096,
        presets: &[],
        asks: &[Ask {
            preset: "balanced",
            extra: &[],
        }],
        knobs: &["prefill_chunk"],
        respelled: true,
    });
    assert_eq!(done, 1);
}

#[test]
fn freetoken_max_running_requests_lifts_as_the_slots_count() {
    let root = TempDir::new("typed-render-ft-slots");
    let config = row(
        &root,
        FREETOKEN,
        &["--max-running-requests", "8", "--seed", "1"],
        None,
        4096,
    );
    let model = config.resolve_model(FREETOKEN).unwrap();
    let keys = RowKeys {
        context: Some(model.context),
        ..RowKeys::default()
    };
    let mut profile = Profile::default();
    let edit = KnobEdit {
        knob: Knob::Slots,
        field: "count",
        value: "8".into(),
    };
    let lifted = lift(
        model.backend_kind().spec(),
        &model.args,
        &mut profile,
        &edit,
        &keys,
    )
    .unwrap();
    assert_eq!(profile.slots, Some(8));
    assert_eq!(lifted.args, strings(&["--seed", "1"]));
    assert_eq!(lifted.lifted, ["--max-running-requests 8"]);
    let edited = with_lift(&config, FREETOKEN, &profile, &lifted);
    let command = launch(&edited, FREETOKEN, "balanced", &[]).unwrap();
    assert_eq!(
        last(&command, "--max-running-requests").as_deref(),
        Some("8")
    );
    assert_eq!(count(&command, "--max-running-requests"), 1);

    // A row that states no count lifts its other knobs without stating one: the engine runs four.
    let config = row(
        &root,
        FREETOKEN,
        &["--max-output-tokens", "2048"],
        None,
        4096,
    );
    let model = config.resolve_model(FREETOKEN).unwrap();
    let mut profile = Profile::default();
    let edit = KnobEdit {
        knob: Knob::MaxOutputTokens,
        field: "tokens",
        value: "2048".into(),
    };
    let lifted = lift(
        model.backend_kind().spec(),
        &model.args,
        &mut profile,
        &edit,
        &keys,
    )
    .unwrap();
    assert_eq!(profile.slots, None);
    let edited = with_lift(&config, FREETOKEN, &profile, &lifted);
    let command = launch(&edited, FREETOKEN, "balanced", &[]).unwrap();
    assert_eq!(count(&command, "--max-running-requests"), 0);
    assert_eq!(
        last(&command, "--max-output-tokens").as_deref(),
        Some("2048")
    );
}

#[test]
fn freetoken_keeps_its_context_options_and_refuses_the_knobs_it_has_no_option_for() {
    let root = TempDir::new("typed-render-ft-typed");
    let profile = Profile {
        context_per_slot: Some(16_384),
        slots: Some(2),
        max_output_tokens: Some(TokenLimit::Tokens(1024)),
        prefill_chunk: Some(2048),
        ..Profile::default()
    };
    let config = row(&root, FREETOKEN, &[], Some(profile), 16_384);
    let command = launch(&config, FREETOKEN, "balanced", &[]).unwrap();
    // The context options stay the adapter's, written once each.
    for option in ["--max-seq-len-override", "--num-tokens"] {
        assert_eq!(last(&command, option).as_deref(), Some("16384"), "{option}");
        assert_eq!(count(&command, option), 1);
    }
    assert_eq!(
        last(&command, "--max-running-requests").as_deref(),
        Some("2")
    );
    assert_eq!(
        last(&command, "--max-output-tokens").as_deref(),
        Some("1024")
    );
    assert_eq!(
        last(&command, "--max-prefill-length").as_deref(),
        Some("2048")
    );

    let kv = Profile {
        kv: Some(KvPrecision::Both("int8".into())),
        ..Profile::default()
    };
    let config = row(&root, FREETOKEN, &[], Some(kv), 4096);
    let refused = launch(&config, FREETOKEN, "balanced", &[]).unwrap_err();
    assert_eq!(
        refused.to_string(),
        "model `freetoken-test`: FreeToken has no option for the typed knob `kv.k`"
    );
}

#[test]
fn a_word_the_typed_form_cannot_write_stays_raw() {
    // `ngram` is a word of the profile NInfer has no method for: the group-mate is not lifted
    // into a profile that would then fail to render.
    let root = TempDir::new("typed-render-unspellable");
    let config = row(
        &root,
        NINFER,
        &["--spec", "ngram", "--draft-tokens", "2"],
        None,
        4096,
    );
    let model = config.resolve_model(NINFER).unwrap();
    let keys = RowKeys {
        context: Some(model.context),
        ..RowKeys::default()
    };
    let mut profile = Profile::default();
    let edit = KnobEdit {
        knob: Knob::Speculative,
        field: "draft_tokens",
        value: "2".into(),
    };
    let lifted = lift(
        model.backend_kind().spec(),
        &model.args,
        &mut profile,
        &edit,
        &keys,
    )
    .unwrap();
    assert_eq!(lifted.args, strings(&["--spec", "ngram"]));
    assert_eq!(profile.speculative.and_then(|s| s.depth), Some(2));
}

#[test]
fn a_row_that_is_not_in_the_catalog_yet_renders_from_the_input_and_not_from_the_model() {
    use crate::backend_kind::engine::EngineBuild;
    use crate::backends::adapter::{RenderInput, ResolveInput, adapter};
    for (kind, key, option, value) in [
        (BackendKind::NInfer, NINFER, "--max-concurrency", "3"),
        (BackendKind::Vllm, VLLM, "--max-num-seqs", "3"),
        (
            BackendKind::FreeToken,
            FREETOKEN,
            "--max-running-requests",
            "3",
        ),
    ] {
        let root = TempDir::new("typed-render-edited");
        let config = row(&root, key, &["--seed", "1"], None, 4096);
        let model = config.resolve_model(key).unwrap();
        let profile = Profile {
            context_per_slot: Some(12_288),
            slots: Some(3),
            ..Profile::default()
        };
        let raw = strings(&["--profile", "fast"]);
        let asked = request(key, "balanced", None, &[]);
        let command = adapter(kind)
            .render(&RenderInput {
                profile: &profile,
                raw: &raw,
                resolve: ResolveInput {
                    config: &config,
                    model,
                    request: &asked,
                    build: &EngineBuild::static_for(kind.spec()),
                },
            })
            .unwrap();
        // The profile and the arguments of the input, not the catalog's row.
        assert_eq!(last(&command, option).as_deref(), Some(value), "{key}");
        assert!(command.args.iter().any(|arg| arg == "fast"), "{key}");
        assert!(!command.args.iter().any(|arg| arg == "--seed"), "{key}");
        let context = ["--max-context", "--max-model-len", "--max-seq-len-override"]
            .iter()
            .find_map(|option| last(&command, option));
        assert_eq!(context.as_deref(), Some("12288"), "{key}");
    }
}

#[test]
fn the_typed_knobs_of_every_engine_are_credited_to_the_row_and_come_before_the_raw_tail() {
    use crate::launch::knobs::KnobSource;
    let root = TempDir::new("typed-render-sources");
    let kv = Profile {
        slots: Some(2),
        prefill_chunk: Some(1024),
        ..Profile::default()
    };
    for (key, count, chunk) in [
        (NINFER, "--max-concurrency", "--prefill-chunk"),
        (VLLM, "--max-num-seqs", "--max-num-batched-tokens"),
        (FREETOKEN, "--max-running-requests", "--max-prefill-length"),
    ] {
        let config = row(&root, key, &["--seed", "1"], Some(kv.clone()), 4096);
        let plan = plan_of(&config, &request(key, "balanced", None, &[])).unwrap();
        for field in ["count", "tokens"] {
            let reading = plan
                .knobs()
                .readings
                .iter()
                .find(|reading| reading.field == field && reading.knob != Knob::MaxOutputTokens)
                .unwrap_or_else(|| panic!("{key} {field}"));
            assert_eq!(reading.source, KnobSource::Row, "{key} {field}");
        }
        let args = &plan.built().args;
        let at = |option: &str| args.iter().position(|arg| arg == option).unwrap();
        assert!(
            at(count) < at("--seed") && at(chunk) < at("--seed"),
            "{key}"
        );
    }
}

#[test]
fn a_projector_switched_off_is_refused_by_an_engine_with_no_projector_option() {
    use crate::config::schema_v2::{Vision, VisionProjector};
    let root = TempDir::new("typed-render-projector");
    for (key, name) in [(VLLM, "vLLM"), (FREETOKEN, "FreeToken")] {
        let off = Profile {
            vision: Some(Vision {
                projector: Some(VisionProjector::Off),
            }),
            ..Profile::default()
        };
        let config = row(&root, key, &[], Some(off), 4096);
        let refused = launch(&config, key, "balanced", &[]).unwrap_err();
        assert_eq!(
            refused.to_string(),
            format!("model `{key}`: {name} has no option for the typed knob `vision.projector`")
        );
        // Left to the server, it states nothing.
        let auto = Profile {
            vision: Some(Vision {
                projector: Some(VisionProjector::Auto),
            }),
            ..Profile::default()
        };
        let config = row(&root, key, &[], Some(auto), 4096);
        assert!(launch(&config, key, "balanced", &[]).is_ok(), "{key}");
    }
}

#[test]
fn ninfer_loads_a_projector_only_with_its_vision_switch_so_off_says_what_is_so_without_it() {
    use crate::config::schema_v2::{Vision, VisionProjector};
    let root = TempDir::new("typed-render-ninfer-projector");
    let off = || Profile {
        vision: Some(Vision {
            projector: Some(VisionProjector::Off),
        }),
        ..Profile::default()
    };
    let config = row(&root, NINFER, &[], Some(off()), 4096);
    let command = launch(&config, NINFER, "balanced", &[]).unwrap();
    assert!(!command.args.contains(&"--vision".to_owned()));
    let config = row(&root, NINFER, &["--vision"], Some(off()), 4096);
    let refused = launch(&config, NINFER, "balanced", &[]).unwrap_err();
    assert_eq!(
        refused.to_string(),
        format!(
            "model `{NINFER}`: the typed knob `vision.projector` contradicts the raw option `--vision` in `args`"
        )
    );
}
