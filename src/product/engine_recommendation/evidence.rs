//! The measured evidence the recommendation can use, and how it is compared.
//!
//! A figure is evidence only when it was **measured** (a recipe with status `measured` that states a
//! throughput) on a rig of the **same class as this PC**: a card whose memory is within a factor of
//! two of this machine's largest, the same number of cards (an absent `gpu_count` is one), and, for
//! an engine whose strength is keeping weights in system memory, system memory within a factor of
//! two of this PC's. A figure of the `cpu` flavour says nothing about a PC with a card. Two figures
//! are compared with **each other** only when their cards are within a factor of two of each other
//! too, so a 16 GiB card is never set against a 48 GiB one because both are near a 24 GiB PC.
//!
//! Engines are compared **on the same model**. For each model each engine speaks with one figure:
//! the build the person gets when there is a figure for it (`Contender::reference`: the registered
//! version, or the version the product installs), else the newest measured build, in which case the
//! figure says so (`Speaker::differs`). Of a build's figures the **median** counts, never the best.
//! The best of the flavours that can run here speaks for the engine. An engine is placed by its mean
//! share of the fastest figure over the models it was compared on, and engines that share a model
//! form a **group**: only members of one group are ordered by these shares (`rank::recommend`
//! keeps the slots they held), because shares of engines nobody compared with each other mean
//! nothing together.
//!
//! Builds are ordered by the numbers in their names only when both names look like versions
//! (`b11574`, `0.1.43`); otherwise the later measurement is the newer.

use super::machine::Machine;
use crate::backend_kind::{BackendKind, ThroughputFocus};
use crate::product::recipes::tuning::{Recipe, RecipeStatus};
use std::cmp::Ordering;

/// How far a card's memory (or system memory) may differ from another's for the two to count as one
/// class of hardware: not less than a half, not more than twice.
const CLASS_FACTOR: u64 = 2;
/// The flavour of an engine build that runs on the processor alone: no evidence for a PC with a card.
const CPU_FLAVOUR: &str = "cpu";

/// One measured figure: an engine build answered a model at a rate, on a rig.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Evidence {
    pub(crate) backend: BackendKind,
    /// The engine build the figure was measured on, as the engine names it (`b11574`).
    pub(crate) build: String,
    /// The build flavour (`cpu`, `vulkan`); empty is the engine's default.
    pub(crate) flavour: String,
    /// The model it answered, `owner/name/file`: engines are compared on the same model only.
    pub(crate) model: String,
    pub(crate) tokens_per_second: f64,
    /// `YYYY-MM-DD`: orders two builds that cannot be ordered by their names.
    pub(crate) measured_on: String,
    /// The memory of the measured card in MiB; `None` cannot be compared with this machine.
    pub(crate) card_mib: Option<u64>,
    /// How many cards the measurement used; absent is one.
    pub(crate) gpu_count: Option<u32>,
    /// The system memory of the measured machine in MiB.
    pub(crate) ram_mib: Option<u64>,
}

impl Evidence {
    /// The evidence a recipe holds: nothing for an example, for a recipe that states no rate, or
    /// for a backend this build does not know.
    pub(crate) fn of(recipe: &Recipe) -> Option<Self> {
        if recipe.status != RecipeStatus::Measured {
            return None;
        }
        let throughput = recipe.throughput?;
        let provenance = recipe.provenance.as_ref()?;
        Some(Self {
            backend: recipe.engine.backend.parse().ok()?,
            build: recipe.engine.build.clone(),
            flavour: recipe.engine.flavour.clone(),
            model: format!("{}/{}", recipe.model.repo, recipe.model.file),
            tokens_per_second: throughput.decode_tokens_per_second,
            measured_on: provenance.measured_on.clone(),
            card_mib: provenance.vram_mib,
            gpu_count: provenance.gpu_count,
            ram_mib: provenance.ram_mib,
        })
    }

    /// Whether the figure was taken on a rig of the class of this PC.
    fn fits(&self, machine: &Machine) -> bool {
        let memory = !keeps_weights_in_memory(self.backend)
            || matches!(
                (self.ram_mib, machine.ram_mib),
                (Some(measured), Some(here)) if same_class(measured, here)
            );
        self.fits_cards(machine) && memory
    }

