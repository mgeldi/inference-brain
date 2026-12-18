//! The statements of the maintainer in a candidates file (`standing`, `leads`, `[[candidate.curated]]`):
//! what parses, what is refused with the candidate and the field named, and that a candidate which
//! states none is the candidate it was before.

use super::check;
use super::commit_caution_tests::{CARD_MIB, FREE_MIB, RAM_MIB, pack};
use super::curation::{Curated, CuratedRole, Curation, Leads, Standing};
use super::offer::Offer;
use super::rank::recommend;
use super::shipped;
use super::synthetic::{Fixture, GIB, Spec, file_of, machine_mib, offers_of, rig, shipped_offers};
use super::types::{PairRecommendation, PairRole, PairSpeed, PickBasis, Purpose, PurposeList};
use crate::backend_kind::BackendKind;
use crate::product::engine_recommendation::{Evidence, Machine};
use crate::product::recipes::tuning;
use crate::product::{GpuDevice, HardwareInventory};

const A: &str = "example-a";
const REPO: &str = "example-org/Example-A-GGUF";

const BALANCED: &str = r#"
[[candidate.curated]]
role = "balanced"
card_mib = 32000
ram_mib = 90000
stated_on = "2026-11-11"
"#;

/// A candidate with `keys` in its table and `curated` after it.
fn text(keys: &str, curated: &str) -> String {
    file_of(&[Spec {
        keys,
        curated,
        ..Spec::new(A, REPO)
    }])
}

/// The words of the refusal of a candidate with `keys` and `curated`.
fn refusal(keys: &str, curated: &str) -> String {
    check::parse("c.toml", &text(keys, curated))
        .expect_err("the file is refused")
        .to_string()
}

