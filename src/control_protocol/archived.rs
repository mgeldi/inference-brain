//! The `model_archived` code of a lifecycle refusal, read from the typed error behind the
//! control category.
//!
//! The words of a refusal already say that the card is kept and its data is deleted, and the
//! clients that show them need no code. The clients that *branch* do: the window keeps an archived
//! card out of every "start it" door, and the tray leaves the row out of its list, and both ask
//! this code of the reply instead of reading the sentence (rule 3: never branch on error text).
//!
//! The code belongs to a refusal of a *named* row, so it is read from the catalog's own
//! [`ConfigError::ModelArchived`], found by walking the `source()` chain of the cause the category
//! carries: a plan that failed is a `LaunchError` whose cause is the `ConfigError`, and the plan of
//! a prepared launch carries the same cause. The category is never changed here — a start of an
//! archived row is the request's own fault, the 400 it always was.

use crate::config::ConfigError;
use crate::control_error::ControlError;
use crate::launch::LaunchError;

/// The `error_code` of a lifecycle refusal that named an archived row. A client branches on this
/// word; the words beside it stay for people.
pub(crate) const MODEL_ARCHIVED: &str = "model_archived";

/// Whether `error` refused because the model it names is archived.
///
/// The refusal is the catalog's own [`ConfigError::ModelArchived`], and a start reaches the control
/// boundary through the launch layer's transparent wrapper: the chain below the category is
/// `LaunchError::Config(ConfigError)`, whose `source()` is the config error's own (a transparent
/// variant forwards it), so the word is read from the `LaunchError`, and from a `ConfigError` that
/// stands on its own.
pub(crate) fn is_archived_refusal(error: &ControlError) -> bool {
    std::iter::successors(error.inner(), |cause| std::error::Error::source(*cause)).any(is_archived)
}

/// Whether one cause of the chain names an archived row.
fn is_archived(cause: &(dyn std::error::Error + 'static)) -> bool {
    let config = |error: &ConfigError| matches!(error, ConfigError::ModelArchived { .. });
    cause.downcast_ref::<ConfigError>().is_some_and(config)
        || cause
            .downcast_ref::<LaunchError>()
            .is_some_and(|error| matches!(error, LaunchError::Config(inner) if config(inner)))
}
