//! The decorations of a launch plan: the arguments a start adds to or strips from the command an
//! adapter built, as a function of the built command, the engine's `EngineSpec` and what the
//! caller knows (`DecorateCtx`). Pure: nothing here creates a directory, reads a file or takes a
//! lock; the caller does that I/O first and passes the outcome in.
//!
//! The decorations, in the order they run (the order the arguments end up in):
//!
//! - **S0** drops the staging transport (`--slot-save-stage-path`). Staging directories belong
//!   to individual launches, so none is ever carried over from another;
//! - **S1** tells an engine that keeps conversations where to save its slots
//!   (`spec.launch.slot_cache.save_path`), unless the command already names a directory;
//! - **S2** turns on the metrics endpoint of an engine that serves it only when asked to
//!   (`spec.launch.metrics_flag`), once and last. A `Primary` launch only: the metrics feed the
//!   daemon's performance session, which a foreground launch does not have;
//! - **S4** takes the slot-cache options out again when the cache directory is unusable
//!   (`spec.launch.slot_cache.strip_on_failure`);
//! - **S5** adds the directory a staged writeback is captured in
//!   (`spec.launch.slot_cache.stage_path`).
//!
//! **S6**, the physical stage, is not a decoration: [`LaunchPlan::physical`] rewrites the listen
//! options of the (decorated) command for the private port the inference gateway gives the engine,
//! whatever the command said. It runs when a launch is spawned, never before the decorations, and
//! its result is not decorated again.
//!
//! S3 (NInfer's request log) is not part of `decorate`: it prepares a file, so it is the
//! adapter's `prepare_telemetry`, which runs on the decorated plan just before the spawn and
//! edits it through `remove_option` and `append_option`. Decorating again, from `built`, therefore
//! loses the telemetry options; a preview that shows them calls the hook on the decorated plan.
//!
//! Every decoration starts from `built`, never from the output of an earlier one, so decorating
//! a decorated plan is decorating its `built` command: a restart that enters the decoration with
//! the command it started from gets the same arguments as the first start did, with nothing
//! stacked up or carried over.

use crate::backend_kind::engine::EngineSpec;
use crate::launch::LaunchCommand;
use crate::launch::argv::{filter_options, has_option, matches_option};
use crate::launch::plan::{AppliedEdit, DecorateCtx, EditKind, LaunchPlan, LaunchRole};
use crate::units::Port;
use std::path::Path;

/// The host an engine behind the gateway listens on: only the gateway reaches it.
const BACKEND_HOST: &str = "127.0.0.1";

/// The option that carries a staged writeback's directory, whatever the engine: S0 removes it
/// from every command, also from one of an engine that has no staging.
const STAGING_TRANSPORT: &str = "--slot-save-stage-path";

impl LaunchPlan {
    /// This plan with the decorations of its role applied to `built`. Only a `Primary` and a
    /// `Foreground` launch are decorated; a plan of any other role comes back as it is.
    pub(crate) fn decorate(&self, ctx: &DecorateCtx) -> LaunchPlan {
        let role = self.role();
        if !matches!(role, LaunchRole::Primary | LaunchRole::Foreground) {
            return self.clone();
        }
        self.decorate_as(role, ctx)
    }

    /// The command a primary start of this plan runs, as far as the plan alone decides it: the
    /// decorations of a `Primary` launch with nothing the caller prepares (no conversation or
    /// stage directory), then the engine listening on `backend_port` behind the gateway. `ib
    /// dry-run --effective` prints it and the window's model page draws it, so neither states a
    /// start line the start does not run.
    pub(crate) fn started(&self, backend_port: Port) -> LaunchPlan {
        self.decorate_as(LaunchRole::Primary, &DecorateCtx::default())
            .physical(backend_port)
    }

