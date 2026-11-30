//! `ProductAction::MoveModels { from, to }` (EN5): every model row that runs on the runtime `from`
//! moves onto the registered runtime `to` in **one** edit of the catalog. The owner who installs a
//! build beside their own, or who takes an engine out, should not have to open eleven model pages:
//! this is the same move `SetModelEngine` makes of one row, for all of them, and written once.
//!
//! A row runs on `from` when the catalog as the daemon loads it (`CatalogBinding::load_as_daemon`)
//! says so: its `backend_runtime` names `from`, or it names none and the id of its adapter (the
//! kind's default, `BackendKind::default_runtime_id`) is `from`. The row is moved exactly as
//! `SetModelEngine` writes it — `config_edit::replace_engine` sets `backend_kind` and
//! `backend_runtime`, nothing else — and the rows are edited one after the other on the same text, so
//! the file is written once, through the binding every catalog change uses (the validator on a
//! staging copy, the atomic write, the pin).
//!
//! What is refused before anything is written, and how:
//!
//! 1. `from` and `to` are one runtime: `ProductError::MoveOntoItself`.
//! 2. `to` is not registered, or its program is gone: the refusals `SetModelEngine` makes
//!    (`ProductError::RuntimeNotRegistered`, `ProductError::RuntimeProgramMissing`). These do not
//!    depend on a row, so they refuse the action whole. `from` needs no registration: rows that
//!    name a runtime that is gone are what the move is for.
//! 3. A catalog that does not load as the daemon loads it, or a text edit the file does not take
//!    (`ProductError::EngineEdit`): the whole action is refused.
//! 4. No row runs on `from`: `ProductError::NoModelsOnRuntime`.
//!
//! **Per row**, the refusals of `SetModelEngine` keep the row where it is and name it with a stable
//! code ([`KeptReason`]); the other rows move all the same:
//!
//! - `cannot_read`: the kind of `to` cannot read the row's model file (the support matrix's
//!   `model_formats`; a row of the target's own kind always can);
//! - `shadowed`: the user catalog redefines the row (or defines it alone, so that the file has no
//!   row of that key): the candidate is loaded as the daemon loads it, and a row whose engine does
//!   not change there would only change the file, not what the daemon runs.
//!
//! When **no** row can move the action fails with `ProductError::ModelsNotMoved`, which carries the
//! list, and changes nothing. Otherwise its result names `moved`, `kept` (model and code) and
//! `running`: a row whose model is running right now is moved in the catalog too and takes the
//! engine at its next start. Nothing here stops, starts or restarts a model.
//!
//! The speed history's profile id and the prompt cache's identity digest the backend and the
//! runtime's program, so the old engine's history and saved state stay under the old profile and
//! the new engine starts fresh, for each row, as for `SetModelEngine`; the result line says so.

use super::actions::ActionResult;
use super::set_engine::{Target, names_row};
use super::{CatalogBinding, ProductService};
use crate::config::Config;
use crate::config_edit;
use crate::control_error::Cause;
use crate::product::ProductError;
use crate::product::error::NAMED_MODELS;
use serde_json::{Value, json};

/// Why a model row stays where it is when its runtime's models move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeptReason {
    /// The kind of the target cannot read the row's model file.
    CannotRead,
    /// The user catalog redefines the row, so the daemon would keep running the row it has.
    Shadowed,
}

impl KeptReason {
    /// The stable word a failed or finished job carries for it, which the window words itself.
    pub fn code(self) -> &'static str {
        match self {
            Self::CannotRead => "cannot_read",
            Self::Shadowed => "shadowed",
        }
    }

    /// The reason in the words of the job's message and log.
    fn words(self) -> &'static str {
        match self {
            Self::CannotRead => "the target cannot read its file",
            Self::Shadowed => "your own catalog defines it",
        }
    }
}

/// A model row that did not move, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptModel {
    /// The row's catalog key.
    pub model: String,
    pub reason: KeptReason,
}

impl KeptModel {
    /// The entry of the job's `kept` list.
    fn value(&self) -> Value {
        json!({"model": self.model, "code": self.reason.code()})
    }

    /// The list of a job result: every kept row, in the order the catalog lists them.
    pub(crate) fn list(kept: &[Self]) -> Value {
        Value::Array(kept.iter().map(Self::value).collect())
    }

    /// The rows as the sentence says them: up to [`NAMED_MODELS`] with their reason, then the count
    /// of the rest.
    pub(crate) fn sentence(kept: &[Self]) -> String {
        let named = kept
            .iter()
            .take(NAMED_MODELS)
            .map(|row| format!("{} ({})", row.model, row.reason.words()))
            .collect::<Vec<String>>()
            .join(", ");
        match kept.len().saturating_sub(NAMED_MODELS) {
            0 => named,
            more => format!("{named} and {more} more"),
        }
    }
}

/// What the rows became: the text with every row that could move moved, and the two lists.
struct Plan {
    candidate: String,
    moved: Vec<String>,
    kept: Vec<KeptModel>,
}

