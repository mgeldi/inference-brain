//! The cache a launch states: the type of its keys and of its values, as the engine names them.
//!
//! The memory estimate's cache term is calibrated for an **f16** cache (`launch::estimate`), which
//! is what an engine serves when a launch states nothing. A launch that states a cache type for
//! its keys (`-ctk`) or its values (`-ctv`) — from its typed profile's `kv.k` / `kv.v`, a raw
//! argument, the preset's arguments or the request's — serves a cache of another size, and the
//! estimate has to follow it. This module reads the types off a resolved plan the way the launch
//! was resolved — from what the **built command** states for the engine's knob rows
//! (`LaunchPlan::command_states`), so that a plan made from a built command, which is what the
//! daemon's switch holds, reads as the plan that resolved it — and keeps the facts of the launch
//! that decide how the engine allocates them: its environment, `--swa-full` and the physical
//! batch. `launch::kv_size` turns the pair into bytes over the model's own dimensions.
//!
//! The cost of a type is the engine's data: `EngineSpec::kv_types`, whose rows give the bytes of
//! one block for the values it holds — a quantised ggml type by **its block size**, an unquantised
//! one by its width. A word is matched **exactly**, as the engine matches it (`Q8_0` is not
//! `q8_0`: llama-server refuses it). A word the table does not name, and any stated type on an
//! engine with no table, is a cache the estimate cannot size: [`StatedCache::types`] is `None`,
//! which is an unknown and never a guess of f16. A launch that states nothing caches at f16.
//!
//! A field named `k` or `v` moves that side alone, so a launch that quantises one side keeps the
//! other at f16, which is what the engine does; any other field of the cache knob (NInfer's
//! `--kv-dtype`, Strata's `--kv`) is one type for both sides. A field of the cache knob that
//! takes a **whole number** (Strata's `--kv-resident`, the tokens of KV the engine keeps on the
//! card) is no type at all and takes no part in this reading: it is a figure of how much cache
//! stands where, and `launcher::fit`'s Pack rule reads it (T-09G3). Folding it as a type would
//! make the whole cache of a resident-window launch unknown, which is not what the row says.
//!
//! The context probe sizes its own search a different way, and this is not a second copy of it:
//! `context_probe::gguf` turns the **file's dimensions** and the catalog row's `kv` **label**
//! into MiB a token with a bit-rate guess (`kv_cache_bytes`, `q8_0` as 1 byte), for a measurement
//! it takes against the running engine. Folding its guess into the engine's block table would
//! move the figures its calibrated search is tuned on (q8_0 by about 6 %), so it stays what it is;
//! "Known second homes (rule 11)" in `docs/development/style.md` records it as the second home of
//! a cache type's size, and what merges it.

use super::plan::LaunchPlan;
use crate::backend_kind::knobs::{ElementBytes, Knob, KvEngineRules, KvTypeBytes};
use std::ffi::OsString;

/// The engine's default physical batch (`-ub`), which sizes the sliding-window cache.
const DEFAULT_UBATCH: u64 = 512;

/// One side of the cache: the type's word, what one value of it costs and the size the engine
/// pads a head to before it quantises it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CacheSide {
    pub(crate) name: &'static str,
    pub(crate) cost: ElementBytes,
    /// The engine pads the attention head to a multiple of this many values (1: it does not).
    pub(crate) pads_head_to: u64,
}

impl CacheSide {
    /// The f16 cache: 2 bytes a value. What an engine serves when a launch states no cache type,
    /// and what the estimate's calibration was measured against.
    pub(crate) const F16: Self = Self {
        name: "f16",
        cost: ElementBytes::plain(2),
        pads_head_to: 1,
    };

    /// The key side of `row`.
    fn key(row: &KvTypeBytes) -> Self {
        Self {
            name: row.name,
            cost: row.k,
            pads_head_to: row.pads_head_to,
        }
    }

    /// The value side of `row`.
    fn value(row: &KvTypeBytes) -> Self {
        Self {
            name: row.name,
            cost: row.v,
            pads_head_to: row.pads_head_to,
        }
    }

