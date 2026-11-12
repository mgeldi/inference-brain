//! The rules a tuning recipe must obey after it parses, so that a refusal can name the recipe and
//! the field instead of the parser's offset. Start at `validate`.
//!
//! Three rules of the format are the whole reason the loader is not a `Deserialize` call:
//!
//! - **provenance**: the table and its four parts must say something, and `measured_on` must be a
//!   date;
//! - **public only**: no value may name a file of a machine (an absolute path, a home directory, a
//!   drive, a `..` reference) or a private place (a mail address, a URL, a host);
//! - **shape**: the identifiers are catalog keys, the repository is `owner/name`, the backend is a
//!   backend of this crate, the counts are in range and the sampling texts are numbers.
//!
//! The private-name rule catches the *shapes* a private reference takes. The names themselves are
//! the repository's privacy gate's, which reads every file the change adds.

use super::error::TuningError;
use super::types::{Knobs, LayerCount, Recipe, RecipeStatus};
use crate::backend_kind::BackendKind;
use crate::ident::{self, IdentKind, MAX_KEY_BYTES};

/// The most characters a free text of a recipe may hold: a value longer than this is a document
/// pasted in, not a sentence about a measurement.
pub(crate) const MAX_TEXT_CHARS: usize = 240;
/// The largest context this format states, in tokens.
pub(crate) const MAX_CONTEXT: u64 = 1_048_576;
/// The most parallel slots a recipe asks for.
const MAX_PARALLEL: u64 = 64;
/// The most CPU threads a recipe states.
const MAX_THREADS: u64 = 512;
/// The most layers a recipe can put on a GPU.
const MAX_LAYERS: u64 = 512;
/// The largest file a recipe states, in bytes: 1 TiB, far past any weights file.
pub(crate) const MAX_FILE_BYTES: u64 = 1 << 40;
/// The most cards a measurement used.
const MAX_GPUS: u64 = 64;
/// The most system memory a measurement states, in MiB: 16 TiB.
const MAX_MEMORY_MIB: u64 = 1 << 24;
/// The most tokens per second a measurement states: far past any engine, so a typo is caught.
const MAX_TOKENS_PER_SECOND: f64 = 100_000.0;

pub(crate) fn validate(name: &str, recipe: &Recipe) -> Result<(), TuningError> {
    check_public(name, recipe)?;
    check_identity(name, recipe)?;
    check_provenance(name, recipe)?;
    check_sizes(name, recipe)?;
    check_throughput(name, recipe)?;
    check_knobs(name, &recipe.knobs)?;
    check_requirements(name, recipe)
}

/// The numbers a recipe states about the file and the machine, as a count a window can word: a
/// size of nothing, no card, or a memory past anything a machine has is the file's error.
fn check_sizes(name: &str, recipe: &Recipe) -> Result<(), TuningError> {
    ranged(
        name,
        "model.size_bytes",
        recipe.model.size_bytes,
        1,
        MAX_FILE_BYTES,
    )?;
    let Some(provenance) = &recipe.provenance else {
        return Ok(());
    };
    ranged(
        name,
        "provenance.gpu_count",
        provenance.gpu_count.map(u64::from),
        1,
        MAX_GPUS,
    )?;
    ranged(
        name,
        "provenance.ram_mib",
        provenance.ram_mib,
        1,
        MAX_MEMORY_MIB,
    )
}

/// A throughput figure is a measurement: it needs the `measured` status (an example's number is
/// invented, and the loader never presents an unlabelled number as a measurement) and a rate a
/// machine can have.
fn check_throughput(name: &str, recipe: &Recipe) -> Result<(), TuningError> {
    let Some(throughput) = &recipe.throughput else {
        return Ok(());
    };
    if recipe.status != RecipeStatus::Measured {
        return Err(TuningError::ThroughputUnmeasured {
            name: name.to_owned(),
        });
    }
    let rate = throughput.decode_tokens_per_second;
    if rate.is_finite() && rate > 0.0 && rate <= MAX_TOKENS_PER_SECOND {
        return Ok(());
    }
    Err(TuningError::ThroughputRange {
        name: name.to_owned(),
        value: rate,
        most: MAX_TOKENS_PER_SECOND,
    })
}

