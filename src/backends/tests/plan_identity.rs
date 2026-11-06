//! The speed-history profile of a launch plan against the 22 pinned commands: it is what
//! `model_profile::from_launch` gives for the plan's built command, and so what the identity
//! goldens pin. Compiled on the host the goldens were taken on.

use super::identity_goldens::{IDENTITY_GOLDENS, neutral};
use super::{EXPECTED, all_cases_with};
use crate::backend_kind::engine::EngineBuild;
use crate::backends::builds::EngineBuilds;
use crate::config::Config;
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::launch::{LaunchCommand, LaunchError, LaunchRequest};
use crate::model_profile::from_launch;
use crate::testkit::TempDir;
use std::cell::RefCell;
use std::path::Path;
use std::sync::Arc;

thread_local! {
    static PLANS: RefCell<Vec<LaunchPlan>> = const { RefCell::new(Vec::new()) };
}

/// The route of a case through the plan: records the plan and returns its built command.
fn through_the_plan(
    config: &Config,
    request: &LaunchRequest,
) -> Result<LaunchCommand, LaunchError> {
    let plan = LaunchPlan::resolve(
        config,
        &EngineBuilds::static_only(),
        request,
        LaunchRole::Preview,
    )?;
    let built = plan.built().clone();
    PLANS.with(|plans| plans.borrow_mut().push(plan));
    Ok(built)
}

#[test]
fn plan_profile_identity_equals_from_launch_for_the_pinned_commands() {
    const ARTIFACT: &str = "/synthetic/artifact";
    const PROJECTOR: &str = "/synthetic/projector";
    PLANS.with(|plans| plans.borrow_mut().clear());
    let root = TempDir::new("plan-identity");
    let cases = all_cases_with(&root, through_the_plan);
    let plans = PLANS.with(|plans| std::mem::take(&mut *plans.borrow_mut()));
    assert_eq!(cases.len(), EXPECTED.len());
    assert_eq!(plans.len(), IDENTITY_GOLDENS.len());
    let root_text = root.path().display().to_string();

    for (plan, (name, golden)) in plans.iter().zip(IDENTITY_GOLDENS) {
        // On the files of the fixture, with and without a projector: the plan's identity is
        // `from_launch` of its built command.
        for projector in [None, Some(Path::new(PROJECTOR))] {
            assert_eq!(
                plan.profile_identity(Path::new(ARTIFACT), projector),
                from_launch(plan.built(), Path::new(ARTIFACT), projector),
                "{name}: projector {projector:?}"
            );
        }
        // On the machine-independent command of the goldens: the pinned id and label.
        let neutral_plan = LaunchPlan::at_built(
            plan.spec(),
            Arc::new(EngineBuild::static_for(plan.spec())),
            plan.role(),
            neutral(plan.built().clone(), &root_text),
            plan.facts().clone(),
        );
        let profile = neutral_plan.profile_identity(Path::new(ARTIFACT), None);
        assert_eq!(profile.id, golden.profile_id, "{name}: profile id");
        assert_eq!(profile.label, golden.profile_label, "{name}: profile label");
    }
}
