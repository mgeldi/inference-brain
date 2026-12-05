//! The OOM preflight against the plans of synthetic launches: a figure the host did not report
//! never blocks, an estimate above the free VRAM warns, and only weights that exceed the VRAM
//! and the RAM of the machine together are refused. Nothing here reads a file or the machine.

use super::preflight::{MemoryFacts, Preflight, PreflightVerdict, kv_footprint};
use crate::backend_kind::BackendKind;
use crate::backends::builds::EngineBuilds;
use crate::config::{Config, parse_config};
use crate::launch::plan::{AdmissionFacts, LaunchPlan, LaunchRole};
use crate::launch::projector::ProjectorBytes;
use crate::launch::slots::{Pool, SlotPolicy};
use crate::launch::{LaunchCommand, LaunchRequest};
use crate::launcher::preflight::LaunchFacts;
use crate::platform::host::{CardMemory, GpuError, GpuProbe};
use crate::testkit::TempDir;
use crate::units::{Mib, Pid, Port};

const CATALOG: &str = include_str!("../../tests/fixtures/catalog.toml");
const MIB: u64 = 1_048_576;

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(ToString::to_string).collect()
}

/// The fixture catalog with `key` launched with `args`.
fn catalog(key: &str, args: &[&str]) -> Config {
    let mut config: Config = parse_config(CATALOG).expect("parse the fixture catalog");
    let model = config
        .models
        .iter_mut()
        .find(|model| model.key == key)
        .expect("the fixture has the model");
    model.args = strings(args);
    // The catalog's context is the ceiling a request may use.
    model.context = 262_144;
    config
}

/// The plan of `key` once its arguments are `args`.
fn plan_of(key: &str, args: &[&str]) -> LaunchPlan {
    plan_in(&catalog(key, args), key)
}

fn plan_in(config: &Config, key: &str) -> LaunchPlan {
    let request = LaunchRequest {
        model: key.to_owned(),
        preset: "balanced".to_owned(),
        port: None,
        extra_args: Vec::new(),
    };
    LaunchPlan::resolve(
        config,
        &EngineBuilds::static_only(),
        &request,
        LaunchRole::Preview,
    )
    .expect("the fixture launch resolves")
}

/// One llama.cpp slot over a 262144-token context, every layer on the card (`-ngl 99 -fit off`
/// leaves nothing to offload): 4096 MiB of KV cache by the estimate.
fn llama() -> LaunchPlan {
    plan_of(
        "llama-test",
        &["-c", "262144", "-np", "1", "-ngl", "99", "-fit", "off"],
    )
}

/// A machine with a 32000 MiB card of which `free` is free, and `ram` MiB of system memory.
fn machine(free: u64, ram: u64) -> MemoryFacts {
    MemoryFacts {
        vram_total_mib: Some(32_000),
        vram_free_mib: Some(free),
        ram_total_mib: Some(ram),
        commit_free_mib: None,
        engine_holds_mib: None,
    }
}

fn verdict(plan: &LaunchPlan, weights_mib: u64, memory: &MemoryFacts) -> PreflightVerdict {
    plan.preflight(Some(weights_mib * MIB), ProjectorBytes::Absent, memory)
        .verdict
}

#[test]
fn unknown_memory_facts_never_block() {
    // Weights that no machine could hold, and a host that reported nothing, or one figure.
    let huge = 10_000_000;
    let none = MemoryFacts::default();
    let only_ram = MemoryFacts {
        ram_total_mib: Some(1),
        ..none
    };
    let only_vram = MemoryFacts {
        vram_total_mib: Some(1),
        vram_free_mib: Some(1),
        ..none
    };
    for memory in [none, only_ram, only_vram] {
        let verdict = verdict(&llama(), huge, &memory);
        assert!(
            matches!(
                verdict,
                PreflightVerdict::Unknown | PreflightVerdict::Warn { .. }
            ),
            "{memory:?}: {verdict:?}"
        );
        assert!(
            !llama()
                .preflight(Some(huge * MIB), ProjectorBytes::Absent, &memory)
                .blocks(),
            "{memory:?}"
        );
    }
    // Not knowing how much is free says nothing, whatever the weights.
    let no_free = MemoryFacts {
        vram_free_mib: None,
        ..machine(0, 60_000)
    };
    assert_eq!(
        verdict(&llama(), 20_000, &no_free),
        PreflightVerdict::Unknown
    );
}

