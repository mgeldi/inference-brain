//! A field that leaves the row (`launch::lift::unset`): every raw occurrence of its options goes out
//! of `args`, its typed place is cleared and the part of the profile that held only it goes too, a
//! field the row does not state is no change, and the fields a catalog key states (the memory)
//! and the fields an engine does not declare cannot leave.

use super::lift::{ProfileWrite, unset};
use crate::backend_kind::BackendKind;
use crate::config::Profile;
use crate::config::schema_v2::{Placement, Rope, RopeScaling};

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(ToString::to_string).collect()
}

const TRIO: [&str; 6] = [
    "--rope-scaling",
    "yarn",
    "--rope-scale",
    "4",
    "--yarn-orig-ctx",
    "262144",
];
const FIELDS: [&str; 3] = ["rope.scaling", "rope.scale", "rope.original_context"];

/// The three rope fields taken out of `row` and `profile`, in the order the window sends them:
/// what is left of the arguments, of the profile, what the lifts took and what they wrote.
fn leave(
    kind: BackendKind,
    row: &[&str],
    mut profile: Profile,
) -> (Vec<String>, Profile, Vec<String>, Vec<ProfileWrite>) {
    let mut left = args(row);
    let mut taken = Vec::new();
    let mut writes = Vec::new();
    for field in FIELDS {
        let result = unset(kind.spec(), &left, &mut profile, field)
            .unwrap_or_else(|| panic!("{kind:?} can take {field} out"));
        left = result.args;
        taken.extend(result.lifted);
        writes.extend(result.writes);
    }
    (left, profile, taken, writes)
}

fn typed_trio() -> Profile {
    Profile {
        rope: Some(Rope {
            scaling: Some(RopeScaling::Yarn),
            scale: Some("4".to_owned()),
            original_context: Some(262_144),
        }),
        ..Profile::default()
    }
}

#[test]
fn the_raw_words_of_the_three_fields_leave_args_in_every_spelling() {
    for kind in [BackendKind::LlamaCpp, BackendKind::Strata] {
        let (left, profile, taken, writes) = leave(kind, &TRIO, Profile::default());
        assert!(left.is_empty(), "{kind:?}: {left:?}");
        assert_eq!(profile, Profile::default());
        assert_eq!(
            taken,
            [
                "--rope-scaling yarn",
                "--rope-scale 4",
                "--yarn-orig-ctx 262144"
            ],
            "{kind:?}: what the page shows as having left"
        );
        assert!(writes.is_empty(), "{kind:?}: nothing typed to clear");
    }
    let inline = [
        "--rope-scaling=yarn",
        "--rope-scale=2",
        "--yarn-orig-ctx=262144",
    ];
    let (left, _, taken, _) = leave(BackendKind::LlamaCpp, &inline, Profile::default());
    assert!(left.is_empty(), "{left:?}");
    assert_eq!(taken, inline);
}

#[test]
fn the_typed_fields_are_cleared_and_the_table_that_held_only_them_goes() {
    let (left, profile, taken, writes) =
        leave(BackendKind::Strata, &["--kv", "int8"], typed_trio());
    assert_eq!(left, ["--kv", "int8"]);
    assert_eq!(profile.rope, None, "an emptied table is no table");
    assert!(taken.is_empty());
    assert_eq!(
        writes
            .iter()
            .map(|write| (write.field, write.words.is_empty()))
            .collect::<Vec<_>>(),
        [
            ("rope.scaling", true),
            ("rope.scale", true),
            ("rope.original_context", true)
        ],
        "one write with no words per field, which the catalog text turns into a key that is gone"
    );
}

#[test]
fn one_raw_and_two_typed_fields_all_leave() {
    let mut profile = typed_trio();
    if let Some(rope) = profile.rope.as_mut() {
        rope.scale = None;
    }
    let row = ["-ngl", "99", "--rope-scale", "2", "--threads", "8"];
    let (left, profile, taken, writes) = leave(BackendKind::LlamaCpp, &row, profile);
    assert_eq!(
        left,
        ["-ngl", "99", "--threads", "8"],
        "every other token keeps its place"
    );
    assert_eq!(taken, ["--rope-scale 2"]);
    assert_eq!(profile.rope, None);
    assert_eq!(writes.len(), 2, "only the two the profile stated");
}

#[test]
fn a_part_of_the_profile_that_holds_something_else_stays() {
    let mut profile = typed_trio();
    profile.placement = Some(Placement::default());
    let (_, profile, _, _) = leave(BackendKind::LlamaCpp, &[], profile);
    assert_eq!(profile.rope, None);
    assert_eq!(
        profile.placement, None,
        "an emptied part is no part: the catalog reads none"
    );
    let mut keeps = typed_trio();
    keeps.kv_resident = Some(32_768);
    let (_, kept, _, _) = leave(BackendKind::Strata, &[], keeps);
    assert_eq!(
        kept.kv_resident,
        Some(32_768),
        "a field beside the rope table is not its business"
    );
}

#[test]
fn a_field_the_row_does_not_state_is_no_change() {
    let row = args(&["--kv", "int8", "--threads", "8"]);
    let mut profile = Profile::default();
    let result = unset(BackendKind::Strata.spec(), &row, &mut profile, "rope.scale")
        .expect("a declared field");
    assert_eq!(result.args, row);
    assert!(result.lifted.is_empty());
    assert!(result.writes.is_empty());
    assert_eq!(profile, Profile::default());
}

#[test]
fn the_memory_and_a_field_the_engine_does_not_have_cannot_leave() {
    let mut profile = Profile::default();
    for kind in [BackendKind::LlamaCpp, BackendKind::Strata] {
        assert!(
            unset(
                kind.spec(),
                &args(&["-c", "4096"]),
                &mut profile,
                "context_per_slot"
            )
            .is_none(),
            "{kind:?}: the memory is set, never taken out"
        );
        assert!(
            unset(kind.spec(), &[], &mut profile, "sampling.no_such_thing").is_none(),
            "{kind:?}"
        );
    }
    for kind in [
        BackendKind::Vllm,
        BackendKind::Edge0,
        BackendKind::PolyStrata,
    ] {
        assert!(
            unset(kind.spec(), &[], &mut profile, "rope.scale").is_none(),
            "{kind:?} has no rope fields to take out"
        );
    }
}

#[test]
fn an_option_that_travels_behind_a_wrapper_leaves_with_its_wrapper() {
    let row = [
        "--model-dir",
        "x",
        "--strata-arg",
        "--reasoning-effort",
        "--strata-arg",
        "high",
        "--context",
        "4096",
    ];
    let mut profile = Profile::default();
    let result = unset(
        BackendKind::Edge0.spec(),
        &args(&row),
        &mut profile,
        "reasoning.mode",
    )
    .expect("Edge0 declares the level");
    assert_eq!(result.args, ["--model-dir", "x", "--context", "4096"]);
    assert_eq!(
        result.lifted,
        ["--strata-arg --reasoning-effort --strata-arg high"]
    );
}
