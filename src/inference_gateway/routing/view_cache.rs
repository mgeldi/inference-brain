//! The routing view and the port that routes from it: the publish of a view, its one-refresh
//! flag, and the reads that answer from it.
//!
//! The cache is a leaf of the gateway: a publisher takes it under the host's lifecycle lock, a
//! reader takes it for one statement, and no guard is ever held across an `.await`. Start at
//! [`GatewayPorts::publish_routing_view`], [`read_view`] and [`read_list_view`]; [`Refresh`] is
//! the single-flight flag, held as a guard that gives the flag back when the request that took
//! it is answered or dropped.

use super::super::{ConnectionContext, GatewayHost, GatewayPorts};
use crate::hibernation::Hibernation;
use crate::protocol::routing::RoutingView;
use crate::sync::LockExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

impl GatewayPorts {
    /// Publish `view` as what the gateway knows of the host's catalog, keeping the greater
    /// version: a view of a state the daemon has already left behind never lands. The host calls
    /// this under its own lifecycle lock; the leaf lock is taken for the comparison and the write,
    /// so a reader on the async path is never kept waiting by a publish.
    pub(crate) fn publish_routing_view(&self, view: Arc<RoutingView>) -> bool {
        publish_newer(&self.routing, view)
    }

    /// The published view: the leaf cache, cloned, with no lock kept past the statement. The
    /// empty view is the state before the first publish, and belongs to no launch. The request
    /// path reaches the cache through the connection's clone of it; this is the gateway's own
    /// read, used by the tests of the cache.
    #[cfg_attr(
        not(all(test, unix)),
        expect(dead_code, reason = "the tests of the routing cache")
    )]
    pub(crate) fn routing_view(&self) -> Arc<RoutingView> {
        Arc::clone(&self.routing.lock_recover())
    }

    /// Whether the cache holds the knowledge of the launch the gateway admits requests to: its
    /// epoch is the current one. Both locks are leaves, each taken for one statement.
    #[cfg_attr(
        not(all(test, unix)),
        expect(dead_code, reason = "the tests of the routing cache")
    )]
    pub(crate) fn routing_view_is_current(&self) -> bool {
        self.routing
            .lock_recover()
            .is_current(self.admission.epoch())
    }

    /// The view of the launch the host runs: the cache when it is of this launch, and older than
    /// that, the host asked on a blocking thread and its answer published. A host that is gone,
    /// or whose call panicked, leaves the last view standing: the gateway keeps answering with
    /// what it knows. The request path reads the cache the same way through the connection's
    /// clone of it (`route`); this is the gateway's own entry, used by the tests of the cache.
    #[cfg_attr(
        not(all(test, unix)),
        expect(dead_code, reason = "the tests of the routing cache")
    )]
    pub(crate) async fn current_routing_view(&self) -> Arc<RoutingView> {
        current_view(
            &self.routing,
            &self.host,
            &self.admission,
            &self.routing_refresh,
        )
        .await
    }
}

/// Put `view` into `cache` when its version is the greater one: a publish never replaces a newer
/// view with an older one, which is what keeps a refresh that finished after a publish from
/// restoring a catalog that is gone. The leaf lock is taken for the comparison and the write, and
/// is never held past this call.
fn publish_newer(cache: &Arc<Mutex<Arc<RoutingView>>>, view: Arc<RoutingView>) -> bool {
    let mut current = cache.lock_recover();
    if current.version >= view.version {
        return false;
    }
    *current = view;
    true
}

/// The view of the launch the gateway serves, read the one way: the leaf cache when it is of this
/// launch, and older than that, the host asked on a blocking thread and its answer published into
/// every cache — only while the cache has not moved past the view the refresh read, and the answer
/// the caller gets is then the newer cache. A cache that names no model at all is answered from
/// itself, with no host call: a gateway nobody has published to has nothing to route from, and its
/// requests do not queue behind the lifecycle lock to find that out. One refresh runs at a time,
/// so a lifecycle lock held by a long start costs one blocking thread and not every request of
/// the port; the readers behind the refresh route from the cache. A host that is gone, or whose
/// call panicked, leaves the last view standing.
async fn current_view(
    cache: &Arc<Mutex<Arc<RoutingView>>>,
    host: &Weak<dyn GatewayHost>,
    admission: &Hibernation,
    refresh: &Arc<AtomicBool>,
) -> Arc<RoutingView> {
    let cached = Arc::clone(&cache.lock_recover());
    if cached.is_current(admission.epoch()) || cached.is_empty() {
        return cached;
    }
    let Some(owner) = host.upgrade() else {
        return cached;
    };
    let Some(refreshing) = Refresh::take(refresh) else {
        return cached;
    };
    let built = tokio::task::spawn_blocking(move || owner.routing_view()).await;
    // The flag goes back with the guard, and the guard goes with this future: at the answer, and at
    // the drop of a request that never got one.
    drop(refreshing);
    // best effort: a build that died leaves the last view standing, and the gateway keeps
    // answering with what it knows of the launch.
    let Ok(fresh) = built else {
        return cached;
    };
    if publish_newer(cache, Arc::clone(&fresh)) {
        return fresh;
    }
    Arc::clone(&cache.lock_recover())
}

