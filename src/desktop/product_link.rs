//! The desktop's link to the product service: the attach that grants it the lifecycle controls of
//! the daemon the shell owns, and the watch that tells the window when the service's state moved.
//!
//! The attach is a job like any other (`ControlAction::AttachSupervisor`), and the shell uses it
//! instead of the service's own start path (AD-3, AD-4). The watch compares a fingerprint of the
//! whole snapshot — jobs with their progress and messages, the catalog, the last refusal, who owns
//! the supervisor — so a download's first byte is an event and a repeated state is not. While a job
//! runs and nothing else moved, the event is the jobs alone: the whole snapshot is hundreds of KB
//! and ranked anew each time, and a download moves only its own figures. It looks at
//! the service itself, never at what a poll answered: an engine install runs while the daemon is
//! down, and the window must see it then.

use super::error::DesktopError;
use super::events::Notice;
use super::login_watch::LoginWatch;
use super::unadded;
use crate::product::{
    ControlAction, JobId, JobSnapshot, JobStatus, ProductAction, ProductService, ProductSnapshot,
};
use std::collections::HashSet;
use std::collections::hash_map::DefaultHasher;
use std::hash::Hasher;
use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The longest a waiting caller goes between two looks at the attach job.
pub(super) const ATTACH_POLL: Duration = Duration::from_millis(20);

/// The first pause of a wait: an attach against a daemon that answers settles in a few
/// milliseconds, and the start of the window waits for it on the main thread, so the first looks
/// come close together and each pause is twice the last until it is [`ATTACH_POLL`].
const ATTACH_FIRST_PAUSE: Duration = Duration::from_millis(1);

/// The pauses between the looks of one wait: 1, 2, 4, 8, 16 ms, then [`ATTACH_POLL`] for as long as
/// the wait lasts.
pub(super) fn pauses() -> impl Iterator<Item = Duration> {
    std::iter::successors(Some(ATTACH_FIRST_PAUSE), |pause| {
        Some(pause.saturating_mul(2).min(ATTACH_POLL))
    })
}

/// Queues the attach with the lifecycle allowed. The service never starts a supervisor of its own
/// through this: it learns that one answers, and may then drive it.
pub(crate) fn attach(service: &ProductService) -> Result<JobId, DesktopError> {
    service
        .dispatch(ProductAction::Control {
            command: ControlAction::AttachSupervisor {
                allow_lifecycle: true,
            },
        })
        .map_err(|source| DesktopError::Product {
            source: DesktopError::cause(source),
        })
}

/// Waits up to `budget` for the job `id` to leave the queue, and says whether it did. It looks at
/// once and then after each of [`pauses`], so a job that settles at once is seen at once. What the
/// job answered is in the snapshot: a failed attach is a failed job and the service's `last_error`,
/// which the window reads as a product event.
pub(crate) fn wait_settled(service: &ProductService, id: &JobId, budget: Duration) -> bool {
    let deadline = Instant::now() + budget;
    let mut pauses = pauses();
    while Instant::now() < deadline {
        if settled(&service.snapshot(), id) {
            return true;
        }
        std::thread::sleep(pauses.next().unwrap_or(ATTACH_POLL));
    }
    false
}

/// Whether the job `id` is in the snapshot and has left the queue.
pub(crate) fn settled(snapshot: &ProductSnapshot, id: &JobId) -> bool {
    snapshot
        .jobs
        .iter()
        .any(|job| &job.id == id && !is_open(job))
}

fn is_open(job: &JobSnapshot) -> bool {
    matches!(job.status, JobStatus::Queued | JobStatus::Running)
}

/// How long the jobs may go out alone: what the snapshot says of the disk moves while a download
/// fills it, and a person who reads it then should not read the figure of its first second.
const WHOLE_AT_LEAST: Duration = Duration::from_secs(30);

/// What moved between two looks.
pub(crate) enum ProductChange {
    Whole(Box<ProductSnapshot>),
    /// Only the jobs did, and one of them runs.
    Jobs(Vec<JobSnapshot>),
}

/// The state the last whole snapshot was made of: its print without the jobs, and when.
struct Sent {
    rest: u64,
    at: Instant,
    jobs: Option<u64>,
}

/// What the poller remembers of the service between two looks.
pub(crate) struct ProductWatch {
    service: Option<ProductService>,
    /// The toggle of `app.toml`, which replaces the service's own copy in what the window gets.
    autostart: Option<Arc<LoginWatch>>,
    seen: Option<u64>,
    sent: Option<Sent>,
    /// The attach this watch queued and has not seen settle.
    attaching: Option<JobId>,
    /// The downloads whose file was left without a row and that were told to the window.
    told: HashSet<JobId>,
}

