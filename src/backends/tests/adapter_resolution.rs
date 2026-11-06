//! The 22 pinned commands of `backends::tests`, built through the adapter registry instead of
//! the launcher: `adapter(kind).render` gives the commands the former per-kind dispatch gave.
//! `through_the_registry` is also the oracle the launch plan and `ib dry-run` are measured against:
//! the adapter called directly, with no plan, no launcher and no catalog policy in between.

use super::{Build, EXPECTED, all_cases_with, assert_pinned};
use crate::backend_kind::engine::EngineBuild;
use crate::backends::adapter::{RenderInput, ResolveInput, adapter};
use crate::config::Config;
use crate::launch::{LaunchCommand, LaunchError, LaunchRequest};
use crate::testkit::TempDir;

pub(crate) fn through_the_registry(
    config: &Config,
    request: &LaunchRequest,
) -> Result<LaunchCommand, LaunchError> {
    let model = config.resolve_model(&request.model)?;
    let engine = adapter(model.backend_kind());
    assert_eq!(engine.spec().kind, model.backend_kind());
    let build = EngineBuild::static_for(engine.spec());
    engine.render(&RenderInput::of(ResolveInput {
        config,
        model,
        request,
        build: &build,
    }))
}

#[test]
fn adapter_resolution_equals_the_former_dispatch_for_every_pinned_command() {
    let root = TempDir::new("backends-adapter-resolution");
    let route: Build = through_the_registry;
    let cases = all_cases_with(&root, route);
    assert_eq!(cases.len(), EXPECTED.len());
    assert_pinned(&root, cases);
}
