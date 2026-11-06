//! `LaunchPlan::admission`: what a gateway needs to admit requests to a launch, from the engine's
//! declarations and the facts of the built command alone, before the server is asked. Each
//! engine's figures are those of its declared slot behaviour: llama.cpp divides or pools its
//! context, NInfer pools it, Strata and PolyStrata give every slot the whole of it.

use crate::backend_kind::BackendKind;
use crate::backend_kind::capabilities::{DISABLES_MTP_DRAFTING, DISABLES_PROMPT_CACHE, Overload};
use crate::backends::builds::EngineBuilds;
use crate::config::parse_config;
use crate::launch::LaunchCommand;
use crate::launch::plan::{AdmissionFacts, LaunchPlan, LaunchRole};
use crate::launch::slots::{Pool, SlotPolicy};
use crate::units::Port;

const CONTEXT: u32 = 262_144;
const KEY: &str = "admit";

/// The admission facts of a launch of `backend` with `args`, for a catalog row of `CONTEXT`.
fn admission(backend: BackendKind, args: &[&str]) -> AdmissionFacts {
    let mut config = parse_config(include_str!("../../../tests/fixtures/catalog.toml")).unwrap();
    let mut row = config.models[0].clone();
    row.key = KEY.into();
    row.context = CONTEXT;
    config.models.push(row);
    let command = LaunchCommand {
        program: "/nonexistent/server".into(),
        args: args.iter().map(ToString::to_string).collect(),
        env: vec![],
        model_key: KEY.into(),
        port: Port::from(8081),
        backend,
        backend_label: "test".into(),
    };
    LaunchPlan::from_built(
        &config,
        &EngineBuilds::static_only(),
        command,
        LaunchRole::Primary,
    )
    .admission()
}

#[test]
fn llama_cpp_splits_or_pools_its_context_and_queues_what_it_cannot_serve() {
    let split = admission(BackendKind::LlamaCpp, &["-np", "4"]);
    assert_eq!(split.effective_slots, Some(4));
    assert_eq!(split.policy, Some(SlotPolicy::SplitEvenly));
    assert_eq!(
        (split.request_ceiling, split.pool),
        (Some(CONTEXT / 4), Pool::None)
    );
    assert_eq!(split.overload, Some(Overload::Queue));
    assert!(split.pin);
    // The launch states four slots, so the slot-save prompt cache is off for it.
    assert_eq!(split.disables, [DISABLES_PROMPT_CACHE]);
    assert_eq!(split.hard_limit, None);

    // A unified cache is one pool of the whole `-c`, and any slot may use all of it.
    let unified = admission(BackendKind::LlamaCpp, &["-np", "4", "--kv-unified"]);
    assert_eq!(unified.policy, Some(SlotPolicy::SharedPool));
    assert_eq!(
        (unified.request_ceiling, unified.pool),
        (Some(CONTEXT), Pool::Tokens(u64::from(CONTEXT)))
    );
    // No `-np` is auto: four slots on a unified cache.
    let auto = admission(BackendKind::LlamaCpp, &[]);
    assert_eq!(
        (auto.effective_slots, auto.policy),
        (Some(4), Some(SlotPolicy::SharedPool))
    );
    assert_eq!(auto.pool, Pool::Tokens(u64::from(CONTEXT)));
    // A launch that states no count keeps the cache the facts say it keeps: slot 0 of the four
    // auto slots is saved on a switch, so nothing is disabled for it, and nor for one slot.
    assert!(auto.disables.is_empty());
    assert!(
        admission(BackendKind::LlamaCpp, &["-np", "1"])
            .disables
            .is_empty()
    );
    assert!(
        admission(BackendKind::LlamaCpp, &["-np", "-1"])
            .disables
            .is_empty()
    );
}

#[test]
fn ninfer_pools_its_kv_and_rejects_what_the_pool_cannot_hold() {
    let sized = admission(
        BackendKind::NInfer,
        &[
            "--max-concurrency",
            "4",
            "--kv-capacity",
            "524288",
            "--max-context",
            "65536",
        ],
    );
    assert_eq!(sized.effective_slots, Some(4));
    assert_eq!(sized.policy, Some(SlotPolicy::SharedPool));
    assert_eq!(sized.pool, Pool::Tokens(524_288));
    assert_eq!(sized.request_ceiling, Some(65_536));
    assert_eq!(
        (sized.overload, sized.hard_limit, sized.pin),
        (Some(Overload::Reject429), Some(8), false)
    );
    assert!(sized.disables.is_empty());

    // Without a pool option the pool is as large as the limit; `auto` is sized at start.
    let unsized_pool = admission(BackendKind::NInfer, &["--max-concurrency", "2"]);
    assert_eq!(unsized_pool.pool, Pool::Tokens(u64::from(CONTEXT)));
    assert_eq!(unsized_pool.request_ceiling, Some(CONTEXT));
    let auto = admission(BackendKind::NInfer, &["--kv-capacity", "auto"]);
    assert_eq!(auto.pool, Pool::Unknown);
    assert_eq!(auto.effective_slots, Some(1));
}

#[test]
fn strata_and_polystrata_give_every_slot_the_whole_context_and_bound_their_queue() {
    for backend in [BackendKind::Strata, BackendKind::PolyStrata] {
        let batched = admission(backend, &["--batch", "4"]);
        let name = backend.as_str();
        assert_eq!(batched.effective_slots, Some(4), "{name}");
        assert_eq!(batched.policy, Some(SlotPolicy::Replicated), "{name}");
        assert_eq!(
            (batched.request_ceiling, batched.pool),
            (Some(CONTEXT), Pool::None),
            "{name}"
        );
        assert_eq!(
            (batched.overload, batched.hard_limit, batched.pin),
            (Some(Overload::Bounded), Some(8), false),
            "{name}"
        );
        // A launch that states no count has no count to multiply: the policy reads as `/models`
        // publishes it, and nothing is disabled for it.
        let plain = admission(backend, &[]);
        assert_eq!(
            (plain.effective_slots, plain.policy),
            (None, None),
            "{name}"
        );
        assert!(plain.disables.is_empty(), "{name}");
    }
    // Only the main line loses its prompt cache and MTP drafting in batch slots, and only with
    // more than one of them; PolyStrata has neither to lose.
    assert_eq!(
        admission(BackendKind::Strata, &["--batch", "2"]).disables,
        [DISABLES_PROMPT_CACHE, DISABLES_MTP_DRAFTING]
    );
    assert!(
        admission(BackendKind::Strata, &["--batch", "1"])
            .disables
            .is_empty()
    );
    assert!(
        admission(BackendKind::PolyStrata, &["--batch", "4"])
            .disables
            .is_empty()
    );
}

#[test]
fn an_engine_that_declares_no_slot_option_has_no_queue_behaviour_to_name() {
    for backend in [BackendKind::Vllm, BackendKind::FreeToken] {
        let facts = admission(backend, &[]);
        assert_eq!(
            (facts.overload, facts.pin, facts.hard_limit, facts.policy),
            (None, false, None, None),
            "{}",
            backend.as_str()
        );
        assert!(facts.disables.is_empty());
        assert_eq!(facts.pool, Pool::None);
    }
}
