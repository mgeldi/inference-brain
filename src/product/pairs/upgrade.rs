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
use crate::product::types::ModelSummary;
use std::path::Path;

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
        if names_work && !place.is_some_and(|place| place.is_absolute() && place.exists()) {
            return true;
        }
    }
    false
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
