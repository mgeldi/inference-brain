//! One owned thread that carries out jobs one after another, so the thread that hands a job over
//! never waits for it.
//!
//! The tray's clicks arrive on the toolkit's main thread, the same thread that draws the window.
//! A click can mean a lease taken back (a request bound to 180 s), a daemon started (ten seconds)
//! or a keyring that waits for an unlock prompt, so the handler of the click only puts the job
//! here and returns; the tray app does the same with its own worker threads (AD-4, rule 6).
//!
//! The thread is the worker's: [`Worker::start`] spawns it, [`Worker::stop`] tells it to end after
//! the job it is running, and dropping the worker waits for it. The jobs run in the order they were
//! handed over, because two clicks on one menu are one person's two decisions.

use std::sync::OnceLock;
use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;

use crate::commands::ShellError;

/// One thing to carry out.
type Job = Box<dyn FnOnce() + Send + 'static>;

enum Message {
    Run(Job),
    Stop,
}

/// The thread, and the way to reach it.
pub(crate) struct Worker {
    sender: Sender<Message>,
    handle: OnceLock<JoinHandle<()>>,
}

impl Worker {
    /// Starts the thread, named `name`.
    pub(crate) fn start(name: &str) -> Result<Self, ShellError> {
        let (sender, jobs) = channel::<Message>();
        let handle = std::thread::Builder::new()
            .name(name.to_string())
            .spawn(move || {
                while let Ok(Message::Run(job)) = jobs.recv() {
                    job();
                }
            })
            .map_err(ShellError::window)?;
        let worker = Self {
            sender,
            handle: OnceLock::new(),
        };
        // best effort: a fresh cell, the set cannot find a value there
        let _ = worker.handle.set(handle);
        Ok(worker)
    }

    /// Hands `job` over and returns at once. `false` when the thread has ended.
    pub(crate) fn submit(&self, job: impl FnOnce() + Send + 'static) -> bool {
        self.sender.send(Message::Run(Box::new(job))).is_ok()
    }

    /// Asks the thread to end after the job it is running. Jobs handed over after this one are
    /// not run.
    pub(crate) fn stop(&self) {
        // best effort: a thread that has ended has nothing left to stop
        let _ = self.sender.send(Message::Stop);
    }
}

impl Drop for Worker {
    /// Ends the thread and waits for it. The longest this blocks is the job it is running.
    fn drop(&mut self) {
        self.stop();
        if let Some(handle) = self.handle.take() {
            // best effort: a job that panicked has said so on standard error already
            let _ = handle.join();
        }
    }
}

/// One owned thread that calls a function once per `pace` until it says stop or is stopped.
///
/// The shell's watch (the seconds of a stop, the first-paint bound, the clipboard's expiry) is one
/// of these. The stop is a message, not a flag read between sleeps, so a stopped ticker ends at
/// once instead of at its next tick.
pub(crate) struct Ticker {
    stop: Sender<()>,
    handle: OnceLock<JoinHandle<()>>,
}

impl Ticker {
    /// Starts the thread, named `name`. `tick` returns `false` to end it.
    pub(crate) fn start(
        name: &str,
        pace: std::time::Duration,
        mut tick: impl FnMut() -> bool + Send + 'static,
    ) -> Result<Self, ShellError> {
        let (stop, stopped) = channel::<()>();
        let handle = std::thread::Builder::new()
            .name(name.to_string())
            .spawn(move || {
                let mut going = true;
                while going
                    && matches!(
                        stopped.recv_timeout(pace),
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                    )
                {
                    going = tick();
                }
            })
            .map_err(ShellError::window)?;
        let ticker = Self {
            stop,
            handle: OnceLock::new(),
        };
        // best effort: a fresh cell, the set cannot find a value there
        let _ = ticker.handle.set(handle);
        Ok(ticker)
    }

    /// Ends the thread at once, mid-wait.
    pub(crate) fn stop(&self) {
        // best effort: a thread that has ended has nothing left to stop
        let _ = self.stop.send(());
    }
}

impl Drop for Ticker {
    /// Ends the thread and waits for it: at most one tick of the function it calls.
    fn drop(&mut self) {
        self.stop();
        if let Some(handle) = self.handle.take() {
            // best effort: a tick that panicked has said so on standard error already
            let _ = handle.join();
        }
    }
}