/// Every string a file states, with the field that holds it, in the order the tables read.
fn strings(recipe: &Recipe) -> Vec<(String, String)> {
    let mut values = Vec::new();
    for (field, value) in [
        ("id", &recipe.id),
        ("label", &recipe.label),
        ("summary", &recipe.summary),
        ("summary_de", &recipe.summary_de),
        ("model.repo", &recipe.model.repo),
        ("model.file", &recipe.model.file),
        ("model.quant", &recipe.model.quant),
        ("engine.backend", &recipe.engine.backend),
        ("engine.build", &recipe.engine.build),
        ("engine.flavour", &recipe.engine.flavour),
    ] {
        push(&mut values, field, value);
    }
    push_knobs(&mut values, "knobs", &recipe.knobs);
    if let Some(provenance) = &recipe.provenance {
        for (field, value) in [
            ("provenance.measured_on", &provenance.measured_on),
            ("provenance.hardware", &provenance.hardware),
            ("provenance.backend_revision", &provenance.backend_revision),
            ("provenance.method", &provenance.method),
        ] {
            push(&mut values, field, value);
        }
    }
    for (index, need) in recipe.requires.iter().enumerate() {
        push(
            &mut values,
            &format!("requires[{index}].build"),
            &need.build,
        );
        push(
            &mut values,
            &format!("requires[{index}].reason"),
            &need.reason,
        );
        push_knobs(
            &mut values,
            &format!("requires[{index}].upstream_fallback"),
            &need.upstream_fallback,
        );
    }
    values
}

fn push(values: &mut Vec<(String, String)>, field: &str, value: &str) {
    values.push((field.to_owned(), value.to_owned()));
}

fn push_knobs(values: &mut Vec<(String, String)>, prefix: &str, knobs: &Knobs) {
    for (key, value) in knobs.entries() {
        push(values, &format!("{prefix}.{key}"), &value);
    }
}

/// A value is refused before its field: the words of a refusal repeat it, so a private name never
/// reaches a log.
fn check_public(name: &str, recipe: &Recipe) -> Result<(), TuningError> {
    for (field, value) in strings(recipe) {
        if looks_private(&value) {
            return Err(TuningError::PrivateName {
                name: name.to_owned(),
                field,
                value,
            });
        }
        if looks_like_path(&value) {
            return Err(TuningError::LocalPath {
                name: name.to_owned(),
                field,
                value,
            });
        }
        if value.chars().count() > MAX_TEXT_CHARS {
            return Err(TuningError::TooLong {
                name: name.to_owned(),
                field,
                max: MAX_TEXT_CHARS,
            });
        }
    }
    Ok(())
}

fn check_identity(name: &str, recipe: &Recipe) -> Result<(), TuningError> {
    key(name, "id", &recipe.id)?;
    // A path inside the repository, `/` between folders, as a candidate's `model.file` is: the
    // file a recipe measured is matched to the candidate by repository and path.
    (recipe.model.file.split('/')).try_for_each(|part| key(name, "model.file", part))?;
    key(name, "engine.build", &recipe.engine.build)?;
    for (field, value) in [
        ("model.quant", &recipe.model.quant),
        ("engine.flavour", &recipe.engine.flavour),
    ] {
        if !value.is_empty() {
            key(name, field, value)?;
        }
    }
    let parts = recipe.model.repo.split('/').collect::<Vec<_>>();
    if parts.len() != 2 {
        return Err(TuningError::ModelRepo {
            name: name.to_owned(),
            value: recipe.model.repo.clone(),
        });
    }
    for part in parts {
        key(name, "model.repo", part)?;
    }
    recipe
        .engine
        .backend
        .parse::<BackendKind>()
        .map_err(|source| TuningError::Backend {
            name: name.to_owned(),
            source,
        })?;
    Ok(())
}

fn check_provenance(name: &str, recipe: &Recipe) -> Result<(), TuningError> {
    let Some(provenance) = &recipe.provenance else {
        return Err(TuningError::ProvenanceMissing {
            name: name.to_owned(),
        });
    };
    for (field, value) in [
        ("measured_on", &provenance.measured_on),
        ("hardware", &provenance.hardware),
        ("backend_revision", &provenance.backend_revision),
        ("method", &provenance.method),
    ] {
        if value.trim().is_empty() {
            return Err(TuningError::ProvenanceEmpty {
                name: name.to_owned(),
                field,
            });
        }
    }
    if !is_date(&provenance.measured_on) {
        return Err(TuningError::ProvenanceDate {
            name: name.to_owned(),
            value: provenance.measured_on.clone(),
        });
    }
    if provenance.vram_mib == Some(0) {
        return Err(TuningError::OutOfRange {
            name: name.to_owned(),
            field: "provenance.vram_mib".into(),
            value: 0,
            least: 1,
            most: u64::MAX,
        });
    }
    Ok(())
}