#[test]
fn fits_below_free_vram() {
    // 20000 + 2048 + 4096 = 26144 MiB against 30000 free.
    assert_eq!(
        verdict(&llama(), 20_000, &machine(30_000, 60_000)),
        PreflightVerdict::Fits
    );
    // The edge: an estimate equal to the free VRAM still fits.
    assert_eq!(
        verdict(&llama(), 20_000, &machine(26_144, 60_000)),
        PreflightVerdict::Fits
    );
}

#[test]
fn warns_when_the_estimate_exceeds_free_vram_but_the_weights_fit() {
    let plan = llama();
    let preflight = plan.preflight(
        Some(20_000 * MIB),
        ProjectorBytes::Absent,
        &machine(24_000, 60_000),
    );

    assert_eq!(
        preflight.verdict,
        PreflightVerdict::Warn {
            estimate_mib: 26_144,
            free_mib: 24_000
        }
    );
    assert!(!preflight.blocks());
    let line = preflight.report().expect("a warning has a line");
    assert!(line.contains("llama-test"), "{line}");
    assert!(line.contains("26144") && line.contains("24000"), "{line}");
}

/// The same llama.cpp launch, caching both sides at q8_0: 34 bytes of 32 values where f16 is 2
/// of 1, so 0.53125 of the cache.
fn llama_quantised() -> LaunchPlan {
    plan_of(
        "llama-test",
        &[
            "-c", "262144", "-np", "1", "-ngl", "99", "-fit", "off", "-ctk", "q8_0", "-ctv", "q8_0",
        ],
    )
}

#[test]
fn the_cache_the_launch_keeps_is_the_cache_the_verdict_counts() {
    // 20000 of weights, the 2048 allowance, and the cache of 262144 tokens: 4096 MiB at f16,
    // 2176 MiB at q8_0 on both sides.
    assert_eq!(
        LaunchFacts::of_plan(&llama(), ProjectorBytes::Absent).tokens,
        262_144
    );
    let f16 = LaunchFacts::of_plan(&llama(), ProjectorBytes::Absent);
    let q8 = LaunchFacts::of_plan(&llama_quantised(), ProjectorBytes::Absent);
    assert_eq!(
        (
            f16.estimate(BackendKind::LlamaCpp, Some(20_000 * MIB), false),
            q8.estimate(BackendKind::LlamaCpp, Some(20_000 * MIB), false)
        ),
        (Some(26_144), Some(24_224)),
        "one card of cache, at two precisions"
    );
    // The verdict follows: a card that cannot take the f16 cache takes the quantised one.
    assert_eq!(
        verdict(&llama(), 20_000, &machine(25_000, 60_000)),
        PreflightVerdict::Warn {
            estimate_mib: 26_144,
            free_mib: 25_000
        }
    );
    assert_eq!(
        verdict(&llama_quantised(), 20_000, &machine(25_000, 60_000)),
        PreflightVerdict::Fits
    );
}

