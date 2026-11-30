//! Parallel-slot facts about a catalog entry, read from its launch arguments.
//!
//! A worker pool is one model server with several slots. A client that fans work out over it
//! (an agent harness, for one) needs to know how many slots an entry serves and how much context
//! one slot gets, and it must not guess: llama.cpp divides `-c` evenly across `--parallel` slots,
//! so `context` alone says nothing about what a single worker can hold. Both numbers are
//! published on every `/models` row; either is `null` when the launch does not state it. `shape`
//! adds what the server will run when the launch states no count, and how it shares its context.
//!
//! What counts as a slot flag, and how a backend divides its context, is declared once in
//! `BackendKind::capabilities()`; nothing here names a backend. The `ModelSlots` value itself is
//! declared in `launch::slots`, below the launch plan that carries it, and re-exported here.

use crate::backend_kind::BackendKind;
use crate::backend_kind::capabilities::{ParallelSlotsCapability, SlotContext};
use crate::backend_kind::engine::EngineSpec;
use crate::backend_kind::knobs::Knob;
use crate::config::{Config, ModelConfig};
use crate::launch::knobs::{KnobValue, values_of};
pub(crate) use crate::launch::slots::{ModelSlots, Pool, SlotPolicy, SlotShape, SlotWindow};

/// The `preferred_roles` token that marks an entry as a parallel worker pool. The token keeps
/// its historical spelling: clients select pools by it.
pub(crate) const WORKER_POOL_ROLE: &str = "swarm";

/// A worker-pool entry serves at least this many slots; one slot is just a single worker.
const MIN_POOL_SLOTS: u32 = 2;

/// Slots of `model` as its default-preset launch would see them.
///
/// Environment variables the backend also reads (llama.cpp's `LLAMA_ARG_*`) are not consulted:
/// only the argument list is, so an environment-only setting reads as "not explicit".
pub(crate) fn for_model(config: &Config, model: &ModelConfig) -> ModelSlots {
    derive(
        model.backend_kind(),
        model.context,
        &effective_args(config, model),
    )
}

pub(crate) fn derive(kind: BackendKind, context: u32, args: &[String]) -> ModelSlots {
    let capabilities = kind.capabilities();
    let parallel_slots = capabilities
        .parallel_slots
        .and_then(|capability| explicit_slots(args, capability));
    let slot_context = parallel_slots.and_then(|slots| match capabilities.slot_context {
        SlotContext::SharedPool {
            pool_flags,
            request_limit_flags,
        } => shared_pool_slot_context(args, context, slots, pool_flags, request_limit_flags),
        // One slot owns the whole context, pooled or not.
        _ if slots == 1 => Some(context),
        current if current.per_request_pool(args).is_some() => {
            (current.per_request_pool(args) == Some(false)).then_some(context)
        }
        SlotContext::Undivided => None,
        // Every slot has the whole context, whatever the count.
        SlotContext::Replicated => Some(context),
        SlotContext::SplitOrReplicated {
            full_context_flag,
            min_per_slot,
            ..
        } => Some(if args.iter().any(|arg| arg == full_context_flag) {
            context
        } else {
            (context / slots).max(min_per_slot)
        }),
        SlotContext::SplitEvenly {
            unified_kv,
            separate_kv,
            ..
        } => (!kv_is_pooled(args, unified_kv, separate_kv))
            .then(|| context / slots)
            .filter(|per_slot| *per_slot > 0),
    });
    ModelSlots {
        parallel_slots,
        slot_context,
    }
}

