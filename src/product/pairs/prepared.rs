//! Where the files of a prepared model are, and the steps and row arguments of its candidate with
//! those places filled in. Nothing here starts a program, and only [`Run::done`] reads the disk (to
//! tell whether a step's files are there); the rest is pure text. The candidate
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
    /// What the folder `makes` is in must hold for the launch, `makes` among it: the members the
    /// engine's rule lists for the row option that names the folder (`launch_folders`), less those a
    /// later step makes. Empty when `makes` is in no such folder. The step is not done while one is
    /// missing or empty, as the launch drops a folder with one.
    pub(crate) members: Vec<PathBuf>,
    /// The model is ready without this step (`CandidatePrepare::optional`).
    pub(crate) optional: bool,
    /// The step imports llama.cpp's gguf-py, checked right before it starts.
    pub(crate) gguf_py: bool,
    /// What the step fetches, in bytes, where the candidate states it (`CandidatePrepare`).
    pub(crate) download_bytes: Option<u64>,
}

impl Run {
    /// Whether the step is done: its file and marker ([`step_done`]), and each of its `members` a
    /// regular file with bytes in it, as the launch asks of a folder (`backends::strata_mtp`).
    pub(crate) fn done(&self) -> bool {
        step_done(&self.makes)
            && (self.members.iter())
                .all(|file| std::fs::metadata(file).is_ok_and(|m| m.is_file() && m.len() > 0))
    }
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

/// The folders that the row of `offer` names for an option whose engine rule lists the files that
/// make a folder usable (Strata's `--pack` and `--mtp`), each with those files.
fn launch_folders(
    offer: &Offer,
    places: &Places,
) -> Result<Vec<(PathBuf, &'static [&'static str])>, ExpandError> {
    let rules = offer.backend.spec().artifacts.additional;
    let mut folders = Vec::new();
    for pair in offer.row_args.windows(2) {
        let [option, folder] = pair else { continue };
        let rule = rules.iter().find(|rule| {
            rule.names.contains(&option.as_str()) && !rule.required_members.is_empty()
        });
        if let Some(rule) = rule {
            folders.push((
                PathBuf::from(expand(folder, places)?),
                rule.required_members,
            ));
        }
    }
    Ok(folders)
}

/// The members of the folder `makes` is in, less the files `later` steps make (the launch's folder
/// is whole only after the last step).
fn members_of(folders: &[(PathBuf, &[&str])], makes: &Path, later: &[PathBuf]) -> Vec<PathBuf> {
    folders
        .iter()
        .filter(|(folder, _)| makes.parent() == Some(folder.as_path()))
        .flat_map(|(folder, members)| members.iter().map(|member| folder.join(member)))
        .filter(|file| !later.contains(file))
        .collect()
}

/// The steps of `offer` with every argument and made file expanded.
pub(crate) fn runs(offer: &Offer, places: &Places) -> Result<Vec<Run>, ExpandError> {
    let folders = launch_folders(offer, places)?;
    let makes = (offer.prepare.iter())
        .map(|step| expand(&step.makes, places).map(PathBuf::from))
        .collect::<Result<Vec<_>, _>>()?;
    offer
        .prepare
        .iter()
        .zip(&makes)
        .enumerate()
        .map(|(at, (step, made))| {
            Ok(Run {
                tool: step.tool.clone(),
                args: step
                    .args
                    .iter()
                    .map(|arg| expand(arg, places))
                    .collect::<Result<_, _>>()?,
                makes: made.clone(),
                members: members_of(&folders, made, makes.get(at + 1..).unwrap_or_default()),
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
