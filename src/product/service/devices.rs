//! The service's answer to "does a model serve right now?", which the one thing it starts beside a
//! model needs: the device check after an install (`product::device_check`) makes a CUDA context
//! and must not run next to one. The service itself does not know; its owner does (the desktop
//! core reads its newest dashboard), and tells it with [`ProductService::set_model_serving`].
//! Until it does, the answer is yes, so a service whose owner never said runs no such program.

use super::ProductService;
use crate::backends::builds::ProbeCtx;
use crate::sync::LockExt;
use std::sync::Arc;

/// How the service asks whether a model serves.
pub(super) type ModelServing = Arc<dyn Fn() -> bool + Send + Sync>;

/// The answer of a service nobody told: a model serves, so nothing is started beside it.
pub(super) fn assume_serving() -> ModelServing {
    Arc::new(|| true)
}

impl ProductService {
    /// Tells the service how to ask whether a model serves, for the programs it would start beside
    /// one. `serving` is asked right before each such program and must not wait for a lock.
    pub fn set_model_serving(&self, serving: impl Fn() -> bool + Send + Sync + 'static) {
        *self.inner.model_serving.lock_recover() = Arc::new(serving);
    }

    /// Whether a model serves, as the service is told to ask: yes for a service nobody told.
    #[cfg(all(test, unix))]
    pub(crate) fn model_serving(&self) -> bool {
        self.probe_ctx().model_serving()
    }

    /// The question as a probe context, taken now: the closure is copied out and its lock released
    /// before anything runs.
    pub(super) fn probe_ctx(&self) -> ProbeCtx {
        let serving = Arc::clone(&*self.inner.model_serving.lock_recover());
        ProbeCtx::new(move || serving())
    }
}
