//! The configuration part of the package: a typed view of the catalog, never a copy of it. The
//! portable catalog (`catalog::portable_export`) already drops what is private by name; this view
//! then keeps only the keys the [schema](schema) names, **at every level** — settings, backends,
//! presets, roles, model rows and the tables of a row's profile — and only values of the type the
//! schema gives the key. A key it does not name is not in the package and is counted ("n fields
//! left out"), never named, because the name of a key a person typed can be the credential.
//! What is kept is the launch policy a maintainer needs to reproduce a problem; free text a person
//! wrote (`hint`, `purpose`, `display_name`), references, environments, hook URLs, host lists and
//! directories are not. Start at [`configuration_text`].
//!
//! A catalog that does not read is not quoted. The part says what kind of fault it found and where
//! (see [`Fault`]), and nothing the parser printed: a parser's error quotes the line it could not
//! read, and that line is where a key pasted without its quotes sits.
//!
//! The names of the kept keys are this list and are trusted; the values are scrubbed like any
//! other text: a string as a line, an argument list for the value after a secret flag.
mod schema;
mod typed;

use super::super::scrub::{Home, scrub_json_values};
use super::fault::Fault;
use crate::product::catalog;
use serde_json::{Value, json};
use typed::Walk;

#[cfg(test)]
use schema::is_decided;

/// The text of the `configuration.json` part: the typed view of `raw`, or the fault that says why
/// there is none.
pub(super) fn configuration_text(raw: &str, home: &Home) -> String {
    let value = view(raw, home).unwrap_or_else(|fault| unavailable(&fault));
    let text = serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".to_owned());
    home.collapse(&text)
}

/// The part for a catalog that is not there to read.
pub(super) fn unreadable_text() -> String {
    let text = serde_json::to_string_pretty(&unavailable(&Fault::Unreadable));
    text.unwrap_or_else(|_| "{}".to_owned())
}

fn unavailable(fault: &Fault) -> Value {
    json!({
        "unavailable": "the configuration is not shown: the catalog does not read",
        "error": fault.to_value(),
    })
}

fn view(raw: &str, home: &Home) -> Result<Value, Fault> {
    let portable =
        catalog::portable_export(raw).map_err(|error| Fault::of_catalog_error(raw, &error))?;
    let table: toml::Table = portable.parse().map_err(|_| Fault::Invalid)?;
    let mut walk = Walk::default();
    let mut kept = walk.root(&table);
    kept.insert("fields_left_out".to_owned(), Value::from(walk.left_out));
    Ok(scrub_json_values(&Value::Object(kept), home))
}

#[cfg(test)]
mod tests;
