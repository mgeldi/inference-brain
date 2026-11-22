//! The ranking over synthetic machines and synthetic evidence: an NVIDIA card on Linux and on
//! Windows, an AMD card, no card, a Mac, and the measurements that change the order (a faster
//! engine inside the slots the compared engines hold, a build the person does not get, hardware
//! that is not comparable, an engine that cannot run here).

use super::evidence::Evidence;
use super::machine::Machine;
use super::rank::recommend;
use super::synthetic::{figure, machine, on_model};
use super::types::{EngineRank, EngineRanking, InstallRoute, RankingBasis, Reason, Unavailable};
use crate::backend_kind::{BackendKind, GpuVendor};
use crate::product::ProductPlatform;
use crate::product::recipes::{support_matrix_for, tested_version};

const OTHER_MODEL: &str = "example-org/Another/Another-Q4_K_M.gguf";

/// The build of llama.cpp the person gets: the pin of its recipe, read from the recipe. The figures
/// of that build are the figures that speak for the engine, so they are never written here.
fn installed() -> &'static str {
    tested_version(BackendKind::LlamaCpp, &ProductPlatform::Linux).expect("llama.cpp has a pin")
}

/// A PC with one NVIDIA card of 24 GiB, named as the one card NInfer is built for (`ninfer_card`),
/// so that every NVIDIA engine is offered; `ninfer_is_offered_to_an_rtx_5090_and_to_no_other_card`
/// is the test of the other cards.
fn nvidia_24gb(ram_gib: u64) -> Machine {
    let mut pc = machine(Some(GpuVendor::Nvidia), 24_576, ram_gib);
    pc.cards[0].name = "NVIDIA GeForce RTX 5090".to_owned();
    pc
}

fn rank(machine: &Machine, platform: &ProductPlatform, evidence: &[Evidence]) -> EngineRanking {
    recommend(machine, &support_matrix_for(platform), &[], evidence)
}

fn linux(evidence: &[Evidence]) -> EngineRanking {
    rank(&nvidia_24gb(64), &ProductPlatform::Linux, evidence)
}

fn names(ranking: &EngineRanking) -> Vec<&str> {
    ranking
        .engines
        .iter()
        .map(|engine| engine.backend.as_str())
        .collect()
}

fn engine<'a>(ranking: &'a EngineRanking, backend: &str) -> &'a EngineRank {
    ranking
        .engines
        .iter()
        .find(|engine| engine.backend.as_str() == backend)
        .unwrap_or_else(|| panic!("no engine {backend}"))
}

fn fastest(build: &str, tokens_per_second: f64) -> Reason {
    Reason::MeasuredFastest {
        build: build.to_owned(),
        tokens_per_second,
        build_differs: false,
    }
}

const DECLARED_ON_NVIDIA: [&str; 8] = [
    "strata",
    "polystrata",
    "edge0",
    // Basalt offloads experts too, on its one card architecture and with a model format of its own.
    "basalt",
    "ninfer",
    "llama-cpp",
    "vllm",
    "freetoken",
];

#[test]
fn an_nvidia_card_with_the_memory_to_hold_experts_puts_the_specialised_engines_first() {
    let ranking = linux(&[]);
    assert_eq!(names(&ranking), DECLARED_ON_NVIDIA);
    assert_eq!(ranking.basis, RankingBasis::Declared);
    let strata = engine(&ranking, "strata");
    assert!(strata.recommended);
    assert_eq!(strata.place, 1);
    assert_eq!(
        strata.route,
        InstallRoute::Automatic,
        "the Linux recipe installs it"
    );
    assert_eq!(
        engine(&ranking, "polystrata").route,
        InstallRoute::Automatic,
        "the Linux recipe builds it"
    );
    assert_eq!(strata.reasons, [Reason::MoeOffload]);
    assert_eq!(strata.cautions, [Reason::PreparedModels]);
    assert_eq!(
        ranking
            .engines
            .iter()
            .filter(|rank| rank.recommended)
            .count(),
        1
    );
}

