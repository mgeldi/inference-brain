//! This PC's own use as measured evidence: the speed history the daemon keeps is the record of how
//! fast every model really answered *here*, and a model of the candidate list that the person
//! already ran through Inference Brain speaks with that figure.
//!
//! A profile of the history is the speed of one (model, launch profile) on this PC, filed under the
//! **catalog key** of the model. For every profile of **enough use** — `MIN_DECODE_TOKENS` generated
//! tokens over `MIN_SESSIONS` model processes, enough that one slow or fast request does not decide
//! — the catalog row of that key names the model file; when that file is on disk with the size a
//! candidate states, the candidate whose `model.file` is that file is the model the person ran (for a
//! model folder, Edge0's: the row names the repository's folder and the folder holds the candidate's
//! `model.file` at its size), and its figure is `decode_tokens / decode_seconds`.
//!
//! The figure joins the evidence of the tuning recipes as one `Evidence` made exactly as
//! `engine_recommendation::library` makes one from a recipe: the rate, the engine the row runs, the
//! build registered on it and that build's variant, and the rig it was taken on — here this PC itself, from the hardware
//! inventory (its largest card, its card count, its system memory). The pair recommendation's speed
//! code (`speed`) chooses among the figures as it always does: the median of the build the person
//! gets, in which this figure takes part like any other. **Only the pairs read the history**: the
//! engine ranking is ordered by the recipes alone.
//!
//! Nothing here reads the history file — `model_history` loaded it and its profiles come in as
//! inputs — and the only disk this module touches is the size of a row's model file: one `metadata`
//! call of the path the catalog resolves, the row's `file` as the daemon's launch and the desktop's
//! model list use it. A row whose file is missing, or is of another size, matches nothing: this
//! PC's use measured some other file.
//!
//! **The figures are kept.** The window's watch asks for the ranked snapshot up to four times a
//! second, so `Cache` holds the figures of the last look and keys them by a stamp of everything they
//! are read from — the history file, the catalog file, the version registered on each engine, the
//! candidates and this PC's rig — and reads again only when a stamp moves: a look that changes
//! nothing costs the two `metadata` calls of that stamp. The shape is the recipes' and the
//! candidates' own `Library`: the lock is taken to compare and to store, never across a read of the
//! disk, and the readers (the history loader) are handed in, so a test counts the reads. A model
//! file whose size moves **on disk alone**, with none of the stamped inputs moving, keeps the figure
//! it had until the next stamp moves: the same staleness the catalog's own `available` rows and the
//! cached candidates carry, and one the setup's own catalog write ends.
//!
//! Start at `usage_evidence` for the figures and at `Cache::figures` for keeping them.

use super::offer::Offer;
use super::world::EngineFact;
use crate::backend_kind::BackendKind;
use crate::clock;
use crate::model_history::ModelProfileHistory;
use crate::product::ModelSummary;
use crate::product::engine_recommendation::{Evidence, Machine};
use crate::sync::LockExt;
use std::path::Path;
use std::sync::Mutex;
use std::time::SystemTime;

/// The least a profile must have generated on this PC for its rate to say what this PC is like:
/// enough use that one slow or fast request does not decide.
pub(crate) const MIN_DECODE_TOKENS: u64 = 2_000;
/// The least number of model processes a figure is taken over: enough use that one slow or fast
/// request does not decide.
pub(crate) const MIN_SESSIONS: u64 = 3;
/// The milliseconds of one day: the unit the day a figure carries is counted in.
const MILLISECONDS_A_DAY: u64 = 86_400_000;
/// The whole days from the epoch to `9999-12-31`, the last day a four-digit year names: a
/// millisecond count past that reads as that day, so the day arithmetic never runs out of numbers
/// and the day never grows a digit.
const MAX_DAYS: i64 = 2_932_896;
/// The days from `0000-03-01` to the epoch, the shift that makes February the last month of the
/// year the day arithmetic counts.
const DAYS_TO_EPOCH: i64 = 719_468;
/// The days of one 400-year era of the Gregorian calendar, and the years in it.
const DAYS_PER_ERA: i64 = 146_097;
const YEARS_PER_ERA: i64 = 400;

