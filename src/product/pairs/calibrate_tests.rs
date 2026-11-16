//! The calibration of an estimate on this PC's own measurements: the **median** of the ratios of the
//! measured figures this PC has of *other* candidates, per placement kind, clamped to a factor of two
//! each way. Fewer than two figures calibrate nothing. A measured candidate keeps its figure, an
//! estimated one is multiplied before its class is drawn, and no figure is invented.
//!
//! The unit tests build figures by hand; the collector tests run on the synthetic machines of
//! `synthetic`, and the last test runs the five shipped measurements over the 5090 rig of
//! `speed_tests` and measures what they do to `qwen3-32b`, which nobody measured.

use super::calibrate::{Calibration, Figure, KINDS, MAX_FACTOR, MIN_FACTOR, factor, factors};
use super::judge;
use super::speed::{class_of, estimated_tps, estimated_tps_at, same_placement, speed_of};
use super::synthetic::{
    Fixture, GIB, figure, machine_mib, rig, shipped_offer, shipped_offers, tested,
};
use super::types::{PairSpeed, PlacementKind, SpeedClass};
use super::world::World;
use crate::product::engine_recommendation::{Evidence, Library, Machine, measured_for};
use crate::product::{GpuDevice, HardwareInventory};
use crate::testkit::TempDir;

/// One card figure: the estimate of a candidate says `estimate` here, the measurement said `measured`.
fn card(estimate: f64, measured: f64) -> Figure {
    Figure {
        kind: PlacementKind::Card,
        estimate,
        measured,
    }
}

/// The same on the processor.
fn processor(estimate: f64, measured: f64) -> Figure {
    Figure {
        kind: PlacementKind::Processor,
        estimate,
        measured,
    }
}

/// The factor of `figures`, as a ratio to one.
fn of(kind: PlacementKind, figures: &[Figure]) -> Option<f64> {
    factor(kind, figures.iter().copied())
}

#[test]
fn two_figures_calibrate_with_the_mean_of_their_ratios() {
    let figures = [card(100.0, 120.0), card(100.0, 160.0)];
    let factor = of(PlacementKind::Card, &figures).expect("two figures calibrate");
    assert!(
        (factor - 1.4).abs() < 1e-9,
        "the mean of 1.2 and 1.6: {factor}"
    );
}

#[test]
fn three_figures_calibrate_with_the_middle_ratio() {
    let figures = [
        card(100.0, 120.0),
        card(100.0, 160.0),
        card(50.0, 70.0), // 1.4, the middle of 1.2, 1.4, 1.6
    ];
    let factor = of(PlacementKind::Card, &figures).expect("three figures calibrate");
    assert!(
        (factor - 1.4).abs() < 1e-9,
        "the middle, not the mean: {factor}"
    );
}

#[test]
fn four_figures_calibrate_with_the_mean_of_the_middle_pair() {
    let figures = [
        card(100.0, 110.0),
        card(100.0, 200.0),
        card(100.0, 120.0),
        card(100.0, 160.0),
    ];
    let factor = of(PlacementKind::Card, &figures).expect("four figures calibrate");
    assert!(
        (factor - 1.4).abs() < 1e-9,
        "the mean of the middle pair 1.2 and 1.6: {factor}"
    );
}

#[test]
fn one_figure_is_not_enough_and_neither_is_none() {
    assert!(of(PlacementKind::Card, &[]).is_none(), "no figure");
    assert!(
        of(PlacementKind::Card, &[card(100.0, 300.0)]).is_none(),
        "one rig's one figure is its own story, not this class's"
    );
}