#[test]
fn a_projector_on_the_card_raises_the_estimate_a_projector_that_is_not_there_says_nothing() {
    // The same launch, and a 4 GiB projector the engine loads onto the card.
    let plan = llama();
    let heavy = ProjectorBytes::Known(4 * 1_024 * MIB);
    assert_eq!(
        plan.preflight(Some(20_000 * MIB), heavy, &machine(30_000, 60_000))
            .verdict,
        PreflightVerdict::Warn {
            estimate_mib: 30_240,
            free_mib: 30_000
        },
        "the estimate is the weights, the allowance, the cache and the projector's file"
    );
    assert_eq!(
        verdict(&plan, 20_000, &machine(30_400, 60_000)),
        PreflightVerdict::Fits,
        "the same launch without a projector stands on that card"
    );
    // A projector whose file is not there: the estimate has no figure, and a check that cannot
    // measure never refuses.
    assert_eq!(
        plan.preflight(
            Some(20_000 * MIB),
            ProjectorBytes::Unknown,
            &machine(30_000, 60_000)
        )
        .verdict,
        PreflightVerdict::Unknown,
        "unknown is not a warning, and never a zero"
    );
    // Weights between the free VRAM (10000) and the whole machine (92000): without a projector the
    // estimate warns; with one that cannot be weighed it says nothing, and it blocks nothing.
    let memory = machine(10_000, 60_000);
    assert!(matches!(
        verdict(&plan, 40_000, &memory),
        PreflightVerdict::Warn { .. }
    ));
    let unweighed = plan.preflight(Some(40_000 * MIB), ProjectorBytes::Unknown, &memory);
    assert_eq!(unweighed.verdict, PreflightVerdict::Unknown);
    assert!(
        !unweighed.blocks(),
        "the block rule stands on the weights alone, not on the projector"
    );
    // And a projector far past the machine only warns: it is no weights.
    assert!(matches!(
        plan.preflight(
            Some(20_000 * MIB),
            ProjectorBytes::Known(500_000 * MIB),
            &machine(30_000, 60_000)
        )
        .verdict,
        PreflightVerdict::Warn { .. }
    ));
    assert_eq!(
        plan.preflight(
            Some(100_000 * MIB),
            ProjectorBytes::Unknown,
            &machine(30_000, 60_000)
        )
        .verdict,
        PreflightVerdict::Block {
            weights_mib: 100_000,
            machine_mib: 92_000
        },
        "and a launch whose weights fit nowhere is refused with the projector unread"
    );
}

#[test]
fn replicated_multiplies_the_kv_part_by_slots() {
    let replicated = |slots: u32| AdmissionFacts {
        effective_slots: Some(slots),
        request_ceiling: Some(262_144),
        pool: Pool::None,
        policy: Some(SlotPolicy::Replicated),
        overload: None,
        pin: false,
        disables: &[],
        hard_limit: None,
    };
    // Every slot holds the whole context.
    assert_eq!(kv_footprint(&replicated(4)), (262_144, 4));
    assert_eq!(kv_footprint(&replicated(1)), (262_144, 1));
    // A context divided among the slots adds up to the whole of it, held once.
    let split = AdmissionFacts {
        policy: Some(SlotPolicy::SplitEvenly),
        request_ceiling: Some(65_536),
        ..replicated(4)
    };
    assert_eq!(kv_footprint(&split), (262_144, 1));
    // A pool is one cache of the pool's size.
    let pooled = AdmissionFacts {
        policy: Some(SlotPolicy::SharedPool),
        pool: Pool::Tokens(131_072),
        ..replicated(4)
    };
    assert_eq!(kv_footprint(&pooled), (131_072, 1));
    // A launch that states nothing holds the context it was given once.
    let bare = AdmissionFacts {
        effective_slots: None,
        policy: None,
        ..replicated(1)
    };
    assert_eq!(kv_footprint(&bare), (262_144, 1));
}

#[test]
fn blocks_only_when_weights_exceed_vram_plus_ram() {
    let plan = llama();
    // 100000 MiB of weights against 32000 + 60000.
    let preflight = plan.preflight(
        Some(100_000 * MIB),
        ProjectorBytes::Absent,
        &machine(30_000, 60_000),
    );
    assert_eq!(
        preflight.verdict,
        PreflightVerdict::Block {
            weights_mib: 100_000,
            machine_mib: 92_000
        }
    );
    assert!(preflight.blocks());
    let line = preflight.report().unwrap();
    assert!(line.contains("100000") && line.contains("92000"), "{line}");
    // The edge: weights equal to everything the machine has are not refused.
    assert!(
        !plan
            .preflight(
                Some(92_000 * MIB),
                ProjectorBytes::Absent,
                &machine(30_000, 60_000),
            )
            .blocks()
    );
    // With 90000 MiB of RAM they could be paged in: a warning, the launch goes ahead.
    assert!(matches!(
        verdict(&plan, 100_000, &machine(30_000, 90_000)),
        PreflightVerdict::Warn { .. }
    ));
}