/// Everything `usage_evidence` reads, as inputs: the profiles of this PC's speed history as
/// `model_history` loaded them, the rows of the catalog, the candidates the recommendation ranks,
/// the engines with the build registered on each, and this machine.
pub(crate) struct Usage<'a> {
    pub(crate) history: &'a [ModelProfileHistory],
    pub(crate) models: &'a [ModelSummary],
    pub(crate) offers: &'a [&'a Offer],
    pub(crate) engines: &'a [EngineFact],
    pub(crate) machine: &'a Machine,
}

/// One candidate a profile names, with the engine and the build the row runs on and the rate this
/// PC answered at: what a figure is made of.
struct Found<'a> {
    offer: &'a Offer,
    backend: BackendKind,
    build: String,
    flavour: String,
    rate: f64,
}

/// One figure with the candidate it belongs to and the tokens behind it: what decides which profile
/// speaks for a candidate.
struct Figure {
    candidate: String,
    tokens: u64,
    evidence: Evidence,
}

/// The measured figures this PC's own use gives the pair recommendation: one per candidate the
/// person ran, taken from the profile of it that generated the most tokens.
pub(crate) fn usage_evidence(usage: &Usage<'_>) -> Vec<Evidence> {
    let mut figures: Vec<Figure> = Vec::new();
    for profile in usage.history.iter().filter(|profile| enough_use(profile)) {
        if let Some(found) = model_run_here(usage, profile) {
            figures.push(Figure {
                candidate: found.offer.id.clone(),
                tokens: profile.history.decode_tokens,
                evidence: figure_of(usage, profile, &found),
            });
        }
    }
    spoken_by_the_most(figures)
}

/// Enough use that one slow or fast request does not decide what this PC is like.
fn enough_use(profile: &ModelProfileHistory) -> bool {
    profile.history.decode_tokens >= MIN_DECODE_TOKENS && profile.history.sessions >= MIN_SESSIONS
}

/// The candidate a profile names: the catalog row of its model key, the engine and the build that
/// row runs on, the rate the model answered here, and the candidate that file is offered as. `None`
/// for a model the catalog does not have, an engine this build does not know, a rate the history
/// cannot state, a file that is not on disk at the size a candidate states, or an engine with no
/// registered build to name.
fn model_run_here<'a>(usage: &'a Usage<'_>, profile: &ModelProfileHistory) -> Option<Found<'a>> {
    let row = usage.models.iter().find(|row| row.key == profile.model)?;
    let backend = row.backend.parse::<BackendKind>().ok()?;
    let (build, flavour) = registered_build(usage.engines, backend)?;
    let rate = profile.history.decode_tps?;
    let bytes = artifact_bytes(Path::new(&row.artifact));
    let offer = usage.offers.iter().copied().find(|offer| match bytes {
        Some(bytes) => is_the_row_file(offer, &row.artifact, bytes),
        None => is_the_row_folder(offer, &row.artifact),
    })?;
    Some(Found {
        offer,
        backend,
        build,
        flavour,
        rate,
    })
}

/// The build registered on the engine the row runs, as the engine ranking reads it, and the variant
/// of that build. `None` when this PC has no registered build for it: the figure would have no build
/// to speak for, and the person has no installation of that engine the recommendation could offer
/// them.
fn registered_build(engines: &[EngineFact], backend: BackendKind) -> Option<(String, String)> {
    let engine = engines.iter().find(|engine| engine.kind == backend)?;
    Some((engine.installed.clone()?, engine.flavour.clone()))
}

/// The bytes of the model file a catalog row names, at the path the catalog resolves it to: one
/// `metadata` call. `None` when the file is not there, is not a file, or cannot be read.
fn artifact_bytes(artifact: &Path) -> Option<u64> {
    std::fs::metadata(artifact)
        .ok()
        .filter(|meta| meta.is_file())
        .map(|meta| meta.len())
}

/// Whether a candidate is the model of the row: the base name of the row's file is the candidate's
/// `model.file`, and the file on disk has the size the candidate states. A file of another size is
/// another quant, and a candidate of it was never run here as this file.
fn is_the_row_file(offer: &Offer, artifact: &str, bytes: u64) -> bool {
    let file = Path::new(artifact);
    let named = Path::new(&offer.file);
    file.file_name() == named.file_name() && offer.size_bytes == Some(bytes)
}