#[test]
fn a_candidate_that_states_nothing_has_the_default_statements_and_so_has_every_unstated_shipped_one()
 {
    let offers = check::parse("c.toml", &text("", "")).expect("valid");
    assert_eq!(offers[0].curation, Curation::default());
    assert_eq!(Curation::default().standing, Standing::Current);
    assert_eq!(Curation::default().leads, Leads::Anywhere);
    assert_eq!(shipped_offers().len(), 34);
    // Only what the maintainer has stated: the Qwen3 generation is legacy; Swift leads where backed
    // and is the balanced pick of the class of 24 GB + 64 GiB (and so of every larger one); the
    // Basalt packs lead where backed and are the balanced picks of their classes (Flash-Next on a
    // 32 GB card with about 64 GiB of RAM, the 27B on the same card with about 32 GiB).
    for offer in shipped_offers() {
        match offer.id.as_str() {
            "qwen3-0.6b"
            | "qwen3-1.7b"
            | "qwen3-4b"
            | "qwen3-4b-vllm"
            | "qwen3-4b-freetoken"
            | "qwen3-8b"
            | "qwen3-14b"
            | "qwen3-32b"
            | "qwen3-30b-a3b-instruct-2507"
            | "qwen3-coder-30b-a3b" => assert_eq!(
                offer.curation,
                Curation {
                    standing: Standing::Legacy,
                    ..Curation::default()
                }
            ),
            "qwen4-35b-a3b-q8-0" => assert_eq!(
                offer.curation,
                Curation {
                    standing: Standing::Current,
                    leads: Leads::WhereBacked,
                    curated: vec![Curated {
                        role: CuratedRole::Quality,
                        card_mib: 46_080,
                        ram_mib: 20_480,
                        stated_on: "2026-12-05".to_owned(),
                        maintainer: false,
                    }],
                }
            ),
            "qwen4-strata-compact" | "qwen4-strata-balanced" | "qwen4-strata-ultra" => {
                let card_mib = match offer.id.as_str() {
                    "qwen4-strata-compact" => 11_776,
                    "qwen4-strata-balanced" => 22_528,
                    _ => 30_720,
                };
                assert_eq!(
                    offer.curation,
                    Curation {
                        standing: Standing::Current,
                        leads: Leads::WhereBacked,
                        curated: vec![Curated {
                            role: CuratedRole::Balanced,
                            card_mib,
                            ram_mib: 20_480,
                            stated_on: "2026-12-05".to_owned(),
                            maintainer: false,
                        }],
                    }
                );
            }
            "strata-swift-1-5-iq3-s" => assert_eq!(
                offer.curation,
                Curation {
                    standing: Standing::Current,
                    leads: Leads::WhereBacked,
                    curated: vec![Curated {
                        role: CuratedRole::Balanced,
                        card_mib: 23_000,
                        ram_mib: 60_000,
                        stated_on: "2026-11-11".to_owned(),
                        maintainer: true,
                    },],
                }
            ),
            "strata-swift-1-5-iq3-xxs" | "strata-unsloth-ud-iq4-xs" => {
                let role = if offer.id.ends_with("xxs") {
                    CuratedRole::Speed
                } else {
                    CuratedRole::Quality
                };
                let mut curated = vec![Curated {
                    role,
                    card_mib: 32_000,
                    ram_mib: 90_000,
                    stated_on: "2026-11-12".to_owned(),
                    maintainer: true,
                }];
                // IQ3_XXS is also the better answers of a 24 GB card with about 48 GiB, an order the
                // maintainer agreed to and has not stated as his own: labelled estimated.
                if offer.id.ends_with("xxs") {
                    curated.push(Curated {
                        role: CuratedRole::Quality,
                        card_mib: 23_000,
                        ram_mib: 46_000,
                        stated_on: "2026-11-14".to_owned(),
                        maintainer: false,
                    });
                }
                assert_eq!(
                    offer.curation,
                    Curation {
                        standing: Standing::Current,
                        leads: Leads::WhereBacked,
                        curated,
                    }
                );
            }
            "strata-swift-1-5-iq2-xs" => assert_eq!(
                offer.curation,
                Curation {
                    standing: Standing::Current,
                    leads: Leads::WhereBacked,
                    curated: vec![Curated {
                        role: CuratedRole::Balanced,
                        card_mib: 23_000,
                        ram_mib: 46_000,
                        stated_on: "2026-11-14".to_owned(),
                        maintainer: false,
                    }],
                }
            ),
            // Edge0 leads only where it is measured: its speed elsewhere is the vendor's.
            "edge0-145b-q3k" => assert_eq!(
                offer.curation,
                Curation {
                    leads: Leads::WhereBacked,
                    ..Curation::default()
                }
            ),
            // The recommendation of the two Basalt pairs: Flash-Next on a 32 GB Blackwell card
            // with about 64 GiB of RAM or more, the 27B on the same card with less memory.
            "qwen38-27b-basalt" | "qwen38-flash-next-basalt" => assert_eq!(
                offer.curation,
                Curation {
                    standing: Standing::Current,
                    leads: Leads::WhereBacked,
                    curated: vec![Curated {
                        role: CuratedRole::Balanced,
                        card_mib: 31_000,
                        ram_mib: if offer.id.ends_with("27b-basalt") {
                            30_000
                        } else {
                            60_000
                        },
                        stated_on: "2026-11-18".to_owned(),
                        maintainer: true,
                    }],
                }
            ),
            // The Basalt Qwen4 pack: the class is an order agreed on and not a measurement of
            // the maintainer, so the statement is labelled estimated and the pair reads as one.
            "qwen4-35b-a3b-basalt" => assert_eq!(
                offer.curation,
                Curation {
                    standing: Standing::Current,
                    leads: Leads::WhereBacked,
                    curated: vec![Curated {
                        role: CuratedRole::Balanced,
                        card_mib: 30_720,
                        ram_mib: 20_480,
                        stated_on: "2026-12-07".to_owned(),
                        maintainer: false,
                    }],
                }
            ),
            // The llama.cpp Mistral pair may lead where backed, as the other very strong ones do;
            // no statement gives it a class of its own yet.
            "mistral-5-nano-mxfp4" => assert_eq!(
                offer.curation,
                Curation {
                    standing: Standing::Current,
                    leads: Leads::WhereBacked,
                    curated: Vec::new(),
                }
            ),
            // The Mistral 5 Nano Basalt pack: the class comes from the makers' hardware figure and
            // is not a measurement of the maintainer, so it is labelled estimated too.
            "mistral-5-nano-basalt" => assert_eq!(
                offer.curation,
                Curation {
                    standing: Standing::Current,
                    leads: Leads::WhereBacked,
                    curated: vec![Curated {
                        role: CuratedRole::Balanced,
                        card_mib: 30_720,
                        ram_mib: 60_000,
                        stated_on: "2026-12-18".to_owned(),
                        maintainer: false,
                    }],
                }
            ),
            other => assert_eq!(offer.curation, Curation::default(), "{other}"),
        }
    }
}