#[test]
fn the_factor_is_clamped_to_a_factor_of_two_each_way() {
    let low = of(PlacementKind::Card, &[card(100.0, 10.0), card(100.0, 20.0)])
        .expect("two figures calibrate");
    assert!(
        (low - MIN_FACTOR).abs() < 1e-9,
        "a median of 0.15 may not move an estimate by more than a factor of two: {low}"
    );
    let high = of(
        PlacementKind::Card,
        &[card(100.0, 500.0), card(100.0, 900.0)],
    )
    .expect("two figures calibrate");
    assert!(
        (high - MAX_FACTOR).abs() < 1e-9,
        "a median of 7.0 may not move an estimate by more than a factor of two: {high}"
    );
    // A median that lands on a boundary is kept as it is.
    let edge = of(PlacementKind::Card, &[card(100.0, 40.0), card(100.0, 60.0)])
        .expect("two figures calibrate");
    assert!((edge - 0.5).abs() < 1e-9, "0.5 is inside the band: {edge}");
}

#[test]
fn a_card_figure_does_not_calibrate_the_processor() {
    let figures = [card(100.0, 120.0), card(100.0, 160.0)];
    let on_card = of(PlacementKind::Card, &figures).expect("the card's own figures");
    assert!((on_card - 1.4).abs() < 1e-9);
    assert!(
        of(PlacementKind::Processor, &figures).is_none(),
        "card figures say nothing about the processor"
    );
    // The processor's own figures, mixed in with the card's, calibrate the processor alone.
    let mixed = [
        card(100.0, 120.0),
        card(100.0, 160.0),
        processor(100.0, 50.0),
        processor(100.0, 70.0),
    ];
    let on_processor = of(PlacementKind::Processor, &mixed).expect("the processor's figures");
    assert!(
        (on_processor - 0.6).abs() < 1e-9,
        "the processor's own ratios alone: {on_processor}"
    );
    assert!(
        (of(PlacementKind::Card, &mixed).expect("the card's figures") - 1.4).abs() < 1e-9,
        "and the card's, unchanged by the processor's"
    );
}

#[test]
fn a_figure_without_a_rate_to_compare_is_left_out() {
    // A candidate that states no size has no estimate to compare a figure with (`factors` gives it
    // no figure); a figure of nothing is no ratio.
    let figures = [
        card(0.0, 100.0),
        card(100.0, 0.0),
        card(f64::NAN, 100.0),
        card(100.0, 120.0),
    ];
    assert!(
        of(PlacementKind::Card, &figures).is_none(),
        "one usable figure is not two"
    );
    let two = [card(0.0, 100.0), card(100.0, 120.0), card(100.0, 160.0)];
    let factor = of(PlacementKind::Card, &two).expect("two usable figures");
    assert!(
        (factor - 1.4).abs() < 1e-9,
        "the figure of no estimate counts for nothing: {factor}"
    );
}

#[test]
fn a_kind_without_figures_leaves_the_estimate_unchanged() {
    let empty = Calibration::default();
    for kind in KINDS {
        assert!(
            (empty.factor(kind) - 1.0).abs() < f64::EPSILON,
            "{kind:?}: nothing measured here, nothing calibrated"
        );
    }
}

#[test]
fn the_collector_leaves_out_a_figure_that_is_not_of_this_pcs_class() {
    // 72 GiB cards are not this PC's class (24 GiB): the class rule of `measured_for` decides here
    // too, so the collector has no figure and no kind is calibrated.
    let mut fixture = Fixture::new(Some(24), 64);
    fixture.evidence = vec![
        figure("qwen3-8b", tested(), 71.5, 72),
        figure("qwen3-4b", tested(), 120.0, 72),
    ];
    let world = fixture.world();
    let calibration = factors(
        &shipped_offers(),
        world.machine,
        &world.engines,
        &world.pools,
        world.evidence,
    );
    for kind in KINDS {
        assert!(
            (calibration.factor(kind) - 1.0).abs() < f64::EPSILON,
            "{kind:?}: a figure of another class calibrates nothing"
        );
    }
}