/// Whether a model folder (Edge0's) is the model of the row: the row names the repository's folder,
/// as the setup registers it (`world::row_of`), and the candidate's `model.file` inside it has the
/// size the candidate states. Edge0's row names a folder, which no file size matches, so without
/// this its own use never spoke for it.
fn is_the_row_folder(offer: &Offer, artifact: &str) -> bool {
    let folder = Path::new(artifact);
    offer.is_folder()
        && folder.ends_with(offer.repo.split('/').collect::<std::path::PathBuf>())
        && artifact_bytes(
            &offer
                .file
                .split('/')
                .fold(folder.to_path_buf(), |path, part| path.join(part)),
        ) == offer.size_bytes
}

/// The figure of one profile: the rate this PC answered at, the engine, build and variant of the row, and
/// the rig — this PC, from the hardware inventory. Every field of the recipe's `Evidence` is filled
/// the same way; the struct names no place a figure came from, so this says no more.
fn figure_of(usage: &Usage<'_>, profile: &ModelProfileHistory, found: &Found<'_>) -> Evidence {
    Evidence {
        backend: found.backend,
        build: found.build.clone(),
        // The variant of the registered build, so that the figure joins the median of the
        // recipes of the same build (`speaker_of` picks the fastest flavour): filed under no
        // flavour, one figure of a mixed workload outranked every measurement of its build.
        flavour: found.flavour.clone(),
        model: found.offer.model_key(),
        tokens_per_second: found.rate,
        measured_on: day_of_ms(profile.history.last_used_ms.unwrap_or_else(clock::unix_ms)),
        card_mib: usage.machine.largest_card_mib(),
        gpu_count: u32::try_from(usage.machine.card_count()).ok(),
        ram_mib: usage.machine.ram_mib,
    }
}

/// One figure per candidate: where two profiles of one candidate qualify, the one that generated
/// more tokens speaks. The order is by candidate, so the evidence list of a snapshot does not move
/// between looks.
fn spoken_by_the_most(mut figures: Vec<Figure>) -> Vec<Evidence> {
    figures.sort_by(|left, right| {
        left.candidate
            .cmp(&right.candidate)
            .then(right.tokens.cmp(&left.tokens))
    });
    figures.dedup_by(|left, right| left.candidate == right.candidate);
    figures.into_iter().map(|figure| figure.evidence).collect()
}

/// The day a figure of this PC's own use carries: the whole day of a millisecond count since the
/// epoch, in UTC, as `YYYY-MM-DD` — the shape every measured figure's day takes. A count that does
/// not fit the day arithmetic reads as the last day a four-digit year names.
pub(crate) fn day_of_ms(milliseconds: u64) -> String {
    let days = i64::try_from(milliseconds / MILLISECONDS_A_DAY)
        .ok()
        .filter(|days| *days <= MAX_DAYS)
        .unwrap_or(MAX_DAYS);
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

/// The calendar date of a day counted from 1970-01-01 (a day before the epoch counts backwards):
/// the proleptic Gregorian rule, cut into 400-year eras, the year of the era, the day of the year
/// and the month counted from March — which is why January and February take the year after. No
/// table of month lengths, and no calendar library.
fn civil_from_days(days: i64) -> (i64, u8, u8) {
    let shifted = days + DAYS_TO_EPOCH;
    let era = floor_div(shifted, DAYS_PER_ERA);
    let day_of_era = shifted - era * DAYS_PER_ERA;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * YEARS_PER_ERA;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_of_year = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_of_year + 2) / 5 + 1;
    let month = if month_of_year < 10 {
        month_of_year + 3
    } else {
        month_of_year - 9
    };
    let year = if month <= 2 { year + 1 } else { year };
    (
        year,
        u8::try_from(month).unwrap_or(1),
        u8::try_from(day).unwrap_or(1),
    )
}

