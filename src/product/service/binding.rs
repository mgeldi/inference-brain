//! The files a product service edits, as one value, and the operation that holds to them.
//!
//! A service is opened on one catalog, and its owner can point it at another afterwards: the
//! desktop shell follows the daemon it is attached to, which can be reloaded or replaced onto
//! another file at any time. [`CatalogBinding`] is that pointing (the catalog, and the user
//! catalog the roles are written to), and `ProductService::bind` is the one way to move it.
//!
//! A change must never be written into a file other than the one it was made for. So a job does
//! not read the binding when it needs it: it is **pinned** to the binding the change was queued on
//! (`ProductService::dispatch_pinned`), and an [`Operation`] holds to it from the moment the job
//! gets the operation lock to the moment it writes:
//!
//! - it refuses to begin when the service has been moved since the pin ([`ProductError::CatalogMoved`]);
//! - the one catalog text it edits is the one it read from the pinned file, and its write is
//!   refused when the service has moved meanwhile, or when the file is no longer what was read
//!   ([`ProductError::CatalogChanged`]): somebody replaced or edited it while the validator ran;
//! - a refused write leaves both files as they were.
//!
//! The check and the write are two steps, so a file that changes between them is a lost update that
//! only a lock shared with the other writer could prevent; the window is the rename itself.

use super::{PersistedState, ProductService};
use crate::config::{Config, ConfigError};
use crate::product::types::{CatalogState, RuntimeOwnership};
use crate::product::{ProductError, catalog, storage};
use crate::sync::LockExt;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::MutexGuard;

/// Where the roles of the user are written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum UserCatalog {
    /// The file this process's own environment names (`<config home>/inference-brain/catalog.toml`):
    /// the service of a front end that has no daemon of its own to ask.
    Derived,
    /// The file the daemon says it layers over its catalog (`user_catalog_path` of its status).
    Named(PathBuf),
    /// The daemon does not say, so a role has no file to be written to.
    Unknown,
}

impl UserCatalog {
    /// The user configuration directory this file lies in, when the daemon named it: the loader
    /// looks for the user catalog at `<config home>/inference-brain/catalog.toml`, so the file a
    /// daemon reports has one config home. `None` for any other binding, and for a path that
    /// does not have that shape, which no daemon reports: the environment decides then.
    fn config_home(&self) -> Option<PathBuf> {
        match self {
            Self::Named(path) if path.ends_with("inference-brain/catalog.toml") => {
                path.parent()?.parent().map(Path::to_path_buf)
            }
            Self::Named(_) | Self::Derived | Self::Unknown => None,
        }
    }
}

/// The process environment with the user configuration directory (`XDG_CONFIG_HOME`, `APPDATA`)
/// moved to `home`: what the loader reads to look for the user catalog there.
pub(super) fn config_home_environment(home: PathBuf) -> impl Fn(&str) -> Option<OsString> {
    daemon_environment(Some(home), None)
}

/// The process environment as the daemon's loader would see it where the daemon says: the user
/// configuration directory (`XDG_CONFIG_HOME`, `APPDATA`) moved to `home`, and the machine overlay
/// (`INFERENCE_BRAIN_LOCAL_CONFIG`) named `overlay`. Nothing else of the daemon's environment is
/// known here (the `INFERENCE_BRAIN_BACKEND_<ID>_PROGRAM` overrides are not published), so those
/// come from this process's own.
fn daemon_environment(
    home: Option<PathBuf>,
    overlay: Option<PathBuf>,
) -> impl Fn(&str) -> Option<OsString> {
    move |key| match (key, &home, &overlay) {
        ("XDG_CONFIG_HOME" | "APPDATA", Some(home), _) => Some(home.as_os_str().to_os_string()),
        ("INFERENCE_BRAIN_LOCAL_CONFIG", _, Some(overlay)) => {
            Some(overlay.as_os_str().to_os_string())
        }
        _ => crate::host_config::process_environment(key),
    }
}