#[test]
fn every_statement_parses_into_the_offer() {
    let keys = "standing = \"legacy\"\nleads = \"where_backed\"";
    let ladder = format!(
        "{BALANCED}{}",
        BALANCED
            .replace("balanced", "speed")
            .replace("90000", "48000")
            .replace("2026-11-11", "2026-11-12")
    );
    let offers = check::parse("c.toml", &text(keys, &ladder)).expect("valid");
    let curation = &offers[0].curation;
    assert_eq!(curation.standing, Standing::Legacy);
    assert_eq!(curation.leads, Leads::WhereBacked);
    assert_eq!(curation.curated.len(), 2);
    assert_eq!(
        curation.curated[0],
        Curated {
            role: CuratedRole::Balanced,
            card_mib: 32_000,
            ram_mib: 90_000,
            stated_on: "2026-11-11".to_owned(),
            maintainer: true,
        }
    );
    assert_eq!(curation.curated[1].role, CuratedRole::Speed);
    assert_eq!(curation.curated[1].ram_mib, 48_000);
}

#[test]
fn an_unknown_word_is_refused_with_the_candidate_and_the_field() {
    for (keys, field) in [
        ("standing = \"old\"", "standing = \"old\""),
        ("leads = \"always\"", "leads = \"always\""),
    ] {
        let words = refusal(keys, "");
        assert!(
            words.starts_with("c.toml: candidate \"example-a\""),
            "{words}"
        );
        assert!(words.contains(field), "{words}");
    }
    let words = refusal("", &BALANCED.replace("\"balanced\"", "\"best\""));
    assert!(words.contains("curated[0].role = \"best\""), "{words}");
    assert!(words.contains("speed, balanced, quality"), "{words}");
}

#[test]
fn a_statement_needs_its_class_and_its_date_and_knows_no_other_key() {
    for key in ["card_mib", "ram_mib", "stated_on", "role"] {
        let without = BALANCED
            .lines()
            .filter(|line| !line.starts_with(key))
            .collect::<Vec<_>>()
            .join("\n");
        let words = refusal("", &without);
        assert!(words.contains(&format!("missing field `{key}`")), "{words}");
    }
    let words = refusal("", &format!("{BALANCED}note = \"x\"\n"));
    assert!(words.contains("note"), "{words}");
}

#[test]
fn an_impossible_class_or_date_is_refused() {
    for (from, to, field) in [
        (
            "card_mib = 32000",
            "card_mib = 0",
            "curated[0].card_mib = 0",
        ),
        ("ram_mib = 90000", "ram_mib = 0", "curated[0].ram_mib = 0"),
        (
            "ram_mib = 90000",
            "ram_mib = 99999999999",
            "curated[0].ram_mib = 99999999999",
        ),
    ] {
        let words = refusal("", &BALANCED.replace(from, to));
        assert!(words.contains(field), "{words}");
        assert!(words.contains("outside 1..="), "{words}");
    }
    for date in ["last Tuesday", "2026-13-01", "2026-11-1x", ""] {
        let words = refusal("", &BALANCED.replace("2026-11-11", date));
        assert!(words.contains("curated[0].stated_on"), "{words}");
        assert!(words.contains("YYYY-MM-DD"), "{words}");
    }
}

#[test]
fn the_same_role_for_the_same_class_twice_is_refused_but_a_ladder_is_not() {
    let twice = format!("{BALANCED}{}", BALANCED.replace("2026-11-11", "2026-11-12"));
    let words = refusal("", &twice);
    assert!(words.contains("\"balanced\" twice"), "{words}");
    assert!(words.contains("32000 MiB card"), "{words}");
    let ladder = format!("{BALANCED}{}", BALANCED.replace("32000", "16000"));
    assert!(check::parse("c.toml", &text("", &ladder)).is_ok());
    let other_role = format!("{BALANCED}{}", BALANCED.replace("balanced", "quality"));
    assert!(check::parse("c.toml", &text("", &other_role)).is_ok());
}

const PLAIN: &str = "example-org/Example-Plain-GGUF";