#[test]
fn an_offloading_launch_and_a_remote_artifact_are_unknown() {
    let memory = machine(1_000, 1_000);
    // Weights partly in system RAM: the file's size is no measure of the card.
    let offloading = plan_of("llama-test", &["-c", "262144", "-ngl", "99", "--cpu-moe"]);
    assert_eq!(
        verdict(&offloading, 20_000, &memory),
        PreflightVerdict::Unknown
    );
    // A remote artifact has no file to weigh, and a file of no size is no weights.
    assert_eq!(
        llama()
            .preflight(None, ProjectorBytes::Absent, &memory)
            .verdict,
        PreflightVerdict::Unknown
    );
    assert_eq!(
        llama()
            .preflight(Some(MIB - 1), ProjectorBytes::Absent, &memory)
            .verdict,
        PreflightVerdict::Unknown
    );
    // An engine whose weights are not in VRAM is not judged by its file.
    for key in ["vllm-test", "freetoken-test"] {
        let plan = plan_of(key, &[]);
        assert_eq!(
            verdict(&plan, 20_000, &memory),
            PreflightVerdict::Unknown,
            "{key}"
        );
    }
}

#[test]
fn only_a_warning_or_a_block_has_a_line() {
    let line = |verdict| {
        Preflight {
            model: "m".to_owned(),
            verdict,
        }
        .report()
    };
    assert_eq!(line(PreflightVerdict::Fits), None);
    assert_eq!(line(PreflightVerdict::Unknown), None);
    assert!(
        line(PreflightVerdict::Warn {
            estimate_mib: 2,
            free_mib: 1
        })
        .is_some()
    );
    assert!(
        line(PreflightVerdict::Block {
            weights_mib: 2,
            machine_mib: 1
        })
        .is_some()
    );
}

/// The figures of a verdict that has a finding, for every machine the host can report: the words
/// say whether there is a finding, and its figures come with it. A `Block` names its own weights
/// and needs no reading of the free memory to state them, so the refusal of a launch that cannot
/// fit cannot depend on a figure that is missing.
#[test]
fn a_finding_has_its_words_and_its_figures_together() {
    // The card's total and the RAM are known; the running model's holding is not, so the free
    // VRAM is unknown: a block rests on the totals, which no running model changes.
    let blind = MemoryFacts {
        vram_total_mib: Some(32_000),
        vram_free_mib: None,
        ram_total_mib: Some(60_000),
        commit_free_mib: None,
        engine_holds_mib: None,
    };
    let block = Preflight {
        model: "m".to_owned(),
        verdict: PreflightVerdict::Block {
            weights_mib: 100_000,
            machine_mib: 92_000,
        },
    };

    let facts = block.facts(&blind, MIB);

    assert!(block.report().is_some(), "a block has words");
    assert_eq!(facts.model, "m");
    assert_eq!(
        facts.weights_mib,
        Some(100_000),
        "the verdict's own figure, not a re-reading of the bytes"
    );
    assert_eq!(facts.estimate_mib, None, "a block computes no estimate");
    assert_eq!(facts.available_mib, None, "what is free was not read");
    assert_eq!(
        (facts.vram_total_mib, facts.ram_total_mib),
        (Some(32_000), Some(60_000)),
        "the machine of the sentence is the two totals of the object"
    );
    assert_eq!(facts.machine_mib(), Some(92_000));
    // A warning states its estimate and the free memory it was measured against.
    let warning = Preflight {
        model: "m".to_owned(),
        verdict: PreflightVerdict::Warn {
            estimate_mib: 26_144,
            free_mib: 24_000,
        },
    };
    let warned = warning.facts(&machine(24_000, 60_000), 20_000 * MIB);
    assert_eq!(
        (
            warned.estimate_mib,
            warned.available_mib,
            warned.weights_mib
        ),
        (Some(26_144), Some(24_000), Some(20_000))
    );
    // A verdict with no words is a reply with no finding at all: the caller writes the figures
    // beside the line, so nothing rides a reply that has no line.
    for verdict in [PreflightVerdict::Fits, PreflightVerdict::Unknown] {
        assert_eq!(
            Preflight {
                model: "m".to_owned(),
                verdict,
            }
            .report(),
            None,
            "{verdict:?}"
        );
    }
}

/// A stand-in for the card: what it holds in total and free, and what the process group that is
/// about to stop holds (`None` when that cannot be read).
#[derive(Debug)]
struct Card {
    memory: Option<CardMemory>,
    held: Option<u64>,
}