/// The figure each shipped candidate of this world gives this PC: `measured_for` over the estimate
/// at an empty context, in the same two functions the module uses.
fn figures_of_the_measured(world: &World<'_>) -> Vec<Figure> {
    shipped_offers()
        .into_iter()
        .filter_map(|offer| {
            let placement = judge::place(offer, &world.pools)?;
            let reference = world
                .engine(offer.backend)
                .and_then(|engine| engine.reference.clone());
            let comparable = world
                .evidence
                .iter()
                .filter(|measured| same_placement(offer, measured, placement.kind))
                .cloned()
                .collect::<Vec<_>>();
            let measured = measured_for(
                world.machine,
                &comparable,
                offer.backend,
                &offer.model_key(),
                reference.as_deref(),
            )?;
            let estimate = estimated_tps_at(offer, &placement, &world.pools, 0)?;
            Some(Figure {
                kind: placement.kind,
                estimate,
                measured: measured.tokens_per_second,
            })
        })
        .collect()
}

#[test]
fn the_shipped_five_calibrate_the_estimate_of_a_candidate_nobody_measured() {
    let temp = TempDir::new("calibrate-shipped-five");
    let shipped = Library::default().read(&temp.join("recipes"));
    let mut fixture = Fixture::on(rig());
    fixture.evidence = shipped.evidence;
    let world = fixture.world();
    let figures = figures_of_the_measured(&world);
    assert_eq!(
        figures.len(),
        9,
        "the nine measured candidates: five on the rig's card, the three Strata ones and Edge0 with their experts in memory"
    );
    let median = factor(PlacementKind::Card, figures.iter().copied()).expect("five figures");
    assert!(
        median > 1.0 && median < MAX_FACTOR,
        "the rig answers faster than the constants estimate at an empty context: {median}"
    );
    // This PC *is* the rig the figures were taken on, so the collector answers that median.
    assert!(
        (collected(&world).factor(PlacementKind::Card) - median).abs() < 1e-9,
        "a PC equal to the rig gets the median of its five figures"
    );
    // Qwen3 32B was never measured: its estimate is the estimate, times that median.
    let offer = shipped_offer("qwen3-32b");
    let placement = judge::place(offer, &world.pools).expect("placed on the rig's card");
    assert_eq!(placement.kind, PlacementKind::Card);
    let raw = estimated_tps(offer, &placement, &world.pools).expect("an estimate");
    let speed = speed_of(offer, &placement, &world).expect("a speed");
    assert!(
        (speed.tokens_per_second - raw * median).abs() < 1e-9,
        "{} against {raw} times {median}",
        speed.tokens_per_second
    );
    assert_eq!(
        speed.shown,
        PairSpeed::Estimated {
            class: class_of(raw * median),
        },
        "the class follows the calibrated rate, and no figure is invented"
    );
    // A measured candidate is unchanged: the shipped figure of qwen3-8b speaks for itself.
    let measured_offer = shipped_offer("qwen3-8b");
    let measured_placement = judge::place(measured_offer, &world.pools).expect("placed");
    let measured = speed_of(measured_offer, &measured_placement, &world).expect("a speed");
    assert!(
        (measured.tokens_per_second - 281.4).abs() < f64::EPSILON,
        "the measured figure is the shipped one, times nothing: {:?}",
        measured.shown
    );
    assert!(
        matches!(measured.shown, PairSpeed::Measured { .. }),
        "{:?}",
        measured.shown
    );
}

#[test]
fn a_small_factor_moves_the_class_the_window_is_shown() {
    // Two card figures far below the estimate: the factor is the clamp, a factor of two down, and
    // the class of an unmeasured candidate follows the lowered rate.
    let mut fixture = Fixture::new(Some(24), 64);
    fixture.evidence = vec![
        figure("qwen3-8b", tested(), 1.0, 24),
        figure("qwen3-4b", tested(), 1.0, 24),
    ];
    let world = fixture.world();
    let offer = shipped_offer("qwen3-32b");
    let placement = judge::place(offer, &world.pools).expect("placed");
    let raw = estimated_tps(offer, &placement, &world.pools).expect("an estimate");
    assert_eq!(
        class_of(raw),
        SpeedClass::Fast,
        "uncalibrated, this pair reads fast: {raw}"
    );
    let speed = speed_of(offer, &placement, &world).expect("a speed");
    assert!(
        (speed.tokens_per_second - raw * MIN_FACTOR).abs() < 1e-9,
        "{} against {raw} times the clamp {MIN_FACTOR}",
        speed.tokens_per_second
    );
    assert_eq!(
        speed.shown,
        PairSpeed::Estimated {
            class: SpeedClass::Smooth,
        },
        "the class is drawn from the calibrated rate"
    );
}