/// What a launch of `kind` with `args` runs at once, as the server will, and how its context is
/// shared between the slots. `stated` is what `derive` read of the arguments and `knobs` what the
/// arguments say about the engine's knobs (`launch::knobs::values_of`).
///
/// The count is the stated one, else the default the backend declares for a launch that states
/// none (`ParallelSlotsCapability::default_when_absent`). A backend without a slots capability
/// whose `count` knob row names a default (FreeToken's four requests) has the stated or default
/// reading of that row; one that names none has no count to publish. The policy is the backend's
/// `SlotContext`. A context split evenly is pooled when the engine forces a unified cache for a
/// launch that states no count (`DefaultSlots::forces_unified_kv`: llama.cpp's auto mode sets it
/// after the arguments are read, so a switch that separates it is overridden), else when the last
/// unified-KV switch says so.
pub(crate) fn shape(
    kind: BackendKind,
    args: &[String],
    stated: ModelSlots,
    knobs: &[KnobValue],
) -> SlotShape {
    let capabilities = kind.capabilities();
    let default = capabilities
        .parallel_slots
        .and_then(|capability| capability.default_when_absent);
    let effective_slots = match capabilities.parallel_slots {
        Some(_) => stated.parallel_slots.or(default.map(|slots| slots.count)),
        None => knob_count(kind.spec(), knobs),
    };
    let policy = match capabilities.slot_context {
        current if current.per_request_pool(args) == Some(false) => Some(SlotPolicy::Replicated),
        // Pooling is model-dependent when requested: only the engine knows what the pack supports.
        current if current.per_request_pool(args) == Some(true) => None,
        SlotContext::Undivided => None,
        // A launch that states a count runs that many whole copies of the context; one that
        // states none has no count to multiply and says nothing.
        SlotContext::Replicated => stated.parallel_slots.map(|_| SlotPolicy::Replicated),
        SlotContext::SharedPool { .. } => Some(SlotPolicy::SharedPool),
        SlotContext::SplitOrReplicated {
            full_context_flag, ..
        } => Some(if args.iter().any(|arg| arg == full_context_flag) {
            SlotPolicy::Replicated
        } else {
            SlotPolicy::SplitEvenly
        }),
        SlotContext::SplitEvenly {
            unified_kv,
            separate_kv,
            ..
        } => {
            let forced = stated.parallel_slots.is_none()
                && default.is_some_and(|slots| slots.forces_unified_kv);
            let pooled = forced || last_kv_switch(args, unified_kv, separate_kv).unwrap_or(false);
            Some(if pooled {
                SlotPolicy::SharedPool
            } else {
                SlotPolicy::SplitEvenly
            })
        }
    };
    SlotShape {
        effective_slots,
        policy,
    }
}

/// What one request may use and what the slots share, as far as the built command and the row's
/// `context` say (`0` for a row that is not in the catalog): the figures behind the gateway's
/// admission facts. A context option in a preset or a request is not reflected, like the rest of
/// the plan's slot facts.
///
/// A split context gives a request its slot's share, and a pooled one the whole of `-c`; a shared
/// pool is capped by the per-request limit and sized by its flag; every other engine gives a
/// request the context.
pub(crate) fn window(
    kind: BackendKind,
    context: u32,
    args: &[String],
    stated: ModelSlots,
    shape: SlotShape,
) -> SlotWindow {
    let whole = (context > 0).then_some(context);
    match kind.capabilities().slot_context {
        current if current.per_request_pool(args) == Some(true) => SlotWindow {
            request_ceiling: whole,
            pool: Pool::Unknown,
        },
        SlotContext::SharedPool {
            pool_flags,
            request_limit_flags,
        } => shared_pool_window(args, whole, pool_flags, request_limit_flags),
        SlotContext::SplitEvenly { .. } if shape.policy == Some(SlotPolicy::SharedPool) => {
            SlotWindow {
                request_ceiling: whole,
                pool: whole.map_or(Pool::Unknown, |tokens| Pool::Tokens(u64::from(tokens))),
            }
        }
        SlotContext::SplitEvenly { .. } => SlotWindow {
            request_ceiling: stated.slot_context,
            pool: Pool::None,
        },
        SlotContext::SplitOrReplicated { .. } => SlotWindow {
            request_ceiling: whole.and(stated.slot_context.or(whole)),
            pool: Pool::None,
        },
        SlotContext::Replicated | SlotContext::Undivided => SlotWindow {
            request_ceiling: whole,
            pool: Pool::None,
        },
    }
}

/// The window of a shared pool: the per-request limit is the stated one, else the row's context;
/// the pool is the stated size, `Unknown` for a word such as `auto`, else as large as the limit.
fn shared_pool_window(
    args: &[String],
    context: Option<u32>,
    pool_flags: &[&str],
    request_limit_flags: &[&str],
) -> SlotWindow {
    let positive = |value: &str| value.parse::<u64>().ok().filter(|tokens| *tokens > 0);
    let limit = match last_value(args, request_limit_flags) {
        Some(value) => positive(value),
        None => context.map(u64::from),
    };
    let pool = match last_value(args, pool_flags) {
        Some(value) => positive(value),
        None if last_value(args, &["--context-capacity"]).is_some() => None,
        None => limit,
    };
    SlotWindow {
        request_ceiling: limit.and_then(|tokens| u32::try_from(tokens).ok()),
        pool: pool.map_or(Pool::Unknown, Pool::Tokens),
    }
}

