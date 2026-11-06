//! Which `slot_policy` an engine can run, read from how it shares its context
//! (`SlotContext::offers`, `SlotContext::default_policy`): what the schema reader checks a row's
//! policy against, so that a row never asks an engine for a policy it cannot do. One case per
//! engine; llama.cpp offers pooling because it has a unified-KV flag.

use super::BackendKind;
use super::capabilities::SlotContext;

const POLICIES: [&str; 3] = ["split_evenly", "shared_pool", "replicated"];

fn offered(kind: BackendKind) -> Vec<&'static str> {
    let context = kind.capabilities().slot_context;
    POLICIES
        .into_iter()
        .filter(|policy| context.offers(policy))
        .collect()
}

#[test]
fn each_engine_offers_the_policies_its_way_of_sharing_the_context_can_do() {
    assert_eq!(
        offered(BackendKind::LlamaCpp),
        ["split_evenly", "shared_pool"]
    );
    assert_eq!(offered(BackendKind::NInfer), ["shared_pool"]);
    assert_eq!(offered(BackendKind::Strata), ["replicated"]);
    assert_eq!(offered(BackendKind::PolyStrata), ["replicated"]);
    // The declaration of these two cannot tell a pool from a copy, so only a split is refused.
    assert_eq!(offered(BackendKind::Vllm), ["shared_pool", "replicated"]);
    assert_eq!(
        offered(BackendKind::FreeToken),
        ["shared_pool", "replicated"]
    );
}

#[test]
fn a_word_that_is_no_policy_is_offered_by_nobody() {
    for kind in BackendKind::ALL {
        let context = kind.capabilities().slot_context;
        for word in ["", "unequal", "Replicated", "shared"] {
            assert!(!context.offers(word), "{} {word:?}", kind.as_str());
        }
    }
}

#[test]
fn the_default_policy_is_one_the_engine_offers_and_only_a_dividing_engine_has_one() {
    for kind in BackendKind::ALL {
        let context = kind.capabilities().slot_context;
        match context.default_policy() {
            Some(policy) => assert!(context.offers(policy), "{}", kind.as_str()),
            None => assert_eq!(context, SlotContext::Undivided, "{}", kind.as_str()),
        }
    }
    assert_eq!(
        BackendKind::LlamaCpp
            .capabilities()
            .slot_context
            .default_policy(),
        Some("split_evenly")
    );
    assert_eq!(
        BackendKind::NInfer
            .capabilities()
            .slot_context
            .default_policy(),
        Some("shared_pool")
    );
    for kind in [BackendKind::Strata, BackendKind::PolyStrata] {
        assert_eq!(
            kind.capabilities().slot_context.default_policy(),
            Some("replicated")
        );
    }
}