impl Card {
    fn of(total: u64, free: u64, held: Option<u64>) -> Self {
        Self {
            memory: Some(CardMemory {
                total: Mib::from(total),
                free: Mib::from(free),
            }),
            held,
        }
    }
}

impl GpuProbe for Card {
    fn free_mib(&self) -> Result<Mib, GpuError> {
        self.memory.map(|card| card.free).ok_or(GpuError::NoRows)
    }
    fn memory_mib(&self) -> Result<CardMemory, GpuError> {
        self.memory.ok_or(GpuError::NoRows)
    }
    fn release_sample(&self, _: Pid) -> Option<(Mib, Mib)> {
        self.held.map(|held| (Mib::from(0), Mib::from(held)))
    }
}

fn outgoing() -> Option<Pid> {
    Some(Pid::from(4242))
}

/// A card that counts how often the outgoing process's holding is asked for: each ask is a slow
/// call of the GPU helper on the daemon.
#[derive(Debug)]
struct CountingCard {
    card: Card,
    samples: std::sync::atomic::AtomicU32,
}

impl GpuProbe for CountingCard {
    fn free_mib(&self) -> Result<Mib, GpuError> {
        self.card.free_mib()
    }
    fn memory_mib(&self) -> Result<CardMemory, GpuError> {
        self.card.memory_mib()
    }
    fn release_sample(&self, pid: Pid) -> Option<(Mib, Mib)> {
        self.samples
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.card.release_sample(pid)
    }
}

#[test]
fn a_card_that_cannot_be_read_is_not_asked_what_the_outgoing_model_holds() {
    // The figure would be thrown away: the free VRAM is unknown without the card's own reading.
    let counting = CountingCard {
        card: Card {
            memory: None,
            held: Some(22_000),
        },
        samples: std::sync::atomic::AtomicU32::new(0),
    };
    let facts = MemoryFacts::sample(&counting, outgoing());
    assert_eq!(facts.vram_free_mib, None);
    assert_eq!(
        counting.samples.load(std::sync::atomic::Ordering::SeqCst),
        0
    );
    // A card that can be read is asked once.
    let readable = CountingCard {
        card: Card::of(32_000, 9_000, Some(22_000)),
        samples: std::sync::atomic::AtomicU32::new(0),
    };
    MemoryFacts::sample(&readable, outgoing());
    assert_eq!(
        readable.samples.load(std::sync::atomic::Ordering::SeqCst),
        1
    );
}

/// The figure of what the outgoing model holds is absent in two situations, and this build does
/// not tell them apart on the wire: a cold start, where there is nothing to free, and a process
/// whose holding the host could not read, where the free memory is unknown with it. The reply's
/// object has no key that says which, and the docs say so; what tells them apart is `GET /status`,
/// which names the model that runs. Pinned here because the two readings must not silently be
/// merged into one figure: a cold start keeps a known free memory, an unreadable process costs
/// it.
#[test]
fn an_absent_held_amount_means_two_things_and_the_free_memory_says_which() {
    let card = Card::of(32_000, 9_000, None);
    // Nothing runs: the free memory the card reports is the answer, and no holding is stated.
    let cold = MemoryFacts::sample(&card, None);
    // A model runs and its holding cannot be read: the free memory is unknown, and no holding is
    // stated. The same absent figure, and the second half of the pair is what a client reads.
    let unreadable = MemoryFacts::sample(&card, outgoing());

    assert_eq!(cold.engine_holds_mib, None);
    assert_eq!(unreadable.engine_holds_mib, None);
    assert_eq!(
        cold.vram_free_mib,
        Some(9_000),
        "nothing runs: 9000 MiB are free"
    );
    assert_eq!(
        unreadable.vram_free_mib, None,
        "a model runs and what it holds is unknown: so the free memory is unknown"
    );
    // A held amount that is read is a figure, not an absence, for both keys at once.
    let read = MemoryFacts::sample(&Card::of(32_000, 9_000, Some(22_000)), outgoing());
    assert_eq!(read.engine_holds_mib, Some(22_000));
    assert_eq!(read.vram_free_mib, Some(31_000));
}

