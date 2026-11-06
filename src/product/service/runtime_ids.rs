//! The names of the runtimes the product writes, and the engines of the catalog it must not write
//! over.
//!
//! A catalog can define engines itself (`[backends.*]` blocks that the state file does not know:
//! `product::configured_runtimes`). `catalog::upsert_runtime` replaces a block of its id as a whole,
//! so the service, not the window, is where the rule is kept that **the product never writes over
//! such a block**:
//!
//! - [`ProductService::write_runtime_block`] is the one way a runtime block is written for an
//!   install, an adoption or a roll back, and it refuses (`ProductError::ConfiguredRuntimeBlock`)
//!   when the effective catalog defines a block of that id and the state file registers none;
//! - [`ProductService::free_runtime_id`] gives a managed install or an adoption whose default id
//!   (`llama-cpp`) is such a block the id `<default-id>-<version>`, and refuses when that is a block
//!   of the catalog's too;
//! - [`ProductService::refuse_taken_id`] refuses an adoption whose id is registered for another
//!   program, so that a second adoption never replaces the first.
//!
//! When the effective catalog does not load whole, the blocks of the catalog file's own `[backends]`
//! table are the ones that count (`service::configured::defined`), so a catalog the loader refuses is
//! no way to write over its engines.
//!
//! The registration is written before the catalog and taken back when the catalog write is
//! refused, so that a block the product wrote is never, even for a moment, an engine "from the
//! configuration" (`restore_registration`).

use super::binding::Operation;
use super::configured::defined;
use super::runtime_actions::resolved_program;
use super::{PersistedState, ProductService};
use crate::product::types::{InstallPlan, RuntimeOwnership, RuntimeRegistration};
use crate::product::{Cause, ProductError, catalog, storage};
use std::collections::BTreeSet;

/// `wanted`, or, when that is one of the catalog's own blocks, `<wanted>-<version>` beside it (`unknown`
/// for a version nobody knows); a refusal when that is one too.
fn beside(owners: &BTreeSet<String>, wanted: &str, version: &str) -> Result<String, ProductError> {
    if !owners.contains(wanted) {
        return Ok(wanted.to_owned());
    }
    let version = if version.is_empty() {
        "unknown"
    } else {
        version
    };
    let alternative = format!("{wanted}-{version}");
    if owners.contains(&alternative) {
        return Err(ProductError::ConfiguredRuntimeBlock { id: alternative });
    }
    Ok(alternative)
}

/// Whether the registration the state file holds is for the program `registration` (resolved as an
/// adoption resolves it) names: the same path as written, or as it resolves. The resolution keeps
/// the name of a Python environment's interpreter, so two environments on one system interpreter are
/// two programs.
fn same_program(held: &RuntimeRegistration, registration: &RuntimeRegistration) -> bool {
    held.program == registration.program
        || resolved_program(&held.backend, &held.program)
            .is_ok_and(|resolved| resolved == registration.program)
}

/// Whether `registration` is what the state file holds already, asked for again with nothing
/// changed: the same id, program, version and ownership. Such a call writes the engine's block into a
/// catalog that lacks it (the setup's first write after a catalog was deleted) and is not a new
/// adoption, so what the registration is stays what it is: a managed install keeps its rollback and
/// the removal of its files.
pub(super) fn is_held_as_is(
    held: &RuntimeRegistration,
    registration: &RuntimeRegistration,
) -> bool {
    held.id == registration.id
        && held.version == registration.version
        && held.ownership == registration.ownership
        && same_program(held, registration)
}

impl ProductService {
    /// The ids of the engines the catalog `text` defines that the state file does not register: the
    /// owner's own blocks.
    fn owner_blocks(&self, text: &str) -> Result<BTreeSet<String>, ProductError> {
        let registered: BTreeSet<String> = self
            .persisted_state()?
            .runtimes
            .into_iter()
            .map(|runtime| runtime.id)
            .collect();
        Ok(defined(&self.binding(), text)
            .into_iter()
            .map(|runtime| runtime.id)
            .filter(|id| !registered.contains(id))
            .collect())
    }

