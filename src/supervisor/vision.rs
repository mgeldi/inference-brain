//! Whether the launch a model list row speaks of reads images.
//!
//! A row's `vision` states whether its launch reads images. The launch of the model that runs is
//! the one that was started, whatever the preset, the runtime mode or the request put into its
//! arguments, so its word is read off the plan it runs under ([`Supervisor::launch_reads_images`]);
//! every other model is listed under the launch its default preset builds, as `/models` has always
//! listed it. The list is cached per running launch (`ListingKey::running`), so the word follows a
//! relaunch of the same model, and the routing view takes the word of the row it is built from: a
//! picture is refused for a model by what the model does, not by what its catalog row could do.
//!
//! Called with the Supervisor lock held, by the row build; reads no file.

use super::Supervisor;
use crate::launch::plan::LaunchPlan;

impl Supervisor {
    /// Whether the launch of the model `key` reads images: the plan the model runs under when it
    /// runs, else `default`, the plan its default preset builds (`None`: it does not resolve).
    pub(super) fn launch_reads_images(
        &self,
        key: &str,
        default: Option<&LaunchPlan>,
    ) -> Option<bool> {
        let running = (self.primary.launched())
            .filter(|plan| self.primary.is_running() && plan.built().model_key == key);
        running.or(default).and_then(crate::launch::vision::reads)
    }
}