    /// The side of the type the table names `name`, for the key (`as_key`) or the value.
    pub(crate) fn named(table: &[KvTypeBytes], name: &str, as_key: bool) -> Option<Self> {
        let row = table.iter().find(|row| row.name == name)?;
        Some(if as_key {
            Self::key(row)
        } else {
            Self::value(row)
        })
    }
}

/// The two types a launch caches at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CacheTypes {
    pub(crate) key: CacheSide,
    pub(crate) value: CacheSide,
}

impl CacheTypes {
    /// The f16 cache on both sides.
    pub(crate) const F16: Self = Self {
        key: CacheSide::F16,
        value: CacheSide::F16,
    };

    /// The same cache with one field of the cache knob stated as `word`: `k` and `v` move their
    /// side, any other field moves both. `None` when the engine's table does not name the word,
    /// which makes the whole cache unknown.
    fn with_field(self, field: &str, word: Option<&str>, table: &[KvTypeBytes]) -> Option<Self> {
        let Some(word) = word else {
            return Some(self);
        };
        let row = table.iter().find(|row| row.name == word)?;
        Some(match field {
            "v" => Self {
                value: CacheSide::value(row),
                ..self
            },
            "k" => Self {
                key: CacheSide::key(row),
                ..self
            },
            _ => Self {
                key: CacheSide::key(row),
                value: CacheSide::value(row),
            },
        })
    }
}

/// What a launch states about its cache, and the facts of the launch that decide how the engine
/// allocates it. `Default` is the cache of a launch nobody read: f16, no table, no rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StatedCache {
    /// The types the launch caches at; `None` when it states a word the engine's table does not
    /// name (or any word on an engine with no table): a cache the estimate cannot size.
    pub(crate) types: Option<CacheTypes>,
    /// The engine's table of cache types, for the rules that name a type.
    pub(crate) table: &'static [KvTypeBytes],
    /// What the engine does to the types before it allocates.
    pub(crate) rules: KvEngineRules,
    /// The environment the engine will run in names a variable that changes its rules: the
    /// launch's own `env`, over the daemon's environment the child inherits (see
    /// [`StatedCache::of_plan_in`]).
    pub(crate) env_changes_rules: bool,
    /// The launch asks for the sliding-window layers to keep a full-size cache (`--swa-full`).
    pub(crate) swa_full: bool,
    /// The physical batch of the launch, which the sliding-window cache holds beside its window.
    pub(crate) ubatch: u64,
}

impl Default for StatedCache {
    fn default() -> Self {
        Self {
            types: Some(CacheTypes::F16),
            table: &[],
            rules: KvEngineRules::NONE,
            env_changes_rules: false,
            swa_full: false,
            ubatch: DEFAULT_UBATCH,
        }
    }
}

impl StatedCache {
    /// What the plan's launch states about its cache: the cache types of its knobs and its built
    /// command read over the engine's table, and the launch facts the engine's rules read. The
    /// daemon's own environment is the process's.
    pub(crate) fn of_plan(plan: &LaunchPlan) -> Self {
        Self::of_plan_in(plan, |name| std::env::var_os(name))
    }

