//! Tuning recipes: a public model, an engine build, the knob values measured on that pair, and the
//! **provenance** of the measurement. The install recipes of the parent module are untouched; this
//! is the other half of the name.
//!
//! A recipe is data in a `recipes/*.toml` file. It names a public model repository and a file
//! inside it, never a file of a machine, and states the date, the hardware, the backend revision
//! and the method behind its numbers. `load_dir` reads a directory of them and `parse` one file:
//! both validate, which is where a recipe without provenance, one that names a path, and one that
//! names a private place are refused. `Recipe::view` is what a front end renders — the provenance
//! line beside the values, the measurement labelled as a measurement, and every "needs build X"
//! mark with its upstream fallback. `Recipe::auto_fit` says what the recipe means on a smaller
//! card and lowers the context to fit, and says so; a recipe it cannot speak to is left alone
//! rather than guessed at. A measurement is never a guarantee, and nothing here presents it as one.
//!
//! Start at `parse` and `load_dir`. `docs/configuration.md` ("Tuning recipes") is the format's
//! reference: `tests/test_docs_drift.py` compares its tables with the structs of `types`, and
//! `tests/test_repository_boundary.py` reads the files the repository ships. These types carry no
//! lock, no process and no open file: `load_dir` opens each file, reads it and closes it.

mod check;
mod error;
mod fit;
mod types;
mod view;

use check::validate;
use error::name_of;

pub(crate) use check::{
    MAX_CONTEXT, MAX_FILE_BYTES, MAX_TEXT_CHARS, is_date, looks_like_path, looks_private,
};
pub use error::TuningError;
pub use fit::{AutoFit, Lowering};
pub use types::{
    EngineRef, Knobs, LayerCount, LayerWord, ModelRef, Provenance, Recipe, RecipeStatus,
    Requirement, Throughput,
};
pub use view::{KnobView, MeasurementView, ProvenanceView, RecipeView, RequirementView};

use std::path::{Path, PathBuf};

/// Read one recipe file and validate it.
pub fn parse(text: &str) -> Result<Recipe, TuningError> {
    from_text(text, None)
}

/// Every `*.toml` of `dir`, in name order. A file that does not parse is an error that names it,
/// and so is a directory that cannot be read: only a directory that is not there at all is an
/// empty list, which is the state of a machine that has copied no recipes in.
pub fn load_dir(dir: &Path) -> Result<Vec<Recipe>, TuningError> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => {
            return Err(TuningError::Read {
                path: dir.to_path_buf(),
                source,
            });
        }
    };
    let mut files = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("toml"))
        .collect::<Vec<_>>();
    files.sort_by(|left, right| left.file_name().cmp(&right.file_name()));
    files.iter().map(|path| one_file(path)).collect()
}

/// The directory of the recipes of this machine: `recipes` under the product data root. The
/// portable examples of the repository's `recipes/` are copied there by a person who wants them.
pub fn data_dir() -> Result<PathBuf, TuningError> {
    let paths = crate::product::ProductPaths::default_for_user()
        .map_err(|source| TuningError::Paths { source })?;
    Ok(paths.root.join("recipes"))
}

/// The recipes of this machine: `load_dir` on `data_dir`, and an empty list when it is not there.
pub fn load_data() -> Result<Vec<Recipe>, TuningError> {
    load_dir(&data_dir()?)
}

fn one_file(path: &Path) -> Result<Recipe, TuningError> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let text = std::fs::read_to_string(path).map_err(|source| TuningError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    from_text(&text, Some(&name))
}

/// `file` is what a refusal calls the recipe by: the name of the file it came from, when a
/// directory read knows one, and the recipe's own id otherwise.
fn from_text(text: &str, file: Option<&str>) -> Result<Recipe, TuningError> {
    let recipe: Recipe = toml::from_str(text).map_err(|source| TuningError::Parse {
        name: file
            .map(str::to_owned)
            .unwrap_or_else(|| "this recipe".to_owned()),
        source,
    })?;
    validate(&name_of(file, &recipe), &recipe)?;
    Ok(recipe)
}

#[cfg(test)]
mod throughput_tests;
#[cfg(test)]
mod tuning_tests;
#[cfg(test)]
mod wire_tests;