#[test]
fn a_reason_is_a_strength_or_a_measurement_and_a_caution_is_kept_apart() {
    let ranking = linux(&[]);
    let codes = |backend: &str| {
        let rank = engine(&ranking, backend);
        (rank.reasons.clone(), rank.cautions.clone())
    };
    assert_eq!(codes("llama-cpp"), (vec![Reason::ReadsMostModels], vec![]));
    assert_eq!(
        codes("ninfer"),
        (vec![Reason::SingleCard], vec![Reason::OwnModelFormat])
    );
    assert_eq!(
        codes("vllm"),
        (vec![Reason::ManyRequests], vec![Reason::OwnModelFormat])
    );
    assert_eq!(
        codes("polystrata"),
        (vec![Reason::MoeOffload], vec![Reason::PreparedModels])
    );
    assert_eq!(
        codes("basalt"),
        (vec![Reason::MoeOffload], vec![Reason::OwnModelFormat]),
        "the pack format is the caution, the offload the strength"
    );
    // No engine says "uses the graphics card": it tells one card from another nothing.
    for rank in &ranking.engines {
        assert!(!format!("{:?}", rank.reasons).contains("UsesGpu"));
    }
}

#[test]
fn every_engine_is_listed_with_the_way_it_gets_onto_the_pc() {
    let ranking = linux(&[]);
    assert_eq!(ranking.engines.len(), BackendKind::ALL.len());
    assert_eq!(engine(&ranking, "llama-cpp").route, InstallRoute::Automatic);
    assert_eq!(engine(&ranking, "vllm").route, InstallRoute::Automatic);
    assert_eq!(engine(&ranking, "freetoken").route, InstallRoute::Automatic);
    // The three that no maker publishes a Linux binary for are built on the PC from a pinned source.
    assert_eq!(engine(&ranking, "ninfer").route, InstallRoute::Automatic);
    assert_eq!(
        engine(&ranking, "polystrata").route,
        InstallRoute::Automatic
    );
    assert_eq!(engine(&ranking, "edge0").route, InstallRoute::Automatic);
    // Basalt's maker publishes a binary for both systems, so it is installed, not built.
    assert_eq!(engine(&ranking, "basalt").route, InstallRoute::Automatic);
    let places = ranking
        .engines
        .iter()
        .map(|engine| engine.place)
        .collect::<Vec<_>>();
    assert_eq!(places, [1, 2, 3, 4, 5, 6, 7, 8]);
}

#[test]
fn too_little_system_memory_takes_the_offload_engines_off_the_top_and_says_why() {
    // 32 GiB of system memory beside a 24 GiB card is less than twice the card.
    let ranking = rank(&nvidia_24gb(32), &ProductPlatform::Linux, &[]);
    assert_eq!(
        names(&ranking),
        [
            "ninfer",
            "llama-cpp",
            "vllm",
            "freetoken",
            "strata",
            "polystrata",
            "edge0",
            "basalt"
        ]
    );
    let strata = engine(&ranking, "strata");
    assert!(strata.reasons.is_empty());
    assert_eq!(
        strata.cautions,
        [Reason::MoeNeedsMemory, Reason::PreparedModels]
    );
    assert!(engine(&ranking, "ninfer").recommended);
}

#[test]
fn an_amd_card_leaves_the_nvidia_engines_unavailable_and_llama_cpp_on_top() {
    let amd = machine(Some(GpuVendor::Amd), 24_576, 64);
    let ranking = rank(&amd, &ProductPlatform::Linux, &[]);
    assert_eq!(names(&ranking)[0], "llama-cpp");
    assert!(engine(&ranking, "llama-cpp").recommended);
    assert!(engine(&ranking, "llama-cpp").cautions.is_empty());
    let needs_nvidia = InstallRoute::Unavailable(Unavailable::NeedsGpu {
        vendors: vec![GpuVendor::Nvidia],
    });
    for backend in ["vllm", "ninfer", "strata", "polystrata", "basalt"] {
        let rank = engine(&ranking, backend);
        assert_eq!(rank.route, needs_nvidia, "{backend}");
        assert!(
            rank.reasons.is_empty() && rank.cautions.is_empty(),
            "{backend}"
        );
        assert!(!rank.recommended, "{backend}");
    }
    // FreeToken runs on the processor: its acceleration is NVIDIA's, and this PC has an AMD card.
    let freetoken = engine(&ranking, "freetoken");
    assert!(freetoken.route.is_available());
    assert_eq!(
        freetoken.cautions,
        [Reason::RunsOnProcessor, Reason::OwnModelFormat]
    );
    let usable = ranking
        .engines
        .iter()
        .map(|engine| engine.route.is_available())
        .collect::<Vec<_>>();
    assert_eq!(
        usable,
        [true, true, false, false, false, false, false, false]
    );
}