    /// [`StatedCache::of_plan`] over the daemon's environment as `daemon_env` answers it.
    ///
    /// The engine's child inherits the daemon's environment and the launch's `env` is set over it,
    /// so a variable the catalog sets wins and a variable it does not set is the daemon's: a
    /// `TURBO_AUTO_ASYMMETRIC` exported where the daemon started changes the engine's rules as
    /// much as one in the catalog row does. A variable that is set in either is named, and the
    /// estimate cannot say what the engine allocates (the value is not read: the rules the
    /// estimate models are the defaults).
    pub(crate) fn of_plan_in(
        plan: &LaunchPlan,
        daemon_env: impl Fn(&str) -> Option<OsString>,
    ) -> Self {
        let spec = plan.spec();
        let types = spec
            .knobs
            .iter()
            // Only the fields whose value is a **word of the engine's cache table** name a type:
            // a cache field that takes a whole number (Strata's `--kv-resident`, the tokens of
            // the resident window) states how much cache the launch keeps, not at what
            // precision, and the fit's rules read that figure.
            .filter(|decl| decl.knob == Knob::Kv && decl.value.names_a_type())
            .try_fold(CacheTypes::F16, |cost, decl| {
                let stated = plan.command_states(Knob::Kv, decl.field);
                cost.with_field(decl.field, stated, spec.kv_types)
            });
        let ubatch = plan
            .command_states(Knob::PrefillChunk, "physical_tokens")
            .and_then(|batch| batch.parse::<u64>().ok())
            .filter(|batch| *batch > 0)
            .unwrap_or(DEFAULT_UBATCH);
        Self {
            types,
            table: spec.kv_types,
            rules: spec.kv_rules,
            env_changes_rules: spec.kv_rules.env.iter().any(|variable| {
                let launch = plan.built().env.iter().find(|(name, _)| name == variable);
                launch.is_some() || daemon_env(variable).is_some()
            }),
            swa_full: plan.has_option("--swa-full"),
            ubatch,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend_kind::BackendKind;
    use crate::backends::builds::EngineBuilds;
    use crate::config::{Config, parse_config};
    use crate::launch::LaunchRequest;
    use crate::launch::plan::LaunchPlan;
    use crate::launch::plan::LaunchRole;

    const CATALOG: &str = include_str!("../../tests/fixtures/catalog.toml");

    /// The fixture catalog with `key` launched with `args` and `env`, and the plan of that launch.
    fn plan_with(key: &str, args: &[&str], env: &[(&str, &str)]) -> LaunchPlan {
        let mut config: Config = parse_config(CATALOG).expect("parse the fixture catalog");
        let model = config
            .models
            .iter_mut()
            .find(|model| model.key == key)
            .expect("the fixture has the model");
        model.args = args.iter().map(ToString::to_string).collect();
        model.env = env
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        let request = LaunchRequest {
            model: key.to_owned(),
            preset: "balanced".to_owned(),
            port: None,
            extra_args: Vec::new(),
        };
        LaunchPlan::resolve(
            &config,
            &EngineBuilds::static_only(),
            &request,
            LaunchRole::Preview,
        )
        .expect("the fixture launch resolves")
    }

    /// What `plan` states, over a daemon whose environment holds none of the engine's variables
    /// (a test does not read the environment of the machine it runs on).
    fn stated(plan: &LaunchPlan) -> StatedCache {
        StatedCache::of_plan_in(plan, |_| None)
    }

    fn plan_of(key: &str, args: &[&str]) -> LaunchPlan {
        plan_with(key, args, &[])
    }

    fn llama(args: &[&str]) -> StatedCache {
        stated(&plan_of("llama-test", args))
    }

    /// The types of a llama.cpp launch that states them: `(key word, value word)`.
    fn words(args: &[&str]) -> Option<(&'static str, &'static str)> {
        llama(args)
            .types
            .map(|types| (types.key.name, types.value.name))
    }

    #[test]
    fn a_launch_that_states_nothing_caches_at_f16() {
        assert_eq!(
            llama(&["-ngl", "99"]).types,
            Some(CacheTypes::F16),
            "the fixture row's own arguments state a cache type; these do not"
        );
        assert_eq!(StatedCache::default().types, Some(CacheTypes::F16));
    }

    #[test]
    fn each_side_takes_the_type_its_option_names() {
        assert_eq!(
            words(&["-ctk", "q8_0", "-ctv", "q4_0"]),
            Some(("q8_0", "q4_0"))
        );
        // Only K quantised: the V side stays the f16 the engine keeps it at.
        assert_eq!(words(&["-ctk", "q8_0"]), Some(("q8_0", "f16")));
        assert_eq!(words(&["-ctv", "q5_1"]), Some(("f16", "q5_1")));
        // The cost is the type's block: 34 bytes of 32 values for q8_0, 4 bytes of 1 for f32.
        let q8 = llama(&["-ctk", "q8_0"]).types.expect("a named type").key;
        assert_eq!((q8.cost.bytes, q8.cost.elements), (34, 32));
        let f32 = llama(&["-ctv", "f32"]).types.expect("a named type").value;
        assert_eq!((f32.cost.bytes, f32.cost.elements), (4, 1));
    }

    #[test]
    fn a_word_is_matched_exactly_as_the_engine_matches_it() {
        // llama-server compares `ggml_type_name(type) == word`: `Q8_0` is refused at start-up, so
        // the estimate does not size it as q8_0.
        assert_eq!(words(&["-ctk", "Q8_0"]), None);
        assert_eq!(words(&["-ctv", "TURBO3"]), None);
        assert_eq!(words(&["-ctk", "q8_0 "]), None, "not trimmed either");
    }

    #[test]
    fn a_type_the_engine_table_does_not_name_is_an_unknown_cache() {
        // A fork's own word, a type the server refuses and the spellings of its C identifiers:
        // none is f16 and none is a guess.
        for word in [
            "iq2_xxs", "made-up", "q8_3", "auto", "q8_1", "q4_k", "turbo3_0",
        ] {
            assert_eq!(words(&["-ctk", word, "-ctv", word]), None, "{word}");
            assert_eq!(words(&["-ctv", word]), None, "{word} on the value side");
        }
    }

    #[test]
    fn the_typed_profile_names_the_types_as_a_raw_argument_does() {
        // The Simple presets write `kv.k` / `kv.v`; a row's raw arguments write the same two.
        let mut config: Config = parse_config(CATALOG).expect("parse the fixture catalog");
        let model = config
            .models
            .iter_mut()
            .find(|model| model.key == "llama-test")
            .expect("the fixture has the model");
        model.args = Vec::new();
        model.profile = Some(
            toml::from_str("kv = { k = \"q8_0\", v = \"q4_0\" }")
                .expect("a profile of two cache types"),
        );
        let request = LaunchRequest {
            model: "llama-test".to_owned(),
            preset: "balanced".to_owned(),
            port: None,
            extra_args: Vec::new(),
        };
        let typed = LaunchPlan::resolve(
            &config,
            &EngineBuilds::static_only(),
            &request,
            LaunchRole::Preview,
        )
        .expect("the typed launch resolves");
        assert_eq!(
            stated(&typed).types,
            llama(&["-ctk", "q8_0", "-ctv", "q4_0"]).types,
            "a preset's cache types and a raw argument name the same cache"
        );
    }

    #[test]
    fn an_engine_that_states_one_type_for_both_sides_names_both() {
        // NInfer's `--kv-dtype`: `k8v4` is an FP8 key side over an NVFP4 value side, and the two
        // sides are not the same cost.
        let ninfer = |args: &[&str]| stated(&plan_of("ninfer-test", args));
        assert_eq!(
            ninfer(&[]).types,
            Some(CacheTypes::F16),
            "a row that states nothing"
        );
        let k8v4 = ninfer(&["--kv-dtype", "k8v4"]).types.expect("a named type");
        assert_eq!(
            (k8v4.key.cost, k8v4.value.cost),
            (
                ElementBytes {
                    bytes: 258,
                    elements: 256
                },
                ElementBytes {
                    bytes: 144,
                    elements: 256
                }
            ),
            "an fp8 key plane over an nvfp4 value plane, per head of 256 values"
        );
        // `fp16` and `auto` are words `--kv-dtype` refuses.
        for word in ["fp16", "auto"] {
            assert_eq!(ninfer(&["--kv-dtype", word]).types, None, "{word}");
        }
    }

    #[test]
    fn a_stated_type_on_an_engine_with_no_table_is_unknown_and_none_is_f16() {
        let vllm = |args: &[&str]| stated(&plan_of("vllm-test", args));
        assert_eq!(vllm(&["--kv-cache-dtype", "fp8"]).types, None);
        assert_eq!(vllm(&[]).types, Some(CacheTypes::F16));
        assert!(BackendKind::Vllm.spec().kv_types.is_empty());
    }

    #[test]
    fn the_launch_facts_the_engines_rules_read_are_taken_off_the_plan() {
        let plain = llama(&[]);
        assert!(!plain.env_changes_rules && !plain.swa_full);
        assert_eq!(plain.ubatch, 512);
        assert!(
            !plain.rules.env.is_empty(),
            "llama.cpp declares the TurboQuant rules"
        );

        assert!(llama(&["--swa-full"]).swa_full);
        assert_eq!(llama(&["-ub", "2048"]).ubatch, 2_048);
        assert_eq!(
            llama(&["--ubatch-size", "0"]).ubatch,
            512,
            "zero is no batch"
        );
        assert_eq!(llama(&["-ub", "many"]).ubatch, 512);

        let env =
            |name: &str| stated(&plan_with("llama-test", &[], &[(name, "0")])).env_changes_rules;
        assert!(env("TURBO_AUTO_ASYMMETRIC"));
        assert!(env("TURBO_LAYER_ADAPTIVE"));
        assert!(!env("CUDA_VISIBLE_DEVICES"));
    }

    #[test]
    fn a_rule_variable_in_the_daemons_own_environment_is_named_as_one_in_the_catalog_is() {
        // The child inherits the daemon's environment: `TURBO_AUTO_ASYMMETRIC=0` exported where
        // the daemon started changes the engine's rules whether or not the catalog row says so.
        let plan = plan_of("llama-test", &[]);
        let daemon =
            |named: &'static str| move |name: &str| (name == named).then(|| OsString::from("0"));

        for variable in ["TURBO_AUTO_ASYMMETRIC", "TURBO_LAYER_ADAPTIVE"] {
            assert!(
                StatedCache::of_plan_in(&plan, daemon(variable)).env_changes_rules,
                "{variable} in the daemon's environment"
            );
        }
        // A variable that is not the engine's changes nothing, and neither does an empty daemon.
        assert!(!StatedCache::of_plan_in(&plan, daemon("CUDA_VISIBLE_DEVICES")).env_changes_rules);
        assert!(!StatedCache::of_plan_in(&plan, |_| None).env_changes_rules);
        // A variable that is set but empty is set: the engine reads it as it finds it.
        assert!(
            StatedCache::of_plan_in(&plan, |name| {
                (name == "TURBO_LAYER_ADAPTIVE").then(OsString::new)
            })
            .env_changes_rules
        );
    }

    #[test]
    fn the_catalogs_variable_and_the_daemons_are_one_variable_and_the_catalog_wins() {
        // Set in both, it is named once (and the launch's value is the one the child sees: the
        // spawn sets the catalog's `env` over the inherited one).
        let both = plan_with("llama-test", &[], &[("TURBO_AUTO_ASYMMETRIC", "1")]);
        let named = |name: &str| (name == "TURBO_AUTO_ASYMMETRIC").then(|| OsString::from("0"));

        assert!(StatedCache::of_plan_in(&both, named).env_changes_rules);
        assert!(StatedCache::of_plan_in(&both, |_| None).env_changes_rules);
        assert!(stated(&both).env_changes_rules);
    }

    #[test]
    fn the_block_of_a_type_is_the_one_home_r02_and_the_estimate_read() {
        // Rule 11: the 12 words llama-server accepts for `-ctk` / `-ctv`, each once, with the
        // values in its block and the bytes of it (`ggml-common.h`'s `static_assert`s).
        let table = BackendKind::LlamaCpp.spec().kv_types;
        let rows: Vec<(&str, u64, u64, u64)> = table
            .iter()
            .map(|row| (row.name, row.k.bytes, row.k.elements, row.pads_head_to))
            .collect();
        assert_eq!(
            rows,
            [
                ("f32", 4, 1, 1),
                ("f16", 2, 1, 1),
                ("bf16", 2, 1, 1),
                ("q8_0", 34, 32, 1),
                ("q4_0", 18, 32, 1),
                ("q4_1", 20, 32, 1),
                ("iq4_nl", 18, 32, 1),
                ("q5_0", 22, 32, 1),
                ("q5_1", 24, 32, 1),
                ("turbo2", 34, 128, 128),
                ("turbo3", 50, 128, 128),
                ("turbo4", 66, 128, 128),
            ]
        );
        assert!(
            table.iter().all(|row| row.k == row.v),
            "no llama.cpp type quantises its two sides apart"
        );
    }
}