#[test]
fn the_vram_a_switch_gets_includes_what_the_outgoing_model_holds() {
    let card = |held| Card::of(32_000, 9_000, held);
    // Nothing runs: what is free is what the model gets.
    assert_eq!(
        MemoryFacts::sample(&card(None), None).vram_free_mib,
        Some(9_000)
    );
    // A model runs and holds 22000 MiB: it lets go before the next one starts.
    assert_eq!(
        MemoryFacts::sample(&card(Some(22_000)), outgoing()).vram_free_mib,
        Some(31_000)
    );
    // Never more than the card has.
    assert_eq!(
        MemoryFacts::sample(&card(Some(30_000)), outgoing()).vram_free_mib,
        Some(32_000)
    );
    // What it holds cannot be read: the free VRAM is unknown, the total is still known.
    let blind = MemoryFacts::sample(&card(None), outgoing());
    assert_eq!(
        (blind.vram_total_mib, blind.vram_free_mib),
        (Some(32_000), None)
    );
    // A card that cannot be read leaves no VRAM figure at all.
    let dark = MemoryFacts::sample(
        &Card {
            memory: None,
            held: Some(1),
        },
        outgoing(),
    );
    assert_eq!((dark.vram_total_mib, dark.vram_free_mib), (None, None));
}

#[test]
fn a_big_to_big_switch_fits_once_the_running_model_has_let_go() {
    let plan = llama();
    // 20000 MiB of weights: 26144 MiB by the estimate. The card has 9000 MiB free while the
    // running model holds 22000 of the rest.
    let sampled = MemoryFacts::sample(&Card::of(32_000, 9_000, Some(22_000)), outgoing());
    let memory = MemoryFacts {
        ram_total_mib: Some(60_000),
        ..sampled
    };

    assert_eq!(verdict(&plan, 20_000, &memory), PreflightVerdict::Fits);
    // The figure taken as it was before the model stops is what warned falsely.
    assert!(matches!(
        verdict(&plan, 20_000, &machine(9_000, 60_000)),
        PreflightVerdict::Warn { .. }
    ));
}

#[test]
fn a_held_amount_that_cannot_be_read_is_no_warning_and_does_not_unblock() {
    let plan = llama();
    let sampled = MemoryFacts::sample(&Card::of(32_000, 100, None), outgoing());
    let memory = MemoryFacts {
        ram_total_mib: Some(60_000),
        ..sampled
    };

    // Not knowing what the VRAM will be says nothing, whatever the weights ...
    assert_eq!(verdict(&plan, 20_000, &memory), PreflightVerdict::Unknown);
    // ... and a block rests on totals, which a running model does not change.
    assert!(matches!(
        verdict(&plan, 100_000, &memory),
        PreflightVerdict::Block { .. }
    ));
    for free in [None, Some(0), Some(31_000)] {
        let memory = MemoryFacts {
            vram_free_mib: free,
            ..memory
        };
        assert!(
            plan.preflight(Some(100_000 * MIB), ProjectorBytes::Absent, &memory)
                .blocks(),
            "{free:?}"
        );
    }
}

#[test]
fn the_doctor_judges_a_machine_with_nothing_on_it() {
    let busy = machine(100, 60_000);

    let empty = busy.emptied();

    assert_eq!(empty.vram_free_mib, Some(32_000));
    assert_eq!(
        (empty.vram_total_mib, empty.ram_total_mib),
        (busy.vram_total_mib, busy.ram_total_mib)
    );
    assert_eq!(verdict(&llama(), 20_000, &empty), PreflightVerdict::Fits);
    // Without a card there is nothing to empty.
    assert_eq!(MemoryFacts::default().emptied(), MemoryFacts::default());
}

#[test]
fn strata_and_polystrata_are_never_judged_by_the_size_of_their_file() {
    // A 100 GiB file maps from RAM on a 92 GiB host and runs: it is not weights in VRAM.
    for backend in [BackendKind::Strata, BackendKind::PolyStrata] {
        let command = LaunchCommand {
            program: "/nonexistent/test".into(),
            args: strings(&["--batch", "4"]),
            env: vec![],
            model_key: "test".into(),
            port: Port::from(8081),
            backend,
            backend_label: backend.as_str().into(),
        };
        let plan = LaunchPlan::from_built(
            &catalog("llama-test", &[]),
            &EngineBuilds::static_only(),
            command,
            LaunchRole::Primary,
        );

        assert_eq!(
            verdict(&plan, 100 * 1024, &machine(100, 60_000)),
            PreflightVerdict::Unknown,
            "{backend:?}"
        );
    }
}

