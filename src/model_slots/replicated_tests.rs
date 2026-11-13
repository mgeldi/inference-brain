//! Strata and PolyStrata give every slot the whole context: the slot context a launch with
//! `--batch N` publishes is the context, the policy is `replicated`, and a count of 0 or 1 is one
//! slot (the engine spells one slot as 0 and turns a batch of 1 off). llama.cpp and NInfer are
//! pinned as the control: their figures are what they were.

use crate::backend_kind::BackendKind;
use crate::launch::knobs::values_of;
use crate::model_slots::tests::args;
use crate::model_slots::{
    ModelSlots, SlotPolicy, SlotShape, derive, is_single_slot, launch_is_multi_slot, shape,
};

const CONTEXT: u32 = 262_144;
const STRATA_KINDS: [BackendKind; 2] = [BackendKind::Strata, BackendKind::PolyStrata];

fn slots_of(kind: BackendKind, items: &[&str]) -> ModelSlots {
    derive(kind, CONTEXT, &args(items))
}

fn shape_of(kind: BackendKind, items: &[&str]) -> SlotShape {
    let list = args(items);
    shape(
        kind,
        &list,
        derive(kind, CONTEXT, &list),
        &values_of(kind.spec(), &list),
    )
}

fn single_slot(kind: BackendKind, items: &[&str]) -> bool {
    let capability = kind.capabilities().parallel_slots.unwrap();
    is_single_slot(&args(items), capability)
}

#[test]
fn replicated_slot_context_publishes_the_full_context_per_slot() {
    for kind in STRATA_KINDS {
        for (items, count) in [
            (&["--batch", "4"][..], 4),
            (&["--slots", "8"], 8),
            (&["--batch=2"], 2),
            (&["--slots=3"], 3),
        ] {
            assert_eq!(
                slots_of(kind, items),
                ModelSlots {
                    parallel_slots: Some(count),
                    slot_context: Some(CONTEXT)
                },
                "{} {items:?}",
                kind.as_str()
            );
        }
        // Zero and one are one slot, which has the whole context as well.
        for count in ["0", "1"] {
            let one = ModelSlots {
                parallel_slots: Some(1),
                slot_context: Some(CONTEXT),
            };
            assert_eq!(slots_of(kind, &["--batch", count]), one, "{count}");
        }
        // A launch that states no count states no window.
        assert_eq!(slots_of(kind, &[]), ModelSlots::default());
        assert_eq!(slots_of(kind, &["--batch", "many"]), ModelSlots::default());
    }
    // The control: a split context is still divided and a pool still shared.
    assert_eq!(
        slots_of(BackendKind::LlamaCpp, &["-np", "4"]).slot_context,
        Some(CONTEXT / 4)
    );
    assert_eq!(
        slots_of(BackendKind::NInfer, &["--max-concurrency", "4"]).slot_context,
        Some(CONTEXT / 4)
    );
}

#[test]
fn the_replicated_policy_is_published_with_a_stated_count() {
    for kind in STRATA_KINDS {
        let stated = shape_of(kind, &["--batch", "4"]);
        assert_eq!(stated.effective_slots, Some(4));
        assert_eq!(stated.policy, Some(SlotPolicy::Replicated));
        assert_eq!(stated.policy.map(SlotPolicy::as_str), Some("replicated"));
        let one = shape_of(kind, &["--slots=0"]);
        assert_eq!(
            (one.effective_slots, one.policy),
            (Some(1), Some(SlotPolicy::Replicated))
        );
        // The engine's default is not declared, so a launch that states none says nothing.
        assert_eq!(shape_of(kind, &[]), SlotShape::default());
    }
}

#[test]
fn a_count_of_zero_or_one_is_a_single_slot_on_both_strata_kinds() {
    for kind in STRATA_KINDS {
        for items in [
            &[][..],
            &["--batch", "0"],
            &["--batch", "1"],
            &["--slots=1"],
            &["--slots=0"],
            &["--batch", "4", "--slots", "1"],
        ] {
            assert!(single_slot(kind, items), "{} {items:?}", kind.as_str());
            assert!(!launch_is_multi_slot_of(kind, items), "{items:?}");
        }
        for items in [
            &["--batch", "2"][..],
            &["--slots=8"],
            &["--batch", "1", "--slots", "3"],
            &["--batch", "many"],
            &["--batch"],
        ] {
            assert!(!single_slot(kind, items), "{} {items:?}", kind.as_str());
        }
    }
    // The control: a count of one is single on llama.cpp and NInfer, and none is single where the
    // engine's own default is one slot (NInfer) but not on llama.cpp, whose default is four
    // (WIN-218).
    assert!(!single_slot(BackendKind::LlamaCpp, &[]));
    assert!(single_slot(BackendKind::NInfer, &[]));
    assert!(single_slot(BackendKind::LlamaCpp, &["-np", "1"]));
    assert!(!single_slot(BackendKind::LlamaCpp, &["-np", "0"]));
    assert!(!single_slot(BackendKind::LlamaCpp, &["-np", "2"]));
    assert!(single_slot(
        BackendKind::NInfer,
        &["--max-concurrency", "1"]
    ));
    assert!(!single_slot(
        BackendKind::NInfer,
        &["--max-concurrency", "2"]
    ));
}

fn launch_is_multi_slot_of(kind: BackendKind, items: &[&str]) -> bool {
    launch_is_multi_slot(&crate::launch::LaunchCommand {
        program: "/nonexistent".into(),
        args: args(items),
        env: vec![],
        model_key: "m".into(),
        port: crate::units::Port::from(0),
        backend: kind,
        backend_label: "m".into(),
    })
}

/// The words of the catalog's `slot_policy` are written three times (the L0 declaration, the
/// published `SlotPolicy` and the schema reader's); this ties the first two, and every word the
/// published policy has is one an engine offers.
#[test]
fn the_policy_words_of_the_declaration_are_the_published_ones() {
    use crate::model_slots::SlotPolicy;
    let policies = [
        SlotPolicy::SplitEvenly,
        SlotPolicy::SharedPool,
        SlotPolicy::Replicated,
    ];
    for policy in policies {
        let offered = BackendKind::ALL
            .into_iter()
            .any(|kind| kind.capabilities().slot_context.offers(policy.as_str()));
        assert!(offered, "no engine offers {}", policy.as_str());
    }
    let words = policies.map(SlotPolicy::as_str);
    assert_eq!(words, ["split_evenly", "shared_pool", "replicated"]);
    for kind in BackendKind::ALL {
        if let Some(word) = kind.capabilities().slot_context.default_policy() {
            assert!(words.contains(&word), "{}: {word}", kind.as_str());
        }
    }
}
