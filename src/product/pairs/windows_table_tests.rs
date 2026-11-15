//! The recommendation of about thirty Windows PCs, with the sizes Windows reports, on one page: the
//! shipped candidates through the Windows support matrix of a fresh PC (no engine installed), the
//! shipped measurements as evidence. The invariants are the tests; the table is for the maintainer.
//! With `IB_RECOMMENDATION_TABLE` set to a path the test writes the table there as Markdown
//! (`target/agent-logs/build-b/recommendations.md` for build B); its title names the version.
//!
//! Strata's oracle is upstream's tier rule (`setup.py` of the pinned runtime: `MEMORY_TIERS`,
//! `tier_pick`): the first tier whose RAM + VRAM - 5 GiB reaches its floor names the file. A Strata
//! pair is never offered below its tier, and upstream's pick is offered or listed as too large with
//! what it needs.

use super::calibrate::Calibration;
use super::curation::Standing;
use super::judge::{self, Pools};
use super::rank::recommend;
use super::shipped;
use super::synthetic::shipped_offers;
use super::types::{Pair, PairRecommendation, PickBasis, Purpose, PurposeList};
use super::world::{World, engine_facts};
use crate::backend_kind::BackendKind;
use crate::product::engine_recommendation::{Evidence, Machine, recommend as rank_engines};
use crate::product::recipes::{support_matrix_for, tuning};
use crate::product::{GpuDevice, HardwareInventory, ProductPlatform};
use std::collections::BTreeSet;

/// RAM as Windows reports 16, 32, 48, 64 and 96 GiB, MiB.
const RAMS: [u64; 5] = [16_179, 32_563, 48_742, 65_331, 97_894];
/// NVIDIA cards as Windows reports them, MiB, with a name the bandwidth table knows.
const CARDS: [(u64, &str); 5] = [
    (8_188, "NVIDIA GeForce RTX 4060"),
    (12_282, "NVIDIA GeForce RTX 3060"),
    (16_376, "NVIDIA GeForce RTX 4070 Ti SUPER"),
    (24_564, "NVIDIA GeForce RTX 4090"),
    (32_607, "NVIDIA GeForce RTX 5090"),
];
/// The card the shipped measurements were taken on.
const MEASURED_CARD_MIB: u64 = 32_607;
/// Upstream's tiers: (RAM + VRAM - 5 GiB floor, the pair).
const STRATA_TIERS: [(f64, &str); 3] = [
    (62.0, "strata-swift-1-5-iq3-s"),
    (46.0, "strata-swift-1-5-iq3-xxs"),
    (38.0, "strata-swift-1-5-iq2-xs"),
];
/// Upstream's tier pick that the maintainer moved to the warned list (2026-11-14): IQ3_S on a 24
/// GB card with about 48 GiB, which read about 30 GB from the SSD per answer in the emulation.
const DECIDED_WARNED: [(u64, u64, &str); 1] = [(24_564, 48_742, "strata-swift-1-5-iq3-s")];

/// One PC of the table.
struct Pc {
    name: String,
    machine: Machine,
}

fn card(name: &str, mib: u64) -> GpuDevice {
    GpuDevice {
        name: name.to_owned(),
        memory_mib: Some(mib),
        driver: None,
        compute_cap: None,
    }
}

fn pc(name: String, gpu: Vec<GpuDevice>, ram_mib: u64, processor_graphics: bool) -> Pc {
    Pc {
        name,
        machine: Machine::of(&HardwareInventory {
            memory_bytes: Some(ram_mib << 20),
            gpu,
            processor_graphics,
            ..HardwareInventory::default()
        }),
    }
}

fn gib(mib: u64) -> String {
    format!("{:.1}", mib as f64 / 1_024.0)
}