/// The view a routed request answers from, read the one way every request reads it: the leaf cache
/// of this launch, and an older cache, the host asked on a blocking thread and its answer published
/// (`current_view`). A routed request is admitted on the view it routed from, so it waits for the
/// refresh a stale cache asks for; the port's own list does not, and reads through
/// [`read_list_view`] instead.
pub(super) async fn read_view(context: &ConnectionContext) -> Arc<RoutingView> {
    current_view(
        &context.routing,
        &context.host,
        &context.admission,
        &context.routing_refresh,
    )
    .await
}

/// The longest a list read waits for a first publish. A gateway nobody has published to has nothing
/// to answer with, so the daemon's first view is worth a moment; a moment is also the most this
/// port's own list costs a client while a lifecycle operation holds the host.
const FIRST_VIEW_WAIT: Duration = Duration::from_secs(2);

/// The view the port's own list answers from (R-M3-26). The list is a read of what the gateway
/// knows, never of what the host is doing: a cache of this launch is the answer, and a cache of a
/// launch that is gone is the answer too — the refresh it asks for runs as a task of its own,
/// behind the answer, under the same one-refresh flag every refresh takes. Only a gateway nobody
/// has **ever** published to has no rows to answer with, and that read waits for the first
/// publish up to [`FIRST_VIEW_WAIT`] and then answers with what the cache holds. Nothing of this
/// path holds a lock across an `.await`, and nothing of it waits on the lifecycle lock past the
/// bound.
pub(in crate::inference_gateway) async fn read_list_view(
    context: &ConnectionContext,
) -> Arc<RoutingView> {
    let cached = Arc::clone(&context.routing.lock_recover());
    if cached.is_current(context.admission.epoch()) {
        return cached;
    }
    if !cached.never_published() {
        refresh_in_background(context);
        return cached;
    }
    first_view(context).await
}

/// Ask the host for the view of the launch that runs, as a task of its own: the list was answered
/// from the cache, so no client waits on this call, and a lifecycle lock held by a long start costs
/// one blocking thread and no answer. The refresh flag is taken here, on the async path, and goes
/// back with the guard when the host answers; the task ends at that answer, and no later than the
/// runtime's.
fn refresh_in_background(context: &ConnectionContext) {
    let Some(owner) = context.host.upgrade() else {
        return;
    };
    let Some(refreshing) = Refresh::take(&context.routing_refresh) else {
        return;
    };
    let cache = Arc::clone(&context.routing);
    tokio::spawn(async move {
        let built = tokio::task::spawn_blocking(move || owner.routing_view()).await;
        drop(refreshing);
        // best effort: a build that died leaves the last view standing, and the gateway keeps
        // answering with what it knows of the launch.
        if let Ok(fresh) = built {
            publish_newer(&cache, fresh);
        }
    });
}

/// The first publish, waited for up to [`FIRST_VIEW_WAIT`]: a gateway with no view has no list, and
/// the daemon's first answer is worth a bounded moment. Past the bound the read answers from the
/// cache as it stands, and the flag goes back with the guard this future drops — which is what lets
/// the next reader ask again and take the publish when it comes.
async fn first_view(context: &ConnectionContext) -> Arc<RoutingView> {
    let cached = Arc::clone(&context.routing.lock_recover());
    let Some(owner) = context.host.upgrade() else {
        return cached;
    };
    let Some(refreshing) = Refresh::take(&context.routing_refresh) else {
        return cached;
    };
    let asked = tokio::time::timeout(
        FIRST_VIEW_WAIT,
        tokio::task::spawn_blocking(move || owner.routing_view()),
    )
    .await;
    drop(refreshing);
    // best effort: a host that is gone, one bound by the wait, or a build that died leaves the
    // cache standing, and the list answers with what the port has.
    let Ok(Ok(fresh)) = asked else {
        return Arc::clone(&context.routing.lock_recover());
    };
    publish_newer(&context.routing, fresh);
    Arc::clone(&context.routing.lock_recover())
}

/// The one-refresh flag of the routing cache, taken as a guard: it is given back by the `Drop` of
/// this, so the flag goes with the request that took it, whether that request is answered or
/// dropped at its `.await` (a client's reset drops the in-flight service future, and hyper does not
/// run it again), and with the background refresh a list read starts. A flag left standing by a
/// drop answers every later reader from the cache and asks
/// the host nothing for the life of the gateway, which leaves the paths that refresh — a sleep, a
/// wake, a block, a manual unload, a lease — answering from a launch that is gone. This is a flag
/// and not a lock: it holds nothing, and nothing of it is read across the `.await` it spans.
struct Refresh {
    flag: Arc<AtomicBool>,
}

impl Refresh {
    /// Takes the flag when no refresh runs; `None` is a refresh already running, whose answer lands
    /// in the cache for every reader.
    fn take(flag: &Arc<AtomicBool>) -> Option<Self> {
        flag.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
            .then_some(Self {
                flag: Arc::clone(flag),
            })
    }
}

impl Drop for Refresh {
    fn drop(&mut self) {
        self.flag.store(false, Ordering::Release);
    }
}
