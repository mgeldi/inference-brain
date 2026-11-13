//! The start of the idle daemon, in one place for the four callers that make one: the window's
//! "Start again" and the tray (`DesktopCore::start_daemon`), a restart, the start of a model that
//! finds no daemon (`DesktopCore::ensure_daemon`), and the poller, which starts the first daemon of
//! a first run on its own the moment the catalog first holds a model.
//!
//! A first run opens no daemon (`start::open_daemon`): the daemon cannot load a catalog that holds
//! no model. The setup's model step adds the first row, from a file the person chose or from a
//! verified download, and what the wizard shows next (the row in the model list, the fit verdicts,
//! the estimate of the memory step) is the daemon's, so nothing may wait for a person to start it:
//! the poller sees the product snapshot move from "no model" to "a model" ([`first_model`]) and
//! starts the daemon through [`IdleStart::start_for_first_model`].
//!
//! What every start keeps: the daemon is spawned through `DaemonChild::start` (owned, or attached
//! to one that already answers); one start at a time (the `gate`, which a restart holds across its
//! stop as well); no daemon once a quit or a force stop has begun, and one that is being started
//! when it begins is stopped by the deadline of that stop, or at once if it was forced
//! ([`IdleStart::keep_unless_stopping`]). A start made on a thread that a stop joins (the poller's)
//! is cancelled instead of waited for: `cancelled` is asked while the daemon is awaited
//! ([`IdleStart::start_gated`]).
//!
//! Lock order: `gate`, then the daemon cell, then `app` (copied out and released at once), as in the
//! header of `core`. The cell is never held across the spawn.

use super::error::DesktopError;
use super::exit::Exit;
use super::start;
use crate::app::config::AppConfig;
use crate::app::daemon_child::{DaemonChild, START_TIMEOUT};
use crate::app::error::AppError;
use crate::sync::LockExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Whether a snapshot is the first one that holds a model: the catalog went from none (or from a
/// catalog without a model) to one with a row. `before` is `catalog.configured` of the snapshot
/// seen last, `None` before the first, and `now` is that of this one. A catalog that was configured
/// at the first look is not a first model: the start of the core has opened its daemon.
pub(crate) fn first_model(before: Option<bool>, now: bool) -> bool {
    before == Some(false) && now
}

/// What a test chooses of the starts (`Tuning::start_timeout`, `Tuning::revive`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct IdleTuning {
    /// How long a start waits for its daemon to answer: [`START_TIMEOUT`] when `None`.
    pub(crate) timeout: Option<Duration>,
    /// Whether a daemon of the core that died is started again on its own.
    pub(crate) revive: bool,
}

/// What a start of the idle daemon needs and shares with the core.
pub(crate) struct IdleStart {
    /// `app.toml` as the core holds it: where the daemon's catalog, files and socket are.
    app: Arc<Mutex<AppConfig>>,
    /// The program started as the daemon.
    control: PathBuf,
    /// One start of a daemon at a time: a second caller waits and then finds the first one's.
    gate: Mutex<()>,
    /// What a quit and a force stop share.
    exit: Arc<Exit>,
    /// The daemon: `Some` while it is ours to stop.
    daemon: Arc<Mutex<Option<DaemonChild>>>,
    /// How long a start waits for the daemon it spawned to answer.
    timeout: Duration,
    /// Whether a daemon of this core that died is started again on its own (`Tuning::revive`).
    revive: bool,
}

impl IdleStart {
    /// The start of a core: `app` is its config (shared from here on), `control` the program that is
    /// the daemon, `daemon` the cell it keeps its daemon in. The phase of a stop is made here.
    pub(crate) fn shared(
        app: AppConfig,
        control: &Path,
        daemon: &Arc<Mutex<Option<DaemonChild>>>,
        tuning: IdleTuning,
    ) -> Arc<Self> {
        let mut start = Self::new(
            Arc::new(Mutex::new(app)),
            control.to_path_buf(),
            Arc::new(Exit::default()),
            Arc::clone(daemon),
        );
        start.timeout = tuning.timeout.unwrap_or(START_TIMEOUT);
        start.revive = tuning.revive;
        Arc::new(start)
    }

    /// A start over the parts a test names.
    pub(crate) fn new(
        app: Arc<Mutex<AppConfig>>,
        control: PathBuf,
        exit: Arc<Exit>,
        daemon: Arc<Mutex<Option<DaemonChild>>>,
    ) -> Self {
        Self {
            app,
            control,
            gate: Mutex::new(()),
            exit,
            daemon,
            timeout: START_TIMEOUT,
            revive: false,
        }
    }