/// Every PC of the table: no card, five NVIDIA cards with five RAM sizes, processor graphics, an
/// AMD card and two cards.
fn pcs() -> Vec<Pc> {
    let mut all: Vec<Pc> = RAMS
        .iter()
        .take(4)
        .map(|ram| pc(format!("no card / {} GiB", gib(*ram)), vec![], *ram, false))
        .collect();
    for (mib, name) in CARDS {
        for ram in RAMS {
            let label = format!(
                "{} {} MiB / {} GiB",
                name.trim_start_matches("NVIDIA GeForce "),
                mib,
                gib(ram)
            );
            all.push(pc(label, vec![card(name, mib)], ram, false));
        }
    }
    let graphics = card("Intel(R) Arc(TM) Graphics", 16_384);
    all.push(pc(
        "processor graphics / 31.8 GiB".to_owned(),
        vec![graphics],
        RAMS[1],
        true,
    ));
    let amd = card("AMD Radeon RX 7900 XTX", 24_560);
    all.push(pc(
        "AMD RX 7900 XTX 24560 MiB / 63.8 GiB".to_owned(),
        vec![amd],
        RAMS[3],
        false,
    ));
    let two = vec![
        card("NVIDIA GeForce RTX 3090", 24_576),
        card("NVIDIA GeForce RTX 3090", 24_576),
    ];
    all.push(pc(
        "2x RTX 3090 24576 MiB / 63.8 GiB".to_owned(),
        two,
        RAMS[3],
        false,
    ));
    all
}

fn evidence() -> Vec<Evidence> {
    shipped::MEASURED
        .iter()
        .filter_map(|text| tuning::parse(text).ok())
        .filter_map(|recipe| Evidence::of(&recipe))
        .collect()
}

/// The recommendation on a fresh Windows PC: nothing installed, every route of the matrix.
fn on_windows(machine: &Machine, evidence: &[Evidence]) -> PairRecommendation {
    let support = support_matrix_for(&ProductPlatform::Windows);
    let ranking = rank_engines(machine, &support, &[], evidence);
    let mut world = World {
        machine,
        pools: Pools::of(machine),
        engines: engine_facts(&ranking, &[], &support, true),
        models: &[],
        free_disk_bytes: Some(2_048 << 30),
        models_dir: None,
        staging_dir: None,
        evidence,
        calibration: Calibration::default(),
    };
    world.calibrate(&shipped_offers());
    recommend(&world, &shipped_offers())
}

fn list(recommendation: &PairRecommendation, purpose: Purpose) -> &PurposeList {
    recommendation
        .lists
        .iter()
        .find(|list| list.purpose == purpose)
        .expect("a list per purpose")
}

/// Every pair the list shows as fitting: its top, its alternatives and each engine's group.
fn shown(list: &PurposeList) -> Vec<&Pair> {
    let groups = (list.by_engine.iter())
        .flat_map(|group| std::iter::once(&group.top).chain(&group.alternatives));
    list.top
        .iter()
        .chain(&list.alternatives)
        .chain(groups)
        .collect()
}

fn ids(list: &PurposeList) -> BTreeSet<String> {
    shown(list).iter().map(|pair| pair.id.clone()).collect()
}

/// Upstream's Strata pick for a PC, by `tier_pick`: `None` below the lowest tier or without a card.
fn upstream_pick(machine: &Machine) -> Option<&'static str> {
    let card = machine.largest_card_mib()?;
    let total = (card + machine.ram_mib?) as f64 / 1_024.0 - 5.0;
    STRATA_TIERS
        .iter()
        .find(|(floor, _)| total >= *floor)
        .map(|(_, id)| *id)
}

fn tier_of(id: &str) -> Option<f64> {
    STRATA_TIERS
        .iter()
        .find(|(_, tier_id)| *tier_id == id)
        .map(|(floor, _)| *floor)
}

