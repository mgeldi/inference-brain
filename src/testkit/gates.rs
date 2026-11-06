//! The gates a test stands a production step still by, so that a moment inside that step can be
//! read and not raced.
//!
//! A gate is `None` until a test arms it; a step that reaches an unarmed gate runs at once, and a
//! step that reaches an armed one waits for the sender to be sent to **or dropped** (a test that
//! panics on the way lets the step go). The gate is the suite's own, held in a `static`: a
//! production step has no test's handle to be handed one, and a test that arms it names the moment
//! it wants to stand in. `park_the_copy` of `inference_gateway::budget` is the per-budget sibling
//! of the same idea.

use crate::sync::LockExt;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, OnceLock};

/// The gate of the host's archive step: `None` is the ordinary preparation.
static ARCHIVE_GATE: OnceLock<Mutex<Option<Receiver<()>>>> = OnceLock::new();

/// The gate's map: a `Mutex` of an `Option` cannot be built in a `static` — the receiver is not
/// `const`-constructible — so the cell is filled on first use, which no test can race: `OnceLock`
/// initialises once, and every later call takes the same lock.
fn archive_gate() -> &'static Mutex<Option<Receiver<()>>> {
    ARCHIVE_GATE.get_or_init(|| Mutex::new(None))
}

/// Stands the next **archive step** of a host's preparation of a conversation still, and hands
/// back the sender that lets it go: the moment after the request's tree was parsed and its room
/// given back, and before the archive is asked for a live context. The ordering of BC-13's three
/// parts lives in that window and nowhere else — a preparation that never handed the tree's part
/// to the parse, or that keeps it standing over the archive step, reads the same at the end of the
/// call (I-3).
pub(crate) fn park_the_archive() -> Sender<()> {
    let (sent, arrived) = channel();
    *archive_gate().lock_recover() = Some(arrived);
    sent
}

/// The archive step's own wait: no gate installed, no wait at all.
pub(crate) fn stand_still_at_the_archive() {
    let parked = archive_gate().lock_recover().take();
    if let Some(arrived) = parked {
        // best effort: a gate the test threw away is a step that runs at once
        let _ = arrived.recv_timeout(super::PATIENCE);
    }
}