#[test]
fn a_pc_without_a_card_recommends_the_engine_that_runs_on_the_processor() {
    let ranking = rank(&machine(None, 0, 16), &ProductPlatform::Linux, &[]);
    assert_eq!(names(&ranking)[..2], ["llama-cpp", "freetoken"]);
    let llama = engine(&ranking, "llama-cpp");
    assert!(llama.recommended);
    assert_eq!(llama.reasons, [Reason::ReadsMostModels]);
    // The product found no card: it says so, and does not say what the PC does not have.
    assert_eq!(llama.cautions, [Reason::NoGpuFound]);
    assert!(!engine(&ranking, "strata").route.is_available());
}

#[test]
fn on_windows_vllm_and_freetoken_are_automatic_and_ninfer_needs_a_5090() {
    let mut machine = nvidia_24gb(64);
    machine.cards[0].name = "Example Card".to_owned();
    let ranking = rank(&machine, &ProductPlatform::Windows, &[]);
    assert_eq!(engine(&ranking, "vllm").route, InstallRoute::Automatic);
    assert_eq!(engine(&ranking, "llama-cpp").route, InstallRoute::Automatic);
    assert_eq!(engine(&ranking, "strata").route, InstallRoute::Automatic);
    assert_eq!(engine(&ranking, "freetoken").route, InstallRoute::Automatic);
    assert_eq!(
        engine(&ranking, "polystrata").route,
        InstallRoute::Automatic
    );
    assert!(!engine(&ranking, "ninfer").route.is_available());
    machine.cards[0].name = "NVIDIA GeForce RTX 5090".into();
    let ranking = rank(&machine, &ProductPlatform::Windows, &[]);
    assert_eq!(engine(&ranking, "ninfer").route, InstallRoute::Automatic);
}

#[test]
fn ninfer_is_offered_to_an_rtx_5090_and_to_no_other_card() {
    // Its source is compiled for `sm_120a`: the one button must not offer it where its recipe refuses.
    for platform in [ProductPlatform::Linux, ProductPlatform::Windows] {
        let ranking = rank(&nvidia_24gb(64), &platform, &[]);
        assert_eq!(engine(&ranking, "ninfer").route, InstallRoute::Automatic);
        let mut other = nvidia_24gb(64);
        other.cards[0].name = "NVIDIA GeForce RTX 5080".to_owned();
        let ranking = rank(&other, &platform, &[]);
        assert_eq!(
            engine(&ranking, "ninfer").route,
            InstallRoute::Unavailable(Unavailable::NeedsGpu {
                vendors: vec![GpuVendor::Nvidia]
            }),
            "{platform:?}"
        );
        assert!(
            engine(&ranking, "polystrata").route == InstallRoute::Automatic,
            "{platform:?}: the other engines are not held to that card"
        );
    }
}

#[test]
fn windows_with_32_gib_vram_and_64_gib_ram_recommends_strata_and_distinguishes_unknown_ram() {
    let mut machine = machine(Some(GpuVendor::Nvidia), 32_768, 64);
    let ranking = rank(&machine, &ProductPlatform::Windows, &[]);
    assert!(engine(&ranking, "strata").recommended);
    assert_eq!(engine(&ranking, "strata").route, InstallRoute::Automatic);

    machine.ram_mib = None;
    let ranking = rank(&machine, &ProductPlatform::Windows, &[]);
    let cautions = &engine(&ranking, "strata").cautions;
    assert!(cautions.contains(&Reason::MoeMemoryUnknown));
    assert!(!cautions.contains(&Reason::MoeNeedsMemory));
}