/// The words of one pair for the table: id, role, basis, placement.
fn words(pair: &Pair) -> String {
    let place = pair.placement.as_ref().map_or(String::new(), |p| {
        let mib = |value: Option<u64>| value.map_or("-".to_owned(), gib);
        let low = if p.low_ram { " low-RAM" } else { "" };
        format!(
            " [{:?} card {} RAM {} ctx {}{low}]",
            p.kind,
            mib(p.card_mib),
            mib(p.ram_mib),
            p.context
        )
    });
    format!("{} ({:?}, {:?}){place}", pair.id, pair.role, pair.basis)
}

/// What each engine of the matrix shows on a PC: its pick, or why it has none.
fn engine_cells(recommendation: &PairRecommendation, machine: &Machine) -> Vec<String> {
    let support = support_matrix_for(&ProductPlatform::Windows);
    let ranking = rank_engines(machine, &support, &[], &evidence());
    let general = list(recommendation, Purpose::General);
    ranking
        .engines
        .iter()
        .map(|rank| {
            let backend = rank.backend;
            let cell = engine_reason(general, backend, rank.route.is_available());
            format!("{}: {cell}", backend.as_str())
        })
        .collect()
}

/// The pick of `backend` in `general`, or the reason it has none; `None` stands for no reason.
fn engine_reason(general: &PurposeList, backend: BackendKind, available: bool) -> String {
    if let Some(group) = general
        .by_engine
        .iter()
        .find(|group| group.backend == backend)
    {
        return group.top.id.clone();
    }
    if !available {
        return "cannot run on this PC (engine route unavailable)".to_owned();
    }
    let too_big: Vec<&str> = (general.too_big.iter())
        .filter(|pair| pair.backend == backend)
        .map(|pair| pair.id.as_str())
        .collect();
    if !too_big.is_empty() {
        return format!("too large here: {}", too_big.join(", "));
    }
    if general.manual.iter().any(|pair| pair.backend == backend) {
        return "set up by hand".to_owned();
    }
    let any_pair = shipped_offers()
        .iter()
        .any(|offer| offer.backend == backend);
    if any_pair {
        "only a legacy pair, hidden while a current one fits".to_owned()
    } else {
        "no model by button (own model needed)".to_owned()
    }
}

fn row(pc: &Pc, recommendation: &PairRecommendation) -> String {
    let general = list(recommendation, Purpose::General);
    let coding = list(recommendation, Purpose::Coding);
    let top = |list: &PurposeList| {
        list.top
            .as_ref()
            .map_or_else(|| format!("none ({:?})", list.nothing), words)
    };
    let alternatives: Vec<String> = general.alternatives.iter().map(words).collect();
    let warned: Vec<String> = (general.too_big.iter())
        .map(|pair| {
            format!(
                "{} (needs RAM {} card {})",
                pair.id,
                pair.needs_ram_mib.map_or("-".into(), gib),
                pair.needs_card_mib.map_or("-".into(), gib)
            )
        })
        .collect();
    let upstream = upstream_pick(&pc.machine).map_or("-".to_owned(), |pick| {
        let offered = shown(general).iter().any(|pair| pair.id == pick);
        let warned = general.too_big.iter().any(|pair| pair.id == pick);
        let how = if offered {
            "offered"
        } else if warned {
            "warned here"
        } else {
            "not listed"
        };
        format!("{pick} ({how})")
    });
    format!(
        "| {} | {} | {} | {} | {} | {} | {} |\n",
        pc.name,
        top(general),
        top(coding),
        alternatives.join("<br>"),
        engine_cells(recommendation, &pc.machine).join("<br>"),
        warned.join("<br>"),
        upstream,
    )
}

