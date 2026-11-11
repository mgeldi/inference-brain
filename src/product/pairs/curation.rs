//! What the maintainer states about a candidate beyond what is measured: whether the model is still
//! current, where the pair may lead the list, and the role it plays on a class of hardware. The
//! statements are data of the candidates file (`standing`, `leads`, `[[candidate.curated]]`), read
//! and checked here after the parse like `quality`; no engine and no model is named in code. A
//! candidate that states none gets `Curation::default()`, which changes nothing about how it ranks.

use super::candidate::{Candidate, CandidateCurated};
use super::error::PairsError;
use super::judge::Pools;
use super::offer::Offer;
use super::speed::same_placement;
use super::types::Placement;
use super::world::World;
use crate::product::recipes::tuning::is_date;

/// The largest memory a curated class may name, MiB (16 TiB): far past any PC, so that a typo in
/// the unit is refused.
const MAX_CLASS_MIB: u64 = 1 << 24;

/// Whether the maintainer still stands behind the model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Standing {
    #[default]
    Current,
    Legacy,
}

/// Where the pair may be the overall top of a list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Leads {
    #[default]
    Anywhere,
    /// Only on a PC where the pair is measured or curated.
    WhereBacked,
}

/// The role the maintainer gives a pair on a class of hardware.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CuratedRole {
    Speed,
    Balanced,
    Quality,
}

/// One statement: on a PC with at least `card_mib` of card and `ram_mib` of system memory the pair
/// plays `role`; `stated_on` is the day the maintainer said so.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Curated {
    pub(crate) role: CuratedRole,
    pub(crate) card_mib: u64,
    pub(crate) ram_mib: u64,
    pub(crate) stated_on: String,
}

/// Everything a candidate states about its standing, its lead and its roles.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Curation {
    pub(crate) standing: Standing,
    pub(crate) leads: Leads,
    pub(crate) curated: Vec<Curated>,
}

/// The statements of `candidate`, checked: known words, a class that can exist, a date, and no
/// statement twice.
pub(super) fn curation_of(name: &str, candidate: &Candidate) -> Result<Curation, PairsError> {
    let standing = word(
        name,
        "standing",
        candidate.standing.as_deref(),
        &[("current", Standing::Current), ("legacy", Standing::Legacy)],
        "current, legacy",
    )?;
    let leads = word(
        name,
        "leads",
        candidate.leads.as_deref(),
        &[
            ("anywhere", Leads::Anywhere),
            ("where_backed", Leads::WhereBacked),
        ],
        "anywhere, where_backed",
    )?;
    let mut curated: Vec<Curated> = Vec::with_capacity(candidate.curated.len());
    for (index, raw) in candidate.curated.iter().enumerate() {
        let statement = curated_one(name, index, raw)?;
        let same = |other: &&Curated| {
            (other.role, other.card_mib, other.ram_mib)
                == (statement.role, statement.card_mib, statement.ram_mib)
        };
        if curated.iter().any(|other| same(&other)) {
            return Err(PairsError::CuratedRepeated {
                name: name.to_owned(),
                role: raw.role.clone(),
                card_mib: raw.card_mib,
                ram_mib: raw.ram_mib,
            });
        }
        curated.push(statement);
    }
    Ok(Curation {
        standing,
        leads,
        curated,
    })
}

/// The word of an optional key: `None` is the first of `words`, the default of the format.
fn word<T: Copy + Default>(
    name: &str,
    field: &str,
    found: Option<&str>,
    words: &[(&str, T)],
    allowed: &'static str,
) -> Result<T, PairsError> {
    let Some(found) = found else {
        return Ok(T::default());
    };
    words
        .iter()
        .find(|(word, _)| *word == found)
        .map(|(_, value)| *value)
        .ok_or_else(|| PairsError::Word {
            name: name.to_owned(),
            field: field.to_owned(),
            value: found.to_owned(),
            allowed,
        })
}

/// One `[[candidate.curated]]` entry, checked.
fn curated_one(name: &str, index: usize, raw: &CandidateCurated) -> Result<Curated, PairsError> {
    let field = |key: &str| format!("curated[{index}].{key}");
    let role = match raw.role.as_str() {
        "speed" => CuratedRole::Speed,
        "balanced" => CuratedRole::Balanced,
        "quality" => CuratedRole::Quality,
        other => {
            return Err(PairsError::Word {
                name: name.to_owned(),
                field: field("role"),
                value: other.to_owned(),
                allowed: "speed, balanced, quality",
            });
        }
    };
    for (key, value) in [("card_mib", raw.card_mib), ("ram_mib", raw.ram_mib)] {
        if !(1..=MAX_CLASS_MIB).contains(&value) {
            return Err(PairsError::OutOfRange {
                name: name.to_owned(),
                field: field(key),
                value,
                least: 1,
                most: MAX_CLASS_MIB,
            });
        }
    }
    if !is_date(&raw.stated_on) {
        return Err(PairsError::Date {
            name: name.to_owned(),
            field: field("stated_on"),
            value: raw.stated_on.clone(),
        });
    }
    Ok(Curated {
        role,
        card_mib: raw.card_mib,
        ram_mib: raw.ram_mib,
        stated_on: raw.stated_on.clone(),
    })
}

/// What backs a pair on this machine: a figure taken on this very rig, a statement of the maintainer
/// for a class this machine reaches, or neither (an estimate).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Backing {
    pub(crate) measured: bool,
    pub(crate) curated: bool,
}

impl Backing {
    /// Measured or curated: the one test a pair that leads `where_backed` must pass.
    pub(crate) fn backed(self) -> bool {
        self.measured || self.curated
    }
}

impl Curation {
    /// The statements whose class `pools` reaches: at least that card and that system memory.
    pub(crate) fn applying<'a>(&'a self, pools: &'a Pools) -> impl Iterator<Item = &'a Curated> {
        let reaches = |have: Option<u64>, need: u64| have.is_some_and(|have| have >= need);
        (self.curated.iter()).filter(move |c| {
            reaches(pools.card_mib, c.card_mib) && reaches(pools.ram_mib, c.ram_mib)
        })
    }

    /// Whether the pair may be the overall top, given what backs it here.
    pub(crate) fn may_lead(&self, backing: Backing) -> bool {
        self.standing == Standing::Current && (self.leads == Leads::Anywhere || backing.backed())
    }
}

/// What backs `offer` placed as `placement` on this machine. Measured is the strict rig match
/// (`Evidence::same_rig`) of a figure of the same model on the same engine, placed the same way.
pub(crate) fn backing(world: &World<'_>, offer: &Offer, placement: &Placement) -> Backing {
    let uses_ram = placement.ram_mib.is_some();
    let model = offer.model_key();
    let measured = world.evidence.iter().any(|figure| {
        figure.backend == offer.backend
            && figure.model == model
            && figure.same_rig(world.machine, uses_ram)
            && same_placement(offer, figure, placement.kind)
    });
    Backing {
        measured,
        curated: offer.curation.applying(&world.pools).next().is_some(),
    }
}
