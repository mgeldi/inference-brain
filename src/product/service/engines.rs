//! The Engines facts and the one setting behind them: `engine_facts` reads the registered runtimes
//! and the hardware the service holds and makes the document of `product::engine_facts`;
//! `set_engine_offers` keeps the opt-in for offers of newer, untested versions in
//! `product-state.json`, where the service already keeps the runtimes and the autostart flag.
//!
//! An offer of a newer llama.cpp build comes from the document the release feed keeps
//! (`product::engine_facts::feed::llama`), and a facts read never asks GitHub. While the setting is
//! on and that document is missing, unreadable, stamped in the future, or older than
//! [`FEED_WINDOW`], the read starts **one** background check and answers at once from the file it
//! has. The thread belongs to the service: its handle sits in `release_slot`, the slot names which
//! check is running so a second read starts none, and a guard on the thread empties the slot on the
//! way out — by the answer, by a refusal, or by a panic. The check is bounded per request (20 s of
//! `reqwest`'s timeout each, which for the blocking client bounds the connect and every read of a
//! body), so a check that keeps answering ends when the three requests end.
//! [`ProductService::check_engine_releases`] is the same check in the foreground, for a test and for
//! a caller that wants the answer now.
//!
//! A **test** process asks GitHub nothing: the production runner refuses it
//! (`platform::paths::is_test_process`, the rule that keeps a test out of the person's real places),
//! and it starts no check thread at all unless the test handed in its own runner
//! (`with_release_check`). A test that exercises the 24 h rule therefore counts a runner it injected
//! and joins the thread it started (`wait_release_check`), so its writes are finished before its
//! directory goes away.
//!
//! A refused check keeps the document that is there — the facts go on offering what the last round
//! proved — and leaves one line in `logs/engine-releases.log` naming the host, the status or the
//! shape it refused: no body and no credential, because a [`FeedError`] keeps none. The facts never
//! fail because of a check, and a check never installs anything: the plan it offers is installed by
//! the person's click on the Engines screen, through the ordinary install action, from the address
//! the recipe builds.
//!
//! Neither door starts a job, and neither touches the catalog or the daemon. The reads hold the
//! snapshot lock only to copy the runtimes and the inventory out; the files are read after it is
//! released. The write of the setting takes `state_lock`, which every writer of the state file
//! takes around its read-modify-write, so it cannot interleave with a registration; it does not
//! take the operation lock, which an install holds for its whole download, so turning the switch
//! never waits for one. `release_slot` is held only to read or to set the slot, never across a
//! request, and no lock is held while the log line is written (rule 2).

use super::{ProductService, ReleaseSlot};
use crate::clock;
use crate::platform::fs::{Mode, write_atomic};
use crate::platform::paths::is_test_process;
use crate::product::engine_facts::{
    EngineFacts, FeedDocument, FeedError, GitHubApi, ReleasesDocument, answered_models,
    answered_runtimes, archives_document_path, check_release_archives, check_releases,
    document_path, read_archives_document, read_document,
};
use crate::product::types::ProductPlatform;
use crate::product::{ProductError, storage};
use crate::sync::LockExt;
use serde::Serialize;
use std::path::Path;
use std::sync::MutexGuard;
use std::sync::atomic::Ordering;
// why: `Arc` is used only by the runners a test hands in (`with_release_check`, `with_release_clock`)
#[cfg(test)]
use std::sync::Arc;
use std::time::Duration;

/// How long a llama.cpp feed document answers before a facts read asks for a newer check.
const FEED_WINDOW: Duration = Duration::from_secs(24 * 60 * 60);
/// The file a refused check leaves in the product's log folder.
const RELEASE_LOG: &str = "engine-releases.log";
/// The file a refused check of the release archives leaves in the product's log folder.
const ARCHIVE_LOG: &str = "engine-archives.log";
/// The longest that line is, in bytes: a longer refusal is cut.
const MAX_LOG_LINE_BYTES: usize = 512;
/// What the check's thread is called, for a host that lists its threads.
const CHECK_THREAD: &str = "ib-engine-releases";