/// The ids a purpose lists: the top, then its alternatives and every engine's group.
fn listed(recommendation: &PairRecommendation) -> (String, Vec<String>) {
    let list = &recommendation.lists[0];
    assert_eq!(list.purpose, Purpose::General);
    let top = list.top.as_ref().map_or_else(String::new, |p| p.id.clone());
    let all = (list.top.iter().chain(&list.alternatives))
        .chain(
            list.by_engine
                .iter()
                .flat_map(|g| std::iter::once(&g.top).chain(&g.alternatives)),
        )
        .map(|pair| pair.id.clone())
        .collect();
    (top, all)
}

fn ranked(offers: &[Offer], fixture: &Fixture) -> (String, Vec<String>) {
    let refs = offers.iter().collect::<Vec<_>>();
    listed(&recommend(&fixture.world(), &refs))
}

/// A very strong pair with `keys` and `curated`, beside a plain good one.
fn pair_of_two(keys: &'static str, curated: &'static str) -> Vec<Offer> {
    offers_of(&[
        Spec {
            quality: "very_strong",
            keys,
            curated,
            ..Spec::new("example-a", REPO)
        },
        Spec::new("example-b", PLAIN),
    ])
}

#[test]
fn a_legacy_pair_is_hidden_while_a_current_one_fits_and_kept_when_nothing_else_does() {
    let both = pair_of_two("standing = \"legacy\"", "");
    let fixture = Fixture::new(Some(24), 64);
    let (top, all) = ranked(&both, &fixture);
    assert_eq!(top, "example-b");
    assert!(!all.contains(&"example-a".to_owned()), "{all:?}");
    let (top, _) = ranked(&both[..1], &fixture);
    assert_eq!(top, "example-a", "a small PC keeps its model");
    let (top, _) = ranked(&pair_of_two("", ""), &fixture);
    assert_eq!(top, "example-a", "the control: current, it leads");
}

#[test]
fn a_legacy_pair_is_never_the_top_even_when_the_current_pair_has_a_caution() {
    // The pack carries a caution on the measured machine; the plain legacy pair is clean.
    let mut offers = vec![pack()];
    offers.extend(offers_of(&[Spec::new("example-plain", PLAIN)]));
    offers[1].curation.standing = Standing::Legacy;
    let refs = offers.iter().collect::<Vec<_>>();
    let mut fixture = Fixture::on(machine_mib(CARD_MIB, RAM_MIB));
    fixture.registered = vec![(BackendKind::Strata, "0.1.55".to_owned())];
    let mut world = fixture.world();
    world.pools.commit_free_mib = Some(FREE_MIB);
    let (top, all) = listed(&recommend(&world, &refs));
    assert_eq!(top, "example-prepared");
    assert!(
        all.contains(&"example-plain".to_owned()),
        "kept: no clean current pair"
    );
    world.pools.commit_free_mib = Some(90 * GIB);
    let recommendation = recommend(&world, &refs);
    let (top, _) = listed(&recommendation);
    assert_eq!(top, "example-prepared");
    let list = &recommendation.lists[0];
    let mut overall = list.top.iter().chain(&list.alternatives);
    assert!(
        overall.all(|pair| pair.id != "example-plain"),
        "hidden: a clean current pair"
    );
    let older = list.by_engine.last().expect("the engine's older model");
    assert_eq!(
        (older.top.id.as_str(), older.top.role),
        ("example-plain", PairRole::OlderModel)
    );
}

#[test]
fn a_legacy_pair_is_never_the_top_over_a_where_backed_pair_that_is_unbacked_and_cautioned() {
    // The legacy pair is clean; the pack leads only where backed, is neither measured nor curated
    // here, and carries a caution. A legacy pair still never leads while a current pair is offered.
    let mut offers = vec![pack()];
    offers[0].curation.leads = Leads::WhereBacked;
    offers.extend(offers_of(&[Spec::new("example-plain", PLAIN)]));
    offers[1].curation.standing = Standing::Legacy;
    let refs = offers.iter().collect::<Vec<_>>();
    let mut fixture = Fixture::on(machine_mib(CARD_MIB, RAM_MIB));
    fixture.registered = vec![(BackendKind::Strata, "0.1.55".to_owned())];
    let mut world = fixture.world();
    world.pools.commit_free_mib = Some(FREE_MIB);
    let (top, all) = listed(&recommend(&world, &refs));
    assert_eq!(top, "example-prepared");
    assert!(all.contains(&"example-plain".to_owned()), "kept, behind");
}