/// The catalog a service reads and edits, and where the roles go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CatalogBinding {
    /// The shared catalog: what the snapshot shows and every change rewrites.
    pub(crate) catalog: PathBuf,
    /// Where `SetRole` and `ClearRole` write.
    pub(crate) user_catalog: UserCatalog,
    /// The machine overlay the daemon loaded, when it says so (its `local_config_path`, which names
    /// a file that is there): the engines this service reads are the overlay's, not the one this
    /// process's own environment would pick.
    pub(crate) local_config: Option<PathBuf>,
}

impl CatalogBinding {
    /// A binding on `catalog` whose roles go where this process's environment says.
    pub(crate) fn of(catalog: &Path) -> Self {
        Self {
            catalog: catalog.to_path_buf(),
            user_catalog: UserCatalog::Derived,
            local_config: None,
        }
    }

    /// The catalog `text` loaded as the daemon loads the file at `self.catalog`: the machine
    /// overlay and the relative paths beside that file, and the user catalog the daemon named
    /// layered over it (the one the environment names, for a binding that has none from a
    /// daemon). `text` is not read from disk, so a candidate is judged before it is written.
    pub(super) fn load_as_daemon(&self, text: &str) -> Result<Config, ConfigError> {
        let home = self.user_catalog.config_home();
        // A file the daemon names and that is not there is the daemon's default, which loads none.
        let overlay = self.local_config.clone().filter(|path| path.is_file());
        if home.is_none() && overlay.is_none() {
            return Config::load_text(&self.catalog, text);
        }
        Config::load_text_with_env(&self.catalog, text, daemon_environment(home, overlay))
    }

    /// The refusal of a change made for `self` when the service is bound to `now`.
    fn moved_to(&self, now: &Self) -> ProductError {
        ProductError::CatalogMoved {
            from: self.catalog.clone(),
            to: now.catalog.clone(),
        }
    }
}

/// One change to the files a binding names, from the operation lock to the write.
pub(super) struct Operation<'a> {
    service: &'a ProductService,
    _lock: MutexGuard<'a, ()>,
    pin: CatalogBinding,
    /// Whether the change writes the user catalog too, so that a move of it refuses the change.
    roles: bool,
    /// The text of the catalog as this change read it, once it has: the version it edits.
    read: Option<String>,
}

impl ProductService {
    /// The operation of a change to the catalog, made for `pin`: the lock, and the proof that the
    /// service is still bound where the change was made.
    pub(super) fn begin(&self, pin: &CatalogBinding) -> Result<Operation<'_>, ProductError> {
        self.begin_as(pin, false)
    }

    /// [`ProductService::begin`] for a change to the user catalog, which the binding names too.
    pub(super) fn begin_roles(&self, pin: &CatalogBinding) -> Result<Operation<'_>, ProductError> {
        self.begin_as(pin, true)
    }

    fn begin_as(&self, pin: &CatalogBinding, roles: bool) -> Result<Operation<'_>, ProductError> {
        let operation = Operation {
            service: self,
            _lock: self.lock_operations(),
            pin: pin.clone(),
            roles,
            read: None,
        };
        operation.still_bound()?;
        Ok(operation)
    }
}