    /// Whether the figure was taken on a card of the class of this PC's, the same number of cards,
    /// and a build that is no processor build: the part of [`Self::fits`] that does not read the
    /// system memory.
    fn fits_cards(&self, machine: &Machine) -> bool {
        let card = matches!(
            (self.card_mib, machine.largest_card_mib()),
            (Some(measured), Some(here)) if same_class(measured, here)
        );
        let cards = usize::try_from(self.gpu_count.unwrap_or(1)) == Ok(machine.card_count());
        card && cards && self.flavour != CPU_FLAVOUR
    }
}

impl Evidence {
    /// Whether the figure was taken on this very rig, which is stricter than [`Self::fits`]: the same
    /// number of cards, every card of exactly the memory of the measured one, and, when `uses_ram`,
    /// at least 15/16 of the measured system memory (one PC reports 93184 and 95862 MiB on two days).
    pub(crate) fn same_rig(&self, machine: &Machine, uses_ram: bool) -> bool {
        let cards = usize::try_from(self.gpu_count.unwrap_or(1)) == Ok(machine.card_count());
        let card = self.card_mib.is_some()
            && !machine.cards.is_empty()
            && machine.cards.iter().all(|c| c.memory_mib == self.card_mib);
        let ram = !uses_ram
            || matches!(
                (self.ram_mib, machine.ram_mib),
                (Some(measured), Some(here)) if here.saturating_mul(16) >= measured.saturating_mul(15)
            );
        cards && card && ram && self.flavour != CPU_FLAVOUR
    }
}

/// Whether two memory sizes are of one class.
fn same_class(left: u64, right: u64) -> bool {
    left.saturating_mul(CLASS_FACTOR) >= right && left <= right.saturating_mul(CLASS_FACTOR)
}

/// Whether the engine declares itself built to keep the weights in system memory: its figures then
/// depend on that memory.
fn keeps_weights_in_memory(kind: BackendKind) -> bool {
    kind.capabilities().profile.focus == ThroughputFocus::MoeOffload
}

/// The evidence a list of recipes holds.
pub(crate) fn from_recipes(recipes: &[Recipe]) -> Vec<Evidence> {
    recipes.iter().filter_map(Evidence::of).collect()
}

/// The numbers of a build name that looks like a version (`b11574`, `v0.1.43`, `12.3`), `None` for
/// any other name: a hash or a word has no order of its own.
pub(crate) fn version_numbers(name: &str) -> Option<Vec<u64>> {
    let digits = name
        .strip_prefix(['b', 'v'])
        .unwrap_or(name)
        .split('.')
        .map(|part| {
            let numeric = !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
            numeric.then(|| part.parse::<u64>().ok()).flatten()
        })
        .collect::<Option<Vec<_>>>()?;
    (!digits.is_empty()).then_some(digits)
}

/// Orders two measurements of one engine, the newer last: by the version in the build names when both
/// look like versions, then by the day of the measurement, then by the name for a stable answer.
fn newer(left: (&str, &str), right: (&str, &str)) -> Ordering {
    let by_version = match (version_numbers(left.0), version_numbers(right.0)) {
        (Some(left_numbers), Some(right_numbers)) => left_numbers.cmp(&right_numbers),
        _ => Ordering::Equal,
    };
    by_version
        .then_with(|| left.1.cmp(right.1))
        .then_with(|| left.0.cmp(right.0))
}

/// The middle figure of `rates`, the mean of the two in the middle for an even count.
fn median(mut rates: Vec<f64>) -> f64 {
    rates.sort_by(f64::total_cmp);
    let middle = rates.len() / 2;
    let above = rates.get(middle).copied();
    let below = middle
        .checked_sub(1)
        .and_then(|index| rates.get(index))
        .copied();
    match (rates.len() % 2, below, above) {
        (0, Some(below), Some(above)) => f64::midpoint(below, above),
        (_, _, Some(at)) => at,
        _ => 0.0,
    }
}

/// An engine to place, and the build the person gets of it when the product knows one.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Contender {
    pub(crate) kind: BackendKind,
    pub(crate) reference: Option<String>,
}

/// The figure that speaks for one engine on one model.
#[derive(Clone, Debug, PartialEq)]
struct Speaker {
    build: String,
    flavour: String,
    tokens_per_second: f64,
    /// The figure is not for the build the person gets.
    differs: bool,
}

/// How one engine stands against the others it was measured with.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Standing {
    /// The mean share of the fastest figure on each model compared, 1.0 for the fastest.
    pub(crate) share: f64,
    /// The build and the rate shown for the engine, from the model its comparison below is about.
    pub(crate) build: String,
    pub(crate) tokens_per_second: f64,
    /// Whether that figure is not for the build the person gets.
    pub(crate) build_differs: bool,
    /// The engine that was faster on that model; `None` when this one was fastest everywhere.
    pub(crate) slower_than: Option<BackendKind>,
}

