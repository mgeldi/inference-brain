//! Where the files of a prepared model are, and the steps and row arguments of its candidate with
//! those places filled in. Pure text: nothing here reads a file or starts a program. The candidate
//! was checked at load (`check`), so a placeholder that is still unknown here is an error, never
//! passed through. `service::prepare_model` runs what `runs` returns.

#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "chain.rs sets a prepared pair up with these (WIN-02 step 7)"
    )
)]

use super::judge::card_reserve;
use super::offer::Offer;
use crate::product::types::PrepareRun;
use std::path::{Path, PathBuf};

/// A placeholder that has no place, or a place that is not text.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum ExpandError {
    #[error("`{{{word}}}` is not a place of this model")]
    Unknown { word: String },
    #[error("the place {} is not text", .path.display())]
    NotText { path: PathBuf },
}

/// The places a candidate's text names: `{model}`, `{work}` and `{extraN}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Places {
    model: PathBuf,
    work: PathBuf,
    extras: Vec<PathBuf>,
}

impl Places {
    /// The folder the preparation works in.
    pub(crate) fn work(&self) -> &Path {
        &self.work
    }

    fn get(&self, word: &str) -> Option<&Path> {
        match word {
            "model" => Some(&self.model),
            "work" => Some(&self.work),
            _ => self.extras.get(extra_index(word)?).map(PathBuf::as_path),
        }
    }
}

/// The N of `extraN`: digits only, no leading zero, the one spelling the expansion reads.
pub(super) fn extra_index(word: &str) -> Option<usize> {
    let n = word.strip_prefix("extra")?;
    if !n.bytes().all(|b| b.is_ascii_digit()) || (n.len() > 1 && n.starts_with('0')) {
        return None;
    }
    n.parse().ok()
}

/// The places of `offer` whose model file is `model`: its extra files beside it, and a work folder
/// next to it.
pub(crate) fn places(offer: &Offer, model: &Path) -> Places {
    let folder = model.parent().unwrap_or(model);
    Places {
        model: model.to_path_buf(),
        work: model.with_extension("prepared"),
        extras: offer
            .extra
            .iter()
            .map(|extra| folder.join(&extra.file))
            .collect(),
    }
}

/// `text` with each placeholder replaced by its place, in one pass: a replacement is never read
/// again, and it stays inside the one element it was written in.
pub(crate) fn expand(text: &str, places: &Places) -> Result<String, ExpandError> {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('{') {
        out.push_str(before);
        let unknown = |word: &str| ExpandError::Unknown {
            word: word.to_owned(),
        };
        let (word, tail) = after.split_once('}').ok_or_else(|| unknown(after))?;
        let path = places.get(word).ok_or_else(|| unknown(word))?;
        out.push_str(path.to_str().ok_or_else(|| ExpandError::NotText {
            path: path.to_path_buf(),
        })?);
        rest = tail;
    }
    out.push_str(rest);
    Ok(out)
}

/// The steps of `offer` with every argument and made file expanded.
pub(crate) fn runs(offer: &Offer, places: &Places) -> Result<Vec<PrepareRun>, ExpandError> {
    offer
        .prepare
        .iter()
        .map(|step| {
            Ok(PrepareRun {
                tool: step.tool.clone(),
                args: step
                    .args
                    .iter()
                    .map(|arg| expand(arg, places))
                    .collect::<Result<_, _>>()?,
                makes: PathBuf::from(expand(&step.makes, places)?),
            })
        })
        .collect()
}

/// The arguments of the model's row: its `row_args` expanded, and the engine's memory reserve on the
/// largest card (`card_mib`) when the card is known.
pub(crate) fn row_fields(
    offer: &Offer,
    places: &Places,
    card_mib: Option<u64>,
) -> Result<Vec<String>, ExpandError> {
    let mut args = offer
        .row_args
        .iter()
        .map(|arg| expand(arg, places))
        .collect::<Result<Vec<_>, _>>()?;
    if let Some(card) = card_mib {
        args.push("--vram-reserve-mib".to_owned());
        args.push(card_reserve(card).to_string());
    }
    Ok(args)
}