    /// The text of the catalog of `operation` with the block of `registration` written, or a
    /// refusal when the block is one of the owner's.
    ///
    /// # Errors
    ///
    /// [`ProductError::ConfiguredRuntimeBlock`] for a block the state file does not register, and the
    /// errors of reading and editing the catalog.
    pub(super) fn write_runtime_block(
        &self,
        operation: &mut Operation<'_>,
        registration: &RuntimeRegistration,
    ) -> Result<String, ProductError> {
        let text = operation.text()?;
        if self.owner_blocks(&text)?.contains(&registration.id) {
            return Err(ProductError::ConfiguredRuntimeBlock {
                id: registration.id.clone(),
            });
        }
        Ok(catalog::upsert_runtime(&text, registration)?)
    }

    /// The id a runtime of `version` is written under when its own is `wanted`: `wanted`, or, when
    /// that is an engine the catalog defines, `<wanted>-<version>`.
    ///
    /// # Errors
    ///
    /// [`ProductError::ConfiguredRuntimeBlock`] when that is one too.
    pub(super) fn free_runtime_id(
        &self,
        operation: &mut Operation<'_>,
        wanted: &str,
        version: &str,
    ) -> Result<String, ProductError> {
        let owners = self.owner_blocks(&operation.text()?)?;
        beside(&owners, wanted, version)
    }

    /// `plan` under the id it is written as: its own, or, when that is an engine the catalog defines,
    /// the id of the install that was already made beside it (an update is a revision of that
    /// registration, not another one), else [`free_runtime_id`](Self::free_runtime_id)'s.
    pub(super) fn plan_with_free_id(
        &self,
        operation: &mut Operation<'_>,
        plan: &InstallPlan,
    ) -> Result<InstallPlan, ProductError> {
        let owners = self.owner_blocks(&operation.text()?)?;
        let mut renamed = plan.clone();
        if owners.contains(&plan.id) {
            renamed.id = match self.install_beside(&plan.backend, &plan.id)? {
                Some(existing) => existing,
                None => beside(&owners, &plan.id, &plan.version)?,
            };
        }
        Ok(renamed)
    }

    /// The id of the managed registration of `backend` that an earlier install made beside the
    /// catalog's own block `wanted` (`<wanted>-<version>`), when there is one. Of several, the last by name.
    fn install_beside(&self, backend: &str, wanted: &str) -> Result<Option<String>, ProductError> {
        let prefix = format!("{wanted}-");
        Ok(self
            .persisted_state()?
            .runtimes
            .into_iter()
            .filter(|runtime| {
                runtime.ownership == RuntimeOwnership::Managed
                    && runtime.backend == backend
                    && runtime.id.starts_with(&prefix)
            })
            .map(|runtime| runtime.id)
            .max())
    }

    /// Refuses an adoption of `registration` whose id the state file holds for another program.
    ///
    /// # Errors
    ///
    /// [`ProductError::RuntimeIdTaken`].
    pub(super) fn refuse_taken_id(
        &self,
        registration: &RuntimeRegistration,
    ) -> Result<(), ProductError> {
        match self.registration_of(&registration.id)? {
            Some(held) if !same_program(&held, registration) => Err(ProductError::RuntimeIdTaken {
                id: registration.id.clone(),
            }),
            Some(_) | None => Ok(()),
        }
    }

    /// The registration of the state file under `id`.
    pub(super) fn registration_of(
        &self,
        id: &str,
    ) -> Result<Option<RuntimeRegistration>, ProductError> {
        Ok(self
            .persisted_state()?
            .runtimes
            .into_iter()
            .find(|runtime| runtime.id == id))
    }

    /// Puts the registration `id` back to `previous` (or takes it out when there was none) after a
    /// catalog write that was refused, and gives `error` back, with what the restore could not do.
    pub(super) fn restore_registration(
        &self,
        id: &str,
        previous: Option<RuntimeRegistration>,
        error: ProductError,
    ) -> ProductError {
        match self.put_registration_back(id, previous) {
            Ok(()) => error,
            Err(failure) => ProductError::WithCleanup {
                error: Box::new(error),
                cleanup: Cause::new(failure),
            },
        }
    }

    fn put_registration_back(
        &self,
        id: &str,
        previous: Option<RuntimeRegistration>,
    ) -> Result<(), ProductError> {
        let _state = self.lock_state();
        let mut state: PersistedState = self.persisted_state()?;
        state.runtimes.retain(|runtime| runtime.id != id);
        state.runtimes.extend(previous);
        state.runtimes.sort_by(|left, right| left.id.cmp(&right.id));
        storage::write_json_atomic(&self.inner.paths.state, &state)?;
        self.set_runtimes(state.runtimes);
        Ok(())
    }
}