impl Operation<'_> {
    /// The binding this change was made for.
    pub(super) fn pin(&self) -> &CatalogBinding {
        &self.pin
    }

    /// The text of the pinned catalog, read now. It is the version this change edits: the write is
    /// refused if the file is not this text any more. A file that is not there reads as empty.
    pub(super) fn text(&mut self) -> Result<String, ProductError> {
        let text = storage::read_or_empty(&self.pin.catalog)?;
        self.read = Some(text.clone());
        Ok(text)
    }

    /// Takes the pinned catalog as it is now as the version this change writes over, for a change
    /// that replaces the whole text and so reads none.
    pub(super) fn hold(&mut self) -> Result<(), ProductError> {
        self.text().map(drop)
    }

    /// Refuses when the service is bound anywhere else than the pin says.
    pub(super) fn still_bound(&self) -> Result<(), ProductError> {
        let now = self.service.binding();
        if now.catalog != self.pin.catalog {
            return Err(self.pin.moved_to(&now));
        }
        if self.roles && now.user_catalog != self.pin.user_catalog {
            return Err(ProductError::CatalogChanged {
                path: self.pin.catalog.clone(),
            });
        }
        Ok(())
    }

    /// Refuses when the pin is gone or the file is not what this change read.
    pub(super) fn still_current(&self) -> Result<(), ProductError> {
        self.still_bound()?;
        if let Some(read) = &self.read
            && storage::read_or_empty(&self.pin.catalog)? != *read
        {
            return Err(ProductError::CatalogChanged {
                path: self.pin.catalog.clone(),
            });
        }
        Ok(())
    }

    /// Validates `candidate` as a catalog and writes it over the pinned file, then tells the
    /// snapshot. A candidate with models is checked by the validator on a staging copy first.
    pub(super) fn save(&self, candidate: &str) -> Result<(), ProductError> {
        let parsed = catalog::document(candidate)?;
        catalog::validate_sensitive_env(candidate)?;
        if parsed.configured {
            self.validate(candidate)?;
        }
        self.still_current()?;
        storage::write_catalog(&self.pin.catalog, candidate.as_bytes())?;
        self.service.published(&self.pin.catalog, parsed);
        Ok(())
    }

    fn validate(&self, candidate: &str) -> Result<(), ProductError> {
        let path = self
            .service
            .inner
            .paths
            .staging
            .join(format!("catalog-check-{}.toml", std::process::id()));
        storage::write_private(&path, candidate.as_bytes())?;
        let validation = self.service.inner.validator.validate(&path);
        // best effort: the validation copy is a scratch file
        let _ = std::fs::remove_file(&path);
        validation.map_err(ProductError::Validator)
    }
}

impl ProductService {
    /// The binding the service is on now.
    pub(crate) fn binding(&self) -> CatalogBinding {
        self.inner.binding.lock_recover().clone()
    }

    /// The catalog the service reads and edits: its binding's.
    pub fn catalog_path(&self) -> PathBuf {
        self.inner.binding.lock_recover().catalog.clone()
    }

    /// Moves the service to `binding`, and says so in the snapshot: its `paths.catalog`,
    /// `catalog_state` and `catalog` are those of the new file. Returns the binding it replaced,
    /// or `None` when the service was on this one already. Makes nothing at the paths: a file
    /// that is not there is the snapshot's [`CatalogState::Missing`], as at the open.
    ///
    /// The file is read before any lock is taken; the cell and the snapshot are then changed
    /// together under both, in the order of the module header. The binding is compared again
    /// under the lock, because another thread may have bound it while the file was read.
    pub(crate) fn bind(&self, binding: CatalogBinding) -> Option<CatalogBinding> {
        // the poller binds on every poll: a service that is there already costs one comparison
        if *self.inner.binding.lock_recover() == binding {
            return None;
        }
        let state = catalog_state_of(&binding.catalog);
        let document = storage::read_or_empty(&binding.catalog)
            .map_err(|error| error.to_string())
            .and_then(|raw| catalog::document(&raw).map_err(|error| error.to_string()));
        // The engines the new file defines are read with the file, before any lock is taken.
        let runtimes = self.runtimes_for_catalog(
            &binding,
            document
                .as_ref()
                .map_or("", |document| document.toml.as_str()),
        );
        let mut cell = self.inner.binding.lock_recover();
        if *cell == binding {
            return None;
        }
        let previous = std::mem::replace(&mut *cell, binding.clone());
        let mut snapshot = self.inner.snapshot.lock_recover();
        snapshot.paths.catalog = binding.catalog;
        snapshot.catalog_state = state;
        snapshot.runtimes = runtimes;
        match document {
            Ok(document) => snapshot.catalog = document,
            Err(words) => {
                snapshot.catalog = catalog::empty_document();
                snapshot.last_error = Some(words);
            }
        }
        Some(previous)
    }

