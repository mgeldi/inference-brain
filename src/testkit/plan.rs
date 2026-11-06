//! A launch plan for a command a test wrote by hand, for the code that is handed a plan and
//! reads nothing but what the command and the engine of its backend say.

use crate::backends::builds::EngineBuilds;
use crate::config::parse_config;
use crate::launch::LaunchCommand;
use crate::launch::plan::{LaunchPlan, LaunchRole};

/// The `Primary` plan of `command` at `Built`, on the static engine build: what a start makes of
/// the command it is handed, with the facts read off the command (the catalog behind it is the
/// shared fixture, whose models do not include a hand-written key).
pub(crate) fn plan_of(command: &LaunchCommand) -> LaunchPlan {
    let config = parse_config(include_str!("../../tests/fixtures/catalog.toml")).unwrap();
    LaunchPlan::from_built(
        &config,
        &EngineBuilds::static_only(),
        command.clone(),
        LaunchRole::Primary,
    )
}
