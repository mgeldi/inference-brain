//! The ranking over synthetic machines and the shipped candidates: the tops of the design's
//! simulation, the roles of the alternatives, what is left out and why a list is empty.

use super::judge::{self, DISK_MARGIN_BYTES};
use super::offer::Offer;
use super::rank::{REFERENCE_MBIT, recommend};
use super::speed;
use super::synthetic::{
    Fixture, GIB, PREPARED_TAIL, STRATA, Spec, figure, llama_cpp_offers, machine, machine_mib,
    offers_of, prepared_file, sharded_file, shipped_offer, shipped_offers, tested,
};
use super::types::{
    JudgedOn, LeftOut, ManualBecause, NothingFits, Pair, PairBasis, PairCaution, PairLead,
    PairRecommendation, PairRole, PairSpeed, PickBasis, PlacementKind, Pool, Purpose, PurposeList,
    SetupRoute, SpeedClass,
};
use super::world::engine_facts;
use super::{check, shipped};
use crate::backend_kind::BackendKind;
use crate::product::engine_recommendation::{Evidence, Machine, recommend as rank_engines};
use crate::product::recipes::support_matrix_for;
use crate::product::recipes::tuning;
use crate::product::{GpuDevice, HardwareInventory, InstallRoute, ProductPlatform};

fn list(recommendation: &PairRecommendation, purpose: Purpose) -> &PurposeList {
    recommendation
        .lists
        .iter()
        .find(|list| list.purpose == purpose)
        .expect("a list for the purpose")
}

fn recommended(fixture: &Fixture, offers: &[&Offer]) -> PairRecommendation {
    recommend(&fixture.world(), offers)
}

fn top(list: &PurposeList) -> &Pair {
    list.top.as_ref().expect("a top pair")
}

fn kind(pair: &Pair) -> PlacementKind {
    pair.placement.as_ref().expect("a placement").kind
}

fn context(pair: &Pair) -> u32 {
    pair.placement.as_ref().expect("a placement").context
}

fn ids(pairs: &[Pair]) -> Vec<&str> {
    pairs.iter().map(|pair| pair.id.as_str()).collect()
}

