//! The roles of the user catalog that name a model no catalog has any more. The loader refuses the
//! whole configuration for one of them, so a role left behind blocked the removal of its model, and
//! after the last model was removed it blocked adding the next one.
//!
//! [`save_without_orphans`] is the save of a removal: the orphans of the candidate go first, then
//! the catalog is written, and a refused catalog puts the roles back. [`clear`] alone is for an add,
//! which heals a file that was left so. Two files cannot be written as one: between the two writes
//! the user catalog has fewer roles than the catalog allows, which is always a valid state.

use super::binding::Operation;
use super::roles::{clear_role_text, publish, user_catalog_file};
use crate::config::user_catalog::parse_user_catalog;
use crate::product::{ProductError, catalog, storage};
use std::collections::BTreeSet;
use std::path::PathBuf;

/// The roles that were taken out, and the text that brings them back.
pub(super) struct Cleared {
    path: PathBuf,
    before: String,
    names: Vec<String>,
}

/// Saves `candidate` and answers the names of the user's roles that went with it.
pub(super) fn save_without_orphans(
    operation: &Operation<'_>,
    candidate: &str,
) -> Result<Vec<String>, ProductError> {
    operation.still_current()?;
    let cleared = clear(operation, candidate)?;
    if let Err(refusal) = operation.save(candidate) {
        if let Some(cleared) = &cleared {
            // best effort: the refusal is the answer; a file that changed meanwhile is not ours
            let _ = publish(&cleared.path, &cleared.before);
        }
        return Err(refusal);
    }
    Ok(cleared.map(|cleared| cleared.names).unwrap_or_default())
}

/// Takes the roles out of the user catalog whose model is neither in the catalog `text` nor in the
/// user catalog itself. `None` when there is none, or no user catalog this service may write or can
/// read: the loader says what is wrong with that one.
pub(super) fn clear(
    operation: &Operation<'_>,
    text: &str,
) -> Result<Option<Cleared>, ProductError> {
    let Ok(path) = user_catalog_file(operation) else {
        return Ok(None);
    };
    let before = storage::read_or_empty(&path).map_err(ProductError::Storage)?;
    let Ok(user) = parse_user_catalog(&before) else {
        return Ok(None);
    };
    let known: BTreeSet<String> = catalog::document(text)?
        .models
        .into_iter()
        .map(|model| model.key)
        .chain(user.models.into_iter().map(|model| model.key))
        .collect();
    let names: Vec<String> = user
        .roles
        .into_values()
        .filter(|role| !known.contains(&role.model))
        .map(|role| role.name)
        .collect();
    if names.is_empty() {
        return Ok(None);
    }
    let after = names
        .iter()
        .try_fold(before.clone(), |text, name| clear_role_text(&text, name))?;
    operation.still_bound()?;
    publish(&path, &after)?;
    Ok(Some(Cleared {
        path,
        before,
        names,
    }))
}