    /// The config of the core, which the core and every start read.
    pub(crate) fn app(&self) -> Arc<Mutex<AppConfig>> {
        Arc::clone(&self.app)
    }

    /// What a quit and a force stop share with the starts.
    pub(crate) fn exit(&self) -> Arc<Exit> {
        Arc::clone(&self.exit)
    }

    /// Whether a daemon of this core that died is started again on its own (`revive`).
    pub(crate) fn revives(&self) -> bool {
        self.revive
    }

    /// Whether the stop that began is a Force stop: a start that waits for its daemon ends at once.
    pub(crate) fn forced(&self) -> bool {
        self.exit.forced()
    }

    /// The gate of one start: held across a start, and across the stop and start of a restart.
    pub(crate) fn gate(&self) -> MutexGuard<'_, ()> {
        self.gate.lock_recover()
    }

    /// Whether the cell holds a daemon: one this core owns, or one it attached to. An owned one
    /// that has exited is still held until the poller has seen the exit and said so.
    pub(crate) fn held(&self) -> bool {
        self.daemon.lock_recover().is_some()
    }

    /// A daemon this core spawned that has not exited. One that has is dropped from the cell by
    /// `exited_unexpectedly`'s answer, so a start right after the exit sees the cell empty.
    pub(crate) fn owned_and_running(&self) -> bool {
        let mut cell = self.daemon.lock_recover();
        let exited = cell
            .as_mut()
            .filter(|child| child.is_owned())
            .map(|child| child.exited_unexpectedly().is_some());
        match exited {
            Some(true) => {
                *cell = None;
                false
            }
            Some(false) => true,
            None => false,
        }
    }

    /// The start itself, for a caller that holds the gate. Never once a quit has begun, nor on a
    /// catalog the daemon cannot load ([`DesktopError::CatalogMissing`],
    /// [`DesktopError::CatalogUnconfigured`]); a daemon this core owns that still runs is left
    /// alone.
    ///
    /// `cancelled` is asked while the daemon is awaited: a start that is cancelled kills the daemon
    /// it spawned and answers [`DesktopError::NoDaemonStart`]. The command threads pass `|| false`
    /// (they are not waited for by a stop, and a quit stops the late daemon itself); the poller
    /// passes the stop of its own thread and the Force stop, because a stop joins it.
    pub(crate) fn start_gated(&self, cancelled: &dyn Fn() -> bool) -> Result<(), DesktopError> {
        if self.exit.begun() {
            return Err(DesktopError::NoDaemonStart {
                reason: "Inference Brain is stopping",
            });
        }
        if self.owned_and_running() {
            return Ok(());
        }
        let app = self.app.lock_recover().clone();
        if let Some(blocked) = start::catalog_blocks_spawn(&app) {
            return Err(blocked.into());
        }
        let daemon = DaemonChild::start_within(&app, &self.control, self.timeout, cancelled)
            .map_err(|source| match source {
                AppError::DaemonStartCancelled => DesktopError::NoDaemonStart {
                    reason: "Inference Brain is stopping",
                },
                source => DesktopError::daemon_start(source),
            })?;
        self.keep_unless_stopping(daemon)
    }

    /// The daemon of the first model of a first run: started when none is held, under the gate.
    /// `false` when one was held (the person's, an attached one) and nothing was done.
    pub(crate) fn start_for_first_model(
        &self,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<bool, DesktopError> {
        self.start_unless_held(cancelled)
    }

    /// A daemon started when none is held, under the gate: the first model's, and the one that
    /// takes the place of an owned daemon that died (`revive`). `false` when one was held and
    /// nothing was done.
    pub(crate) fn start_unless_held(
        &self,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<bool, DesktopError> {
        let _one_at_a_time = self.gate();
        if self.held() {
            return Ok(false);
        }
        self.start_gated(cancelled).map(|()| true)
    }

    /// Puts the daemon a start has opened into the cell, unless a Quit or a Force stop began while
    /// it was starting (which can take ten seconds): the stop has looked at the cell by then, or
    /// will, and a daemon stored after it would outlive the shell. The check and the store are one
    /// look at the cell under its lock, and a stop takes the daemon out under the same lock, so
    /// one of the two sees the other. A late daemon is stopped here, by the deadline of that stop
    /// or at once if it was forced, and the answer is the outcome of that stop.
    fn keep_unless_stopping(&self, daemon: DaemonChild) -> Result<(), DesktopError> {
        let mut cell = self.daemon.lock_recover();
        if self.exit.begun() {
            drop(cell);
            return self
                .exit
                .stop_handle(daemon, Instant::now(), self.exit.deadline());
        }
        *cell = Some(daemon);
        Ok(())
    }
}