    fn decorate_as(&self, role: LaunchRole, ctx: &DecorateCtx) -> LaunchPlan {
        let spec = self.spec();
        let mut command = self.built().clone();
        let mut args = Arguments::take(&mut command);
        args.drop_staging_transport();
        if self.supports_session_files() {
            args.add_conversation_slot_path(spec, ctx);
        }
        if role == LaunchRole::Primary {
            args.enable_metrics(spec);
        }
        args.strip_slot_cache(spec, ctx);
        if self.supports_session_files() {
            args.add_stage_path(spec, ctx);
        }
        command.args = args.list;
        self.decorated(command, args.edits)
    }
}

impl LaunchPlan {
    /// This plan with the engine listening on `backend_port` of the loopback: the host and port
    /// options of the current command, in either spelling and wherever they stand, are replaced
    /// by `spec.listen`'s flags at the end of the arguments, and the command's `port` is
    /// `backend_port`. The facts keep the public side: `Listen` is read from `built`, never from
    /// this command. Applying it again changes nothing.
    pub(crate) fn physical(&self, backend_port: Port) -> LaunchPlan {
        let listen = self.spec().listen;
        let mut command = self.command().clone();
        command.args = filter_options(&command.args, &[listen.host_flag, listen.port_flag]);
        command.args.extend([
            listen.host_flag.to_owned(),
            BACKEND_HOST.to_owned(),
            listen.port_flag.to_owned(),
            backend_port.to_string(),
        ]);
        command.port = backend_port;
        self.physical_stage(command)
    }
}

/// The arguments of a command being decorated, and what has been changed in them so far.
struct Arguments {
    list: Vec<String>,
    edits: Vec<AppliedEdit>,
}

impl Arguments {
    /// The arguments of `command`, which are left empty until they are put back.
    fn take(command: &mut LaunchCommand) -> Self {
        Self {
            list: std::mem::take(&mut command.args),
            edits: Vec::new(),
        }
    }

    fn record(&mut self, kind: EditKind, option: &str) {
        self.edits.push(AppliedEdit {
            kind,
            option: option.to_owned(),
        });
    }

    fn push_option(&mut self, option: &str, value: &Path) {
        self.list.push(option.to_owned());
        self.list.push(value.display().to_string());
    }

    /// S0.
    fn drop_staging_transport(&mut self) {
        let kept = crate::identity::without_staging_transport(&self.list);
        if kept.len() != self.list.len() {
            self.list = kept;
            self.record(EditKind::Removed, STAGING_TRANSPORT);
        }
    }

    /// S1.
    fn add_conversation_slot_path(&mut self, spec: &EngineSpec, ctx: &DecorateCtx) {
        let (Some(directory), Some(slot_cache)) = (&ctx.conversation_dir, spec.launch.slot_cache)
        else {
            return;
        };
        if has_option(&self.list, slot_cache.save_path) {
            return;
        }
        self.push_option(slot_cache.save_path, directory);
        self.record(EditKind::Added, slot_cache.save_path);
    }

    /// S2.
    fn enable_metrics(&mut self, spec: &EngineSpec) {
        let Some(flag) = spec.launch.metrics_flag else {
            return;
        };
        let before = self.list.len();
        self.list.retain(|argument| !matches_option(argument, flag));
        let kind = if self.list.len() == before {
            EditKind::Added
        } else {
            EditKind::Replaced
        };
        self.list.push(flag.to_owned());
        self.record(kind, flag);
    }

    /// S4.
    fn strip_slot_cache(&mut self, spec: &EngineSpec, ctx: &DecorateCtx) {
        let Some(slot_cache) = spec.launch.slot_cache.filter(|_| ctx.strip_slot_cache) else {
            return;
        };
        for option in slot_cache.strip_on_failure {
            if has_option(&self.list, option) {
                self.list = filter_options(&self.list, &[option]);
                self.record(EditKind::Removed, option);
            }
        }
    }

    /// S5.
    fn add_stage_path(&mut self, spec: &EngineSpec, ctx: &DecorateCtx) {
        let (Some(directory), Some(stage_path)) = (
            &ctx.stage_dir,
            spec.launch.slot_cache.and_then(|cache| cache.stage_path),
        ) else {
            return;
        };
        self.push_option(stage_path, directory);
        self.record(EditKind::Added, stage_path);
    }
}

#[cfg(test)]
mod tests;