/// What the evidence says: the standing of each engine that was compared, and the groups of engines
/// that were compared with each other.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Comparison {
    pub(crate) standings: Vec<(BackendKind, Standing)>,
    pub(crate) groups: Vec<Vec<BackendKind>>,
}

/// Compares `contenders` on the evidence, for a PC like `machine`.
pub(crate) fn compare(
    machine: &Machine,
    evidence: &[Evidence],
    contenders: &[Contender],
) -> Comparison {
    let usable = evidence
        .iter()
        .filter(|figure| {
            contenders.iter().any(|entry| entry.kind == figure.backend) && figure.fits(machine)
        })
        .collect::<Vec<_>>();
    let mut models = usable
        .iter()
        .map(|figure| figure.model.as_str())
        .collect::<Vec<_>>();
    models.sort_unstable();
    models.dedup();
    let here = machine.largest_card_mib().unwrap_or(0);
    let shares = models
        .into_iter()
        .flat_map(|model| {
            let of_model = usable
                .iter()
                .copied()
                .filter(|figure| figure.model == model)
                .collect::<Vec<_>>();
            shares_on_one_model(model, &of_model, contenders, here)
        })
        .collect::<Vec<_>>();
    Comparison {
        standings: contenders
            .iter()
            .filter_map(|entry| {
                standing_of(entry.kind, &shares).map(|standing| (entry.kind, standing))
            })
            .collect(),
        groups: groups_of(&shares),
    }
}

/// The figure that speaks for one engine on one model for a PC of this class, and the rig it was
/// taken on: what the pair recommendation shows beside a model's speed (`measured_for`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Measured {
    /// The engine build the figure speaks for.
    pub(crate) build: String,
    /// The compute flavour measured, when the recipe names one.
    pub(crate) flavour: String,
    /// The median of that build's figures.
    pub(crate) tokens_per_second: f64,
    /// The figure is not for the build the person gets: the newest measured build speaks.
    pub(crate) build_differs: bool,
    /// `YYYY-MM-DD`, of the figure of that build nearest the median.
    pub(crate) measured_on: String,
    /// The measured rig, as the recipe states it.
    pub(crate) card_mib: Option<u64>,
    pub(crate) gpu_count: Option<u32>,
    pub(crate) ram_mib: Option<u64>,
}

/// What the evidence says of `backend` answering `model` (`owner/name/file`) on a PC like `machine`:
/// the figures that pass the class rule (`Evidence::fits`: the card within a factor of two, the same
/// number of cards, the system memory for an engine that depends on it, never the `cpu` flavour for a
/// PC with a card), the median of the build the person gets (`reference`), else of the newest
/// measured build, in which case `build_differs` says so. `None` when no figure passes.
pub(crate) fn measured_for(
    machine: &Machine,
    evidence: &[Evidence],
    backend: BackendKind,
    model: &str,
    reference: Option<&str>,
) -> Option<Measured> {
    let figures = evidence
        .iter()
        .filter(|figure| figure.backend == backend && figure.model == model && figure.fits(machine))
        .collect::<Vec<_>>();
    measured_among(&figures, reference)
}

/// What the evidence says of a **pack** of an engine's own format (`backend`, `model`) on a PC like
/// `machine`: [`measured_for`] with one difference, the system memory. A pack states its own floor
/// of system memory (`pairs::own_pack`), and the placement has checked this PC against it before a
/// speed is asked for, so the figure's class of system memory is the floor and not a factor of two
/// around the rig the figure was taken on: a figure measured on a PC with more memory speaks for
/// every PC that meets the pack's floors, on a card of the same class. The card rule is unchanged,
/// and the caller has run the judge on the rig of the figure (`speed::same_placement`), so the rig
/// met the floors too.
pub(crate) fn measured_for_pack(
    machine: &Machine,
    evidence: &[Evidence],
    backend: BackendKind,
    model: &str,
    reference: Option<&str>,
) -> Option<Measured> {
    let figures = evidence
        .iter()
        .filter(|figure| {
            figure.backend == backend && figure.model == model && figure.fits_cards(machine)
        })
        .collect::<Vec<_>>();
    measured_among(&figures, reference)
}