    /// What a write to `catalog` tells the snapshot, unless the service has moved on from it.
    pub(super) fn published(&self, catalog: &Path, document: crate::product::CatalogDocument) {
        // The engines the written catalog defines are worked out before any lock is taken.
        let runtimes = self.runtimes_for_catalog(&self.binding(), &document.toml);
        let cell = self.inner.binding.lock_recover();
        if cell.catalog != catalog {
            return;
        }
        let mut snapshot = self.inner.snapshot.lock_recover();
        snapshot.runtimes = runtimes;
        snapshot.catalog = document;
        snapshot.catalog_state = CatalogState::Present;
        snapshot.last_error = None;
    }
}

/// What a refresh read, before it is told to the snapshot: the catalog is the file the service was
/// bound to when the read began.
pub(super) struct Refresh {
    catalog: PathBuf,
    document: crate::product::CatalogDocument,
    state: CatalogState,
    status: Option<serde_json::Value>,
    persisted: PersistedState,
    /// What the snapshot shows as registered: `persisted` and the engines `catalog` defines.
    runtimes: Vec<crate::product::RuntimeRegistration>,
    owns_supervisor: bool,
}

impl ProductService {
    /// The first half of a refresh: every look at a file or a socket, with no lock held across
    /// them. The catalog is one look at the binding, so its path, text and state are one file.
    pub(super) fn read_refresh(&self) -> Result<Refresh, ProductError> {
        let catalog = self.catalog_path();
        let raw = storage::read_or_empty(&catalog)?;
        let persisted = self.persisted_state()?;
        let runtimes = super::configured::shown(&self.binding(), persisted.runtimes.clone(), &raw);
        Ok(Refresh {
            document: catalog::document(&raw)?,
            state: catalog_state_of(&catalog),
            catalog,
            status: self.read_status(),
            persisted,
            runtimes,
            owns_supervisor: self.slot_is(|slot| !matches!(slot, super::OwnedSupervisor::None)),
        })
    }

    /// The second half: tells the snapshot what was read. What the read says of the catalog is
    /// dropped when the service has been moved since the read began, because a move tells the
    /// snapshot of its own file and a read of the old one must not undo it; the rest of the read
    /// is true of the service whichever file it is bound to.
    pub(super) fn apply_refresh(&self, read: Refresh) {
        let cell = self.inner.binding.lock_recover();
        let mut snapshot = self.inner.snapshot.lock_recover();
        if cell.catalog == read.catalog {
            snapshot.catalog = read.document;
            snapshot.catalog_state = read.state;
            snapshot.paths.catalog = read.catalog;
            snapshot.runtimes = read.runtimes;
        } else {
            // The read is of a file the service has left: the engines of the file it is on now stay.
            let configured = snapshot
                .runtimes
                .iter()
                .filter(|runtime| runtime.ownership == RuntimeOwnership::Configured)
                .cloned()
                .collect();
            snapshot.runtimes = crate::product::configured_runtimes::merge(
                read.persisted.runtimes,
                configured,
                &std::collections::BTreeSet::new(),
            );
        }
        snapshot.status = read.status;
        snapshot.jobs = self.inner.jobs.snapshots();
        snapshot.owns_supervisor = read.owns_supervisor;
        snapshot.autostart_enabled = read.persisted.autostart_enabled;
    }
}

/// Whether the file `catalog` names exists now.
pub(super) fn catalog_state_of(catalog: &Path) -> CatalogState {
    if catalog.exists() {
        CatalogState::Present
    } else {
        CatalogState::Missing {
            path: catalog.to_path_buf(),
        }
    }
}

#[cfg(test)]
impl ProductService {
    /// A catalog written the way a change writes it, for a test that is not about the change.
    pub(super) fn save_catalog(&self, candidate: &str) -> Result<(), ProductError> {
        let mut operation = self.begin(&self.binding())?;
        operation.hold()?;
        operation.save(candidate)
    }
}
