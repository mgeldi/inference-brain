//! The starter catalog: the first file of a run that has none.
//!
//! A front end that owns its catalog gets one when it opens the service (`ProductService::open`).
//! The desktop's service is opened on the daemon's own file and makes none
//! (`ProductService::open_existing`), so a first run is `CatalogState::Missing` until the setup's
//! first write. [`ProductService::make_starter_catalog`] is that write: the document
//! `catalog::empty_catalog` renders (schema 2, an unconfigured default, the product's models
//! folder), written create-only under the operation lock of the pinned
//! [`Operation`](super::binding::Operation), so the file is made only where the change was queued
//! and never over a file that is there or appears meanwhile. It holds no model, so
//! the daemon cannot load it until the first model row is registered; the setup's later steps do
//! that.
use super::{CatalogBinding, ProductService};
use crate::product::{ProductError, catalog, storage};

impl ProductService {
    /// Makes the starter catalog at the path `pin` names, when no file is there. A file that is
    /// there already, or that another writer makes while this one is written, is left as it is and
    /// is not an error: the write never replaces a file (`storage::write_catalog_new`).
    pub(crate) fn make_starter_catalog(&self, pin: &CatalogBinding) -> Result<(), ProductError> {
        // the operation lock and the proof that the service is still bound where this was asked
        let _operation = self.begin(pin)?;
        if pin.catalog.exists() {
            return Ok(());
        }
        let text = catalog::empty_catalog(&self.inner.paths.models);
        let document = catalog::document(&text)?;
        if storage::write_catalog_new(&pin.catalog, text.as_bytes())? {
            self.published(&pin.catalog, document);
        }
        Ok(())
    }
}