#[test]
fn a_system_the_product_does_not_run_on_has_no_recommendation() {
    let mac = machine(Some(GpuVendor::Apple), 16_384, 32);
    let ranking = rank(&mac, &ProductPlatform::Other, &[]);
    assert_eq!(ranking.engines.len(), BackendKind::ALL.len());
    assert!(ranking.engines.iter().all(|engine| !engine.recommended));
    assert!(
        ranking
            .engines
            .iter()
            .all(|engine| { engine.route == InstallRoute::Unavailable(Unavailable::Platform) })
    );
}

// --- measurements ---------------------------------------------------------------------------------

#[test]
fn a_measurement_reorders_only_the_engines_it_compared_inside_the_slots_they_held() {
    // llama.cpp and vLLM were measured against each other and vLLM was faster: they trade places.
    // Strata, PolyStrata and NInfer, which nobody compared with them, keep theirs.
    let evidence = [
        figure(BackendKind::LlamaCpp, installed(), 60.0),
        figure(BackendKind::Vllm, "0.29.0", 90.0),
    ];
    let ranking = linux(&evidence);
    assert_eq!(ranking.basis, RankingBasis::Measured);
    assert_eq!(
        names(&ranking),
        [
            "strata",
            "polystrata",
            "edge0",
            "basalt",
            "ninfer",
            "vllm",
            "llama-cpp",
            "freetoken"
        ]
    );
    assert!(engine(&ranking, "strata").recommended);
    assert_eq!(engine(&ranking, "vllm").reasons[0], fastest("0.29.0", 90.0));
}

#[test]
fn a_measurement_of_two_general_engines_does_not_take_strata_off_the_top() {
    // The case of the first version: llama.cpp 60 and FreeToken 30, nobody measured Strata.
    let evidence = [
        figure(BackendKind::LlamaCpp, installed(), 60.0),
        figure(BackendKind::FreeToken, "0.1.3", 30.0),
    ];
    let ranking = linux(&evidence);
    assert_eq!(names(&ranking), DECLARED_ON_NVIDIA);
    assert!(engine(&ranking, "strata").recommended);
    assert_eq!(ranking.basis, RankingBasis::Measured);
}

#[test]
fn two_groups_that_share_no_model_do_not_mix_their_shares() {
    // Strata 100 and llama.cpp 90 on one model, FreeToken 30 and vLLM 10 on another. FreeToken has a
    // share of 1.0 in its group and llama.cpp 0.9 in its own: FreeToken is not above llama.cpp.
    let evidence = [
        figure(BackendKind::Strata, "0.1.43", 100.0),
        figure(BackendKind::LlamaCpp, installed(), 90.0),
        on_model(OTHER_MODEL, figure(BackendKind::FreeToken, "0.1.3", 30.0)),
        on_model(OTHER_MODEL, figure(BackendKind::Vllm, "0.29.0", 10.0)),
    ];
    let ranking = linux(&evidence);
    assert_eq!(
        names(&ranking),
        [
            "strata",
            "polystrata",
            "edge0",
            "basalt",
            "ninfer",
            "llama-cpp",
            "freetoken",
            "vllm"
        ]
    );
}

#[test]
fn a_measurement_that_puts_llama_cpp_ahead_of_strata_trades_their_slots_only() {
    // Both figures are of the build each engine's recipe installs (Strata 0.1.65, llama.cpp b12359).
    let evidence = [
        figure(BackendKind::Strata, "0.1.65", 40.0),
        figure(BackendKind::LlamaCpp, installed(), 60.0),
    ];
    let ranking = linux(&evidence);
    assert_eq!(
        names(&ranking),
        [
            "llama-cpp",
            "polystrata",
            "edge0",
            "basalt",
            "ninfer",
            "strata",
            "vllm",
            "freetoken"
        ]
    );
    assert!(engine(&ranking, "llama-cpp").recommended);
    assert_eq!(
        engine(&ranking, "strata").reasons[0],
        Reason::MeasuredSlower {
            build: "0.1.65".to_owned(),
            tokens_per_second: 40.0,
            fastest: BackendKind::LlamaCpp,
            build_differs: false
        }
    );
}

