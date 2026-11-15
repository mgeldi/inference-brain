//! A row the one button wrote for a prepared candidate that the candidate has since moved past: a
//! switch its `row_args` now state is missing from the row (Swift 1.5 IQ3_S set up before its draft
//! layers were shipped has no `--mtp`), or a place below the work folder that the row names is not
//! there (the optional steps that make it failed). Such a row is not "already here": the pair offers
//! its setup again, and the setup runs the steps not done and adds what the row lacks
//! (`chain::prepared`), instead of a new row beside it.
//!
//! Only the product's own rows are judged, by key (the candidate's id, or the id with the number the
//! catalog gave a second one), and only the switches the row lacks are added: what a person changed
//! of a value the row states stays as it is. Start at [`behind`].

use super::offer::Offer;
use super::prepared::step_done;
use super::types::PairUpgrade;
use crate::product::types::ModelSummary;
use std::path::{Path, PathBuf};

/// The switch of Strata's draft layers, which a candidate's row arguments state when its setup makes them.
const MTP_OPTION: &str = "--mtp";

/// Whether `row` is the product's row of `offer` and lacks what the candidate states now.
pub(crate) fn behind(row: &ModelSummary, offer: &Offer) -> bool {
    if !offer.prepares() || !products_key(&row.key, &offer.id) {
        return false;
    }
    let args = row_args(row);
    let mut template = offer.row_args.iter().peekable();
    while let Some(option) = template.next() {
        if !option.starts_with("--") {
            continue;
        }
        let Some(at) = args.iter().position(|arg| arg == option) else {
            return true;
        };
        let names_work = template
            .peek()
            .is_some_and(|next| next.starts_with("{work}/"));
        let place = args.get(at + 1).map(Path::new);
        if names_work && !place.is_some_and(|place| ready(offer, option, place)) {
            return true;
        }
    }
    false
}

/// What the setup of `row` would add, when it is the product's row of `offer` and `behind`: its key
/// and the bytes of the steps not done (`CandidatePrepare::download_bytes`). The work folder is read
/// off a place the row names below it; a row that names none counts every step that states bytes.
pub(crate) fn upgrade_of(row: &ModelSummary, offer: &Offer) -> Option<PairUpgrade> {
    if !behind(row, offer) {
        return None;
    }
    let work = work_of(row, offer);
    let download_bytes = (offer.prepare.iter())
        .filter(|step| {
            let makes =
                (step.makes.strip_prefix("{work}/"))
                    .zip(work.as_ref())
                    .map(|(rest, work)| {
                        rest.split('/')
                            .fold(work.clone(), |path, part| path.join(part))
                    });
            !makes.is_some_and(|makes| step_done(&makes))
        })
        .filter_map(|step| step.download_bytes)
        .sum();
    Some(PairUpgrade {
        key: row.key.clone(),
        download_bytes,
        draft_layers: offer.row_args.iter().any(|arg| arg == MTP_OPTION),
    })
}

/// The work folder of `row`: the value of an option whose template is `{work}/<rest>`, less `<rest>`.
fn work_of(row: &ModelSummary, offer: &Offer) -> Option<PathBuf> {
    let args = row_args(row);
    offer.row_args.windows(2).find_map(|pair| {
        let [option, template] = pair else {
            return None;
        };
        let rest = template.strip_prefix("{work}/")?;
        let at = args.iter().position(|arg| arg == option)?;
        let mut path = PathBuf::from(args.get(at + 1)?);
        for part in rest.split('/').rev() {
            if path.file_name()? != part {
                return None;
            }
            path.pop();
        }
        Some(path)
    })
}

/// Whether the place `place` that `option` names is what the launch needs of it: absolute and
/// there, and for a folder whose engine names the files that make it usable (Strata's `--mtp`:
/// `backend_kind::artifacts`), each of them a file with bytes in it; the launch leaves an
/// incomplete draft folder off its line by the same members (`backends::strata_mtp`).
fn ready(offer: &Offer, option: &str, place: &Path) -> bool {
    if !place.is_absolute() || !place.exists() {
        return false;
    }
    let Some(rule) = (offer.backend.spec().artifacts.additional.iter())
        .find(|rule| rule.names.contains(&option))
    else {
        return true;
    };
    // The launch's own check of the members (a packed pack stands in for its index), and none of
    // those that are there empty.
    rule.validate_members(&place.to_string_lossy(), &offer.id)
        .is_ok()
        && rule
            .required_members
            .iter()
            .all(|member| std::fs::metadata(place.join(member)).map_or(true, |meta| meta.len() > 0))
}

/// `now` with every option of `wanted` (the candidate's expanded row arguments) that it does not
/// state appended with its value; an option `now` states keeps its value.
pub(crate) fn merged_args(now: &[String], wanted: &[String]) -> Vec<String> {
    let mut merged = now.to_vec();
    let mut rest = wanted.iter().peekable();
    while let Some(option) = rest.next() {
        if !option.starts_with("--") {
            continue;
        }
        let value = rest.next_if(|next| !next.starts_with("--"));
        if !now.contains(option) {
            merged.push(option.clone());
            merged.extend(value.cloned());
        }
    }
    merged
}

/// The row's raw arguments as the catalog holds them.
pub(crate) fn row_args(row: &ModelSummary) -> Vec<String> {
    (row.fields.get("args").and_then(serde_json::Value::as_array))
        .map(|args| {
            args.iter()
                .filter_map(serde_json::Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// Whether `key` is a row the one button writes for candidate `id`: the id, or `<id>-<n>`.
fn products_key(key: &str, id: &str) -> bool {
    key == id
        || key
            .strip_prefix(id)
            .and_then(|rest| rest.strip_prefix('-'))
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|byte| byte.is_ascii_digit()))
}