/// The tops the design's simulation gives (section 5 of the design, the table of the brief).
type Top = Option<(&'static str, PlacementKind)>;
const TOPS: [(Option<u64>, u64, Top, Top); 8] = [
    (
        None,
        8,
        Some(("qwen3.5-4b", PlacementKind::Processor)),
        Some(("qwen3.5-4b", PlacementKind::Processor)),
    ),
    (
        None,
        16,
        Some(("qwen3.5-4b", PlacementKind::Processor)),
        Some(("qwen3.5-4b", PlacementKind::Processor)),
    ),
    (
        None,
        32,
        Some(("qwen3.6-35b-a3b-iq4-xs", PlacementKind::Processor)),
        Some(("qwen3.6-35b-a3b-iq4-xs", PlacementKind::Processor)),
    ),
    (
        Some(8),
        16,
        Some(("gpt-oss-20b", PlacementKind::ExpertsInMemory)),
        Some(("gpt-oss-20b", PlacementKind::ExpertsInMemory)),
    ),
    (
        Some(12),
        32,
        Some(("qwen4-strata-compact", PlacementKind::Card)),
        Some(("qwen4-strata-compact", PlacementKind::Card)),
    ),
    (
        Some(16),
        64,
        Some(("qwen4-strata-compact", PlacementKind::Card)),
        Some(("qwen4-strata-compact", PlacementKind::Card)),
    ),
    (
        Some(24),
        64,
        Some(("strata-swift-1-5-iq3-s", PlacementKind::ExpertsInMemory)),
        Some(("strata-swift-1-5-iq3-s", PlacementKind::ExpertsInMemory)),
    ),
    (
        Some(32),
        64,
        Some(("strata-swift-1-5-iq3-s", PlacementKind::ExpertsInMemory)),
        Some(("strata-swift-1-5-iq3-s", PlacementKind::ExpertsInMemory)),
    ),
];

#[test]
fn the_tops_are_those_of_the_designs_simulation() {
    for (card, ram, general, coding) in TOPS {
        let fixture = Fixture::new(card, ram);
        let recommendation = recommended(&fixture, &shipped_offers());
        for (purpose, expected) in [(Purpose::General, general), (Purpose::Coding, coding)] {
            let list = list(&recommendation, purpose);
            let found = list.top.as_ref().map(|pair| (pair.id.as_str(), kind(pair)));
            assert_eq!(found, expected, "{card:?} GiB card, {ram} GiB, {purpose:?}");
            assert_eq!(list.top.is_none(), list.nothing.is_some());
        }
    }
    // The 32 GiB card holds the mixture-of-experts model with its whole memory.
    let fixture = Fixture::new(Some(32), 64);
    let recommendation = recommended(&fixture, &shipped_offers());
    assert_eq!(
        context(top(list(&recommendation, Purpose::General))),
        32_768
    );
}

#[test]
fn a_24_gib_card_shows_three_alternatives_by_their_roles() {
    let fixture = Fixture::new(Some(24), 64);
    let recommendation = recommended(&fixture, &shipped_offers());
    let general = list(&recommendation, Purpose::General);
    let best = top(general);
    // Swift is the balanced pick of this class (24 GB card, 64 GiB of memory).
    assert_eq!(best.id, "strata-swift-1-5-iq3-s");
    assert_eq!(best.role, PairRole::Recommended);
    assert_eq!(best.basis, PickBasis::Curated);
    assert_eq!(best.lead, Some(PairLead::BestBalance));
    assert_eq!(
        general
            .alternatives
            .iter()
            .map(|pair| (pair.id.as_str(), pair.role))
            .collect::<Vec<_>>(),
        [
            // No stated role holds here: the better answers of a smaller class (IQ3_XXS beside IQ2_XS
            // on 48 GiB) are no better than this top.
            ("qwen3.6-35b-a3b-iq4-xs", PairRole::Faster),
            // Compact offers 128K here beside the 32K Swift pick.
            ("qwen4-strata-compact", PairRole::LongerMemory),
            ("gpt-oss-20b", PairRole::SmallerDownload),
        ]
    );
    // The legacy Qwen3 pairs are left out while current pairs fit. Swift keeps the experts in
    // system memory and so gets the full 32K context.
    let placement = best.placement.as_ref().expect("a placement");
    assert_eq!(
        (placement.kind, placement.context, placement.lowered_from),
        (PlacementKind::ExpertsInMemory, 32_768, None)
    );
    // Only the top has a lead, and no repository shows twice.
    assert!(general.alternatives.iter().all(|pair| pair.lead.is_none()));
    let mut repos = general
        .alternatives
        .iter()
        .chain([best])
        .map(|pair| pair.repo.as_str())
        .collect::<Vec<_>>();
    repos.sort_unstable();
    repos.dedup();
    assert_eq!(repos.len(), 4);
}

#[test]
fn a_faster_pair_is_offered_when_it_is_much_faster_and_nearly_as_good() {
    // The top, Swift, is the balanced pick; the Qwen3.6 mixture of experts answers at several times
    // its speed. Swift's own faster quantisation, a stated role, is left out to see the merit.
    let fixture = Fixture::new(Some(24), 64);
    let offers: Vec<_> = shipped_offers()
        .into_iter()
        .filter(|offer| offer.id != "strata-swift-1-5-iq2-xs")
        .collect();
    let recommendation = recommended(&fixture, &offers);
    let general = list(&recommendation, Purpose::General);
    let first = &general.alternatives[0];
    assert_eq!(
        (first.id.as_str(), first.role),
        ("qwen3.6-35b-a3b-iq4-xs", PairRole::Faster)
    );
}

#[test]
fn a_longer_memory_is_offered_when_the_top_had_to_lower_its_own() {
    // A has strong answers and a heavy cache, so a 16 GiB card holds it only at 16K; B is a step
    // below in answers, as fast, and holds the whole 32K.
    let a = Spec {
        quality: "strong",
        purposes: r#"["general"]"#,
        kv_heads: 16,
        ..Spec::new("example-heavy", "example-org/Example-Heavy-GGUF")
    };
    let b = Spec {
        purposes: r#"["general"]"#,
        kv_heads: 2,
        ..Spec::new("example-light", "example-org/Example-Light-GGUF")
    };
    let offers = offers_of(&[a, b]);
    let refs = offers.iter().collect::<Vec<_>>();
    let recommendation = recommended(&Fixture::new(Some(16), 64), &refs);
    let general = list(&recommendation, Purpose::General);
    assert_eq!(top(general).id, "example-heavy");
    assert_eq!(context(top(general)), 16_384);
    assert_eq!(top(general).lead, Some(PairLead::BestBalance));
    assert_eq!(ids(&general.alternatives), ["example-light"]);
    assert_eq!(general.alternatives[0].role, PairRole::LongerMemory);
    assert_eq!(context(&general.alternatives[0]), 32_768);
}

#[test]
fn what_is_left_out_is_counted_by_cause() {
    let fixture = Fixture::new(None, 32);
    let recommendation = recommended(&fixture, &llama_cpp_offers());
    // The 120B model and the two Mistral 5 Nano files do not fit; the 32B and the 24B models
    // would answer too slowly.
    assert_eq!(
        list(&recommendation, Purpose::General).left_out,
        LeftOut {
            too_big: 5,
            too_slow: 2,
            disk_short: 0,
            engine_unavailable: 0
        }
    );
    // An 8 GiB card with 16 GiB of memory runs the 8B and 14B models on the processor; the 32B, the
    // two 30B-A3B, the two 35B-A3B, the 120B, the 24B and the two Mistral 5 Nano models are too
    // big for it.
    let small = recommended(&Fixture::new(Some(8), 16), &llama_cpp_offers());
    assert_eq!(
        list(&small, Purpose::General).left_out,
        LeftOut {
            too_big: 10,
            ..LeftOut::default()
        }
    );
}

#[test]
fn an_engine_that_cannot_be_used_leaves_its_pairs_out_and_counts_them() {
    // vLLM needs a card; this PC has none.
    let vllm = Spec {
        backend: "vllm",
        ..Spec::new("example-vllm", "example-org/Example-Vllm-GGUF")
    };
    let extra = offers_of(&[vllm]);
    let mut offers = llama_cpp_offers();
    offers.extend(&extra);
    let recommendation = recommended(&Fixture::new(None, 16), &offers);
    for purpose in [Purpose::General, Purpose::Coding] {
        assert_eq!(
            list(&recommendation, purpose).left_out.engine_unavailable,
            1
        );
    }
    // With a card it is usable; it reads its own format, so it is listed by hand.
    let with_card = recommended(&Fixture::new(Some(24), 64), &offers);
    let general = list(&with_card, Purpose::General);
    assert_eq!(general.left_out.engine_unavailable, 0);
    assert_eq!(ids(&general.manual), ["example-vllm"]);
}

#[test]
fn a_pair_that_needs_a_prepared_model_is_listed_by_hand_and_never_judged() {
    let strata = check::parse("strata.toml", STRATA).expect("valid");
    let mut offers = llama_cpp_offers();
    offers.extend(&strata);
    let recommendation = recommended(&Fixture::new(Some(24), 64), &offers);
    let general = list(&recommendation, Purpose::General);
    let [pair] = general.manual.as_slice() else {
        panic!("one pair by hand, got {:?}", ids(&general.manual));
    };
    assert_eq!(pair.id, "example-moe");
    assert_eq!(pair.role, PairRole::ManualSetup);
    assert_eq!(
        pair.setup,
        SetupRoute::Manual {
            because: ManualBecause::NeedsPreparedModel
        }
    );
    assert_eq!((pair.placement.as_ref(), pair.speed.as_ref()), (None, None));
    // The top is the shipped list's, and the pair by hand does not take part in the order.
    assert_eq!(top(general).id, "qwen3.6-35b-a3b-iq4-xs");
    // Coding does not list it.
    assert!(list(&recommendation, Purpose::Coding).manual.is_empty());
    // Strata needs a card: without one it is not offered, and is counted.
    let bare = recommended(&Fixture::new(None, 64), &offers);
    let general = list(&bare, Purpose::General);
    assert!(general.manual.is_empty());
    assert_eq!(general.left_out.engine_unavailable, 1);
}

#[test]
fn a_prepared_model_with_download_facts_is_routed_like_a_gguf_one() {
    let route = |text: &str| {
        let offers = check::parse("p.toml", text).expect("valid");
        let mut fixture = Fixture::new(Some(24), 64);
        fixture.registered = vec![(BackendKind::Strata, "0.1.55".to_owned())];
        super::rank::route_for(fixture.world().engine(BackendKind::Strata), &offers[0])
    };
    assert_eq!(route(&prepared_file(PREPARED_TAIL)), SetupRoute::OneButton);
    // Without a preparation step it stays by hand.
    let by_hand = SetupRoute::Manual {
        because: ManualBecause::NeedsPreparedModel,
    };
    assert_eq!(route(&prepared_file("")), by_hand);
    // A step that needs what no installed runtime carries (llama.cpp's gguf-py) is a button too:
    // the setup fetches it first.
    let needs = PREPARED_TAIL.replace(
        "makes = \"{work}/pack\"\n",
        "makes = \"{work}/pack\"\nneeds = [\"gguf-py\"]\n",
    );
    assert_ne!(needs, PREPARED_TAIL);
    assert_eq!(route(&prepared_file(&needs)), SetupRoute::OneButton);
    // A need the product does not know is refused when the file is read.
    let unknown = needs.replace("gguf-py", "a-compiler");
    assert!(check::parse("p.toml", &prepared_file(&unknown)).is_err());
}

#[test]
fn an_installed_engine_counts_as_usable_and_at_most_one_pair_is_listed_by_hand() {
    let second = STRATA.replace("example-moe", "example-moe-2").replace(
        "example-org/Example-MoE-GGUF",
        "example-org/Example-MoE-Two-GGUF",
    );
    let (first, second) = (
        check::parse("a.toml", STRATA).expect("valid"),
        check::parse("b.toml", &second).expect("valid"),
    );
    // The llama.cpp list: the engines that need a card (vLLM, FreeToken) are not what is counted here.
    let mut offers = llama_cpp_offers();
    offers.extend(first.iter().chain(&second));
    // No card, but the engine is registered: it is installed, so it is usable.
    let mut fixture = Fixture::new(None, 64);
    fixture.registered = vec![(BackendKind::Strata, "0.1.55".to_owned())];
    let recommendation = recommended(&fixture, &offers);
    let general = list(&recommendation, Purpose::General);
    assert_eq!(ids(&general.manual), ["example-moe"]);
    assert_eq!(
        general.manual[0].engine_installed.as_deref(),
        Some("0.1.55")
    );
    assert_eq!(general.left_out.engine_unavailable, 0);
}

#[test]
fn a_pair_by_hand_does_not_take_the_place_of_the_pair_by_one_button_of_its_repository() {
    // The same repository on llama.cpp (one button) and on vLLM (by hand): both are offered, each in
    // its own place, whichever engine the engine ranking puts first.
    let llama = Spec::new("example-llama", "example-org/Example-Both-GGUF");
    let vllm = Spec {
        backend: "vllm",
        ..Spec::new("example-vllm", "example-org/Example-Both-GGUF")
    };
    let offers = offers_of(&[vllm, llama]);
    let refs = offers.iter().collect::<Vec<_>>();
    let recommendation = recommended(&Fixture::new(Some(24), 64), &refs);
    let general = list(&recommendation, Purpose::General);
    assert_eq!(top(general).id, "example-llama");
    assert_eq!(top(general).setup, SetupRoute::OneButton);
    assert_eq!(ids(&general.manual), ["example-vllm"]);
}

#[test]
fn of_two_pairs_by_hand_for_one_repository_the_better_placed_engine_stays() {
    let fixture = Fixture::new(Some(24), 64);
    let world = fixture.world();
    let place = |kind| world.engine(kind).expect("an engine").rank.place;
    let (winner, loser) = if place(BackendKind::Vllm) < place(BackendKind::Strata) {
        ("example-vllm", "example-strata")
    } else {
        ("example-strata", "example-vllm")
    };
    let spec = |id| Spec {
        backend: if id == "example-vllm" {
            "vllm"
        } else {
            "strata"
        },
        ..Spec::new(id, "example-org/Example-Both-GGUF")
    };
    // Whichever comes first in the file, the engine with the better place is the one listed.
    for order in [[winner, loser], [loser, winner]] {
        let offers = offers_of(&order.map(spec));
        let refs = offers.iter().collect::<Vec<_>>();
        let recommendation = recommend(&world, &refs);
        assert_eq!(
            ids(&list(&recommendation, Purpose::General).manual),
            [winner]
        );
    }
}

#[test]
fn a_small_card_gets_the_pair_the_same_pc_without_the_card_gets() {
    for ram in [16, 32] {
        let with_card = recommended(&Fixture::new(Some(4), ram), &shipped_offers());
        let without = recommended(&Fixture::new(None, ram), &shipped_offers());
        for purpose in [Purpose::General, Purpose::Coding] {
            let (card, bare) = (top(list(&with_card, purpose)), top(list(&without, purpose)));
            assert_eq!(card.id, bare.id, "{ram} GiB, {purpose:?}");
            let placement = card.placement.as_ref().expect("a placement");
            assert_eq!(placement.kind, PlacementKind::Processor);
            assert_eq!(placement.gpu_layers, Some(0));
            assert_eq!(card.placement, bare.placement);
        }
        assert_eq!(
            with_card.machine.as_ref().map(|machine| &machine.judged_on),
            Some(&JudgedOn::Card)
        );
    }
    // 16 GiB: the 4B model; 32 GiB: the Qwen3.6 IQ4_XS, which only the processor holds there.
    let sixteen = recommended(&Fixture::new(Some(4), 16), &shipped_offers());
    assert_eq!(top(list(&sixteen, Purpose::General)).id, "qwen3.5-4b");
    let thirty_two = recommended(&Fixture::new(Some(4), 32), &shipped_offers());
    assert_eq!(
        top(list(&thirty_two, Purpose::General)).id,
        "qwen3.6-35b-a3b-iq4-xs"
    );
    // A card that holds the model keeps the card: no `gpu_layers`, and the card figure.
    let eight = recommended(&Fixture::new(Some(8), 16), &shipped_offers());
    let faster = &list(&eight, Purpose::General).alternatives[0];
    assert_eq!(kind(faster), PlacementKind::Card);
    assert_eq!(
        faster.placement.as_ref().expect("a placement").gpu_layers,
        None
    );
}

#[test]
fn a_model_already_in_the_catalog_costs_no_download_and_needs_no_free_disk() {
    let key = shipped_offer("gpt-oss-20b");
    let mut fixture = Fixture::new(Some(16), 64);
    fixture.models = vec![
        // A row that is not available, and a row of another file, say nothing.
        super::synthetic::catalog_row("gone", &key.repo, &key.file, false),
        super::synthetic::catalog_row("other", &key.repo, "Other.gguf", true),
        super::synthetic::catalog_row("mine", &key.repo, &key.file, true),
    ];
    let recommendation = recommended(&fixture, &llama_cpp_offers());
    let best = top(list(&recommendation, Purpose::General));
    assert_eq!(best.id, key.id);
    assert_eq!(best.already_here.as_deref(), Some("mine"));
    assert_eq!((best.download_bytes, best.download_seconds), (0, 0));
    // With no free disk at all it is still offered, and the other models are short of space.
    fixture.free_disk_bytes = Some(0);
    let recommendation = recommended(&fixture, &shipped_offers());
    let general = list(&recommendation, Purpose::General);
    assert_eq!(top(general).id, key.id);
    assert!(general.alternatives.is_empty());
    assert!(general.left_out.disk_short >= 1);
}

#[test]
fn a_model_in_shards_shows_and_downloads_and_needs_disk_for_all_its_files() {
    let offers = check::parse("s.toml", &sharded_file()).expect("valid");
    let total = offers[0].total_bytes().expect("a size");
    let mut fixture = Fixture::new(Some(24), 64);
    fixture.registered = vec![(BackendKind::Strata, "0.1.55".to_owned())];
    let recommendation = recommended(&fixture, &[&offers[0]]);
    let best = top(list(&recommendation, Purpose::General));
    assert_eq!((best.size_bytes, best.download_bytes), (Some(total), total));
    fixture.free_disk_bytes = Some(total + DISK_MARGIN_BYTES - 1);
    let short = recommended(&fixture, &[&offers[0]]);
    let general = list(&short, Purpose::General);
    assert!(general.top.is_none());
    assert_eq!(general.left_out.disk_short, 1);
}

#[test]
fn the_download_time_is_worked_out_at_the_reference_line_rate() {
    let fixture = Fixture::new(Some(24), 64);
    let recommendation = recommended(&fixture, &shipped_offers());
    let best = top(list(&recommendation, Purpose::General));
    // The model's files and what its steps fetch beside them (Swift's draft layers), and the
    // picture reader the pair turns images on with: Swift reads images on this PC, and its reader is
    // not here.
    let reader = best.vision.as_ref().expect("Swift reads images");
    assert!(reader.on && !reader.here);
    let bytes = best.size_bytes.expect("a size") + best.prepare_bytes + reader.bytes;
    assert_eq!(best.download_bytes, bytes);
    assert_eq!(
        best.prepare_bytes,
        (shipped_offer(&best.id).prepare.iter())
            .filter_map(|step| step.download_bytes)
            .sum::<u64>()
    );
    assert_eq!(best.reference_mbit, REFERENCE_MBIT);
    assert_eq!(
        best.download_seconds,
        (bytes * 8).div_ceil(u64::from(REFERENCE_MBIT) * 1_000_000)
    );
    let needs = judge::needs(shipped_offer(&best.id));
    assert_eq!(
        (best.needs_card_mib, best.needs_ram_mib),
        (needs.card_mib, needs.ram_mib)
    );
    assert_eq!(best.engine_route, InstallRoute::Automatic);
    assert_eq!(best.setup, SetupRoute::OneButton);
}

#[test]
fn the_only_pair_that_fits_leads_as_the_only_fit() {
    // 7 GiB of system memory leave room for the smallest model alone.
    let fixture = Fixture::new(None, 7);
    let recommendation = recommended(&fixture, &shipped_offers());
    let general = list(&recommendation, Purpose::General);
    assert_eq!(top(general).id, "qwen3.5-2b");
    assert_eq!(top(general).lead, Some(PairLead::OnlyFit));
    assert!(general.alternatives.is_empty());
}

#[test]
fn when_every_pair_is_too_slow_the_fastest_is_offered_alone() {
    let slow = Spec {
        size_bytes: 40_000_000_000,
        ..Spec::new("example-slow", "example-org/Example-Slow-GGUF")
    };
    let slower = Spec {
        size_bytes: 30_000_000_000,
        ..Spec::new("example-slower", "example-org/Example-Slower-GGUF")
    };
    let offers = offers_of(&[slow, slower]);
    let refs = offers.iter().collect::<Vec<_>>();
    let recommendation = recommended(&Fixture::new(None, 64), &refs);
    let general = list(&recommendation, Purpose::General);
    // The 30 GB model reads fewer bytes a token, so it answers faster than the 40 GB one.
    assert_eq!(top(general).id, "example-slower");
    assert_eq!(top(general).lead, Some(PairLead::OnlyFit));
    assert!(general.alternatives.is_empty());
    assert_eq!(general.left_out.too_slow, 1);
    assert!(general.nothing.is_none());
}

#[test]
fn a_measured_top_below_the_smooth_line_leads_as_the_best_at_a_slow_speed() {
    // A figure `class_of` classes as slow: under the smooth line, above the line that leaves a
    // pair out (so the pair is a fit, not the last one kept).
    let rate = 11.0;
    assert_eq!(
        speed::class_of(rate),
        SpeedClass::Slow,
        "the figure below is a slow measured rate"
    );
    let best = Spec {
        quality: "very_strong",
        ..Spec::new("example-strong", "example-org/Example-Strong-GGUF")
    };
    let other = Spec {
        quality: "basic",
        ..Spec::new("example-basic", "example-org/Example-Basic-GGUF")
    };
    let offers = offers_of(&[best, other]);
    let refs = offers.iter().collect::<Vec<_>>();
    let mut fixture = Fixture::new(Some(24), 64);
    fixture.evidence = vec![Evidence {
        backend: BackendKind::LlamaCpp,
        build: tested().to_owned(),
        flavour: String::new(),
        model: refs[0].model_key(),
        tokens_per_second: rate,
        measured_on: "2026-10-12".to_owned(),
        card_mib: Some(24 * GIB),
        gpu_count: Some(1),
        ram_mib: Some(64 * GIB),
    }];
    let recommendation = recommended(&fixture, &refs);
    let general = list(&recommendation, Purpose::General);
    assert_eq!(top(general).id, "example-strong");
    assert!(
        matches!(
            top(general).speed,
            Some(PairSpeed::Measured { tokens_per_second, .. })
                if (tokens_per_second - rate).abs() < f64::EPSILON
        ),
        "the top shows the measured figure, got {:?}",
        top(general).speed
    );
    assert!(!general.alternatives.is_empty());
    assert_eq!(top(general).lead, Some(PairLead::BestButSlow));
}

#[test]
fn a_fast_top_of_several_fits_keeps_the_balanced_lead() {
    let recommendation = recommended(&Fixture::new(Some(24), 64), &shipped_offers());
    let general = list(&recommendation, Purpose::General);
    assert_eq!(
        top(general).speed,
        Some(PairSpeed::Estimated {
            class: SpeedClass::Fast
        })
    );
    assert!(!general.alternatives.is_empty());
    assert_eq!(top(general).lead, Some(PairLead::BestBalance));
}

#[test]
fn a_single_slow_fit_stays_the_only_fit() {
    // The same two models as the too-slow test: the kept one answers at a slow estimate, and a
    // single fit leads as the only fit whatever its speed.
    let slow = Spec {
        size_bytes: 40_000_000_000,
        ..Spec::new("example-slow", "example-org/Example-Slow-GGUF")
    };
    let slower = Spec {
        size_bytes: 30_000_000_000,
        ..Spec::new("example-slower", "example-org/Example-Slower-GGUF")
    };
    let offers = offers_of(&[slow, slower]);
    let refs = offers.iter().collect::<Vec<_>>();
    let recommendation = recommended(&Fixture::new(None, 64), &refs);
    let general = list(&recommendation, Purpose::General);
    assert_eq!(top(general).id, "example-slower");
    assert_eq!(
        top(general).speed,
        Some(PairSpeed::Estimated {
            class: SpeedClass::Slow
        })
    );
    assert_eq!(top(general).lead, Some(PairLead::OnlyFit));
}

#[test]
fn memory_that_was_not_read_is_the_first_cause() {
    let unread = Machine::of(&HardwareInventory::default());
    let recommendation = recommended(&Fixture::on(unread), &llama_cpp_offers());
    for purpose in [Purpose::General, Purpose::Coding] {
        assert_eq!(
            list(&recommendation, purpose).nothing,
            Some(NothingFits::MemoryUnread)
        );
    }
    // Nothing was judged, so nothing is counted as too big for memory nobody read.
    for purpose in [Purpose::General, Purpose::Coding] {
        assert_eq!(list(&recommendation, purpose).left_out, LeftOut::default());
    }
    let machine = recommendation.machine.expect("the machine");
    assert_eq!(machine.judged_on, JudgedOn::Unknown);
}

#[test]
fn a_purpose_no_candidate_lists_has_no_candidates() {
    let general_only = Spec {
        purposes: r#"["general"]"#,
        ..Spec::new("example-general", "example-org/Example-General-GGUF")
    };
    let offers = offers_of(&[general_only]);
    let refs = offers.iter().collect::<Vec<_>>();
    let recommendation = recommended(&Fixture::new(Some(24), 64), &refs);
    assert_eq!(
        list(&recommendation, Purpose::Coding).nothing,
        Some(NothingFits::NoCandidates)
    );
    assert_eq!(
        top(list(&recommendation, Purpose::General)).id,
        "example-general"
    );
}

#[test]
fn the_smallest_candidate_is_named_when_nothing_fits_the_memory() {
    // 7 GiB of system memory, no card: the coding list starts at the Qwen3.5 4B model.
    let recommendation = recommended(&Fixture::new(None, 7), &shipped_offers());
    let coding = list(&recommendation, Purpose::Coding);
    assert_eq!(
        coding.nothing,
        Some(NothingFits::TooSmall {
            label: "Qwen3.5 4B".to_owned(),
            pool: Pool::System,
            needs_mib: judge::demand_mib(shipped_offer("qwen3.5-4b"), Pool::System).expect("need"),
            have_mib: 7 * GIB - 4_096,
        })
    );
    // With a 2 GiB card and no system memory read, the card is the pool: the least demanding model is
    // the smallest one, and it still needs more than the card leaves.
    let inventory = HardwareInventory {
        memory_bytes: None,
        gpu: vec![GpuDevice {
            name: "Example Card".to_owned(),
            memory_mib: Some(2 * GIB),
            driver: None,
            compute_cap: None,
        }],
        ..HardwareInventory::default()
    };
    let card = recommended(&Fixture::on(Machine::of(&inventory)), &shipped_offers());
    let general = list(&card, Purpose::General);
    let Some(NothingFits::TooSmall {
        label,
        pool,
        needs_mib,
        have_mib,
    }) = &general.nothing
    else {
        panic!("too small, got {:?}", general.nothing);
    };
    assert_eq!(label, "Qwen3 0.6B");
    let least = judge::demand_mib(shipped_offer("qwen3-0.6b"), Pool::Card).expect("a demand");
    assert_eq!(
        (*pool, *needs_mib, *have_mib),
        (Pool::Card, least, 2 * GIB - 1_024)
    );
    // With system memory read, the processor is the last place, so it is the pool: the label is the
    // smallest model, not the one with the smallest card part.
    let tight = recommended(&Fixture::new(Some(2), 4), &shipped_offers());
    let Some(NothingFits::TooSmall { label, pool, .. }) = &list(&tight, Purpose::General).nothing
    else {
        panic!("too small");
    };
    assert_eq!((label.as_str(), *pool), ("Qwen3 0.6B", Pool::System));
}

#[test]
fn a_disk_with_less_than_the_margin_left_is_the_cause_and_names_the_best_pair() {
    let mut fixture = Fixture::new(Some(24), 64);
    fixture.free_disk_bytes = Some(1_073_741_824);
    let recommendation = recommended(&fixture, &shipped_offers());
    let general = list(&recommendation, Purpose::General);
    assert!(general.top.is_none());
    // Every pair that fits the memory is counted; the best of them is named.
    assert!(general.left_out.disk_short >= 5);
    let best = shipped_offer("strata-swift-1-5-iq3-s");
    let draft: u64 = (best.prepare.iter())
        .filter_map(|step| step.download_bytes)
        .sum();
    let total = best.total_bytes().expect("a size") + draft;
    assert_eq!(
        general.nothing,
        Some(NothingFits::DiskShort {
            label: best.label.clone(),
            needed_bytes: total + DISK_MARGIN_BYTES,
            free_bytes: 1_073_741_824,
        })
    );
}

#[test]
fn a_disk_that_holds_only_the_small_models_offers_those() {
    let mut fixture = Fixture::new(Some(24), 64);
    // Room for a download of about 7 GB.
    fixture.free_disk_bytes = Some(7_000_000_000 + DISK_MARGIN_BYTES);
    let recommendation = recommended(&fixture, &shipped_offers());
    let general = list(&recommendation, Purpose::General);
    let shown = general.top.iter().chain(&general.alternatives);
    assert!(shown.clone().count() >= 1);
    assert!(
        shown
            .into_iter()
            .all(|pair| pair.download_bytes <= 7_000_000_000)
    );
    assert!(general.left_out.disk_short >= 1);
    assert!(general.nothing.is_none());
}

#[test]
fn a_measured_speed_makes_the_basis_measured_and_an_unmatched_one_does_not() {
    let mut fixture = Fixture::new(Some(24), 64);
    let estimated = recommended(&fixture, &shipped_offers());
    assert_eq!(estimated.basis, PairBasis::Estimated);
    // A llama.cpp pair: the top here is the Strata one, which a figure of this kind does not match.
    let id = "gpt-oss-20b".to_owned();
    fixture.evidence = vec![figure(&id, tested(), 91.0, 24)];
    let measured = recommended(&fixture, &shipped_offers());
    assert_eq!(measured.basis, PairBasis::Measured);
    // The measured pair is shown, with its figure: where it stands follows its speed.
    let general = list(&measured, Purpose::General);
    let shown = general.top.iter().chain(&general.alternatives);
    let pair = shown
        .clone()
        .find(|pair| pair.id == id)
        .expect("the measured pair is shown");
    assert!(matches!(
        pair.speed,
        Some(PairSpeed::Measured { tokens_per_second, .. }) if (tokens_per_second - 91.0).abs() < f64::EPSILON
    ));
    assert!(
        shown
            .filter(|pair| pair.id != id)
            .all(|pair| { !matches!(pair.speed, Some(PairSpeed::Measured { .. })) })
    );
    // A figure from a card three times as large says nothing about this PC.
    fixture.evidence = vec![figure(&id, tested(), 91.0, 72)];
    assert_eq!(
        recommended(&fixture, &shipped_offers()).basis,
        PairBasis::Estimated
    );
}

#[test]
fn the_machine_and_the_lists_are_reported_in_order() {
    let fixture = Fixture::new(Some(24), 64);
    let recommendation = recommended(&fixture, &shipped_offers());
    assert_eq!(
        recommendation
            .lists
            .iter()
            .map(|list| list.purpose)
            .collect::<Vec<_>>(),
        [Purpose::General, Purpose::Coding]
    );
    let machine = recommendation.machine.expect("the machine");
    assert_eq!(machine.judged_on, JudgedOn::Card);
    assert_eq!(
        (machine.card_mib, machine.cards, machine.ram_mib),
        (Some(24 * GIB), 1, Some(64 * GIB))
    );
    assert_eq!(machine.free_disk_bytes, fixture.free_disk_bytes);
}

#[test]
fn an_engine_is_installed_only_in_a_catalog_that_is_there() {
    let support = support_matrix_for(&ProductPlatform::Linux);
    let machine = machine(Some(24), 64);
    let registered = vec![(BackendKind::LlamaCpp, "b1".to_owned())];
    let ranking = rank_engines(&machine, &support, &registered, &[]);
    let installed = |present| {
        engine_facts(&ranking, &registered, &support, present)
            .into_iter()
            .find(|fact| fact.kind == BackendKind::LlamaCpp)
            .expect("llama.cpp")
            .installed
    };
    assert_eq!(installed(true).as_deref(), Some("b1"));
    assert_eq!(installed(false), None);
    // The shipped list is the one the ranking reads.
    assert_eq!(shipped::candidates().len(), 34);
    assert_eq!(llama_cpp_offers().len(), 20);
}

/// The shipped list on a PC of `card_mib` and `ram_mib` with Strata registered, the six shipped
/// measurements as evidence and `commit_free_mib` of free Windows commit.
fn on_swift_pc(card_mib: u64, ram_mib: u64, commit_free_mib: u64) -> PairRecommendation {
    let mut fixture = Fixture::on(machine_mib(card_mib, ram_mib));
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

fn strata_pick(list: &PurposeList) -> Option<&Pair> {
    let group = list.by_engine.iter();
    group
        .filter(|group| group.backend == BackendKind::Strata)
        .map(|group| &group.top)
        .next()
}

#[test]
fn swift_is_the_pick_of_strata_on_the_pc_of_the_native_run_when_the_commit_is_ample() {
    // 32 GB card, about 94 GiB of memory, 90 GiB of free commit: the machine of the native run.
    let recommendation = on_swift_pc(32_607, 95_862, 90 * GIB);
    for purpose in [Purpose::General, Purpose::Coding] {
        let list = list(&recommendation, purpose);
        let pick = strata_pick(list).expect("Strata keeps its group");
        assert_eq!(pick.id, "strata-swift-1-5-iq3-s");
        assert!(pick.cautions.is_empty());
        assert!(matches!(pick.speed, Some(PairSpeed::Measured { .. })));
        println!(
            "SWIFTPROBE top={} alts={:?}",
            top(list).id,
            ids(&list.alternatives)
        );
    }
}

#[test]
fn swift_carries_the_caution_and_stays_the_top_when_the_commit_is_tight() {
    // The free commit of the native run before the start: 75776 MiB against 85248 MiB needed (the charge and the 4 GiB headroom).
    let recommendation = on_swift_pc(32_607, 95_862, 75_776);
    for purpose in [Purpose::General, Purpose::Coding] {
        let list = list(&recommendation, purpose);
        assert_eq!(top(list).id, "strata-swift-1-5-iq3-s");
        let pick = strata_pick(list).expect("Strata keeps its group");
        assert_eq!(pick.id, "strata-swift-1-5-iq3-s");
        assert_eq!(
            pick.cautions,
            [PairCaution::CommitTight {
                needs_mib: 85_248,
                free_mib: 75_776
            }]
        );
        assert!(!ids(&list.alternatives).contains(&"strata-swift-1-5-iq3-s"));
    }
}

#[test]
fn swift_iq3_is_not_offered_below_its_memory_floor_and_compact_fits() {
    // A 16 GB card with 32 GB of memory is under the 62 GB of RAM the engine's own table asks for
    // IQ3_S, and in upstream's 40 GB tier (RAM + VRAM - 5 GB from 38): Swift's IQ2_XS, low-RAM.
    let recommendation = on_swift_pc(16_384, 32_768, 90 * GIB);
    for purpose in [Purpose::General, Purpose::Coding] {
        let list = list(&recommendation, purpose);
        let shown = list
            .top
            .iter()
            .chain(&list.alternatives)
            .chain(&list.manual);
        assert!(
            shown
                .clone()
                .all(|pair| pair.id != "strata-swift-1-5-iq3-s")
        );
        let pick = strata_pick(list).expect("Qwen4 Compact fits this class");
        assert_eq!(pick.id, "qwen4-strata-compact");
        assert!(list.left_out.too_big >= 1);
    }
}

#[test]
fn the_score_gives_full_speed_credit_from_the_smooth_line() {
    use super::rank::score_of;
    use super::types::QualityTier::{Basic, Good, Strong, VeryStrong};
    let context = 32_768;
    assert_eq!(score_of(Good, 12.0, context), score_of(Good, 40.0, context));
    assert!(score_of(Good, 7.0, context) > score_of(Basic, 30.0, context));
    assert!(score_of(Good, 5.0, context) < score_of(Basic, 30.0, context));
    assert!(score_of(VeryStrong, 10.0, context) > score_of(Strong, 30.0, context));
    assert!(score_of(VeryStrong, 8.0, context) < score_of(Strong, 30.0, context));
}

/// A good model that reads a heavy file next to a basic one that is much faster, on a PC without
/// a card: the good one answers slowly, the basic one smoothly.
fn good_against_basic(good_bytes: u64) -> PairRecommendation {
    let better = Spec {
        size_bytes: good_bytes,
        kv_heads: 2,
        purposes: r#"["general"]"#,
        ..Spec::new("example-better", "example-org/Example-Better-GGUF")
    };
    let faster = Spec {
        quality: "basic",
        size_bytes: 1_000_000_000,
        kv_heads: 2,
        purposes: r#"["general"]"#,
        ..Spec::new("example-faster", "example-org/Example-Faster-GGUF")
    };
    let offers = offers_of(&[better, faster]);
    let refs = offers.iter().collect::<Vec<_>>();
    recommend(&Fixture::new(None, 32).world(), &refs)
}

#[test]
fn a_better_pair_at_a_usable_speed_leads_and_the_faster_weaker_one_is_faster() {
    let recommendation = good_against_basic(5_027_783_488);
    let general = list(&recommendation, Purpose::General);
    assert_eq!(top(general).id, "example-better");
    assert_eq!(
        top(general).speed,
        Some(PairSpeed::Estimated {
            class: SpeedClass::Slow
        })
    );
    assert_eq!(top(general).lead, Some(PairLead::BestButSlow));
    let first = &general.alternatives[0];
    assert_eq!(
        (first.id.as_str(), first.role),
        ("example-faster", PairRole::Faster)
    );
}

#[test]
fn below_the_usable_speed_a_better_pair_loses_to_a_faster_one() {
    let recommendation = good_against_basic(10_000_000_000);
    let general = list(&recommendation, Purpose::General);
    assert_eq!(top(general).id, "example-faster");
    let first = &general.alternatives[0];
    assert_eq!(
        (first.id.as_str(), first.role),
        ("example-better", PairRole::BetterAnswers)
    );
}

#[test]
fn a_nested_model_file_is_here_only_when_its_folder_is() {
    let nested = "UD-IQ4_XS/Widget-00001-of-00004.gguf";
    let rows = vec![
        super::synthetic::catalog_row("mine", "acme-lab/widget", nested, true),
        super::synthetic::catalog_row("flat", "acme-lab/widget", "Widget.gguf", true),
    ];
    let here = |repo: &str, file: &str, backend| {
        let mut offer = super::synthetic::shipped_offer("qwen3-8b").clone();
        offer.repo = repo.to_owned();
        offer.file = file.to_owned();
        offer.backend = backend;
        super::world::row_of(&rows, &offer)
    };
    let llama = |file: &str| here("acme-lab/widget", file, BackendKind::LlamaCpp);
    assert_eq!(llama(nested).as_deref(), Some("mine"));
    assert_eq!(llama("Widget.gguf").as_deref(), Some("flat"));
    assert_eq!(llama("UD-Q4/Widget-00001-of-00004.gguf"), None);
    assert_eq!(llama("D-IQ4_XS/Widget-00001-of-00004.gguf"), None);
    assert_eq!(here("other/repo", nested, BackendKind::LlamaCpp), None);
    assert_eq!(
        here("acme-lab/widget", nested, BackendKind::FreeToken),
        None
    );
}