/// The figure that speaks for the build the person gets (`reference`), or the newest measured one,
/// among `figures` the class rule has passed.
fn measured_among(figures: &[&Evidence], reference: Option<&str>) -> Option<Measured> {
    let speaker = speaker_of(figures, reference)?;
    let rig = figures
        .iter()
        .copied()
        .filter(|figure| figure.build == speaker.build && figure.flavour == speaker.flavour)
        .min_by(|left, right| {
            let gap =
                |figure: &Evidence| (figure.tokens_per_second - speaker.tokens_per_second).abs();
            gap(left)
                .total_cmp(&gap(right))
                .then_with(|| right.measured_on.cmp(&left.measured_on))
        })?;
    Some(Measured {
        build: speaker.build,
        flavour: speaker.flavour,
        tokens_per_second: speaker.tokens_per_second,
        build_differs: speaker.differs,
        measured_on: rig.measured_on.clone(),
        card_mib: rig.card_mib,
        gpu_count: rig.gpu_count,
        ram_mib: rig.ram_mib,
    })
}

/// One engine's share of the fastest figure on one model.
struct Share {
    model: String,
    backend: BackendKind,
    speaker: Speaker,
    share: f64,
    fastest: BackendKind,
}

/// The shares of the engines measured on one model, on the biggest set of figures that come from one
/// class of card; none when only one engine was.
fn shares_on_one_model(
    model: &str,
    figures: &[&Evidence],
    contenders: &[Contender],
    here: u64,
) -> Vec<Share> {
    let cluster = best_cluster(figures, here);
    let speakers = contenders
        .iter()
        .filter_map(|entry| {
            let own = cluster
                .iter()
                .copied()
                .filter(|figure| figure.backend == entry.kind)
                .collect::<Vec<_>>();
            speaker_of(&own, entry.reference.as_deref()).map(|speaker| (entry.kind, speaker))
        })
        .collect::<Vec<_>>();
    let Some(best) = speakers
        .iter()
        .map(|(_, speaker)| speaker.tokens_per_second)
        .max_by(f64::total_cmp)
    else {
        return Vec::new();
    };
    let fastest = speakers
        .iter()
        .find(|(_, speaker)| speaker.tokens_per_second.total_cmp(&best) == Ordering::Equal)
        .map(|(kind, _)| *kind);
    match (speakers.len() >= 2, fastest) {
        (true, Some(fastest)) => speakers
            .into_iter()
            .map(|(backend, speaker)| Share {
                model: model.to_owned(),
                backend,
                share: speaker.tokens_per_second / best,
                speaker,
                fastest,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// The figures of one model that come from one class of card, as many engines as possible: a set
/// whose cards all lie within a factor of two of each other, the one with the most engines, then the
/// one nearest to this PC's card.
fn best_cluster<'a>(figures: &[&'a Evidence], here: u64) -> Vec<&'a Evidence> {
    let mut best: Vec<&Evidence> = Vec::new();
    let mut best_key = (0_usize, u64::MAX);
    for anchor in figures.iter().filter_map(|figure| figure.card_mib) {
        let members = figures
            .iter()
            .copied()
            .filter(|figure| {
                figure.card_mib.is_some_and(|card| {
                    card >= anchor && card <= anchor.saturating_mul(CLASS_FACTOR)
                })
            })
            .collect::<Vec<_>>();
        let mut engines = members
            .iter()
            .map(|figure| figure.backend.as_str())
            .collect::<Vec<_>>();
        engines.sort_unstable();
        engines.dedup();
        let key = (engines.len(), anchor.abs_diff(here));
        if key.0 > best_key.0 || (key.0 == best_key.0 && key.1 < best_key.1) {
            best_key = key;
            best = members;
        }
    }
    best
}

/// The figure that speaks for an engine on one model, from the figures of its own that the model has.
fn speaker_of(figures: &[&Evidence], reference: Option<&str>) -> Option<Speaker> {
    let on_reference = figures
        .iter()
        .copied()
        .filter(|figure| Some(figure.build.as_str()) == reference)
        .collect::<Vec<_>>();
    let differs = reference.is_some() && on_reference.is_empty();
    let pool = if on_reference.is_empty() {
        figures.to_vec()
    } else {
        on_reference
    };
    let mut flavours = pool
        .iter()
        .map(|figure| figure.flavour.as_str())
        .collect::<Vec<_>>();
    flavours.sort_unstable();
    flavours.dedup();
    flavours
        .into_iter()
        .filter_map(|flavour| {
            let (build, tokens_per_second) = newest_build_median(&pool, flavour)?;
            Some(Speaker {
                build,
                flavour: flavour.to_owned(),
                tokens_per_second,
                differs,
            })
        })
        .max_by(|left, right| left.tokens_per_second.total_cmp(&right.tokens_per_second))
}

/// The newest build of one flavour among `figures`, and the median of the figures of that build.
fn newest_build_median(figures: &[&Evidence], flavour: &str) -> Option<(String, f64)> {
    let of_flavour = figures
        .iter()
        .copied()
        .filter(|figure| figure.flavour == flavour)
        .collect::<Vec<_>>();
    let newest = of_flavour.iter().copied().max_by(|left, right| {
        newer(
            (&left.build, &left.measured_on),
            (&right.build, &right.measured_on),
        )
    })?;
    let rates = of_flavour
        .iter()
        .filter(|figure| figure.build == newest.build)
        .map(|figure| figure.tokens_per_second)
        .collect::<Vec<_>>();
    Some((newest.build.clone(), median(rates)))
}

/// An engine's standing over every model it was compared on. The figure shown is the one of the
/// comparison the standing is about: the model it lost on by most, else the one it was fastest on at
/// the highest rate.
fn standing_of(kind: BackendKind, shares: &[Share]) -> Option<Standing> {
    let mut own = shares
        .iter()
        .filter(|share| share.backend == kind)
        .collect::<Vec<_>>();
    if own.is_empty() {
        return None;
    }
    own.sort_by(|left, right| left.model.cmp(&right.model));
    let mean = own.iter().map(|share| share.share).sum::<f64>() / own.len() as f64;
    let lost = own
        .iter()
        .copied()
        .filter(|share| share.fastest != kind)
        .min_by(|left, right| left.share.total_cmp(&right.share));
    let shown = lost.or_else(|| {
        own.iter().copied().max_by(|left, right| {
            left.speaker
                .tokens_per_second
                .total_cmp(&right.speaker.tokens_per_second)
        })
    })?;
    Some(Standing {
        share: mean,
        build: shown.speaker.build.clone(),
        tokens_per_second: shown.speaker.tokens_per_second,
        build_differs: shown.speaker.differs,
        slower_than: lost.map(|share| share.fastest),
    })
}

/// The groups of engines that share a model: the connected sets, each in the order the engines
/// first appear.
fn groups_of(shares: &[Share]) -> Vec<Vec<BackendKind>> {
    let mut groups: Vec<Vec<BackendKind>> = Vec::new();
    let mut models = shares
        .iter()
        .map(|share| share.model.as_str())
        .collect::<Vec<_>>();
    models.dedup();
    for model in models {
        let members = shares
            .iter()
            .filter(|share| share.model == model)
            .map(|share| share.backend)
            .collect::<Vec<_>>();
        let (touching, apart): (Vec<_>, Vec<_>) = groups
            .into_iter()
            .partition(|group| group.iter().any(|kind| members.contains(kind)));
        groups = apart;
        let mut merged = members;
        for kind in touching.into_iter().flatten() {
            if !merged.contains(&kind) {
                merged.push(kind);
            }
        }
        groups.push(merged);
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_name_that_looks_like_a_version_has_numbers() {
        assert_eq!(version_numbers("b11574"), Some(vec![11574]));
        assert_eq!(version_numbers("0.1.43"), Some(vec![0, 1, 43]));
        assert_eq!(version_numbers("v0.2"), Some(vec![0, 2]));
        assert_eq!(version_numbers("a3f9c12"), None);
        assert_eq!(version_numbers("tq-0.3.1"), None);
        assert_eq!(version_numbers("mtp-fix"), None);
        assert_eq!(version_numbers(""), None);
        assert_eq!(version_numbers("1..2"), None);
    }

    #[test]
    fn builds_are_ordered_by_version_then_by_the_day() {
        let older = ("b9", "2026-10-30");
        let newer_build = ("b10", "2026-10-01");
        assert_eq!(newer(older, newer_build), Ordering::Less);
        // A name that is not a version is ordered by the day of the measurement.
        assert_eq!(
            newer(("a3f9c12", "2026-10-01"), ("0b8e1d4", "2026-10-02")),
            Ordering::Less
        );
        assert_eq!(
            newer(("b10", "2026-10-02"), ("b10", "2026-10-01")),
            Ordering::Greater
        );
    }

    #[test]
    fn the_median_is_not_the_best() {
        assert!((median(vec![60.0, 140.0, 62.0]) - 62.0).abs() < f64::EPSILON);
        assert!((median(vec![60.0, 140.0]) - 100.0).abs() < f64::EPSILON);
        assert!((median(vec![80.0]) - 80.0).abs() < f64::EPSILON);
    }
}