#[test]
fn only_a_balanced_statement_puts_a_pick_ahead_of_the_score_for_the_top() {
    let mut offers = vec![pack()];
    offers.extend(offers_of(&[Spec {
        quality: "very_strong",
        ..Spec::new("example-plain", PLAIN)
    }]));
    let mut fixture = Fixture::on(machine_mib(CARD_MIB, RAM_MIB));
    fixture.registered = vec![(BackendKind::Strata, "0.1.55".to_owned())];
    let mut world = fixture.world();
    world.pools.commit_free_mib = Some(90 * GIB);
    let top_of = |offers: &[Offer]| {
        let refs = offers.iter().collect::<Vec<_>>();
        listed(&recommend(&world, &refs)).0
    };
    assert_eq!(top_of(&offers), "example-plain", "the control");
    for (role, top) in [
        (CuratedRole::Speed, "example-plain"),
        (CuratedRole::Quality, "example-plain"),
        (CuratedRole::Balanced, "example-prepared"),
    ] {
        offers[0].curation.curated = vec![Curated {
            role,
            card_mib: 32_000,
            ram_mib: 90_000,
            stated_on: "2026-11-11".to_owned(),
            maintainer: true,
        }];
        assert_eq!(top_of(&offers), top, "{role:?}");
    }
}

#[test]
fn a_statement_whose_class_is_not_reached_leaves_the_recommendation_byte_identical() {
    let class = BALANCED.replace("32000", "96000");
    let stated = pair_of_two("", Box::leak(class.into_boxed_str()));
    let plain = pair_of_two("", "");
    let fixture = Fixture::new(Some(24), 64);
    let json = |offers: &[Offer]| {
        let refs = offers.iter().collect::<Vec<_>>();
        serde_json::to_string(&recommend(&fixture.world(), &refs)).expect("serialises")
    };
    assert_eq!(stated[0].curation.curated.len(), 1);
    assert_eq!(json(&stated), json(&plain));
}

const CURATED_32: &str = r#"
[[candidate.curated]]
role = "balanced"
card_mib = 30000
ram_mib = 60000
stated_on = "2026-11-11"
"#;

#[test]
fn a_where_backed_pair_leads_on_its_curated_class_and_not_below_it() {
    let offers = pair_of_two("leads = \"where_backed\"", CURATED_32);
    assert_eq!(ranked(&offers, &Fixture::new(Some(32), 64)).0, "example-a");
    let (top, all) = ranked(&offers, &Fixture::new(Some(24), 64));
    assert_eq!(top, "example-b");
    assert!(all.contains(&"example-a".to_owned()), "still offered");
    assert_eq!(ranked(&offers, &Fixture::new(Some(32), 48)).0, "example-b");
}

#[test]
fn a_where_backed_pair_is_also_backed_by_a_figure_of_exactly_this_rig() {
    let offers = pair_of_two("leads = \"where_backed\"", "");
    let figure = |card_gib: u64| Evidence {
        backend: BackendKind::LlamaCpp,
        build: "b1".to_owned(),
        flavour: String::new(),
        model: offers[0].model_key(),
        tokens_per_second: 60.0,
        measured_on: "2026-10-12".to_owned(),
        card_mib: Some(card_gib * GIB),
        gpu_count: Some(1),
        ram_mib: Some(64 * GIB),
    };
    let mut same = Fixture::new(Some(32), 64);
    same.evidence = vec![figure(32)];
    assert_eq!(ranked(&offers, &same).0, "example-a");
    // A card of another size is "of the class" for the speed, but backs nothing here.
    let mut other = Fixture::new(Some(24), 64);
    other.evidence = vec![figure(32)];
    assert_eq!(ranked(&offers, &other).0, "example-b");
}

#[test]
fn the_rig_of_a_figure_is_the_same_card_and_most_of_the_memory() {
    let figure = Evidence {
        backend: BackendKind::LlamaCpp,
        build: String::new(),
        flavour: String::new(),
        model: String::new(),
        tokens_per_second: 1.0,
        measured_on: String::new(),
        card_mib: Some(32_607),
        gpu_count: None,
        ram_mib: Some(93_184),
    };
    assert!(figure.same_rig(&machine_mib(32_607, 93_184), true));
    assert!(figure.same_rig(&machine_mib(32_607, 87_360), true), "15/16");
    assert!(!figure.same_rig(&machine_mib(32_607, 87_359), true));
    assert!(
        figure.same_rig(&machine_mib(32_607, 1), false),
        "no memory read"
    );
    assert!(
        !figure.same_rig(&machine_mib(32_510, 93_184), false),
        "to the MiB"
    );
    assert!(!figure.same_rig(&machine_mib(0, 93_184), false), "no card");
}