/// A PC of `card_mib` MiB on one card named `name` for the bandwidth table, and `ram_mib` MiB of
/// system memory: a machine an inventory states by name, as `pairs/gpus.toml` reads it.
fn named(card_mib: u64, ram_mib: u64, name: &str) -> Machine {
    Machine::of(&HardwareInventory {
        memory_bytes: Some(ram_mib << 20),
        gpu: vec![GpuDevice {
            name: name.to_owned(),
            memory_mib: Some(card_mib),
            driver: None,
            compute_cap: None,
        }],
        ..HardwareInventory::default()
    })
}

/// A figure of `id` taken on a rig of one card of `card_gib` GiB and `ram_gib` GiB of system memory.
fn rig_figure(id: &str, rate: f64, card_gib: u64, ram_gib: u64) -> Evidence {
    let mut figure = figure(id, tested(), rate, card_gib);
    figure.ram_mib = Some(ram_gib * GIB);
    figure
}

/// What the collector answers for this world.
fn collected(world: &World<'_>) -> Calibration {
    factors(
        &shipped_offers(),
        world.machine,
        &world.engines,
        &world.pools,
        world.evidence,
    )
}

#[test]
fn a_figure_of_a_card_within_the_class_but_not_this_pcs_card_calibrates_nothing() {
    // A 24 GB RTX 4090 (1008 GB/s) is within a factor of two of the 32 GB RTX 5090 (1792 GB/s) the
    // five shipped figures were taken on, so `measured_for` accepts them for this PC: they are the
    // measured speed of their own candidates. They are not this PC's hardware, and the ratio of a
    // 1792 GB/s card over a 1008 GB/s one is 1.8: multiplying every estimate of this PC by it is the
    // defect the own-hardware rule exists to stop.
    let temp = TempDir::new("calibrate-4090-not-the-rig");
    let shipped = Library::default().read(&temp.join("recipes"));
    let mut fixture = Fixture::on(named(24_564, 93_184, "NVIDIA GeForce RTX 4090"));
    fixture.evidence = shipped.evidence;
    let world = fixture.world();
    let calibration = collected(&world);
    for kind in KINDS {
        assert!(
            (calibration.factor(kind) - 1.0).abs() < f64::EPSILON,
            "{kind:?}: a 5090 rig's figures calibrate no estimate of a 4090, got {}",
            calibration.factor(kind)
        );
    }
    // The figure of its own candidate is untouched: qwen3-8b is measured, at the shipped 281.4.
    let offer = shipped_offer("qwen3-8b");
    let placement = judge::place(offer, &world.pools).expect("placed");
    let speed = speed_of(offer, &placement, &world).expect("a speed");
    assert!(
        (speed.tokens_per_second - 281.4).abs() < f64::EPSILON,
        "the class rule still shows the figure of its own candidate: {:?}",
        speed.shown
    );
}

