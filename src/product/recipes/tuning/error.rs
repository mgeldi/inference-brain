//! Why a tuning recipe file was refused. Every variant is one rule of the format, and its
//! `Display` text is what a person reads: it names the file or recipe, the field, and the value
//! found. `tuning::tests::error_texts_are_stated` pins each one.

use super::types::Recipe;
use crate::backend_kind::UnknownBackend;
use crate::ident::IdentError;
use crate::product::ProductError;
use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum TuningError {
    #[error("cannot read {path}: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("cannot use the recipe directory: {source}")]
    Paths {
        #[source]
        source: ProductError,
    },
    #[error("{name}: {source}")]
    Parse {
        name: String,
        #[source]
        source: toml::de::Error,
    },
    #[error(
        "{name}: has no [provenance] table. A recipe states the date, the hardware, the backend \
         revision and the method behind its numbers."
    )]
    ProvenanceMissing { name: String },
    #[error(
        "{name}: provenance {field} is empty. A recipe states the date, the hardware, the backend \
         revision and the method behind its numbers."
    )]
    ProvenanceEmpty { name: String, field: &'static str },
    #[error("{name}: provenance measured_on = {value:?} is not a date of the form YYYY-MM-DD")]
    ProvenanceDate { name: String, value: String },
    #[error(
        "{name}: {field} = {value:?} is a path. A recipe names a public model, an engine build and \
         a file inside a repository, never a file of this machine."
    )]
    LocalPath {
        name: String,
        field: String,
        value: String,
    },
    #[error(
        "{name}: {field} = {value:?} names a private place. A recipe of this repository is public: \
         no account, no mail address, no host, no URL."
    )]
    PrivateName {
        name: String,
        field: String,
        value: String,
    },
    #[error("{name}: {field} is longer than {max} characters")]
    TooLong {
        name: String,
        field: String,
        max: usize,
    },
    #[error("{name}: {field}: {source}")]
    Ident {
        name: String,
        field: String,
        #[source]
        source: IdentError,
    },
    #[error("{name}: {source}")]
    Backend {
        name: String,
        #[source]
        source: UnknownBackend,
    },
    #[error("{name}: model repo = {value:?} is not a public `owner/name` model reference")]
    ModelRepo { name: String, value: String },
    #[error("{name}: {field} = {value} is outside {least}..={most}")]
    OutOfRange {
        name: String,
        field: String,
        value: u64,
        least: u64,
        most: u64,
    },
    #[error("{name}: {field} = {value:?} is not a number")]
    NotANumber {
        name: String,
        field: String,
        value: String,
    },
    #[error("{name}: the requirement on build {build:?} states no reason")]
    RequirementReason { name: String, build: String },
    #[error(
        "{name}: states a [throughput] but its status is not \"measured\". Only a measurement \
         states how fast an engine answered; an example's number would be invented."
    )]
    ThroughputUnmeasured { name: String },
    #[error(
        "{name}: throughput.decode_tokens_per_second = {value} is outside 0..={most} (exclusive of 0)"
    )]
    ThroughputRange { name: String, value: f64, most: f64 },
}

/// The name a validation error calls a recipe by: the file it was read from, which the loader
/// knows and a caller reading one text does not.
pub(crate) fn name_of(file: Option<&str>, recipe: &Recipe) -> String {
    file.map(str::to_owned)
        .unwrap_or_else(|| format!("recipe {:?}", recipe.id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_texts_are_stated() {
        let cases = [
            (
                TuningError::ProvenanceMissing {
                    name: "recipe \"a\"".into(),
                },
                "recipe \"a\": has no [provenance] table. A recipe states the date, the hardware, \
                 the backend revision and the method behind its numbers.",
            ),
            (
                TuningError::ProvenanceEmpty {
                    name: "recipe \"a\"".into(),
                    field: "method",
                },
                "recipe \"a\": provenance method is empty. A recipe states the date, the hardware, \
                 the backend revision and the method behind its numbers.",
            ),
            (
                TuningError::ProvenanceDate {
                    name: "recipe \"a\"".into(),
                    value: "last Tuesday".into(),
                },
                "recipe \"a\": provenance measured_on = \"last Tuesday\" is not a date of the form \
                 YYYY-MM-DD",
            ),
            (
                TuningError::LocalPath {
                    name: "recipe \"a\"".into(),
                    field: "model.file".into(),
                    value: "/home/user/models/m.gguf".into(),
                },
                "recipe \"a\": model.file = \"/home/user/models/m.gguf\" is a path. A recipe names \
                 a public model, an engine build and a file inside a repository, never a file of \
                 this machine.",
            ),
            (
                TuningError::PrivateName {
                    name: "recipe \"a\"".into(),
                    field: "model.repo".into(),
                    value: "someone@host".into(),
                },
                "recipe \"a\": model.repo = \"someone@host\" names a private place. A recipe of \
                 this repository is public: no account, no mail address, no host, no URL.",
            ),
            (
                TuningError::TooLong {
                    name: "recipe \"a\"".into(),
                    field: "summary".into(),
                    max: 240,
                },
                "recipe \"a\": summary is longer than 240 characters",
            ),
            (
                TuningError::Ident {
                    name: "recipe \"a\"".into(),
                    field: "id".into(),
                    source: IdentError::NotKey {
                        label: "recipe id".into(),
                    },
                },
                "recipe \"a\": id: recipe id must use only ASCII letters, digits, '.', '_' or '-'",
            ),
            (
                TuningError::Backend {
                    name: "recipe \"a\"".into(),
                    source: UnknownBackend("nope".into()),
                },
                "recipe \"a\": unknown backend `nope`",
            ),
            (
                TuningError::ModelRepo {
                    name: "recipe \"a\"".into(),
                    value: "solo".into(),
                },
                "recipe \"a\": model repo = \"solo\" is not a public `owner/name` model reference",
            ),
            (
                TuningError::OutOfRange {
                    name: "recipe \"a\"".into(),
                    field: "knobs.context".into(),
                    value: 0,
                    least: 1,
                    most: 1_048_576,
                },
                "recipe \"a\": knobs.context = 0 is outside 1..=1048576",
            ),
            (
                TuningError::NotANumber {
                    name: "recipe \"a\"".into(),
                    field: "knobs.temperature".into(),
                    value: "warm".into(),
                },
                "recipe \"a\": knobs.temperature = \"warm\" is not a number",
            ),
            (
                TuningError::RequirementReason {
                    name: "recipe \"a\"".into(),
                    build: "turboquant".into(),
                },
                "recipe \"a\": the requirement on build \"turboquant\" states no reason",
            ),
            (
                TuningError::ThroughputUnmeasured {
                    name: "recipe \"a\"".into(),
                },
                "recipe \"a\": states a [throughput] but its status is not \"measured\". Only a \
                 measurement states how fast an engine answered; an example's number would be \
                 invented.",
            ),
            (
                TuningError::ThroughputRange {
                    name: "recipe \"a\"".into(),
                    value: -1.5,
                    most: 100_000.0,
                },
                "recipe \"a\": throughput.decode_tokens_per_second = -1.5 is outside \
                 0..=100000 (exclusive of 0)",
            ),
        ];
        for (error, text) in cases {
            assert_eq!(error.to_string(), text, "{error}");
        }
    }
}