impl ProductService {
    /// The facts of the Engines screen, read now: how far each registered build is known, whether
    /// its program is there, the tested version of each engine, the guided setup where there is
    /// one, and the opt-in for offers.
    ///
    /// While offers are on, a feed document that is missing, unreadable, stamped in the future, or
    /// older than [`FEED_WINDOW`] starts one background check
    /// ([`start_release_check`](Self::start_release_check)); the facts answer from the file that is
    /// there, so this never waits for a request. The next facts read shows what a finished check
    /// found.
    ///
    /// # Errors
    ///
    /// [`ProductError`] when the state file cannot be read.
    pub fn engine_facts(&self) -> Result<EngineFacts, ProductError> {
        let offers = self.persisted_state()?.offer_untested_engines;
        if offers {
            self.start_release_check();
        }
        let (runtimes, hardware, models, status) = {
            let snapshot = self.inner.snapshot.lock_recover();
            (
                snapshot.runtimes.clone(),
                snapshot.hardware.clone(),
                snapshot.catalog.models.clone(),
                snapshot.status.clone(),
            )
        };
        let mut facts = self.inner.engines.facts(&runtimes, &hardware, offers);
        facts.configuration_error = self.configuration_error();
        // A model that answered on a build is the fact behind "runs here": the speed history says
        // it, read without its writer's lock; a history that is not there says nothing.
        let history = crate::model_history::history_path(&self.inner.paths.logs);
        let profiles = crate::model_history::read_profiles(&history).unwrap_or_default();
        let status = status.and_then(|status| {
            serde_json::from_value::<crate::protocol::status::StatusDto>(status).ok()
        });
        let answered = answered_models(&profiles, status.as_ref());
        let answered = answered_runtimes(&models, answered.iter().map(String::as_str));
        for build in &mut facts.builds {
            build.answered_here = answered.contains(&build.runtime_id);
        }
        Ok(facts)
    }

    /// Turns the offers of newer, untested versions on or off. Off is the default. Turning them on
    /// asks for a check of the feed when the document is missing, unreadable, stamped in the future
    /// or older than [`FEED_WINDOW`] — on a background thread, as the facts read does, and never of
    /// more than one at a time.
    ///
    /// # Errors
    ///
    /// [`ProductError`] when the state file cannot be read or written.
    pub fn set_engine_offers(&self, enabled: bool) -> Result<(), ProductError> {
        {
            let _guard = self.lock_state();
            let mut state = self.persisted_state()?;
            state.offer_untested_engines = enabled;
            storage::write_json_atomic(&self.inner.paths.state, &state)?;
        }
        if enabled {
            self.start_release_check();
        }
        Ok(())
    }

