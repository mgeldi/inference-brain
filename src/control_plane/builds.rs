//! The control plane's side of the engine builds: the question the prober asks before it starts a
//! process, and the context a catalog reload hands it.

use crate::backends::builds::ProbeCtx;
use crate::supervisor::Supervisor;
use crate::sync::LockExt;
use std::sync::{Arc, Mutex};

/// Whether a model process exists, or the card or the lifecycle is in someone's hands, or the
/// daemon is going down: the lifecycle lock is busy with a model starting or stopping, a GPU lease
/// or a context probe holds the card, a lease's model waits to reload, or a shutdown was asked
/// for. These are the cases in which no probe may start a process that initialises a device
/// runtime. Never waits for the lock: a busy lock is the first of them.
pub(super) fn model_serving(supervisor: &Mutex<Supervisor>) -> bool {
    supervisor.try_lock_recover().is_none_or(|guard| {
        let (model, approval) = guard.current_pids();
        model.is_some()
            || approval.is_some()
            || guard.lease.gpu_in_use()
            || guard.shutdown_requested()
    })
}

/// The context of a refresh: asks the supervisor live, each time the prober is about to start a
/// process, since a model may start while a pass runs. It holds the supervisor weakly, so a prober
/// never keeps a stopped daemon's supervisor alive, and answers "serving" when it is gone.
pub(super) fn probe_ctx(supervisor: &Arc<Mutex<Supervisor>>) -> ProbeCtx {
    let supervisor = Arc::downgrade(supervisor);
    ProbeCtx::new(move || {
        supervisor
            .upgrade()
            .is_none_or(|supervisor| model_serving(&supervisor))
    })
}