#[test]
fn only_a_launch_that_keeps_its_weights_on_the_card_is_worth_measuring_for() {
    let temp = TempDir::new("preflight-judgeable");
    let calls = std::cell::Cell::new(0);
    let weigh = |key: &str, args: &[&str], bytes: Option<u64>| {
        let mut config = catalog(key, args);
        // A directory of its own for every call: the files of one are not the next one's.
        let call = calls.replace(calls.get() + 1);
        config.settings.model_dir = temp.join(format!("{key}-{call}"));
        if let Some(bytes) = bytes {
            let file = config
                .settings
                .model_dir
                .join(&config.model(key).unwrap().file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::File::create(file)
                .and_then(|file| file.set_len(bytes))
                .unwrap();
        }
        plan_in(&config, key).judgeable_weights(&config)
    };
    let on_card = ["-ngl", "99", "-fit", "off"];

    assert_eq!(
        weigh("llama-test", &on_card, Some(64 * MIB)),
        Some(64 * MIB)
    );
    // Not worth measuring for: a file that is not there or is a placeholder, a launch that
    // offloads, and an engine whose weights are not in VRAM.
    assert_eq!(weigh("llama-test", &on_card, None), None);
    assert_eq!(weigh("llama-test", &on_card, Some(MIB - 1)), None);
    assert_eq!(
        weigh("llama-test", &["-ngl", "99", "--cpu-moe"], Some(64 * MIB)),
        None
    );
    assert_eq!(weigh("vllm-test", &[], Some(64 * MIB)), None);
    assert_eq!(weigh("freetoken-test", &[], Some(64 * MIB)), None);
}

#[test]
fn split_qwen4_table_counts_towards_host_memory_and_disk_size_but_not_device_weights() {
    let temp = TempDir::new("resident-ple-split");
    let first = "qwen4-00001-of-00002.gguf";
    let second = "qwen4-00002-of-00002.gguf";
    let mut config = catalog("llama-test", &["-ngl", "99", "-fit", "off"]);
    config.settings.model_dir = temp.join("models");
    let model = config
        .models
        .iter_mut()
        .find(|row| row.key == "llama-test")
        .unwrap();
    model.file = first.to_owned();
    for (name, tensor, mib) in [
        (first, "output.weight", 4),
        (second, "per_layer_token_embd.weight", 32),
    ] {
        let header = crate::testkit::Gguf::new()
            .string("general.architecture", "qwen4exp")
            .tensor(tensor, &[mib * MIB / 2], 1, 0)
            .bytes();
        let path = temp.write(format!("models/{name}"), &header);
        std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .unwrap()
            .set_len(4096 + mib * MIB)
            .unwrap();
    }
    let plan = plan_in(&config, "llama-test");
    let files = plan
        .judgeable_artifacts(&config)
        .expect("both shards are present");
    assert_eq!(files.table_bytes, Some(32 * MIB));
    assert_eq!(files.weights_bytes, 36 * MIB + 8192);
    let (row, _, figures) = super::fit::tests::figures_of(&config, "llama-test");
    assert_eq!(row.artifact_bytes, Some(files.weights_bytes));
    let split = figures.split.expect("the on-disk weights split");
    assert_eq!(
        (split.weights_gpu_mib, split.weights_ram_mib),
        (Some(4), Some(32))
    );
    let exact = machine(figures.estimate_mib.expect("device estimate"), 64);
    assert_eq!(
        plan.preflight_files(Some(&files), &exact).verdict,
        PreflightVerdict::Fits
    );
    let tiny = MemoryFacts {
        vram_total_mib: Some(5),
        ram_total_mib: Some(10),
        ..exact
    };
    assert!(matches!(
        plan.preflight_files(Some(&files), &tiny).verdict,
        PreflightVerdict::Block {
            weights_mib: 36,
            ..
        }
    ));
}