#[test]
fn the_build_the_product_installs_speaks_for_an_engine_not_a_newer_one_it_does_not_install() {
    // The product installs llama.cpp b11960. A figure for b12000 exists and is faster, but the
    // person would get b11960, which was measured slower than Strata.
    let evidence = [
        figure(BackendKind::Strata, "0.1.43", 100.0),
        figure(BackendKind::LlamaCpp, installed(), 60.0),
        figure(BackendKind::LlamaCpp, "b12000", 130.0),
    ];
    let ranking = linux(&evidence);
    assert_eq!(names(&ranking)[0], "strata");
    assert_eq!(
        engine(&ranking, "llama-cpp").reasons[0],
        Reason::MeasuredSlower {
            build: installed().to_owned(),
            tokens_per_second: 60.0,
            fastest: BackendKind::Strata,
            build_differs: false
        }
    );
}

#[test]
fn a_registered_build_speaks_for_the_engine_and_a_newer_registered_build_changes_the_order() {
    let evidence = [
        figure(BackendKind::Strata, "0.1.43", 100.0),
        figure(BackendKind::LlamaCpp, installed(), 60.0),
        figure(BackendKind::LlamaCpp, "b12000", 130.0),
    ];
    let support = support_matrix_for(&ProductPlatform::Linux);
    let rank_with = |version: &str| {
        let registered = [(BackendKind::LlamaCpp, version.to_owned())];
        recommend(&nvidia_24gb(64), &support, &registered, &evidence)
    };
    assert_eq!(names(&rank_with(installed()))[0], "strata");
    let updated = rank_with("b12000");
    assert_eq!(names(&updated)[0], "llama-cpp");
    assert_eq!(
        engine(&updated, "llama-cpp").reasons[0],
        fastest("b12000", 130.0)
    );
}

#[test]
fn a_figure_for_a_build_the_person_does_not_get_is_used_when_there_is_no_other_and_says_so() {
    // Only b12000 was measured; the product installs b11960.
    let evidence = [
        figure(BackendKind::Strata, "0.1.43", 100.0),
        figure(BackendKind::LlamaCpp, "b12000", 130.0),
    ];
    let ranking = linux(&evidence);
    assert_eq!(names(&ranking)[0], "llama-cpp");
    assert_eq!(
        engine(&ranking, "llama-cpp").reasons[0],
        Reason::MeasuredFastest {
            build: "b12000".to_owned(),
            tokens_per_second: 130.0,
            build_differs: true
        }
    );
}

#[test]
fn builds_with_names_that_are_not_versions_are_ordered_by_the_day_of_the_measurement() {
    let mut older = figure(BackendKind::LlamaCpp, "a3f9c12", 50.0);
    older.measured_on = "2026-10-01".to_owned();
    let mut newer = figure(BackendKind::LlamaCpp, "0b8e1d4", 90.0);
    newer.measured_on = "2026-10-02".to_owned();
    let ranking = linux(&[figure(BackendKind::Strata, "0.1.43", 100.0), older, newer]);
    assert_eq!(
        engine(&ranking, "llama-cpp").reasons[0],
        Reason::MeasuredSlower {
            build: "0b8e1d4".to_owned(),
            tokens_per_second: 90.0,
            fastest: BackendKind::Strata,
            build_differs: true
        }
    );
}

#[test]
fn the_median_of_a_build_speaks_not_its_best_run() {
    // Three runs of one build: 60, 62 and an outlier of 140. Strata at 100 is faster than 62.
    let runs = [60.0, 140.0, 62.0].map(|rate| figure(BackendKind::LlamaCpp, installed(), rate));
    let mut evidence = runs.to_vec();
    evidence.push(figure(BackendKind::Strata, "0.1.43", 100.0));
    let ranking = linux(&evidence);
    assert_eq!(names(&ranking)[0], "strata");
    assert_eq!(
        engine(&ranking, "llama-cpp").reasons[0],
        Reason::MeasuredSlower {
            build: installed().to_owned(),
            tokens_per_second: 62.0,
            fastest: BackendKind::Strata,
            build_differs: false
        }
    );
}

