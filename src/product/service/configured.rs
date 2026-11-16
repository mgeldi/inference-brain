//! The engines of the catalog in the service's snapshot: `ProductSnapshot::runtimes` holds the
//! state file's managed and adopted registrations **and** the `[backends.*]` blocks of the
//! effective catalog (`product::configured_runtimes`), so that every reader of the snapshot counts
//! an engine the person configured by hand as installed.
//!
//! The effective catalog is the catalog text loaded the way the daemon loads the file the service is
//! bound to: with the machine overlay beside it and the user catalog the daemon named
//! (`CatalogBinding::load_as_daemon`). A catalog that does not load whole is never an empty list of
//! engines: the blocks of the catalog file's own `[backends]` table are shown instead
//! (`configured_runtimes::from_text`), and the Engines facts carry why it did not load
//! (`EngineFacts::configuration_error`), which the window words in plain language and the shell logs.
//!
//! The runtimes are worked out where the catalog or the state file is read (the open, `bind`, a
//! refresh, a write of the catalog, a registration). The files are read before the snapshot's own
//! lock is taken, and the snapshot is told afterwards; a registration or a removal reads them while
//! it holds the state lock and the operation lock, as it already reads and writes the state file
//! there.

use super::binding::catalog_state_of;
use super::{CatalogBinding, ProductService};
use crate::config::ConfigError;
use crate::product::configured_runtimes::{from_config, from_text, merge};
use crate::product::types::{RuntimeOwnership, RuntimeRegistration};
use crate::product::{ProductError, catalog, storage};
use crate::sync::LockExt;
use std::collections::BTreeSet;

/// The runtimes `binding`'s catalog `text` defines, next to `persisted`.
pub(super) fn shown(
    binding: &CatalogBinding,
    persisted: Vec<RuntimeRegistration>,
    text: &str,
) -> Vec<RuntimeRegistration> {
    merge(persisted, defined(binding, text), &referenced(text))
}

/// The engines `text` defines: those of the effective catalog, or, when it does not load whole, the
/// blocks of the catalog file's own `[backends]` table.
pub(super) fn defined(binding: &CatalogBinding, text: &str) -> Vec<RuntimeRegistration> {
    match binding.load_as_daemon(text) {
        Ok(config) => from_config(&config),
        Err(_) => from_text(&binding.catalog, text),
    }
}

/// Whether `error` is only the starter catalog's default, which names no model before the first
/// setup (`catalog::SETUP_REQUIRED`).
/// The catalog's own error wraps it (`ConfigError::Parse`), so the chain is read down to it.
fn awaits_setup(error: &ConfigError) -> bool {
    match error {
        ConfigError::DefaultModel { model, .. } => model == catalog::SETUP_REQUIRED,
        ConfigError::Parse { source, .. } => awaits_setup(source),
        _ => false,
    }
}

/// Whether the catalog `text` is a setup still to come: it has no `[settings]` and names no model.
/// That is a home nothing was set up on, whether the file is not there yet, is empty, or holds only
/// the engines an install registered, and nothing in it is unreadable. A catalog with content that
/// does not load is not this: it names a model or has settings, and the facts say why it fails.
fn awaits_first_setup(text: &str) -> bool {
    catalog::document(text).is_ok_and(|document| {
        !document.configured
            && document
                .settings
                .as_object()
                .is_none_or(serde_json::Map::is_empty)
    })
}

/// The runtimes the model rows of `text` run on.
pub(super) fn referenced(text: &str) -> BTreeSet<String> {
    catalog::document(text)
        .map(|document| {
            document
                .models
                .into_iter()
                .map(|model| model.runtime_id)
                .filter(|id| !id.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

impl ProductService {
    /// The runtimes the snapshot shows once the catalog is `text`: the state file's, read now, and
    /// the catalog's. A state file that cannot be read leaves the ones the snapshot already holds.
    pub(super) fn runtimes_for_catalog(
        &self,
        binding: &CatalogBinding,
        text: &str,
    ) -> Vec<RuntimeRegistration> {
        let persisted = match self.persisted_state() {
            Ok(state) => state.runtimes,
            Err(_) => self.registered_in_snapshot(),
        };
        shown(binding, persisted, text)
    }

    /// The runtimes the snapshot shows once the state file registers `persisted`: the catalog the
    /// snapshot holds is read again for its own.
    pub(super) fn runtimes_for_state(
        &self,
        persisted: Vec<RuntimeRegistration>,
    ) -> Vec<RuntimeRegistration> {
        let text = self.inner.snapshot.lock_recover().catalog.toml.clone();
        shown(&self.binding(), persisted, &text)
    }

    /// Reads the catalog file the service is bound to, the state file and the machine overlay again
    /// and tells the snapshot: what the daemon does when it reloads, for a service that no action of
    /// its own has refreshed (a catalog or an overlay edited by hand). Starts no job. A failure
    /// leaves the snapshot as it was and is kept, in the service, until a read succeeds: the Engines
    /// facts carry it (`EngineFacts::configuration_error`), so the shell can say it once.
    ///
    /// # Errors
    ///
    /// [`ProductError`] when the catalog or the state file cannot be read.
    pub(crate) fn reread_catalog(&self) -> Result<(), ProductError> {
        let outcome = self.read_catalog_again();
        *self.inner.reread_error.lock_recover() = outcome.as_ref().err().map(ToString::to_string);
        outcome
    }

    fn read_catalog_again(&self) -> Result<(), ProductError> {
        let binding = self.binding();
        let raw = storage::read_or_empty(&binding.catalog)?;
        let document = catalog::document(&raw)?;
        let state = catalog_state_of(&binding.catalog);
        let runtimes = shown(&binding, self.persisted_state()?.runtimes, &raw);
        let cell = self.inner.binding.lock_recover();
        if *cell != binding {
            return Ok(());
        }
        let mut snapshot = self.inner.snapshot.lock_recover();
        snapshot.catalog = document;
        snapshot.catalog_state = state;
        snapshot.runtimes = runtimes;
        Ok(())
    }

    /// Why the catalog the service is bound to does not load as the daemon loads it, or could not be
    /// read again (`EngineFacts::configuration_error`), when that is so.
    /// The starter catalog's placeholder default, and a catalog with no settings and no model yet
    /// (`awaits_first_setup`: no file, an empty one, or only the engines an install registered), are
    /// a setup still to come, not a configuration that does not load: they are no error here.
    pub(super) fn configuration_error(&self) -> Option<String> {
        let text = self.inner.snapshot.lock_recover().catalog.toml.clone();
        self.binding()
            .load_as_daemon(&text)
            .err()
            .filter(|error| !awaits_setup(error) && !awaits_first_setup(&text))
            .map(|error| error.to_string())
            .or_else(|| self.inner.reread_error.lock_recover().clone())
    }

    /// The managed and adopted runtimes the snapshot holds now.
    fn registered_in_snapshot(&self) -> Vec<RuntimeRegistration> {
        self.inner
            .snapshot
            .lock_recover()
            .runtimes
            .iter()
            .filter(|runtime| runtime.ownership != RuntimeOwnership::Configured)
            .cloned()
            .collect()
    }
}