/// The count of the engine's `count` knob row among `knobs`, stated or the row's default, for an
/// engine whose row names a default; `None` for any other.
fn knob_count(spec: &EngineSpec, knobs: &[KnobValue]) -> Option<u32> {
    let row = spec
        .knobs
        .iter()
        .find(|decl| (decl.knob, decl.field) == (Knob::Slots, "count"))?;
    let default = row.default?;
    let stated = knobs
        .iter()
        .find(|value| (value.knob, value.field) == (Knob::Slots, "count"));
    let count = |text: &str| text.parse::<u32>().ok().filter(|count| *count >= 1);
    stated
        .and_then(|value| count(&value.value))
        .or_else(|| count(default))
}

/// [`shape`] of `model` as its default-preset launch would be, for a row whose plan does not
/// resolve; `slots` is what [`for_model`] read.
pub(crate) fn shape_for_model(
    config: &Config,
    model: &ModelConfig,
    slots: ModelSlots,
) -> SlotShape {
    let kind = model.backend_kind();
    let args = effective_args(config, model);
    shape(kind, &args, slots, &values_of(kind.spec(), &args))
}

/// Model arguments followed by the default preset's, the order a launch concatenates them in.
fn effective_args(config: &Config, model: &ModelConfig) -> Vec<String> {
    let mut args = model.args.clone();
    if let Some(preset) = config.presets.get(&config.settings.default_preset) {
        args.extend(preset.iter().cloned());
    }
    args
}

/// The last `--parallel N` / `-np N` / `--parallel=N` in `args`, as a slot count.
///
/// A value equal to the backend's single-slot value is one slot (Strata spells that `0`).
fn explicit_slots(args: &[String], capability: ParallelSlotsCapability) -> Option<u32> {
    let value = last_value(args, capability.flags)?.parse::<i64>().ok()?;
    if value == i64::try_from(capability.single_slot_value).ok()? {
        return Some(1);
    }
    u32::try_from(value).ok().filter(|slots| *slots >= 1)
}

/// The value of the last `flag value` / `flag=value` in `args` for any of `flags`.
///
/// A flag without a value reads as an empty one, so the caller sees "stated, but unusable"
/// rather than "absent".
fn last_value<'a>(args: &'a [String], flags: &[&str]) -> Option<&'a str> {
    let mut stated = None;
    let mut index = 0;
    while index < args.len() {
        let arg = args[index].as_str();
        if flags.contains(&arg) {
            stated = Some(args.get(index + 1).map_or("", String::as_str));
            index += 2;
            continue;
        }
        if let Some((flag, value)) = arg.split_once('=')
            && flags.contains(&flag)
        {
            stated = Some(value);
        }
        index += 1;
    }
    stated
}

/// What one of `slots` slots can count on from a shared KV pool: the pool divided by the slots,
/// capped at the per-request limit.
///
/// The limit is the stated one, else the entry's own `context`. A launch without a pool flag
/// gets a pool the size of that limit. A pool or limit that is stated but not a positive number
/// (`--kv-capacity auto` sizes the pool from free VRAM at start) leaves the answer unknown.
fn shared_pool_slot_context(
    args: &[String],
    context: u32,
    slots: u32,
    pool_flags: &[&str],
    request_limit_flags: &[&str],
) -> Option<u32> {
    let positive = |value: &str| value.parse::<u64>().ok().filter(|tokens| *tokens > 0);
    let limit = match last_value(args, request_limit_flags) {
        Some(value) => positive(value)?,
        None => u64::from(context),
    };
    let pool = match last_value(args, pool_flags) {
        Some(value) => positive(value)?,
        None if last_value(args, &["--context-capacity"]).is_some() => return None,
        None => limit,
    };
    let per_slot = (pool / u64::from(slots)).min(limit);
    u32::try_from(per_slot).ok().filter(|tokens| *tokens > 0)
}

/// Whether the last unified-KV switch in `args` pools the KV buffer (the last one wins).
fn kv_is_pooled(args: &[String], pooled: &[&str], separate: &[&str]) -> bool {
    last_kv_switch(args, pooled, separate).unwrap_or(false)
}

