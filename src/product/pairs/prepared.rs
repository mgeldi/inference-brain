//! Where the files of a prepared model are, and the steps and row arguments of its candidate with
//! those places filled in. Pure text: nothing here reads a file or starts a program. The candidate
//! was checked at load (`check`, which asks `unknown_word` here), so a placeholder that is still
//! unknown when it is expanded is an error, never passed through. `service::prepare_model` runs
//! what `runs` returns.

use super::judge::{Pools, launch_reserve, low_ram_applies};
use super::offer::Offer;
use std::path::{Path, PathBuf};

/// One step of the preparation with its places filled in: the tool below the runtime, its
/// arguments, and the file it makes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Run {
    pub(crate) tool: String,
    pub(crate) args: Vec<String>,
    pub(crate) makes: PathBuf,
    /// The model is ready without this step (`CandidatePrepare::optional`).
    pub(crate) optional: bool,
    /// The step imports llama.cpp's gguf-py, checked right before it starts.
    pub(crate) gguf_py: bool,
    /// What the step fetches, in bytes, where the candidate states it (`CandidatePrepare`).
    pub(crate) download_bytes: Option<u64>,
}

/// A placeholder that has no place, or a place that is not text.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum ExpandError {
    #[error("`{{{word}}}` is not a place of this model")]
    Unknown { word: String },
    #[error("the place {} is not text", .path.display())]
    NotText { path: PathBuf },
}

/// The places a candidate's text names: `{model}`, `{work}`, `{extraN}`, in a row `{reserve}`, and
/// in a step's arguments `{runtime}`, the folder of the engine's runtime (its `data/` files).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Places {
    model: PathBuf,
    work: PathBuf,
    extras: Vec<PathBuf>,
    /// The engine's memory reserve on the largest card, in MiB, where the card is known.
    reserve: Option<u64>,
    /// The runtime's folder, where the steps run.
    runtime: Option<PathBuf>,
}

impl Places {
    /// The folder the preparation works in.
    pub(crate) fn work(&self) -> &Path {
        &self.work
    }

    /// These places with the runtime's folder, for the steps that run there.
    pub(crate) fn with_runtime(self, runtime: &Path) -> Self {
        Self {
            runtime: Some(runtime.to_path_buf()),
            ..self
        }
    }

    fn value(&self, word: &str) -> Result<String, ExpandError> {
        let unknown = || ExpandError::Unknown {
            word: word.to_owned(),
        };
        let path = match word {
            "model" => &self.model,
            "work" => &self.work,
            "reserve" => return self.reserve.map(|mib| mib.to_string()).ok_or_else(unknown),
            "runtime" => self.runtime.as_ref().ok_or_else(unknown)?,
            _ => self
                .extras
                .get(extra_index(word).ok_or_else(unknown)?)
                .ok_or_else(unknown)?,
        };
        path.to_str()
            .map(str::to_owned)
            .ok_or_else(|| ExpandError::NotText { path: path.clone() })
    }
}

/// The N of `extraN`: digits only, no leading zero, the one spelling the expansion reads.
fn extra_index(word: &str) -> Option<usize> {
    let n = word.strip_prefix("extra")?;
    if !n.bytes().all(|b| b.is_ascii_digit()) || (n.len() > 1 && n.starts_with('0')) {
        return None;
    }
    n.parse().ok()
}

/// The places of `offer` whose model file is `model`: its extra files in the repository folder the
/// model's path is under (a file in a subfolder has its extras by their paths from that folder),
/// and the work folder next to it (`<model>.prepared`), the one place that folder is named.
pub(crate) fn places(offer: &Offer, model: &Path) -> Places {
    let depth = offer.file.matches('/').count() + 1;
    let folder = model.ancestors().nth(depth).unwrap_or(model);
    Places {
        model: model.to_path_buf(),
        work: model.with_extension("prepared"),
        extras: offer
            .extra
            .iter()
            .map(|extra| {
                extra
                    .file
                    .split('/')
                    .fold(folder.to_path_buf(), |path, part| path.join(part))
            })
            .collect(),
        reserve: None,
        runtime: None,
    }
}