#[test]
fn the_rig_of_a_figure_counts_every_card() {
    let figure = Evidence {
        backend: BackendKind::LlamaCpp,
        build: String::new(),
        flavour: String::new(),
        model: String::new(),
        tokens_per_second: 1.0,
        measured_on: String::new(),
        card_mib: Some(32_607),
        gpu_count: Some(2),
        ram_mib: Some(93_184),
    };
    let cards = |sizes: &[u64]| {
        Machine::of(&HardwareInventory {
            memory_bytes: Some(93_184 << 20),
            gpu: (sizes.iter())
                .map(|mib| GpuDevice {
                    name: "Example Card".to_owned(),
                    memory_mib: Some(*mib),
                    driver: None,
                    compute_cap: None,
                })
                .collect(),
            ..HardwareInventory::default()
        })
    };
    assert!(figure.same_rig(&cards(&[32_607, 32_607]), true));
    assert!(!figure.same_rig(&cards(&[32_607]), true), "one card of two");
    assert!(!figure.same_rig(&cards(&[32_607; 3]), true), "three of two");
    assert!(
        !figure.same_rig(&cards(&[32_607, 24_576]), true),
        "every card must match"
    );
}

#[test]
fn a_pair_states_the_basis_it_rests_on_and_only_this_rig_makes_it_measured() {
    let plain = pair_of_two("", "");
    let curated = pair_of_two("", CURATED_32);
    let figure = |card_gib: u64| Evidence {
        backend: BackendKind::LlamaCpp,
        build: "b1".to_owned(),
        flavour: String::new(),
        model: plain[0].model_key(),
        tokens_per_second: 60.0,
        measured_on: "2026-10-12".to_owned(),
        card_mib: Some(card_gib * GIB),
        gpu_count: Some(1),
        ram_mib: Some(64 * GIB),
    };
    let top = |offers: &[Offer], card_gib: u64, evidence: Vec<Evidence>| {
        let mut fixture = Fixture::new(Some(card_gib), 64);
        fixture.evidence = evidence;
        let refs = offers.iter().collect::<Vec<_>>();
        let list = recommend(&fixture.world(), &refs).lists.remove(0);
        list.top.expect("a top")
    };
    assert_eq!(top(&plain, 32, vec![]).basis, PickBasis::Estimated);
    assert_eq!(top(&curated, 32, vec![]).basis, PickBasis::Curated);
    assert_eq!(top(&plain, 32, vec![figure(32)]).basis, PickBasis::Measured);
    assert_eq!(
        top(&curated, 32, vec![figure(32)]).basis,
        PickBasis::Measured
    );
    // A figure of a card of another size is the comparison speed of the pair, never its basis.
    let other = top(&plain, 24, vec![figure(32)]);
    assert!(matches!(other.speed, Some(PairSpeed::Measured { .. })));
    assert_eq!(other.basis, PickBasis::Estimated);
    // A statement for a class this PC does not reach states nothing.
    assert_eq!(top(&curated, 24, vec![]).basis, PickBasis::Estimated);
}

const SWIFT: &str = "strata-swift-1-5-iq3-s";
const LEGACY: &str = "qwen3-32b";
/// Free Windows commit that is ample on every machine here: the engine commits more on more memory.
pub(super) const AMPLE: u64 = 200 * GIB;

/// The shipped list on `machine` with Strata registered, the shipped measurements as evidence and
/// `commit_free_mib` of free Windows commit.
pub(super) fn shipped_on(machine: Machine, commit_free_mib: u64) -> PairRecommendation {
    let mut fixture = Fixture::on(machine);
    fixture.registered = vec![(BackendKind::Strata, "0.1.57".to_owned())];
    fixture.evidence = shipped::MEASURED
        .iter()
        .filter_map(|text| tuning::parse(text).ok())
        .filter_map(|recipe| Evidence::of(&recipe))
        .collect();
    let mut world = fixture.world();
    world.pools.commit_free_mib = Some(commit_free_mib);
    recommend(&world, &shipped_offers())
}