/// One row's turn: it moved (the text it now has, as the daemon loads it) or it stays.
enum Step {
    Moved(String, Box<Config>),
    Kept(KeptReason),
}

impl ProductService {
    /// One `MoveModels` on the catalog `pin` names.
    pub(super) fn move_models(&self, pin: &CatalogBinding, from: &str, to: &str) -> ActionResult {
        if from == to {
            return Err(ProductError::MoveOntoItself {
                id: from.to_owned(),
            });
        }
        let target = self.engine_target(to)?;
        let mut operation = self.begin(pin)?;
        let text = operation.text()?;
        let plan = plan_moves(pin, &text, from, &target)?;
        if plan.moved.is_empty() {
            return Err(if plan.kept.is_empty() {
                ProductError::NoModelsOnRuntime {
                    id: from.to_owned(),
                }
            } else {
                ProductError::ModelsNotMoved {
                    from: from.to_owned(),
                    to: to.to_owned(),
                    kept: plan.kept,
                }
            });
        }
        operation.save(&plan.candidate)?;
        let running = self
            .active_model()
            .filter(|key| plan.moved.contains(key))
            .into_iter()
            .collect::<Vec<String>>();
        let words = result_words(&plan, from, to, &running);
        Ok((
            json!({
                "from": from,
                "to": to,
                "backend": target.kind.as_str(),
                "moved": plan.moved,
                "kept": KeptModel::list(&plan.kept),
                "running": running,
            }),
            words,
        ))
    }
}

/// The text of `text` with each row that runs on `from` moved onto `target` where it can be, and
/// the rows that stay with their reasons. Every row is edited on the text the rows before it left,
/// so the result is one text; the candidate of each step is loaded as the daemon loads it.
fn plan_moves(
    pin: &CatalogBinding,
    text: &str,
    from: &str,
    target: &Target,
) -> Result<Plan, ProductError> {
    let mut loaded = Box::new(load(pin, text)?);
    let keys = loaded
        .models
        .iter()
        .filter(|row| row.backend_runtime == from)
        .map(|row| row.key.clone())
        .collect::<Vec<String>>();
    let mut plan = Plan {
        candidate: text.to_owned(),
        moved: Vec::new(),
        kept: Vec::new(),
    };
    for key in keys {
        match step(pin, &plan.candidate, &loaded, &key, target)? {
            Step::Moved(candidate, config) => {
                plan.candidate = candidate;
                loaded = config;
                plan.moved.push(key);
            }
            Step::Kept(reason) => plan.kept.push(KeptModel { model: key, reason }),
        }
    }
    Ok(plan)
}

/// What becomes of the row `key` on `text`, which loads as `config`.
fn step(
    pin: &CatalogBinding,
    text: &str,
    config: &Config,
    key: &str,
    target: &Target,
) -> Result<Step, ProductError> {
    let Some(row) = config.models.iter().find(|row| row.key == key) else {
        return Ok(Step::Kept(KeptReason::Shadowed));
    };
    if target.check(row, &config.settings.model_dir).is_err() {
        return Ok(Step::Kept(KeptReason::CannotRead));
    }
    // A row only the user catalog defines has no row in this file to edit.
    if !names_row(text, key) {
        return Ok(Step::Kept(KeptReason::Shadowed));
    }
    let candidate = config_edit::replace_engine(text, key, target.kind.as_str(), &target.runtime)
        .map_err(|source| ProductError::EngineEdit(Cause::new(source)))?;
    let after = load(pin, &candidate)?;
    if engine_of(&after, key) == engine_of(config, key) {
        return Ok(Step::Kept(KeptReason::Shadowed));
    }
    Ok(Step::Moved(candidate, Box::new(after)))
}

/// `text` as the daemon loads it; a catalog it refuses is refused with the loader's words.
fn load(pin: &CatalogBinding, text: &str) -> Result<Config, ProductError> {
    pin.load_as_daemon(text)
        .map_err(|source| ProductError::EngineEdit(Cause::new(source)))
}

/// The engine the daemon runs the row `key` on: its kind and its runtime.
fn engine_of(config: &Config, key: &str) -> Option<(String, String)> {
    config.models.iter().find(|row| row.key == key).map(|row| {
        (
            row.backend_kind().as_str().to_owned(),
            row.backend_runtime.clone(),
        )
    })
}

/// The line a finished move ends its job with.
fn result_words(plan: &Plan, from: &str, to: &str, running: &[String]) -> String {
    let count = plan.moved.len();
    let rows = if count == 1 {
        "1 model".to_owned()
    } else {
        format!("{count} models")
    };
    let mut words = format!(
        "{rows} moved from runtime `{from}` to runtime `{to}`; each keeps its settings, and the speed \
         history and saved conversations of the old engine stay under the old profile, the new engine \
         starts fresh"
    );
    if !running.is_empty() {
        words.push_str(&format!(
            "; the running model ({}) changes at its next start",
            running.join(", ")
        ));
    }
    if !plan.kept.is_empty() {
        words.push_str(&format!(
            "; left where they were: {}",
            KeptModel::sentence(&plan.kept)
        ));
    }
    words
}