#[test]
fn the_figure_shown_is_the_one_of_the_comparison_the_reason_states() {
    // On one model llama.cpp is slower than Strata, on another it is faster; its mean share is the
    // higher, so it leads. The reason names the model it lost on and shows the figure of that model.
    let evidence = [
        figure(BackendKind::Strata, "0.1.43", 100.0),
        figure(BackendKind::LlamaCpp, installed(), 60.0),
        on_model(OTHER_MODEL, figure(BackendKind::Strata, "0.1.43", 30.0)),
        on_model(
            OTHER_MODEL,
            figure(BackendKind::LlamaCpp, installed(), 90.0),
        ),
    ];
    let ranking = linux(&evidence);
    assert_eq!(names(&ranking)[0], "llama-cpp");
    assert_eq!(
        engine(&ranking, "llama-cpp").reasons[0],
        Reason::MeasuredSlower {
            build: installed().to_owned(),
            tokens_per_second: 60.0,
            fastest: BackendKind::Strata,
            build_differs: false
        }
    );
}

#[test]
fn the_best_flavour_that_runs_here_speaks_and_a_processor_only_build_does_not_count() {
    let mut vulkan = figure(BackendKind::LlamaCpp, installed(), 60.0);
    vulkan.flavour = "vulkan".to_owned();
    let mut cpu = figure(BackendKind::LlamaCpp, installed(), 10.0);
    cpu.flavour = "cpu".to_owned();
    let strata = figure(BackendKind::Strata, "0.1.43", 40.0);
    // The processor-only figure alone compares nothing; the vulkan one does.
    assert_eq!(
        linux(&[strata.clone(), cpu.clone()]).basis,
        RankingBasis::Declared
    );
    let ranking = linux(&[strata, cpu, vulkan]);
    assert_eq!(
        engine(&ranking, "llama-cpp").reasons[0],
        fastest(installed(), 60.0)
    );
}

#[test]
fn the_newest_build_of_each_flavour_is_kept_apart_and_the_best_flavour_speaks() {
    // Strata was measured in two flavours: the newer build is the slower flavour, the older build the
    // faster. The flavours are not mixed: the newest build of each is taken, and the better one speaks.
    let mut slow_new = figure(BackendKind::Strata, "0.1.50", 40.0);
    slow_new.flavour = "vulkan".to_owned();
    let mut fast_old = figure(BackendKind::Strata, "0.1.43", 90.0);
    fast_old.flavour = "cuda".to_owned();
    let llama = figure(BackendKind::LlamaCpp, installed(), 60.0);
    let ranking = linux(&[slow_new, fast_old, llama]);
    assert_eq!(names(&ranking)[0], "strata");
    // Neither build is the one the recipe installs (0.1.65), so the figure says it is another build.
    assert_eq!(
        engine(&ranking, "strata").reasons[0],
        Reason::MeasuredFastest {
            build: "0.1.43".to_owned(),
            tokens_per_second: 90.0,
            build_differs: true
        }
    );
}

#[test]
fn an_engine_that_lost_on_two_models_shows_the_figure_of_the_model_it_lost_on_by_most() {
    // llama.cpp reaches 0.6 of Strata on one model and 0.8 on the other: the reason states the first,
    // with the rate llama.cpp had there.
    let evidence = [
        figure(BackendKind::Strata, "0.1.43", 100.0),
        figure(BackendKind::LlamaCpp, installed(), 60.0),
        on_model(OTHER_MODEL, figure(BackendKind::Strata, "0.1.43", 100.0)),
        on_model(
            OTHER_MODEL,
            figure(BackendKind::LlamaCpp, installed(), 80.0),
        ),
    ];
    let ranking = linux(&evidence);
    assert_eq!(names(&ranking)[0], "strata");
    assert_eq!(
        engine(&ranking, "llama-cpp").reasons[0],
        Reason::MeasuredSlower {
            build: installed().to_owned(),
            tokens_per_second: 60.0,
            fastest: BackendKind::Strata,
            build_differs: false
        }
    );
}