/// `text` with each placeholder replaced by its place, in one pass: a replacement is never read
/// again, and it stays inside the one element it was written in.
pub(crate) fn expand(text: &str, places: &Places) -> Result<String, ExpandError> {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('{') {
        out.push_str(before);
        let (word, tail) = after.split_once('}').ok_or_else(|| ExpandError::Unknown {
            word: after.to_owned(),
        })?;
        out.push_str(&places.value(word)?);
        rest = tail;
    }
    out.push_str(rest);
    Ok(out)
}

/// The first placeholder of `text` that a candidate with `extras` extra files cannot fill, asked
/// of `expand` itself; `field` is where the text stands: `row_args` may name `{reserve}`, and
/// `prepare.args` `{runtime}`.
pub(super) fn unknown_word(text: &str, extras: usize, field: &str) -> Option<String> {
    let (reserve, runtime) = (field == "row_args", field == "prepare.args");
    let dummy = Places {
        model: PathBuf::new(),
        work: PathBuf::new(),
        extras: vec![PathBuf::new(); extras],
        reserve: reserve.then_some(0),
        runtime: runtime.then(PathBuf::new),
    };
    match expand(text, &dummy) {
        Err(ExpandError::Unknown { word }) => Some(word),
        _ => None,
    }
}

/// Whether the step that makes `makes` is done: the file and its marker `<makes>.done`, which is
/// written only after the tool succeeded and made the file (`service::prepare_model`).
pub(crate) fn step_done(makes: &Path) -> bool {
    makes.exists() && marker_of(makes).exists()
}

/// The marker of the step that makes `makes`: `<makes>.done`.
pub(crate) fn marker_of(makes: &Path) -> PathBuf {
    let mut name = makes.as_os_str().to_owned();
    name.push(".done");
    PathBuf::from(name)
}

/// The steps of `offer` with every argument and made file expanded.
pub(crate) fn runs(offer: &Offer, places: &Places) -> Result<Vec<Run>, ExpandError> {
    offer
        .prepare
        .iter()
        .map(|step| {
            Ok(Run {
                tool: step.tool.clone(),
                args: step
                    .args
                    .iter()
                    .map(|arg| expand(arg, places))
                    .collect::<Result<_, _>>()?,
                makes: PathBuf::from(expand(&step.makes, places)?),
                optional: step.optional,
                gguf_py: step.needs.contains(&super::candidate::PrepareNeed::GgufPy),
                download_bytes: step.download_bytes,
            })
        })
        .collect()
}

/// The arguments of the model's row: its `row_args` expanded, `{reserve}` being the engine's
/// memory reserve on the largest card (`card_mib`) where the card is known.
pub(crate) fn row_fields(
    offer: &Offer,
    places: &Places,
    card_mib: Option<u64>,
) -> Result<Vec<String>, ExpandError> {
    let places = Places {
        reserve: card_mib.map(launch_reserve),
        ..places.clone()
    };
    offer
        .row_args
        .iter()
        .map(|arg| expand(arg, &places))
        .collect()
}

/// The arguments the setup writes into the row on a machine with `pools`: [`row_fields`] on its
/// largest card, and the candidate's low-RAM arguments where the machine reaches only its low-RAM
/// floor (`judge::low_ram_applies`).
pub(crate) fn row_fields_on(
    offer: &Offer,
    places: &Places,
    pools: &Pools,
) -> Result<Vec<String>, ExpandError> {
    let mut args = row_fields(offer, places, pools.card_mib)?;
    args.extend(low_ram_args(offer, pools));
    Ok(args)
}

/// The low-RAM arguments of `offer` on a machine with `pools`: none unless it runs there only in its
/// low-RAM mode. Plain words, never a place (`check`).
pub(crate) fn low_ram_args(offer: &Offer, pools: &Pools) -> Vec<String> {
    match &offer.low_ram {
        Some(low) if low_ram_applies(offer, pools) => low.row_args.clone(),
        _ => Vec::new(),
    }
}