impl ProductWatch {
    pub(crate) fn new(service: Option<ProductService>) -> Self {
        Self {
            service,
            autostart: None,
            seen: None,
            sent: None,
            attaching: None,
            told: HashSet::new(),
        }
    }

    /// The watch shows `flag` as "Start at login": the one setting the tray and a `--autostart`
    /// launch read, not the service's copy of it.
    pub(crate) fn showing_autostart(mut self, flag: Option<Arc<LoginWatch>>) -> Self {
        self.autostart = flag;
        self
    }

    /// What moved since the last look. The first look returns the whole snapshot, and so does the
    /// first one at a job.
    pub(crate) fn changed(&mut self) -> Option<ProductChange> {
        let service = self.service.as_ref()?;
        if !service.jobs_now().iter().any(is_open) {
            self.sent = None;
            return self.whole();
        }
        let mut plain = service.snapshot();
        let jobs = std::mem::take(&mut plain.jobs);
        let rest = fingerprint(&plain);
        if let Some(sent) = self.sent.as_mut()
            && rest == Some(sent.rest)
            && sent.at.elapsed() < WHOLE_AT_LEAST
        {
            let print = fingerprint(&jobs);
            if print.is_some() && print == sent.jobs {
                return None;
            }
            sent.jobs = print;
            // the snapshot after the last job is sent whole, whatever the one before it said
            self.seen = None;
            return Some(ProductChange::Jobs(jobs));
        }
        self.sent = rest.map(|rest| Sent {
            rest,
            at: Instant::now(),
            jobs: fingerprint(&jobs),
        });
        self.whole()
    }

    fn whole(&mut self) -> Option<ProductChange> {
        let mut snapshot = self.service.as_ref()?.ranked_snapshot();
        if let Some(watch) = &self.autostart {
            watch.apply(&mut snapshot);
        }
        self.changed_snapshot(snapshot)
            .map(|snapshot| ProductChange::Whole(Box::new(snapshot)))
    }

    /// Deduplicates one already sampled state; live free-disk readings may change between polls.
    pub(super) fn changed_snapshot(
        &mut self,
        snapshot: ProductSnapshot,
    ) -> Option<ProductSnapshot> {
        let print = fingerprint(&snapshot);
        if print.is_some() && print == self.seen {
            return None;
        }
        self.seen = print;
        Some(snapshot)
    }

    /// The notices `jobs` call for that this watch has not sent before: one for each download
    /// that ended with a verified file and no row, once per job, however often the window was
    /// reloaded since ([`Notice::DownloadNotAdded`]).
    pub(crate) fn notices(&mut self, jobs: &[JobSnapshot]) -> Vec<Notice> {
        unadded::untold(&mut self.told, jobs)
    }

    /// Queues the attach again when the service has lost the lifecycle controls (a daemon that
    /// came back, a `Shutdown` the window asked for) and no attach of this watch is still open.
    pub(crate) fn reattach_if_needed(&mut self) {
        let Some(service) = self.service.as_ref() else {
            return;
        };
        let snapshot = service.snapshot();
        if snapshot.attached_lifecycle_allowed || snapshot.owns_supervisor {
            return;
        }
        if self
            .attaching
            .as_ref()
            .is_some_and(|id| !settled(&snapshot, id))
        {
            return;
        }
        // best effort: a job that cannot be queued is in the snapshot's last refusal
        self.attaching = attach(service).ok();
    }
}

/// A hash of the snapshot, or a part of it, as the window receives it. `None` when it cannot be
/// written, which the
/// watch reads as "changed": a snapshot that cannot be compared is sent.
pub(crate) fn fingerprint(snapshot: &impl serde::Serialize) -> Option<u64> {
    let mut hasher = DefaultHasher::new();
    // the serializer writes a token at a time; the hasher is fed in blocks
    let mut feed = io::BufWriter::with_capacity(FEED_BLOCK, HashWriter(&mut hasher));
    serde_json::to_writer(&mut feed, snapshot).ok()?;
    io::Write::flush(&mut feed).ok()?;
    drop(feed);
    Some(hasher.finish())
}

/// The size of the blocks the hasher is fed in: the snapshot is hundreds of KB, written in tokens.
const FEED_BLOCK: usize = 16 * 1024;

/// A writer that feeds a hasher, so a snapshot is compared without being copied into a string.
struct HashWriter<'a>(&'a mut DefaultHasher);

impl io::Write for HashWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.write(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