    /// The checks of the release feeds, and the documents written atomically where the feeds
    /// read them. This blocks on the requests: the background thread calls it, and so does a test
    /// that hands in its own check (`with_release_check`), which is how no test asks GitHub.
    ///
    /// The two feeds are checked one after the other, and each keeps its own answer: a refusal of
    /// one leaves the document of the other where it is, and one line in the log of the feed that
    /// refused.
    ///
    /// # Errors
    ///
    /// Any [`FeedError`]: a host the feed does not speak to, a status that is not an answer, an
    /// answer past a cap, a shape that is not the feed's, and a document that could not be written.
    /// A refusal leaves the document that is there and one line in the log of that feed.
    pub(crate) fn check_engine_releases(&self) -> Result<(), FeedError> {
        let llama = (self.inner.release_check)();
        let archives = (self.inner.archives_check)();
        let mut refused = None;
        match llama {
            Ok(found) => {
                if let Err(error) =
                    self.write_feed(&document_path(&self.inner.paths), &found, RELEASE_LOG)
                {
                    refused = Some(error);
                }
            }
            Err(error) => {
                self.log_release_refusal(&error, RELEASE_LOG);
                refused = Some(error);
            }
        }
        match archives {
            Ok(found) => {
                let path = archives_document_path(&self.inner.paths);
                if let Err(error) = self.write_feed(&path, &found, ARCHIVE_LOG) {
                    refused = refused.or(Some(error));
                }
            }
            Err(error) => {
                self.log_release_refusal(&error, ARCHIVE_LOG);
                refused = refused.or(Some(error));
            }
        }
        match refused {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    /// The document of a feed, written atomically where the feed reads it, and the line of an
    /// earlier refusal removed: a success ends it.
    fn write_feed<T: Serialize>(&self, path: &Path, found: &T, log: &str) -> Result<(), FeedError> {
        if let Err(source) = storage::write_json_atomic(path, found) {
            let error = FeedError::Store {
                path: path.to_path_buf(),
                source,
            };
            self.log_release_refusal(&error, log);
            return Err(error);
        }
        // best effort: the line of a refusal is the last word of one, and a success ends it
        let _ = std::fs::remove_file(self.inner.paths.logs.join(log));
        Ok(())
    }

    /// One background check, and only when one is due: the document is missing, unreadable, stamped
    /// in the future, or older than [`FEED_WINDOW`], and no check is running. Nothing is waited for
    /// here: the facts answer from the file at once, and the next read shows what the check wrote.
    ///
    /// In a test process no thread starts at all unless the test handed in its own runner: a test
    /// that exercises these doors starts nothing and writes nothing, and a test of the 24 h rule
    /// joins the thread it asked for ([`wait_release_check`](Self::wait_release_check)).
    fn start_release_check(&self) {
        if is_test_process() && !self.inner.release_check_injected {
            return;
        }
        if self.feed_is_fresh() {
            return;
        }
        let id = self.inner.release_id.fetch_add(1, Ordering::AcqRel);
        let mut slot = self.inner.release_slot.lock_recover();
        if matches!(*slot, ReleaseSlot::Running { .. }) {
            return;
        }
        // The slot names this check before its thread starts, so the thread can only finish after
        // it: the id is how the thread knows the slot is still its own. The guard is held over the
        // spawn of the thread and nothing else — no request, no file, no wait.
        let service = self.clone();
        let spawned = std::thread::Builder::new()
            .name(CHECK_THREAD.to_owned())
            .spawn(move || {
                // Whatever ends the check — the answer, a refusal, a panic — the slot is emptied on
                // the way out, so a check that ended cannot block every later one.
                let _guard = SlotGuard {
                    service: &service,
                    id,
                };
                // best effort: a refused check is one line in the log and changes no fact
                let _ = service.check_engine_releases();
            });
        match spawned {
            Ok(handle) => *slot = ReleaseSlot::Running { id, handle },
            Err(source) => {
                // No thread: say so in the one line a refusal leaves, and leave the slot free, so
                // the next read asks again. The document that is there keeps answering.
                drop(slot);
                self.log_release_refusal(
                    &FeedError::Unreachable {
                        host: "this process".to_owned(),
                        detail: format!("the check thread was not started: {}", source.kind()),
                    },
                    RELEASE_LOG,
                );
            }
        }
    }

    /// Whether the documents answer for this read: they are there, they parse, and a check ended
    /// within [`FEED_WINDOW`] of the clock's now. A stamp ahead of the clock is **stale**: an age the
    /// clock cannot agree with is no proof of a recent check (a hand written document, a clock that
    /// moved back), and the next check overwrites it.
    fn feed_is_fresh(&self) -> bool {
        let now = (self.inner.release_clock)();
        let llama = read_document(&document_path(&self.inner.paths)).is_some_and(|found| {
            found.checked_ms <= now
                && u128::from(now.saturating_sub(found.checked_ms)) < FEED_WINDOW.as_millis()
        });
        let archives = read_archives_document(&archives_document_path(&self.inner.paths))
            .is_some_and(|found| {
                found.checked_ms <= now
                    && u128::from(now.saturating_sub(found.checked_ms)) < FEED_WINDOW.as_millis()
            });
        llama && archives
    }

    /// The one line a refused check leaves: the moment and the words of the refusal, on one line
    /// and cut at [`MAX_LOG_LINE_BYTES`]. No body and no credential: a [`FeedError`] names a host,
    /// a status or the shape that was not there, and keeps nothing else.
    fn log_release_refusal(&self, error: &FeedError, log: &str) {
        let line = format!("{} engine releases: {error}", clock::unix_seconds());
        let path = self.inner.paths.logs.join(log);
        if write_atomic(&path, &clipped(&line), Mode::Private).is_ok() {
            return;
        }
        // best effort: a log that cannot be written loses the line, not the refusal its caller has
        eprintln!(
            "inference-brain: the release feed log {} was not written",
            path.display()
        );
    }

    /// The release check of this process: GitHub's API, and refused wherever the library runs in a
    /// test — a unit test of this crate, an integration test under `tests/`, a shell test: the same
    /// rule that keeps a test out of the person's real places (`platform::paths::is_test_process`)
    /// keeps it out of these requests. It refuses with an error, not a panic, because it runs on the
    /// check's thread. A test hands in its own runner (`with_release_check`).
    pub(super) fn production_release_check()
    -> impl Fn() -> Result<FeedDocument, FeedError> + Send + Sync {
        move || {
            if is_test_process() {
                return Err(FeedError::TestProcess);
            }
            check_releases(&GitHubApi::github()?)
        }
    }

    /// The check of the release archives of the engines that publish them: the same client, the
    /// same rules, and the platform of this PC, whose builds the answers name.
    ///
    /// It refuses in a test process, like the check of llama.cpp's releases, and a test hands in
    /// its own runner (`with_archives_check`).
    pub(super) fn production_archives_check()
    -> impl Fn() -> Result<ReleasesDocument, FeedError> + Send + Sync {
        move || {
            if is_test_process() {
                return Err(FeedError::TestProcess);
            }
            check_release_archives(&GitHubApi::github()?, &ProductPlatform::current())
        }
    }

    /// Reads the facts with `engines` instead of the system's readers: what a test hands in.
    #[cfg(test)]
    pub(crate) fn with_engine_sources(
        mut self,
        engines: crate::product::engine_facts::Sources,
    ) -> Self {
        Arc::get_mut(&mut self.inner)
            .expect("a freshly opened service is not shared yet")
            .engines = engines;
        self
    }

    /// Runs the three requests with `check` and not GitHub's API: what a test hands in, so that no
    /// test asks the network while the writing of the document, the slot and the log line stay the
    /// service's own work. Handing one in is also what lets a test process start a check thread at
    /// all, and the test that does so joins it (`wait_release_check`).
    #[cfg(test)]
    pub(crate) fn with_release_check(
        mut self,
        check: impl Fn() -> Result<FeedDocument, FeedError> + Send + Sync + 'static,
    ) -> Self {
        let inner =
            Arc::get_mut(&mut self.inner).expect("a freshly opened service is not shared yet");
        inner.release_check = Arc::new(check);
        inner.release_check_injected = true;
        self
    }

    /// Runs the check of the release archives with `check` and not GitHub's API: what a test hands
    /// in, so that no test asks the network.
    #[cfg(test)]
    pub(crate) fn with_archives_check(
        mut self,
        check: impl Fn() -> Result<ReleasesDocument, FeedError> + Send + Sync + 'static,
    ) -> Self {
        let inner =
            Arc::get_mut(&mut self.inner).expect("a freshly opened service is not shared yet");
        inner.archives_check = Arc::new(check);
        self
    }

    /// Judge the age of the document against `now` and not the wall clock: what a test hands in.
    #[cfg(test)]
    pub(crate) fn with_release_clock(
        mut self,
        now: impl Fn() -> u64 + Send + Sync + 'static,
    ) -> Self {
        Arc::get_mut(&mut self.inner)
            .expect("a freshly opened service is not shared yet")
            .release_clock = Arc::new(now);
        self
    }

    /// Waits for the release-check thread this service started, if one is running, and takes its
    /// handle out of the slot: the door a test uses to be sure the check it asked for has finished
    /// **and finished writing** before the test's directory goes away.
    #[cfg(test)]
    pub(crate) fn wait_release_check(&self) {
        let taken = {
            let mut slot = self.inner.release_slot.lock_recover();
            std::mem::replace(&mut *slot, ReleaseSlot::Idle)
        };
        if let ReleaseSlot::Running { handle, .. } = taken {
            // best effort: the thread's own outcome is the document it wrote or the line it
            // logged, and a check that panicked emptied the slot through its guard on the way out.
            let _ = handle.join();
        }
    }
}

/// The check thread's guard on its slot: it empties the slot when the thread ends, by the answer,
/// by a refusal, or by a panic on the way out, and releases the thread's handle with itself. A slot
/// a newer check has taken is put back untouched, so a guard only ever empties its own slot.
struct SlotGuard<'a> {
    service: &'a ProductService,
    id: u64,
}

impl Drop for SlotGuard<'_> {
    fn drop(&mut self) {
        let mut slot: MutexGuard<'_, ReleaseSlot> = self.service.inner.release_slot.lock_recover();
        let taken = std::mem::replace(&mut *slot, ReleaseSlot::Idle);
        // This thread's own slot stays empty, and its handle is released with the guard. A slot a
        // newer check has taken is put back untouched: this thread does not own it.
        if let ReleaseSlot::Running {
            id: running,
            handle,
        } = taken
            && running != self.id
        {
            *slot = ReleaseSlot::Running {
                id: running,
                handle,
            };
        }
    }
}

/// `text` as one line, cut at [`MAX_LOG_LINE_BYTES`] on a character boundary.
fn clipped(text: &str) -> Vec<u8> {
    let one_line: String = text
        .chars()
        .map(|letter| {
            if letter == '\n' || letter == '\r' {
                ' '
            } else {
                letter
            }
        })
        .collect();
    let mut bytes = one_line.as_bytes().to_vec();
    if bytes.len() > MAX_LOG_LINE_BYTES {
        bytes.truncate(MAX_LOG_LINE_BYTES);
        while std::str::from_utf8(&bytes).is_err() {
            bytes.pop();
        }
    }
    bytes.push(b'\n');
    bytes
}
