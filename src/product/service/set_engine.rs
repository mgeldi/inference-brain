//! `ProductAction::SetModelEngine` (UI8): move one model row onto a registered runtime, writing
//! only that row's `backend_kind` and `backend_runtime` — the identity fields `edit_model` is
//! pinned never to write — through the binding every catalog change uses. Every refusal is made
//! before anything is written, in this order:
//!
//! 1. the runtime is registered (`ProductError::RuntimeNotRegistered`) and its program is still
//!    an executable file (`ProductError::RuntimeProgramMissing`, the same check the engine facts
//!    make);
//! 2. the row is in the file (`CatalogError::ModelNotRegistered`);
//! 3. the runtime can read the row's model: its kind is the row's kind, or the kind's
//!    `model_formats` — the support-matrix rows the Engines screen reads — name the format of
//!    the row's artifact (`ProductError::EngineCannotReadModel`);
//! 4. the text edit, `config_edit::replace_engine`, whose refusal of the file is kept whole
//!    (`ProductError::EngineEdit`);
//! 5. the candidate loads as the daemon loads it, and the row names a **different** engine there
//!    than it does now: a row the user catalog redefines wins as a whole, so the edit would
//!    change a file and nothing the daemon runs, and is refused with the words `ib profile set`
//!    answers with (`ConfigEditError::RowShadowed`);
//! 6. `Operation::save`: the validator on a staging copy and the atomic write. Every refusal
//!    leaves the file byte-identical.
//!
//! The speed history's profile id and the prompt cache's identity digest the backend and the
//! runtime's program file (`model_profile::from_launch`, `identity::fingerprint`), so the old
//! engine's history and saved state stay under the old profile and the new engine starts fresh;
//! the result line says so.

use super::actions::ActionResult;
use super::{CatalogBinding, ProductService};
use crate::backend_kind::BackendKind;
use crate::config::text::model_rows;
use crate::config::{Config, ModelConfig};
use crate::config_edit::{self, ConfigEditError};
use crate::control_error::Cause;
use crate::platform::exec::is_executable_file;
use crate::product::types::{BackendSupport, ModelFormat};
use crate::product::{CatalogError, ProductError};
use crate::sync::LockExt;
use serde_json::json;
use std::str::FromStr;

/// The runtime a row (or every row of a runtime, `move_models`) is moved onto, resolved once: the
/// engine kind it runs, and the support matrix's reading of what that kind can open.
pub(super) struct Target {
    /// The id of the registered runtime.
    pub(super) runtime: String,
    /// The kind the runtime's registration names.
    pub(super) kind: BackendKind,
    support: Vec<BackendSupport>,
}

impl Target {
    /// Whether the runtime can read the model `row` runs: its kind is the row's kind, or the kind's
    /// `model_formats` name the format of the row's artifact.
    pub(super) fn check(
        &self,
        row: &ModelConfig,
        model_dir: &std::path::Path,
    ) -> Result<(), ProductError> {
        let format = row_format(&row.file, row.backend_kind());
        if format == ModelFormat::Gguf
            && self.kind == BackendKind::FreeToken
            && let Some(error) = crate::product::setup_fault::freetoken_gguf_fault(
                self.kind,
                &model_dir.join(&row.file),
            )
        {
            return Err(error);
        }
        if self.kind != row.backend_kind() && !can_read(&self.support, self.kind.as_str(), format) {
            return Err(ProductError::EngineCannotReadModel {
                runtime: self.runtime.clone(),
                backend: self.kind.as_str().to_owned(),
                format: format.code(),
            });
        }
        Ok(())
    }
}

impl ProductService {
    /// The registered runtime `runtime` as a place to move a model to: refused when it is not
    /// registered (`ProductError::RuntimeNotRegistered`) or its program is no longer an executable
    /// file (`ProductError::RuntimeProgramMissing`).
    pub(super) fn engine_target(&self, runtime: &str) -> Result<Target, ProductError> {
        let (runtimes, support) = {
            let snapshot = self.inner.snapshot.lock_recover();
            (snapshot.runtimes.clone(), snapshot.support.clone())
        };
        let chosen = runtimes
            .iter()
            .find(|candidate| candidate.id == runtime)
            .ok_or_else(|| ProductError::RuntimeNotRegistered {
                id: runtime.to_owned(),
            })?;
        let kind = BackendKind::from_str(&chosen.backend).map_err(|_| {
            ProductError::RuntimeNotRegistered {
                id: runtime.to_owned(),
            }
        })?;
        if !is_executable_file(&chosen.program) {
            return Err(ProductError::RuntimeProgramMissing {
                path: chosen.program.clone(),
            });
        }
        Ok(Target {
            runtime: runtime.to_owned(),
            kind,
            support,
        })
    }