fn table(results: &[(Pc, PairRecommendation)]) -> String {
    // The title names the version the table was generated from: the table of one build is
    // compared with the next one's.
    let mut out = format!(
        "# Recommendation on Windows PCs ({})\n\n",
        env!("CARGO_PKG_VERSION")
    );
    out.push_str(
        "Generated by `product::pairs::windows_table_tests` from the shipped candidates, the Windows support matrix of a fresh PC (no engine installed) and the shipped measurements (all of one RTX 5090 with about 94 GiB). Sizes are those Windows reports. Basis: `Measured` = measured on this rig, `Curated` = maintainer's statement, `Estimated` = neither. GiB figures are the placement's card and RAM.\n\n| PC | Top · Alltag | Top · Programmieren | Alternatives (Alltag) | Engines | Warned (too large, Alltag) | Upstream Strata tier pick |\n| --- | --- | --- | --- | --- | --- | --- |\n",
    );
    for (pc, recommendation) in results {
        out.push_str(&row(pc, recommendation));
    }
    out
}

fn all() -> Vec<(Pc, PairRecommendation)> {
    let evidence = evidence();
    pcs()
        .into_iter()
        .map(|pc| {
            let recommendation = on_windows(&pc.machine, &evidence);
            (pc, recommendation)
        })
        .collect()
}

#[test]
fn every_windows_pc_gets_a_pick_or_a_stated_reason_and_the_table_is_written() {
    let results = all();
    assert!(results.len() >= 24);
    for (pc, recommendation) in &results {
        for list in &recommendation.lists {
            assert_eq!(
                list.top.is_none(),
                list.nothing.is_some(),
                "{} {:?}",
                pc.name,
                list.purpose
            );
        }
    }
    let markdown = table(&results);
    if let Ok(path) = std::env::var("IB_RECOMMENDATION_TABLE") {
        let path = std::path::PathBuf::from(path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("the table's folder");
        }
        std::fs::write(&path, &markdown).expect("the table is written");
    }
}

#[test]
fn more_memory_never_removes_a_pick() {
    let offers = shipped_offers();
    let card_steps = std::iter::once(0).chain(CARDS.iter().map(|(mib, _)| *mib));
    for card in card_steps {
        for pair in RAMS.windows(2) {
            let pools = |ram: u64| Pools::of(&super::synthetic::machine_mib(card, ram));
            let (less, more) = (pools(pair[0]), pools(pair[1]));
            for offer in &offers {
                let fits_less = judge::place(offer, &less).is_some();
                assert!(
                    !fits_less || judge::place(offer, &more).is_some(),
                    "{} on {card} MiB: {} -> {} MiB of RAM",
                    offer.id,
                    pair[0],
                    pair[1]
                );
            }
        }
    }
    let results = all();
    for window in results.windows(2) {
        let [(small, less), (large, more)] = window else {
            continue;
        };
        let same_card = small.machine.largest_card_mib() == large.machine.largest_card_mib();
        let grows = small.machine.ram_mib < large.machine.ram_mib;
        if same_card && grows && small.machine.cards.len() == large.machine.cards.len() {
            for purpose in [Purpose::General, Purpose::Coding] {
                let had = list(less, purpose).top.is_some();
                assert!(
                    !had || list(more, purpose).top.is_some(),
                    "{} -> {}",
                    small.name,
                    large.name
                );
            }
        }
    }
}

#[test]
fn a_basis_is_measured_only_on_the_measured_card_and_curated_only_where_the_maintainer_said_so() {
    let offers = shipped_offers();
    for (pc, recommendation) in all() {
        let pools = Pools::of(&pc.machine);
        let pairs = recommendation.lists.iter().flat_map(shown);
        for pair in pairs {
            let measured_card = pc.machine.largest_card_mib() == Some(MEASURED_CARD_MIB);
            let ok_measured = pair.basis != PickBasis::Measured || measured_card;
            assert!(
                ok_measured,
                "{}: {} measured off the class",
                pc.name, pair.id
            );
            let stated = (offers.iter())
                .filter(|offer| offer.id == pair.id)
                .any(|offer| offer.curation.applying(&pools).any(|c| c.maintainer));
            let ok_curated = pair.basis != PickBasis::Curated || stated;
            assert!(
                ok_curated,
                "{}: {} reads as the maintainer's",
                pc.name, pair.id
            );
        }
    }
}