#[test]
fn a_processor_figure_from_a_rig_of_other_system_memory_does_not_calibrate() {
    // This PC has a 1 GiB card no model fits, so every candidate runs on the processor, out of 64 GiB
    // of system memory. The figures come from a rig of the same card and, once, of a system memory a
    // factor of two off: the class rule accepts both, and the rate of a token reading its bytes out
    // of 32 GiB says nothing about 64 GiB of it.
    for (ram_gib, calibrates) in [(32, false), (64, true)] {
        let mut fixture = Fixture::on(machine_mib(1_024, 64 * GIB));
        fixture.evidence = vec![
            rig_figure("qwen3-4b", 23.9, 1, ram_gib),
            rig_figure("qwen3-8b", 13.0, 1, ram_gib),
        ];
        let world = fixture.world();
        assert_eq!(
            judge::place(shipped_offer("qwen3-4b"), &world.pools)
                .expect("placed")
                .kind,
            PlacementKind::Processor,
            "this PC runs it on the processor"
        );
        let factor = collected(&world).factor(PlacementKind::Processor);
        if calibrates {
            assert!(
                (factor - 1.0).abs() > f64::EPSILON && (MIN_FACTOR..=MAX_FACTOR).contains(&factor),
                "a rig of this PC's own memory calibrates the processor: {factor}"
            );
        } else {
            assert!(
                (factor - 1.0).abs() < f64::EPSILON,
                "a rig of {ram_gib} GiB of system memory calibrates nothing here: {factor}"
            );
        }
    }
}

#[test]
fn a_card_figure_reads_the_card_of_its_rig_and_not_its_system_memory() {
    // The 5090 rig's own card, in figures that state 64 GiB of system memory where the rig has 91 GiB:
    // a card placement reads no system memory, so these are figures of this PC's own card, and the
    // collector answers the median of the five — the same factor the pure function gives over them.
    let temp = TempDir::new("calibrate-card-rig-memory");
    let shipped = Library::default().read(&temp.join("recipes"));
    let mut fixture = Fixture::on(rig());
    fixture.evidence = shipped.evidence;
    let world = fixture.world();
    let median = factor(
        PlacementKind::Card,
        figures_of_the_measured(&world).iter().copied(),
    )
    .expect("five figures");
    let collected = collected(&world).factor(PlacementKind::Card);
    assert!(
        (collected - median).abs() < 1e-9,
        "the collector's card factor is the median of the five: {collected} against {median}"
    );
}

#[test]
fn a_figure_calibrates_only_the_card_it_was_measured_on() {
    // A memory size names no card: a 32 GB Tesla V100 reports 32510 to 32768 MiB at 900 GB/s, the
    // RTX 5090 the five shipped figures were taken on reports 32607 MiB at 1792 GB/s, and every one
    // of those sizes is within 2 % of the others. **Exact equality of the card's MiB** is what a
    // calibration speaks for; the PC's own use (`usage`, whose rig is this PC) and a twin PC of the
    // same card pass, a card a MiB off does not.
    let temp = TempDir::new("calibrate-exact-card");
    let shipped = Library::default().read(&temp.join("recipes"));
    for (card_mib, calibrates) in [(32_607, true), (32_510, false), (32_768, false)] {
        let mut fixture = Fixture::on(named(card_mib, 93_184, "Example Card"));
        fixture.evidence = shipped.evidence.clone();
        let world = fixture.world();
        let factor = collected(&world).factor(PlacementKind::Card);
        if calibrates {
            assert!(
                (factor - 1.0).abs() > f64::EPSILON && (MIN_FACTOR..=MAX_FACTOR).contains(&factor),
                "{card_mib} MiB is the rig's own card: its median should calibrate, got {factor}"
            );
        } else {
            assert!(
                (factor - 1.0).abs() < f64::EPSILON,
                "{card_mib} MiB is not the rig's 32607 MiB, and a memory size names no card: \
                 got {factor}"
            );
            // The figure is still this PC's speed for its own candidate: the class rule is untouched.
            let offer = shipped_offer("qwen3-8b");
            let placement = judge::place(offer, &world.pools).expect("placed");
            let speed = speed_of(offer, &placement, &world).expect("a speed");
            assert!(
                (speed.tokens_per_second - 281.4).abs() < f64::EPSILON,
                "{card_mib} MiB: the shipped figure still shows: {:?}",
                speed.shown
            );
        }
    }
}