    /// One `SetModelEngine` on the catalog `pin` names.
    pub(super) fn set_engine(
        &self,
        pin: &CatalogBinding,
        key: &str,
        runtime: &str,
    ) -> ActionResult {
        let target = self.engine_target(runtime)?;
        let mut operation = self.begin(pin)?;
        let text = operation.text()?;
        if !names_row(&text, key) {
            return Err(ProductError::Catalog(CatalogError::ModelNotRegistered {
                key: key.to_owned(),
            }));
        }
        let file = crate::config::parse_config(&text)
            .map_err(|source| ProductError::EngineEdit(Cause::new(source)))?;
        let row = file.model(key).ok_or_else(|| {
            ProductError::Catalog(CatalogError::ModelNotRegistered {
                key: key.to_owned(),
            })
        })?;
        target.check(row, &file.settings.model_dir)?;
        let candidate = config_edit::replace_engine(&text, key, target.kind.as_str(), runtime)
            .map_err(|source| ProductError::EngineEdit(Cause::new(source)))?;
        require_moving(pin, &text, &candidate, key)?;
        operation.save(&candidate)?;
        Ok((
            json!({"model": key, "runtime": runtime, "backend": target.kind.as_str()}),
            format!(
                "model {key} switched to runtime `{runtime}`; the speed history and saved \
                 conversations of the old engine stay under the old profile, the new engine starts fresh"
            ),
        ))
    }
}

/// Whether the catalog text has the row `key`, read without the checks a whole catalog gets: a
/// catalog that still waits for its first model refuses an unknown row as unknown, not as
/// unconfigured. Text that does not parse is left to the full reading, which names the fault.
pub(super) fn names_row(text: &str, key: &str) -> bool {
    match toml_edit::Document::parse(text) {
        Ok(document) => model_rows(&*document)
            .iter()
            .any(|row| row.get("key").and_then(toml_edit::Item::as_str) == Some(key)),
        Err(_) => true,
    }
}

/// The format of a row's artifact, from the file it names and the kind it runs: the formats the
/// support matrix speaks (`gguf` file, Strata's pack, NInfer's artifact, a directory for the
/// engines that read folders). A GGUF file of a llama.cpp row is the plain file; the same
/// extension under Strata's kinds names their prepared artifact, which no other engine reads.
fn row_format(file: &str, kind: BackendKind) -> ModelFormat {
    let lower = file.to_ascii_lowercase();
    if lower.ends_with(".strata") {
        return ModelFormat::StrataPack;
    }
    if lower.ends_with(".ninfer") {
        return ModelFormat::NinferArtifact;
    }
    // Basalt's pack: one file no other engine reads (`docs/model-file.md`: the weights, the
    // tokenizer, the template, the drafter and the projector, read in place).
    if lower.ends_with(crate::backend_kind::basalt::BASALT_PACK_SUFFIX) {
        return ModelFormat::BasaltPack;
    }
    if lower.ends_with(".gguf") {
        return match kind {
            BackendKind::Strata => ModelFormat::GgufPack,
            BackendKind::PolyStrata => ModelFormat::GgufSingle,
            _ => ModelFormat::Gguf,
        };
    }
    if lower.ends_with(".ftw") {
        return ModelFormat::FtwDirectory;
    }
    match kind {
        BackendKind::FreeToken => ModelFormat::FtwDirectory,
        BackendKind::Basalt => ModelFormat::BasaltPack,
        _ => ModelFormat::HfDirectory,
    }
}

/// Whether the support row of `backend` names `format` among what that engine reads. No support
/// row is no fact: a kind the product says nothing of reads nothing.
fn can_read(support: &[BackendSupport], backend: &str, format: ModelFormat) -> bool {
    support
        .iter()
        .find(|row| row.backend == backend)
        .is_some_and(|row| row.model_formats.contains(&format))
}

/// Refuses an edit the daemon would not run: the candidate must load as the daemon loads it, and
/// the row must name a different engine there than the file as it is states. A row the user
/// catalog redefines wins as a whole, so its engine never moves.
fn require_moving(
    pin: &CatalogBinding,
    before: &str,
    after: &str,
    key: &str,
) -> Result<(), ProductError> {
    let load = |text: &str| {
        pin.load_as_daemon(text)
            .map_err(|source| ProductError::EngineEdit(Cause::new(source)))
    };
    let engine_of = |config: &Config| {
        config.model(key).map(|row| {
            (
                row.backend_kind().as_str().to_owned(),
                row.backend_runtime.clone(),
            )
        })
    };
    if engine_of(&load(before)?) == engine_of(&load(after)?) {
        return Err(ProductError::ProfileEdit(Cause::new(
            ConfigEditError::RowShadowed {
                model: key.to_owned(),
            },
        )));
    }
    Ok(())
}