#[test]
fn no_engine_is_missing_without_a_reason() {
    for (pc, recommendation) in all() {
        for cell in engine_cells(&recommendation, &pc.machine) {
            assert!(!cell.ends_with(": "), "{}: {cell}", pc.name);
        }
        // An engine with a current pair that fits is listed with it.
        let general = list(&recommendation, Purpose::General);
        let grouped: Vec<BackendKind> = general
            .by_engine
            .iter()
            .map(|group| group.backend)
            .collect();
        for pair in shown(general) {
            assert!(
                grouped.contains(&pair.backend),
                "{}: {} has no group",
                pc.name,
                pair.id
            );
        }
    }
}

#[test]
fn strata_s_offer_follows_upstream_s_tier_rule() {
    let offers = shipped_offers();
    let legacy = |id: &str| {
        offers
            .iter()
            .any(|offer| offer.id == id && offer.curation.standing == Standing::Legacy)
    };
    for (pc, recommendation) in all() {
        let nvidia = pc.machine.cards.len() == 1 && pc.name.contains("RTX");
        let general = list(&recommendation, Purpose::General);
        let offered = ids(general);
        let total = pc.machine.largest_card_mib().unwrap_or(0) + pc.machine.ram_mib.unwrap_or(0);
        let reach = total as f64 / 1_024.0 - 5.0;
        for id in offered.iter().filter(|id| tier_of(id).is_some()) {
            let tier = tier_of(id).unwrap_or(f64::MAX);
            assert!(
                reach >= tier,
                "{}: {id} offered below upstream's tier ({reach:.1} < {tier})",
                pc.name
            );
        }
        let Some(pick) = upstream_pick(&pc.machine).filter(|_| nvidia) else {
            continue;
        };
        if offered.contains(pick) || legacy(pick) {
            continue;
        }
        // Not offered: listed as too large with what it needs. Below upstream's resident line its
        // low-RAM mode would read the experts from the SSD for every token (plain mmap), which the
        // judge does not offer; IQ3_S on 24 GB / 48 GiB is the maintainer's decision.
        let warned = general.too_big.iter().find(|pair| pair.id == pick);
        let short = warned.is_some_and(|pair| {
            pair.needs_ram_mib
                .is_some_and(|need| Some(need) > pc.machine.ram_mib)
                || pair
                    .needs_card_mib
                    .is_some_and(|need| Some(need) > pc.machine.largest_card_mib())
        });
        let decided = DECIDED_WARNED.iter().any(|(card, ram, id)| {
            Some(*card) == pc.machine.largest_card_mib()
                && Some(*ram) == pc.machine.ram_mib
                && *id == pick
        });
        assert!(
            short || (warned.is_some() && decided),
            "{}: upstream picks {pick}; offered {offered:?}",
            pc.name
        );
    }
}

/// On a PC without an NVIDIA card only llama.cpp is offered: every other engine's Windows install
/// is a CUDA build (FreeToken's asks for an NVIDIA card although it runs without one elsewhere).
#[test]
fn a_pc_without_an_nvidia_card_is_offered_llama_cpp_alone() {
    for (pc, recommendation) in all() {
        if pc.name.contains("RTX") {
            continue;
        }
        for list in &recommendation.lists {
            for pair in shown(list) {
                assert_eq!(
                    pair.backend,
                    BackendKind::LlamaCpp,
                    "{}: {}",
                    pc.name,
                    pair.id
                );
            }
        }
    }
}

/// The table's title names the version it was generated from, never a build letter of the past.
#[test]
fn the_table_names_the_version_it_was_generated_from() {
    let title = table(&[]);
    let first = title.lines().next().unwrap_or_default();
    assert_eq!(
        first,
        format!(
            "# Recommendation on Windows PCs ({})",
            env!("CARGO_PKG_VERSION")
        )
    );
    assert!(!title.contains("build A"), "{first}");
}
