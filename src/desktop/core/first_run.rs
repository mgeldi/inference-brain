//! The daemon of a first run: started when the catalog first holds a model, not before.
//!
//! A core that begins without a catalog opens no daemon (`start::open_daemon`): the daemon cannot
//! load a catalog that is not there, and cannot load the starter catalog either until it holds a
//! model. The setup makes the catalog with its first write (`catalog_link::Need::Setup`, the
//! engine) and a model with its model step. The poller starts the daemon the moment that model is
//! in the catalog (`idle_start`); this module is the other door, a start of a model with no daemon
//! held (the one that exited, or was stopped).
//! [`DesktopCore::ensure_daemon`] runs at that door: with no daemon held it starts the idle one the
//! way [`DesktopCore::start_daemon`] does (attaching to one that already answers) and grants the
//! product service the lifecycle controls, which the poller would otherwise only queue a poll
//! later. It does nothing for an attach-only core, which never starts a daemon, nor when a daemon
//! is held, owned or attached.
//!
//! The catalog of a first run is made beside `app.toml`, not in the working directory
//! (`AppConfig::with_product_catalog`), and the setup's first write ([`DesktopCore::pin_catalog`])
//! writes that choice into `app.toml` (`config`, and `workdir` when it names none), so that every
//! later launch, from anywhere, and the tray app find the same catalog. The pin is idempotent:
//! once `app.toml` names the catalog there is nothing left to write.
//!
//! Lock order: the gate of `idle`, then `daemon`, as in the module header of `core`; neither is held
//! across the attach job or the write of `app.toml`.

use super::DesktopCore;
use crate::desktop::error::DesktopError;
use crate::desktop::product_link;
use crate::desktop::start::ATTACH_BUDGET;

impl DesktopCore {
    /// Makes sure a daemon is there for a request that needs one (see the module header). The
    /// failure of the start is the caller's answer: the missing catalog, a daemon that did not
    /// come up, a stop that has begun.
    pub(super) fn ensure_daemon(&self) -> Result<(), DesktopError> {
        if self.attach_only || self.idle.held() {
            return Ok(());
        }
        {
            let _one_at_a_time = self.idle.gate();
            if self.idle.held() {
                return Ok(());
            }
            self.start_gated()?;
        }
        if self.exit.begun() {
            // a quit began while the daemon was starting: it has stopped that daemon, and a start
            // of a model on it would only fail
            return Err(DesktopError::NoDaemonStart {
                reason: "Inference Brain is stopping",
            });
        }
        let attach = product_link::attach(&self.service)?;
        product_link::wait_settled(&self.service, &attach, ATTACH_BUDGET);
        Ok(())
    }

    /// Writes the catalog this run uses into `app.toml` when it sits beside it and `app.toml` does
    /// not name it: a launch from another directory then finds it, and so does the tray app. The
    /// file is replaced whole and atomically (`AppConfig::save`). A failure leaves the choice to be
    /// written by the next write of the setup.
    pub(super) fn pin_catalog(&self) -> Result<(), DesktopError> {
        let app = self.app();
        if !app.pins_a_catalog_beside(&self.app_config) {
            return Ok(());
        }
        app.save(&self.app_config)
            .map_err(|source| DesktopError::ConfigWrite {
                path: self.app_config.clone(),
                source: DesktopError::cause(source),
            })
    }
}
