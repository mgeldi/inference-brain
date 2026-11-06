//! A probe host a test holds inside `run`: it tells the test when a probe has started and
//! finishes it only when the test lets it, so a test can look at the world while a probe is in
//! flight. No sleep, no clock: both ends are channels.

use crate::backends::builds::{ProbeHost, ProbeOutput};
use crate::sync::LockExt;
use crate::testkit::PATIENCE;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

/// What every probe of a [`GatedHost`] prints.
pub(crate) const PRINTED: &str = "strata 0.1.50";

/// The probe host. A probe that has started waits for a token from [`Gate::release`]; when the
/// test is gone, or `PATIENCE` is up, it gives up with an error instead of hanging a thread.
pub(crate) struct GatedHost {
    entered: Mutex<mpsc::Sender<()>>,
    release: Mutex<mpsc::Receiver<()>>,
    programs: Mutex<Vec<PathBuf>>,
    running: AtomicUsize,
    peak: AtomicUsize,
}

/// The test's end of a [`GatedHost`]. Dropping it frees every probe waiting inside the host.
pub(crate) struct Gate {
    host: Arc<GatedHost>,
    entered: mpsc::Receiver<()>,
    release: mpsc::Sender<()>,
}

impl Gate {
    pub(crate) fn new() -> Self {
        let (entered_tx, entered) = mpsc::channel();
        let (release, release_rx) = mpsc::channel();
        Self {
            host: Arc::new(GatedHost {
                entered: Mutex::new(entered_tx),
                release: Mutex::new(release_rx),
                programs: Mutex::default(),
                running: AtomicUsize::new(0),
                peak: AtomicUsize::new(0),
            }),
            entered,
            release,
        }
    }

    pub(crate) fn host(&self) -> Arc<dyn ProbeHost> {
        Arc::clone(&self.host) as Arc<dyn ProbeHost>
    }

    /// Returns once a probe is inside `run`, having started since the last call.
    pub(crate) fn wait_for_probe(&self) {
        self.entered
            .recv_timeout(PATIENCE)
            .expect("a probe to start");
    }

    /// Lets `probes` probes finish.
    pub(crate) fn release(&self, probes: usize) {
        for _ in 0..probes {
            self.release.send(()).expect("the host to be listening");
        }
    }

    /// The program of each probe started so far, in order.
    pub(crate) fn programs(&self) -> Vec<PathBuf> {
        self.host.programs.lock_recover().clone()
    }

    /// How many probes are inside `run` now.
    pub(crate) fn inside(&self) -> usize {
        self.host.running.load(Ordering::SeqCst)
    }

    /// The most probes that were ever inside `run` at once.
    pub(crate) fn peak(&self) -> usize {
        self.host.peak.load(Ordering::SeqCst)
    }
}

impl ProbeHost for GatedHost {
    fn run(&self, program: &Path, _: &[&str], _: Duration) -> io::Result<ProbeOutput> {
        let inside = self.running.fetch_add(1, Ordering::SeqCst) + 1;
        self.peak.fetch_max(inside, Ordering::SeqCst);
        self.programs.lock_recover().push(program.to_path_buf());
        // The test may be gone: nobody is left to hear it.
        let _ = self.entered.lock_recover().send(());
        let released = self.release.lock_recover().recv_timeout(PATIENCE);
        self.running.fetch_sub(1, Ordering::SeqCst);
        released
            .map(|()| ProbeOutput {
                success: true,
                text: PRINTED.to_owned(),
            })
            .map_err(|_| io::Error::other("the probe was not released"))
    }
}