/// What the last unified-KV switch in `args` says: `Some(true)` pools the buffer, `Some(false)`
/// separates it, `None` when the launch names neither.
fn last_kv_switch(args: &[String], pooled: &[&str], separate: &[&str]) -> Option<bool> {
    args.iter().rev().find_map(|arg| {
        if pooled.contains(&arg.as_str()) {
            Some(true)
        } else if separate.contains(&arg.as_str()) {
            Some(false)
        } else {
            None
        }
    })
}

/// Whether `args` run exactly one slot, the shape the conversation cache can save and restore:
/// the last parallel-slots option states the backend's single-slot value or a count of one, or
/// there is none and the engine's own default is one slot. llama.cpp runs four slots when `-np`
/// is absent (`default_when_absent`), so its launch without `-np` is not one slot: its runtime
/// shows four slots, and the single-slot proof of a hibernation request would refuse every
/// request. A value that is not a number is not one slot. A count of one is one slot on
/// every backend, however it spells zero (Strata's `0` and `1` both run one request at a time).
pub(crate) fn is_single_slot(args: &[String], capability: ParallelSlotsCapability) -> bool {
    let mut parallel = Some(
        capability
            .default_when_absent
            .map_or(capability.single_slot_value, |default| {
                u64::from(default.count)
            }),
    );
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if capability.flags.contains(&arg.as_str()) {
            parallel = args.next().and_then(|s| s.parse().ok());
        } else if let Some((_, value)) = arg
            .split_once('=')
            .filter(|(flag, _)| capability.flags.contains(flag))
        {
            // best effort: a non-numeric value means no parallelism flag
            parallel = value.parse().ok();
        }
    }
    parallel.is_some_and(|count| count == capability.single_slot_value || count == 1)
}

/// Whether a built command states several parallel slots, on any backend that states its slot
/// count (llama.cpp, Strata, NInfer): the command's own reading of [`ModelSlots::is_several`],
/// which the daemon reads off the plan's facts (the prompt cache, the staging, the conversation
/// export and the admission facts). A launch with several slots is a worker pool: it gets no
/// `--slot-save-path` and no snapshot when it is switched away, because a pool holds the state of
/// several slots and saving it would slow the switch and fill disk with state nothing can restore.
#[cfg(test)]
pub(crate) fn launch_is_multi_slot(command: &crate::launch::LaunchCommand) -> bool {
    derive(command.backend, 0, &command.args).is_several()
}

pub(crate) fn is_worker_pool_entry(model: &ModelConfig) -> bool {
    model
        .preferred_roles
        .iter()
        .any(|role| role == WORKER_POOL_ROLE)
}

/// Everything wrong with `model` as a worker-pool entry; empty when it is fit to serve a pool.
///
/// A worker pool needs several slots, and the single-slot machinery must stay out of it: the
/// slot save/restore cache covers one slot, and the streaming KV arena requires `-np 1`.
pub(crate) fn worker_pool_problems(config: &Config, model: &ModelConfig) -> Vec<String> {
    let mut problems = Vec::new();
    let args = effective_args(config, model);
    let capabilities = model.backend_kind().capabilities();
    let most_slots = capabilities
        .parallel_slots
        .and_then(|slots| slots.max_slots);
    match for_model(config, model).parallel_slots {
        None => problems.push(format!(
            "parallel_slots is not explicit; launch with an explicit slot count of at least {MIN_POOL_SLOTS}"
        )),
        Some(slots) if slots < MIN_POOL_SLOTS => problems.push(format!(
            "parallel_slots is {slots}; a worker pool entry needs at least {MIN_POOL_SLOTS}"
        )),
        Some(slots) if most_slots.is_some_and(|most| slots > most) => problems.push(format!(
            "parallel_slots is {slots}; this backend serves at most {}",
            most_slots.unwrap_or_default()
        )),
        Some(_) => {}
    }
    for flag in capabilities.single_slot_flags {
        if args
            .iter()
            .any(|arg| crate::launch::argv::matches_option(arg, flag))
        {
            problems.push(format!("{flag} is a single-slot option and cannot be used"));
        }
    }
    if model.prompt_cache != Some(false) {
        problems.push("prompt_cache must be false".to_string());
    }
    problems
}

