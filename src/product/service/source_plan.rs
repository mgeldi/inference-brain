//! The one rule that confines an install which builds an engine from source: the plan that is run
//! is the plan the recipe makes for this PC now.
//!
//! A `SourceBuild` plan is a list of runs of the PC's own `cmake`, and no judgement of a step's
//! arguments can say what a `cmake` will do with them (`-E env`, `-P`, `-C`, a compiler of its own,
//! a build folder elsewhere), nor what the `CMakeLists.txt` of a part it unpacked runs. The plan
//! comes from the client of the control API, so [`ProductService::require_recipe_source`] asks the
//! recipe for the plan of the same engine on this PC, from the inventory the service holds, and
//! runs the plan only when its whole `source` (the parts with their addresses and digests, the
//! needs, the steps, the outputs, the program, the files and the checks) is that plan's. The
//! judging of a plan on paper (`archive::validate_plan`) stays: it is the second line.
//!
//! Start at [`ProductService::require_recipe_source`].
use super::ProductService;
use crate::product::types::{InstallPlan, InstallSource};
use crate::product::{ProductError, recipes};
use crate::sync::LockExt;

impl ProductService {
    /// Refuses a plan that builds from source unless it is the recipe's plan for this PC now.
    /// A plan of any other kind passes: its rules are in `archive::validate_plan`.
    ///
    /// # Errors
    ///
    /// [`ProductError::PlanNotCurrent`] when the plan differs from the recipe's, and the recipe's own
    /// refusal ([`ProductError::Recipe`]) when it no longer makes a plan for this PC (a card that
    /// was removed).
    pub(super) fn require_recipe_source(&self, plan: &InstallPlan) -> Result<(), ProductError> {
        if !matches!(plan.source, InstallSource::SourceBuild { .. }) {
            return Ok(());
        }
        let hardware = self.inner.snapshot.lock_recover().hardware.clone();
        // The three recipes of a build read the cards only, never the libraries of the PC.
        let stack = recipes::GpuStack::default();
        let facts = recipes::PcFacts {
            hardware: &hardware,
            stack: &stack,
        };
        let made = recipes::find(&plan.backend, plan.variant.as_deref(), &facts)?;
        if made.source == plan.source {
            return Ok(());
        }
        Err(ProductError::PlanNotCurrent {
            backend: plan.backend.clone(),
        })
    }
}