fn check_knobs(name: &str, knobs: &Knobs) -> Result<(), TuningError> {
    count(name, "knobs.context", knobs.context, 1, MAX_CONTEXT)?;
    count(name, "knobs.parallel", knobs.parallel, 1, MAX_PARALLEL)?;
    count(name, "knobs.batch", knobs.batch, 1, MAX_CONTEXT)?;
    count(name, "knobs.threads", knobs.threads, 1, MAX_THREADS)?;
    count(
        name,
        "knobs.reasoning_budget",
        knobs.reasoning_budget,
        0,
        MAX_CONTEXT,
    )?;
    count(
        name,
        "knobs.gpu_layers",
        match knobs.gpu_layers {
            Some(LayerCount::Count(layers)) => Some(layers),
            _ => None,
        },
        0,
        MAX_LAYERS,
    )?;
    if let Some(value) = &knobs.kv_cache {
        key(name, "knobs.kv_cache", value)?;
    }
    for (field, value) in [
        ("knobs.temperature", &knobs.temperature),
        ("knobs.top_p", &knobs.top_p),
        ("knobs.top_k", &knobs.top_k),
        ("knobs.min_p", &knobs.min_p),
    ] {
        if let Some(text) = value {
            number(name, field, text)?;
        }
    }
    Ok(())
}

fn check_requirements(name: &str, recipe: &Recipe) -> Result<(), TuningError> {
    for (index, need) in recipe.requires.iter().enumerate() {
        key(name, &format!("requires[{index}].build"), &need.build)?;
        if need.reason.trim().is_empty() {
            return Err(TuningError::RequirementReason {
                name: name.to_owned(),
                build: need.build.clone(),
            });
        }
        check_knobs(name, &need.upstream_fallback)?;
    }
    Ok(())
}

fn key(name: &str, field: &str, value: &str) -> Result<(), TuningError> {
    ident::validate(IdentKind::Key(field), value, MAX_KEY_BYTES).map_err(|source| {
        TuningError::Ident {
            name: name.to_owned(),
            field: field.to_owned(),
            source,
        }
    })
}

fn count(
    name: &str,
    field: &str,
    value: Option<u32>,
    least: u64,
    most: u64,
) -> Result<(), TuningError> {
    ranged(name, field, value.map(u64::from), least, most)
}

fn ranged(
    name: &str,
    field: &str,
    value: Option<u64>,
    least: u64,
    most: u64,
) -> Result<(), TuningError> {
    let Some(value) = value else {
        return Ok(());
    };
    if (least..=most).contains(&value) {
        return Ok(());
    }
    Err(TuningError::OutOfRange {
        name: name.to_owned(),
        field: field.to_owned(),
        value,
        least,
        most,
    })
}

fn number(name: &str, field: &str, text: &str) -> Result<(), TuningError> {
    if text.parse::<f64>().is_ok_and(|value| value.is_finite()) {
        return Ok(());
    }
    Err(TuningError::NotANumber {
        name: name.to_owned(),
        field: field.to_owned(),
        value: text.to_owned(),
    })
}

/// A value that reads as a place on a machine: absolute, relative, a home, a drive, a share.
pub(crate) fn looks_like_path(value: &str) -> bool {
    let text = value.replace('\\', "/");
    let drive = text
        .as_bytes()
        .first()
        .is_some_and(|byte| byte.is_ascii_alphabetic())
        && text.as_bytes().get(1) == Some(&b':');
    text.starts_with('/')
        || text.starts_with('.')
        || text.starts_with("~/")
        || drive
        || [
            "/home/",
            "/mnt/",
            "/media/",
            "/opt/",
            "/root/",
            "/srv/",
            "/tmp/",
            "/var/",
            "/users/",
            "/private/",
        ]
        .iter()
        .any(|needle| text.contains(needle))
}

/// A value that reads as a place of one account, one host or one project: a mail address, a URL, a
/// hostname, a machine name.
pub(crate) fn looks_private(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    [
        "@",
        "://",
        "www.",
        ".local",
        ".internal",
        ".corp",
        ".lan",
        "localhost",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

/// `YYYY-MM-DD`, the one date shape a provenance (or a curated statement) takes: four digits, a month and a day. The
/// calendar is not checked beyond the ranges, so 31 April passes and `last Tuesday` does not.
pub(crate) fn is_date(text: &str) -> bool {
    let parts = text.split('-').collect::<Vec<_>>();
    let [year, month, day] = parts.as_slice() else {
        return false;
    };
    let (Some(year), Some(month), Some(day)) = (
        year.parse::<u16>().ok(),
        month.parse::<u8>().ok(),
        day.parse::<u8>().ok(),
    ) else {
        return false;
    };
    year.to_string().len() == 4
        && (2000..=2100).contains(&year)
        && (1..=12).contains(&month)
        && (1..=31).contains(&day)
}