/// The machines of the maintainer's class (a card of 32000 MiB or more with 90000 MiB or more of
/// system memory): his rig, the same PC another day, and two simulated ones.
fn class_machines() -> Vec<Machine> {
    vec![
        rig(),
        machine_mib(32_607, 95_862),
        machine_mib(32_768, 94_208),
        machine_mib(49_152, 131_072),
    ]
}

/// The machines below it: a card too small, system memory too small, or neither.
fn machines_below() -> Vec<Machine> {
    let gib = |card: u64, ram: u64| machine_mib(card * 1_024, ram * 1_024);
    vec![
        machine_mib(0, 8 * 1_024),
        machine_mib(0, 32 * 1_024),
        machine_mib(0, 128 * 1_024),
        gib(8, 16),
        gib(12, 32),
        gib(16, 64),
        gib(16, 128),
        gib(24, 64),
        gib(24, 128),
        gib(32, 64),
        gib(32, 80),
        machine_mib(31_999, 96 * 1_024),
        machine_mib(32_607, 85_000),
    ]
}

#[test]
fn on_the_class_of_the_maintainer_swift_is_the_overall_top_and_qwen3_32b_is_not_offered_as_top() {
    for machine in class_machines() {
        let recommendation = shipped_on(machine.clone(), AMPLE);
        for list in &recommendation.lists {
            let top = list.top.as_ref().expect("a top");
            assert_eq!(top.id, SWIFT, "{machine:?} {:?}", list.purpose);
            assert!(top.cautions.is_empty(), "{:?}", list.purpose);
            assert!(
                matches!(top.basis, PickBasis::Measured | PickBasis::Curated),
                "{:?}: {:?}",
                list.purpose,
                top.basis
            );
        }
    }
    // The rig itself is measured; a PC of the class that is not that rig is curated.
    let basis = |machine| {
        shipped_on(machine, AMPLE).lists[0]
            .top
            .as_ref()
            .map(|p| p.basis)
    };
    assert_eq!(basis(rig()), Some(PickBasis::Measured));
    assert_eq!(
        basis(machine_mib(32_607, 95_862)),
        Some(PickBasis::Measured)
    );
    assert_eq!(
        basis(machine_mib(49_152, 131_072)),
        Some(PickBasis::Curated)
    );
}

#[test]
fn below_the_classes_of_the_statements_the_overall_top_is_not_swift() {
    // Swift is the balanced pick of 23000 MiB of card with 60000 MiB of memory, and above.
    for machine in machines_below() {
        let card = machine.cards.iter().filter_map(|c| c.memory_mib).max();
        if card >= Some(23_000) && machine.ram_mib >= Some(60_000) {
            continue;
        }
        let recommendation = shipped_on(machine.clone(), AMPLE);
        for list in &recommendation.lists {
            if let Some(top) = &list.top {
                assert_ne!(top.id, SWIFT, "{machine:?} {:?}", list.purpose);
            }
        }
    }
}

/// Whether `list` offers a current pair without a caution, anywhere.
fn offers_a_clean_current_pair(list: &PurposeList) -> bool {
    let groups = list
        .by_engine
        .iter()
        .flat_map(|g| std::iter::once(&g.top).chain(&g.alternatives));
    (list.top.iter().chain(&list.alternatives))
        .chain(groups)
        .any(|pair| pair.id != LEGACY && pair.cautions.is_empty())
}

#[test]
fn qwen3_32b_is_never_the_overall_top_where_a_current_pair_without_caution_is_offered() {
    let mut machines = class_machines();
    machines.extend(machines_below());
    for machine in machines {
        for commit in [AMPLE, 75_776] {
            let recommendation = shipped_on(machine.clone(), commit);
            for list in &recommendation.lists {
                let top = list.top.as_ref().map(|pair| pair.id.as_str());
                let legacy_top = top == Some(LEGACY);
                assert!(
                    !(legacy_top && offers_a_clean_current_pair(list)),
                    "{machine:?} {commit} {:?}",
                    list.purpose
                );
            }
        }
    }
}

