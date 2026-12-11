//! The start of an idle daemon that loads the model the last run served (`[settings].load_last_model`).
//!
//! An idle daemon (`ib daemon --idle`, how the desktop app and the tray start it) loads nothing
//! until it is asked to. With the setting on it does the start a daemon without `--idle` does for
//! the remembered model, and only for that: nothing is loaded when no model is remembered, when
//! the remembered one is not in the catalog any more, when the daemon is not idle (it loads its
//! initial model anyway), or when the owner unloaded that model on purpose (the mark beside the
//! last-model file, see `crate::last_model`). The default model is never the answer here, because a
//! person who asked for "the last model" did not ask for another one.
//!
//! The load runs as a job of its own, after the control socket serves. The shell that started the
//! daemon waits ten seconds for its first answer and stops a daemon that gives none; a load that
//! reads a locked keyring or waits on a slow pre-start hook can take longer than that, so the
//! daemon's start never waits on it.

use crate::config::Config;
use crate::control_protocol::context::ConnectionContext;
use crate::launch::LaunchRequest;
use crate::platform::stdio::error_line;
use crate::supervisor::Supervisor;
use crate::sync::LockExt;
use crate::telemetry::EventKind;
use std::path::Path;
use std::sync::Arc;
use std::thread::{self, JoinHandle};

/// Whether an idle daemon starts the initial request instead of waiting: the setting is on, the
/// request is the remembered model (`initial_launch_request` falls back to the catalog default,
/// which is the other event) and the owner did not unload it on purpose (the mark beside
/// `last_model_file`).
pub(super) fn resumes(
    idle: bool,
    config: &Config,
    event: EventKind,
    last_model_file: Option<&Path>,
) -> bool {
    idle && config.settings.load_last_model
        && event == EventKind::LastModelStarted
        && !last_model_file.is_some_and(crate::last_model::is_unloaded)
}

/// The remembered model's start, held back until the daemon serves.
pub(super) struct Resume {
    request: LaunchRequest,
    event: EventKind,
    epoch: u64,
}

impl Resume {
    pub(super) fn new(request: LaunchRequest, event: EventKind, epoch: u64) -> Self {
        Self {
            request,
            event,
            epoch,
        }
    }
}

/// Runs `resume` on a thread of its own and publishes the result for the reads that follow. The
/// daemon joins the handle when it stops. `None` when the thread could not start: the daemon then
/// stays idle, as it does for a start that failed.
pub(super) fn spawn(resume: Resume, context: &Arc<ConnectionContext>) -> Option<JoinHandle<()>> {
    let context = Arc::clone(context);
    let terminal_output = context.terminal_output;
    let job = thread::Builder::new()
        .name("ib-resume".to_owned())
        .spawn(move || {
            let mut supervisor = context.supervisor.lock_recover();
            // An unload or another launch may have changed the gate while this job waited.
            if !supervisor.sleep.admission().is_epoch(resume.epoch) {
                return;
            }
            if supervisor.model_loading_paused() {
                supervisor.park_idle_or_fallback(&resume.request);
            } else {
                load_initial(
                    &mut supervisor,
                    resume.request,
                    resume.event,
                    context.terminal_output,
                );
            }
            drop(supervisor);
            context.control.publish(&context.supervisor);
        });
    match job {
        Ok(handle) => Some(handle),
        Err(error) => {
            if terminal_output {
                error_line!("[inference-brain] cannot start the remembered model: {error}");
            }
            None
        }
    }
}

/// Switches to `request`. A start that fails is not the daemon's: it serves nothing and forgets
/// the remembered model, so the next start tries another. A start that ended because the daemon is
/// stopping did not fail: the model stays remembered.
pub(super) fn load_initial(
    supervisor: &mut Supervisor,
    request: LaunchRequest,
    event: EventKind,
    terminal_output: bool,
) {
    if let Err(error) = supervisor.switch(request, event) {
        if terminal_output {
            error_line!("[inference-brain] initial launch failed: {error}");
        }
        if !supervisor.shutdown_requested() {
            supervisor.forget_last_model_file();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::parse_config;

    #[test]
    fn only_an_idle_daemon_with_the_setting_on_and_a_remembered_model_resumes() {
        let off = parse_config(include_str!("../../tests/fixtures/supervisor-catalog.toml"))
            .expect("the supervisor test catalog");
        let mut on = off.clone();
        on.settings.load_last_model = true;

        assert!(!off.settings.load_last_model, "off by default");
        assert!(resumes(true, &on, EventKind::LastModelStarted, None));
        assert!(!resumes(true, &off, EventKind::LastModelStarted, None));
        assert!(
            !resumes(true, &on, EventKind::DefaultStarted, None),
            "the default model is not the last one"
        );
        assert!(
            !resumes(false, &on, EventKind::LastModelStarted, None),
            "a daemon that is not idle starts anyway"
        );
    }

    #[test]
    fn a_model_the_owner_unloaded_is_not_resumed() {
        let mut config = parse_config(include_str!("../../tests/fixtures/supervisor-catalog.toml"))
            .expect("the supervisor test catalog");
        config.settings.load_last_model = true;
        let temp = crate::testkit::TempDir::new("resume-unloaded");
        let last = temp.join("last-model");
        let resumed = |last: &Path| resumes(true, &config, EventKind::LastModelStarted, Some(last));

        assert!(resumed(&last), "a remembered model nobody unloaded");
        crate::last_model::mark_unloaded(&last, crate::last_model::UnloadMark::Parked)
            .expect("mark the unload");
        assert!(!resumed(&last));
        crate::last_model::clear_unloaded(&last).expect("a model was started");
        assert!(resumed(&last));
    }

    // the supervisor fixture (a fake host, `Supervisor::with_terminal_output`) is Unix-only
    #[cfg(unix)]
    #[test]
    fn a_start_cut_short_by_the_shutdown_does_not_forget_the_remembered_model() {
        let temp = crate::testkit::TempDir::new("resume-shutdown");
        let last = temp.join("last-model");
        std::fs::write(&last, "dense-test\n").expect("remember a model");
        let config = parse_config(include_str!("../../tests/fixtures/supervisor-catalog.toml"))
            .expect("the supervisor test catalog");
        let request = LaunchRequest {
            model: "dense-test".to_owned(),
            preset: config.settings.default_preset.clone(),
            port: None,
            extra_args: Vec::new(),
        };
        let mut supervisor = Supervisor::with_terminal_output(config, Some(last.clone()), false);
        supervisor.request_shutdown();

        load_initial(&mut supervisor, request, EventKind::LastModelStarted, false);

        assert!(last.exists(), "a daemon that is stopping forgets nothing");
    }
}