#[test]
fn measurements_that_cannot_be_compared_leave_the_declared_order() {
    let strata = figure(BackendKind::Strata, "0.1.43", 40.0);
    let llama = figure(BackendKind::LlamaCpp, installed(), 60.0);
    let declared = linux(&[]);
    let mut other_class = llama.clone();
    other_class.card_mib = Some(98_304);
    let mut unstated = llama.clone();
    unstated.card_mib = None;
    let mut two_cards = llama.clone();
    two_cards.gpu_count = Some(2);
    let other_model = on_model(OTHER_MODEL, llama);
    for stray in [other_class, unstated, two_cards, other_model] {
        let ranking = linux(&[strata.clone(), stray]);
        assert_eq!(ranking, declared);
    }
    // One engine measured alone compares with nothing.
    assert_eq!(linux(&[strata]), declared);
}

#[test]
fn the_system_memory_of_the_rig_counts_for_an_engine_that_lives_on_it() {
    // Strata measured with 256 GiB on a PC with 64 GiB: that figure says nothing about this PC.
    let mut roomy = figure(BackendKind::Strata, "0.1.43", 100.0);
    roomy.ram_mib = Some(256 * 1024);
    let llama = figure(BackendKind::LlamaCpp, installed(), 60.0);
    assert_eq!(linux(&[roomy, llama.clone()]).basis, RankingBasis::Declared);
    // The memory of the rig does not matter for an engine that does not live on it.
    let mut other_ram = llama;
    other_ram.ram_mib = Some(512 * 1024);
    let strata = figure(BackendKind::Strata, "0.1.43", 40.0);
    assert_eq!(linux(&[strata, other_ram]).basis, RankingBasis::Measured);
}

#[test]
fn two_figures_are_compared_only_when_their_cards_are_of_one_class_as_well() {
    // On a 24 GiB PC a 16 GiB card and a 48 GiB card are both within a factor of two of it, but not
    // of each other: Strata and llama.cpp measured on them are not compared.
    let mut small = figure(BackendKind::LlamaCpp, installed(), 60.0);
    small.card_mib = Some(16_384);
    let mut large = figure(BackendKind::Strata, "0.1.43", 40.0);
    large.card_mib = Some(49_152);
    assert_eq!(linux(&[small.clone(), large.clone()]), linux(&[]));
    // The same two on cards of one class are.
    large.card_mib = Some(24_576);
    small.card_mib = Some(24_576);
    assert_eq!(linux(&[small, large]).basis, RankingBasis::Measured);
}

#[test]
fn a_pc_without_a_card_compares_nothing() {
    let evidence = [
        figure(BackendKind::Strata, "0.1.43", 40.0),
        figure(BackendKind::LlamaCpp, installed(), 60.0),
    ];
    let ranking = rank(&machine(None, 0, 64), &ProductPlatform::Linux, &evidence);
    assert_eq!(ranking.basis, RankingBasis::Declared);
}

#[test]
fn an_engine_that_cannot_run_here_takes_no_part_in_the_comparison() {
    // NInfer was measured fastest, but the PC has an AMD card: it cannot run, so llama.cpp and
    // FreeToken are compared with each other as if it had not been measured.
    let evidence = [
        figure(BackendKind::NInfer, "0.7.0", 200.0),
        figure(BackendKind::LlamaCpp, installed(), 60.0),
        figure(BackendKind::FreeToken, "0.1.3", 30.0),
    ];
    let amd = machine(Some(GpuVendor::Amd), 24_576, 64);
    let ranking = rank(&amd, &ProductPlatform::Linux, &evidence);
    assert_eq!(ranking.basis, RankingBasis::Measured);
    assert_eq!(names(&ranking)[..2], ["llama-cpp", "freetoken"]);
    assert_eq!(
        engine(&ranking, "llama-cpp").reasons[0],
        fastest(installed(), 60.0)
    );
    assert!(!engine(&ranking, "ninfer").route.is_available());
}

#[test]
fn the_figure_of_a_reason_is_rounded_to_a_tenth() {
    let evidence = [
        figure(BackendKind::Strata, "0.1.43", 40.0),
        figure(BackendKind::LlamaCpp, installed(), 61.2345),
    ];
    let ranking = linux(&evidence);
    assert_eq!(
        engine(&ranking, "llama-cpp").reasons[0],
        fastest(installed(), 61.2)
    );
}