/// `left / right` rounded towards minus infinity: Rust's division truncates towards zero, which for
/// a day before the epoch would name the era above.
fn floor_div(left: i64, right: i64) -> i64 {
    if left < 0 {
        (left - (right - 1)) / right
    } else {
        left / right
    }
}

/// A file as the caches of this tree tell it apart: its length and the time of its last write;
/// `None` for a file that is not there, and for anything that is not a plain file (the history's own
/// reader refuses those, so they are no evidence and stay nothing kept).
type FileStamp = Option<(u64, Option<SystemTime>)>;

/// Where the figures come from: the history file of this PC, the catalog file its rows were read
/// from, and everything `usage_evidence` reads once the history is loaded.
pub(crate) struct Source<'a> {
    pub(crate) history_path: &'a Path,
    pub(crate) catalog_path: &'a Path,
    pub(crate) models: &'a [ModelSummary],
    pub(crate) offers: &'a [&'a Offer],
    pub(crate) engines: &'a [EngineFact],
    pub(crate) machine: &'a Machine,
}

/// Everything the kept figures are keyed by: the two files they are read from (one `metadata` call
/// each) and what the snapshot already holds — the version and variant registered on each engine, the candidates those files are matched against, and the rig of this PC that
/// every figure carries.
#[derive(Clone, Debug, PartialEq)]
struct Stamp {
    history: FileStamp,
    catalog: FileStamp,
    runtimes: Vec<(BackendKind, String, String)>,
    offers: Vec<(String, String, Option<u64>)>,
    rig: (Option<u64>, usize, Option<u64>),
}

impl Stamp {
    /// The stamp of one look at `source`.
    fn of(source: &Source<'_>) -> Self {
        Self {
            history: file_stamp(source.history_path),
            catalog: file_stamp(source.catalog_path),
            runtimes: source
                .engines
                .iter()
                .map(|engine| {
                    let installed = engine.installed.clone().unwrap_or_default();
                    (engine.kind, installed, engine.flavour.clone())
                })
                .collect(),
            offers: source
                .offers
                .iter()
                .map(|offer| (offer.id.clone(), offer.file.clone(), offer.size_bytes))
                .collect(),
            rig: (
                source.machine.largest_card_mib(),
                source.machine.card_count(),
                source.machine.ram_mib,
            ),
        }
    }
}

/// The stamp of one file: its length and the time of its last write, `None` when no plain file is
/// there. `symlink_metadata` is the history's own reader's view: it refuses a link it did not open.
fn file_stamp(path: &Path) -> FileStamp {
    std::fs::symlink_metadata(path)
        .ok()
        .filter(|meta| meta.is_file())
        .map(|meta| (meta.len(), meta.modified().ok()))
}

/// One look's figures and the stamp they were read at.
struct Cached {
    stamp: Stamp,
    figures: Vec<Evidence>,
}

/// The figures of this PC's own use, kept until a stamp moves: the window's watch asks for the
/// ranked snapshot up to four times a second, and the recipes' and the candidates' directories are
/// kept by the same rule.
///
/// Lock: `slot` is taken to compare and to store, never across a read of the disk.
#[derive(Default)]
pub(crate) struct Cache {
    slot: Mutex<Option<Cached>>,
}

impl Cache {
    /// The figures of `source`: kept from the last look while every stamp is the same, else read now
    /// and stored. `read` loads the history of this PC (bounded, without its writer lock); a look
    /// that changes nothing asks it for nothing and costs the stamp's two `metadata` calls.
    pub(crate) fn figures(
        &self,
        source: &Source<'_>,
        read: &dyn Fn(&Path) -> Vec<ModelProfileHistory>,
    ) -> Vec<Evidence> {
        let stamp = Stamp::of(source);
        if let Some(cached) = self
            .slot
            .lock_recover()
            .as_ref()
            .filter(|cached| cached.stamp == stamp)
        {
            return cached.figures.clone();
        }
        let history = read(source.history_path);
        let figures = usage_evidence(&Usage {
            history: &history,
            models: source.models,
            offers: source.offers,
            engines: source.engines,
            machine: source.machine,
        });
        *self.slot.lock_recover() = Some(Cached {
            stamp,
            figures: figures.clone(),
        });
        figures
    }
}