#[cfg(all(test, unix))]
mod ninfer_tests;
#[cfg(test)]
mod replicated_tests;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::config::parse_config;
    #[cfg(unix)]
    use crate::hibernation::{Hibernation, RememberedTarget};
    #[cfg(unix)]
    use crate::launch::{LaunchCommand, LaunchRequest};
    #[cfg(unix)]
    use crate::launcher::build_command;
    #[cfg(unix)]
    use crate::sync::LockExt;
    #[cfg(unix)]
    use crate::testkit::TempDir;
    #[cfg(unix)]
    use crate::testkit::backend::isolate_cache_dirs;
    #[cfg(unix)]
    use std::sync::{Arc, Mutex};
    #[cfg(unix)]
    use std::time::Duration;

    pub(crate) const FIXTURE: &str = include_str!("../../tests/fixtures/slots-catalog.toml");

    pub(crate) fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| item.to_string()).collect()
    }

    fn llama(context: u32, items: &[&str]) -> ModelSlots {
        derive(BackendKind::LlamaCpp, context, &args(items))
    }

    #[test]
    fn llama_cpp_divides_the_context_across_explicit_slots() {
        let slots = llama(614_400, &["-ngl", "99", "--parallel", "8"]);
        assert_eq!(slots.parallel_slots, Some(8));
        assert_eq!(slots.slot_context, Some(76_800));
        assert_eq!(
            llama(614_400, &["-np", "4"]),
            ModelSlots {
                parallel_slots: Some(4),
                slot_context: Some(153_600)
            }
        );
        assert_eq!(
            llama(1_310_720, &["--parallel=16"]).slot_context,
            Some(81_920)
        );
    }

    #[test]
    fn the_last_slot_flag_wins() {
        assert_eq!(
            llama(8_000, &["--parallel", "2", "-np", "4"]).parallel_slots,
            Some(4)
        );
        assert_eq!(
            llama(8_000, &["-np", "4", "--parallel=2"]).parallel_slots,
            Some(2)
        );
    }

    #[test]
    fn slots_are_none_unless_the_launch_states_a_positive_number() {
        for launch in [
            &[][..],
            &["--parallel"][..],
            &["--parallel", "auto"][..],
            &["--parallel", "-1"][..],
            &["--parallel", "0"][..],
            &["-ngl", "99", "--chat-template-kwargs", "{\"a\":1}"][..],
        ] {
            let slots = llama(65_536, launch);
            assert_eq!(slots, ModelSlots::default(), "{launch:?}");
        }
    }

    #[test]
    fn one_slot_keeps_the_whole_context_even_with_a_pooled_kv() {
        let slots = llama(131_072, &["--parallel", "1", "--kv-unified"]);
        assert_eq!(slots.parallel_slots, Some(1));
        assert_eq!(slots.slot_context, Some(131_072));
    }

    #[test]
    fn a_pooled_kv_leaves_the_per_slot_context_unknown() {
        for pooled in ["--kv-unified", "-kvu"] {
            let slots = llama(262_144, &["--parallel", "4", pooled]);
            assert_eq!(slots.parallel_slots, Some(4));
            assert_eq!(slots.slot_context, None, "{pooled}");
        }
        // The last switch wins, in either direction.
        let separate = llama(
            262_144,
            &["--kv-unified", "--parallel", "4", "--no-kv-unified"],
        );
        assert_eq!(separate.slot_context, Some(65_536));
        let pooled = llama(262_144, &["--no-kv-unified", "--parallel", "4", "-kvu"]);
        assert_eq!(pooled.slot_context, None);
    }

    #[test]
    fn a_context_smaller_than_the_slot_count_has_no_slot_context() {
        assert_eq!(llama(3, &["--parallel", "8"]).slot_context, None);
    }

    #[test]
    fn only_llama_cpp_splits_and_only_ninfer_pools_its_context() {
        assert!(matches!(
            BackendKind::LlamaCpp.capabilities().slot_context,
            SlotContext::SplitEvenly { .. }
        ));
        assert!(matches!(
            BackendKind::NInfer.capabilities().slot_context,
            SlotContext::SharedPool { .. }
        ));
        for kind in [BackendKind::Vllm, BackendKind::FreeToken] {
            assert_eq!(kind.capabilities().slot_context, SlotContext::Undivided);
        }
        // Both Strata kinds give every slot the whole context.
        for kind in [BackendKind::Strata, BackendKind::PolyStrata] {
            assert_eq!(kind.capabilities().slot_context, SlotContext::Replicated);
        }
        for kind in [
            BackendKind::Vllm,
            BackendKind::NInfer,
            BackendKind::FreeToken,
            BackendKind::Strata,
        ] {
            assert!(kind.capabilities().single_slot_flags.is_empty());
        }
        // A backend states a slot count only through its own flag.
        let launch = args(&["--parallel", "8"]);
        for kind in [
            BackendKind::NInfer,
            BackendKind::Vllm,
            BackendKind::Strata,
            BackendKind::PolyStrata,
        ] {
            assert_eq!(derive(kind, 200_000, &launch), ModelSlots::default());
        }
    }

    #[test]
    fn strata_spells_one_slot_as_a_zero_batch() {
        let one = derive(BackendKind::Strata, 262_144, &args(&["--batch", "0"]));
        assert_eq!(one.parallel_slots, Some(1));
        assert_eq!(one.slot_context, Some(262_144));
        let several = derive(BackendKind::Strata, 262_144, &args(&["--batch", "4"]));
        assert_eq!(several.parallel_slots, Some(4));
        // Every Strata slot has the whole context: the figure is the context, not a share of it.
        assert_eq!(several.slot_context, Some(262_144));
    }

    pub(crate) fn fixture() -> Config {
        parse_config(FIXTURE).unwrap()
    }

    pub(crate) fn entry(config: &Config, key: &str) -> ModelConfig {
        config
            .model(key)
            .unwrap_or_else(|| panic!("fixture entry {key}"))
            .clone()
    }

    #[cfg(unix)]
    pub(crate) fn launch(config: &Config, key: &str) -> LaunchCommand {
        build_command(
            config,
            &LaunchRequest {
                model: key.to_string(),
                preset: config.settings.default_preset.clone(),
                port: Some(config.settings.default_port),
                extra_args: Vec::new(),
            },
        )
        .unwrap()
    }

    /// Key, slots, context and the per-slot window the fixture's launch arguments establish.
    /// The llama.cpp pool divides 65,536 by 4; the NInfer pool shares 262,144 tokens across 4
    /// lanes, which is 65,536 each, capped at its 32,768 request limit; the unified KV pool
    /// leaves the per-slot window unknown.
    const POOLS: [(&str, u32, u32, Option<u32>); 3] = [
        ("llama-pool-test", 4, 65_536, Some(16_384)),
        ("ninfer-pool-test", 4, 32_768, Some(32_768)),
        ("llama-unified-test", 4, 65_536, None),
    ];

    #[test]
    fn the_fixture_tags_its_pools_as_worker_pools() {
        let config = fixture();
        for (key, ..) in POOLS {
            assert!(is_worker_pool_entry(&entry(&config, key)), "{key}");
        }
        assert!(!is_worker_pool_entry(&entry(&config, "strata-single-test")));
    }

    #[test]
    fn every_pool_entry_passes_the_rule_and_states_its_slots() {
        let config = fixture();
        for (key, slots, context, per_slot) in POOLS {
            let model = entry(&config, key);
            assert_eq!(
                worker_pool_problems(&config, &model),
                Vec::<String>::new(),
                "{key}"
            );
            assert_eq!(model.context, context, "{key}");
            assert_eq!(
                for_model(&config, &model),
                ModelSlots {
                    parallel_slots: Some(slots),
                    slot_context: per_slot
                },
                "{key}"
            );
        }
    }

    #[test]
    fn a_single_slot_entry_reports_one_slot_and_its_own_context() {
        let config = fixture();
        let model = entry(&config, "strata-single-test");
        assert_eq!(
            for_model(&config, &model),
            ModelSlots {
                parallel_slots: Some(1),
                slot_context: Some(model.context)
            }
        );
        assert_eq!(model.context, 32_768);
    }

    #[cfg(unix)]
    fn models_rows(config: &Config) -> Vec<serde_json::Value> {
        let supervisor = crate::supervisor::Supervisor::new(config.clone(), None);
        let value: serde_json::Value = serde_json::from_str(&supervisor.models_json()).unwrap();
        let rows = value["models"].as_array().unwrap().clone();
        assert_eq!(rows.len(), config.models.len());
        rows
    }

    #[cfg(unix)]
    fn row<'a>(rows: &'a [serde_json::Value], key: &str) -> &'a serde_json::Value {
        rows.iter()
            .find(|row| row["key"] == key)
            .unwrap_or_else(|| panic!("row {key}"))
    }

    #[cfg(unix)]
    #[test]
    fn models_rows_carry_slots_context_and_roles() {
        let config = fixture();
        let rows = models_rows(&config);
        for (key, slots, context, per_slot) in POOLS {
            let row = row(&rows, key);
            assert_eq!(row["parallel_slots"], slots, "{key}");
            assert_eq!(row["context"], context, "{key}");
            match per_slot {
                Some(per_slot) => assert_eq!(row["slot_context"], per_slot, "{key}"),
                None => assert!(row["slot_context"].is_null(), "{key}"),
            }
            assert_eq!(
                row["preferred_roles"],
                serde_json::json!(["swarm"]),
                "{key}"
            );
        }
        // Strata's one slot owns the whole context.
        let single = row(&rows, "strata-single-test");
        assert_eq!(single["parallel_slots"], 1);
        assert_eq!(single["slot_context"], 32_768);
        assert_eq!(single["preferred_roles"], serde_json::json!([]));
    }

    #[cfg(unix)]
    #[test]
    fn models_rows_publish_null_instead_of_guessing() {
        // Strata with no stated slot count: neither number is known.
        let unstated =
            parse_config(&FIXTURE.replace(r#"args = ["--batch", "0"]"#, "args = []")).unwrap();
        let rows = models_rows(&unstated);
        let unstated = row(&rows, "strata-single-test");
        assert!(unstated["parallel_slots"].is_null(), "{unstated}");
        assert!(unstated["slot_context"].is_null(), "{unstated}");
        // Strata with several slots gives each of them the whole context: the count is known,
        // and so is the window, which is the row's `context`.
        let several =
            parse_config(&FIXTURE.replace(r#""--batch", "0""#, r#""--batch", "4""#)).unwrap();
        let rows = models_rows(&several);
        let several = row(&rows, "strata-single-test");
        assert_eq!(several["parallel_slots"], 4);
        assert_eq!(several["slot_context"], 32_768, "{several}");
    }

    const GOOD: &str = r#"
[settings]
default_model = "pool"
fallback_model = "pool"
default_preset = "balanced"
default_port = 18081
model_dir = "/nonexistent"

[backends.llama-cpp]
kind = "llama-cpp"
program = "/bin/true"

[presets.balanced]
args = []

[[models]]
key = "pool"
file = "pool.gguf"
alias = "pool"
purpose = "test"
context = 65536
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
hint = "test"
preferred_roles = ["swarm"]
prompt_cache = false
args = ["--parallel", "4"]
"#;

    fn problems_after(edit: impl Fn(&str) -> String) -> Vec<String> {
        let config = parse_config(&edit(GOOD)).unwrap();
        worker_pool_problems(&config, &config.models[0])
    }

    #[test]
    fn the_worker_pool_rule_names_each_violation() {
        assert_eq!(
            problems_after(|good| good.to_string()),
            Vec::<String>::new()
        );

        let no_slots = problems_after(|good| good.replace("\"--parallel\", \"4\"", ""));
        assert_eq!(no_slots.len(), 1, "{no_slots:?}");
        assert!(no_slots[0].contains("not explicit"), "{no_slots:?}");

        let one_slot = problems_after(|good| good.replace("\"4\"", "\"1\""));
        assert_eq!(one_slot.len(), 1, "{one_slot:?}");
        assert!(one_slot[0].contains("at least 2"), "{one_slot:?}");

        let arena = problems_after(|good| {
            good.replace("\"4\"]", "\"4\", \"--kv-stream-arena-mib\", \"512\"]")
        });
        assert_eq!(arena.len(), 1, "{arena:?}");
        assert!(arena[0].contains("--kv-stream-arena-mib"), "{arena:?}");

        let save_path = problems_after(|good| {
            good.replace("\"4\"]", "\"4\", \"--slot-save-path=/tmp/slots\"]")
        });
        assert_eq!(save_path.len(), 1, "{save_path:?}");
        assert!(save_path[0].contains("--slot-save-path"), "{save_path:?}");

        for cache in ["prompt_cache = true", ""] {
            let cached = problems_after(|good| good.replace("prompt_cache = false", cache));
            assert_eq!(cached, ["prompt_cache must be false"], "{cache:?}");
        }
    }

    #[test]
    fn the_worker_pool_rule_sees_a_preset_that_pins_one_slot() {
        let with_preset = GOOD.replace(
            "[presets.balanced]\nargs = []",
            "[presets.balanced]\nargs = [\"-np\", \"1\"]",
        );
        let config = parse_config(&with_preset).unwrap();
        let problems = worker_pool_problems(&config, &config.models[0]);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("at least 2"), "{problems:?}");
    }

    /// The restore mode `remember_hibernation_launch` assigns to a launch.
    #[cfg(unix)]
    fn admission_for(
        command: &LaunchCommand,
        restore_mode: crate::hibernation::RestoreMode,
    ) -> crate::hibernation::Hibernation {
        let clock = Arc::new(Mutex::new(Duration::ZERO));
        let read = clock;
        let admission = Hibernation::with_clock(
            crate::hibernation_policy::HibernationPolicy {
                enabled: true,
                ..Default::default()
            },
            Arc::new(move || *read.lock_recover()),
        );
        admission.loaded(RememberedTarget {
            command: command.clone(),
            preset: "balanced".into(),
            mode: None,
            public_port: command.port,
            restore_mode,
        });
        admission
    }

    /// A multi-slot launch is not a single-slot native cache, so Inference Brain does not
    /// serialise it.
    #[cfg(unix)]
    #[test]
    fn pool_launches_admit_every_slot_at_once() {
        let temp = TempDir::new("model-slots");
        let mut config = fixture();
        isolate_cache_dirs(&mut config, &temp);
        // The fixture's four slots, then 32 requests against that same launch. Admission knows
        // no slot count, so it must hold none of them back, however far they exceed the slots.
        for (key, permits) in [("llama-pool-test", 4), ("llama-pool-test", 32)] {
            let command = launch(&config, key);
            assert!(!command.args.iter().any(|arg| arg == "--slot-save-path"));
            let cache = crate::prompt_cache::prepare_conversations(
                config.prompt_cache_settings(),
                &crate::testkit::plan_of(&command),
            );
            assert!(!cache.conversation_supported(), "{key}");
            // ... and the supervisor therefore never adds a slot save path or snapshots it on
            // switch-away.
            assert!(launch_is_multi_slot(&command), "{key}");

            // The restore mode `remember_hibernation_launch` assigns when the backend has a
            // native conversation cache but this launch cannot use it: a cold reload.
            let admission = admission_for(&command, crate::hibernation::RestoreMode::ColdReload);
            let mut permits_held = Vec::new();
            for index in 0..permits {
                let mut permit = admission.admit(command.port).unwrap();
                assert!(
                    permit.try_start().unwrap().is_some(),
                    "{key}: permit {index} of {permits} was held back"
                );
                permits_held.push(permit);
            }
            assert_eq!(admission.snapshot()["running_requests"], permits, "{key}");
            assert_eq!(admission.snapshot()["restore_mode"], "cold_reload", "{key}");
        }
    }

    /// The contrast: a one-slot launch of the same backend does use the native cache.
    #[cfg(unix)]
    #[test]
    fn a_one_slot_launch_of_the_same_backend_keeps_the_native_cache() {
        let temp = TempDir::new("model-slots");
        let mut one_slot = parse_config(&FIXTURE.replace(
            r#"args = ["--parallel", "4"]"#,
            r#"args = ["--parallel", "1"]"#,
        ))
        .unwrap();
        isolate_cache_dirs(&mut one_slot, &temp);
        let single = launch(&one_slot, "llama-pool-test");
        assert!(
            crate::prompt_cache::prepare_conversations(
                one_slot.prompt_cache_settings(),
                &crate::testkit::plan_of(&single)
            )
            .conversation_supported()
        );
        assert!(!launch_is_multi_slot(&single));
        // A launch that states no slot count is not a pool either.
        let unstated =
            parse_config(&FIXTURE.replace(r#"args = ["--parallel", "4"]"#, "args = []")).unwrap();
        assert!(!launch_is_multi_slot(&launch(&unstated, "llama-pool-test")));
    }

    /// The control: a single-slot native cache does serialise, so the admission test above can
    /// fail.
    #[cfg(unix)]
    #[test]
    fn a_native_cache_launch_still_serialises_requests() {
        let config = fixture();
        let command = launch(&config, "llama-pool-test");
        let admission = admission_for(&command, crate::hibernation::RestoreMode::NativeCache);
        let mut first = admission.admit(command.port).unwrap();
        let mut second = admission.admit(command.port).unwrap();
        assert!(first.try_start().unwrap().is_some());
        assert!(second.try_start().unwrap().is_none());
    }
}