#[test]
fn when_the_commit_is_tight_on_the_class_swift_stays_the_top_with_its_caution() {
    let recommendation = shipped_on(machine_mib(32_607, 95_862), 75_776);
    for list in &recommendation.lists {
        let top = list.top.as_ref().expect("a top");
        assert_eq!(top.id, SWIFT, "{:?}", list.purpose);
        assert!(!top.cautions.is_empty(), "{:?}", list.purpose);
    }
}

#[test]
fn on_the_maintainers_pc_iq3_s_leads_with_iq3_xxs_as_the_faster_and_unsloth_as_the_better() {
    // 76 GiB of free commit is what the PC had on 2026-11-12: a note on the cards, no demotion.
    for commit in [AMPLE, 75_776] {
        let recommendation = shipped_on(machine_mib(32_607, 95_862), commit);
        for list in &recommendation.lists {
            let top = list.top.as_ref().expect("a top");
            assert_eq!(top.id, SWIFT, "{commit} {:?}", list.purpose);
            let roles = (list.alternatives.iter())
                .map(|pair| (pair.id.as_str(), pair.role))
                .collect::<Vec<_>>();
            for wanted in [
                ("strata-swift-1-5-iq3-xxs", PairRole::Faster),
                ("strata-unsloth-ud-iq4-xs", PairRole::BetterAnswers),
            ] {
                assert!(
                    roles.contains(&wanted),
                    "{commit} {:?}: {roles:?}",
                    list.purpose
                );
            }
        }
    }
}

/// The cautioned pack (tight commit) beside a clean, very strong pair, with `role` stated for the
/// pack on its class (none for `None`): the id of the overall top.
fn top_with_tight_pack(role: Option<CuratedRole>) -> String {
    let mut offers = vec![pack()];
    offers.extend(offers_of(&[Spec {
        quality: "very_strong",
        ..Spec::new("example-plain", PLAIN)
    }]));
    offers[0].curation.curated = role
        .map(|role| Curated {
            role,
            card_mib: 32_000,
            ram_mib: 90_000,
            stated_on: "2026-11-11".to_owned(),
            maintainer: true,
        })
        .into_iter()
        .collect();
    let refs = offers.iter().collect::<Vec<_>>();
    let mut fixture = Fixture::on(machine_mib(CARD_MIB, RAM_MIB));
    fixture.registered = vec![(BackendKind::Strata, "0.1.55".to_owned())];
    let mut world = fixture.world();
    world.pools.commit_free_mib = Some(FREE_MIB);
    listed(&recommend(&world, &refs)).0
}

#[test]
fn a_cautioned_pair_without_a_balanced_statement_is_still_demoted() {
    assert_eq!(top_with_tight_pack(None), "example-plain");
}

#[test]
fn a_cautioned_pair_with_only_a_speed_or_quality_statement_is_still_demoted() {
    for role in [CuratedRole::Speed, CuratedRole::Quality] {
        assert_eq!(top_with_tight_pack(Some(role)), "example-plain", "{role:?}");
    }
    assert_eq!(
        top_with_tight_pack(Some(CuratedRole::Balanced)),
        "example-prepared"
    );
}

const ESTIMATED_32: &str = r#"
[[candidate.curated]]
role = "balanced"
card_mib = 30000
ram_mib = 60000
stated_on = "2026-11-14"
label = "estimated"
"#;

/// An order the maintainer agreed to but has not stated as his own judgement of the class leads as
/// stated and reads as estimated, never as his recommendation (the 24 GB picks, 2026-11-14).
#[test]
fn a_statement_labelled_estimated_leads_as_stated_and_reads_as_estimated() {
    let offers = pair_of_two("leads = \"where_backed\"", ESTIMATED_32);
    assert!(!offers[0].curation.curated[0].maintainer);
    let fixture = Fixture::new(Some(32), 64);
    let refs = offers.iter().collect::<Vec<_>>();
    let top = recommend(&fixture.world(), &refs)
        .lists
        .remove(0)
        .top
        .expect("a top");
    assert_eq!(top.id, "example-a");
    assert_eq!(top.basis, PickBasis::Estimated);
    // No label is the maintainer's own statement; another word is refused with the words it takes.
    assert!(pair_of_two("", CURATED_32)[0].curation.curated[0].maintainer);
    let words = refusal("", &ESTIMATED_32.replace("\"estimated\"", "\"agent\""));
    assert!(words.contains("curated[0].label = \"agent\""), "{words}");
    assert!(words.contains("maintainer, estimated"), "{words}");
}
