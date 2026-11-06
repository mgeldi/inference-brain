//! `ProductAction::ApplyProfileEdits` (T-09N): typed knob edits applied to one model row through
//! the lift the profile preview computes (`profile_edit`), written through the binding like every
//! other catalog change. This is the owner's real catalog, so every refusal is made before
//! anything is written, in this order:
//!
//! 1. the preview the person confirmed was made from this very text (`catalog_revision`), else
//!    [`ProductError::CatalogChangedSincePreview`];
//! 2. the shared engine (`profile_edit::apply`): a catalog without `schema` is
//!    [`ProductError::CatalogSchemaV1`] naming `ib migrate`, and an unknown key, an unknown field,
//!    a lift that cannot move the arguments and a text the engine cannot reproduce are
//!    [`ProductError::ProfileEdit`];
//! 3. edits that change nothing end here: no write, no new file, the job says so;
//! 4. the candidate loads as the daemon loads it (`CatalogBinding::load_as_daemon`: the overlay
//!    and the user catalog layered over it), and the row launches differently there
//!    (`profile_edit::require_effect`, the check `ib profile set` makes): a row the user catalog
//!    redefines wins as a whole, so the edit would change a file and nothing the daemon runs;
//! 5. `Operation::save`: the validator on a staging copy, the pin and the compare of the file with
//!    the text this change read, and the atomic write.

use super::actions::ActionResult;
use super::{CatalogBinding, ProductService};
use crate::product::types::ProfileEditRequest;
use crate::product::{Cause, ProductError};
use crate::profile_edit::{self, ProfileEditError};
use serde_json::json;

impl ProductService {
    /// One `ApplyProfileEdits` on the catalog `pin` names.
    pub(super) fn apply_profile_edits(
        &self,
        pin: &CatalogBinding,
        request: &ProfileEditRequest,
    ) -> ActionResult {
        let ProfileEditRequest {
            key,
            edits,
            catalog_revision: seen,
        } = request;
        let mut operation = self.begin(pin)?;
        let text = operation.text()?;
        if seen
            .as_deref()
            .is_some_and(|seen| seen != profile_edit::catalog_revision(&text))
        {
            return Err(ProductError::CatalogChangedSincePreview {
                path: pin.catalog.clone(),
            });
        }
        let applied = profile_edit::apply(&text, key, edits).map_err(|error| match error {
            ProfileEditError::NeedsMigration => ProductError::CatalogSchemaV1 {
                path: pin.catalog.clone(),
            },
            other => ProductError::ProfileEdit(Cause::new(other)),
        })?;
        if applied.text == text {
            return Ok((
                json!({"model": key, "lifted": []}),
                "Model profile unchanged".into(),
            ));
        }
        require_effect(pin, &text, &applied.text, key)?;
        operation.save(&applied.text)?;
        Ok((
            json!({"model": key, "lifted": applied.lifted}),
            "Model profile updated".into(),
        ))
    }
}

/// Refuses an edit the daemon would not run: the candidate must load as the daemon loads it, and
/// the row must launch differently there than in the file as it is.
fn require_effect(
    pin: &CatalogBinding,
    before: &str,
    after: &str,
    key: &str,
) -> Result<(), ProductError> {
    let load = |text: &str| {
        pin.load_as_daemon(text).map_err(|source| {
            ProductError::ProfileEdit(Cause::new(ProfileEditError::Config(source)))
        })
    };
    profile_edit::require_effect(&load(before)?, &load(after)?, key)
        .map_err(|error| ProductError::ProfileEdit(Cause::new(error)))
}
