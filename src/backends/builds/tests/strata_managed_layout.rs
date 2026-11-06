//! What the build rules make of the layout the Linux install recipe puts down (v0.2.11, engine
//! 0.1.57): the build record is there and states the version, and the release bundle holds none of
//! the engine's sources, so the staged-capture rule cannot be judged. A rule that cannot be judged
//! leaves the build **unverified**, the honest state of a managed Strata until an identity check
//! of the engine package exists; it is no failure, and the launch is not refused for it.

use super::*;
use crate::backend_kind::strata_knobs::{ENGINE_BUILD, STAGED_CAPTURE};

/// `engine/BUILD.json` of the engine package, as the release ships it.
const BUILD_JSON: &str = r#"{"version": "0.1.57", "source": "f-0214-int 0bdcef4682c5", "archs": [75, 86, 89, 120], "vision_archs": "75;86;89;120", "ptx": true, "cuda": "13.0", "portable": true, "vision": "cuda13.0"}"#;

#[test]
fn a_managed_layout_states_its_version_and_leaves_the_staged_capture_unjudged() {
    let dir = TempDir::new("strata-managed-layout");
    dir.write("engine/BUILD.json", BUILD_JSON);
    dir.write("engine/strata", "#!/bin/sh\n");
    dir.write("serve/server.py", "# synthetic\n");
    let builds = builds_with(Some(ScriptedHost::new(Vec::new())), KIND.spec());
    let runtime = runtime(&dir.join("python/bin/python3"), Some(dir.path()));

    pass(&builds, &runtime, &idle());
    let found = build(&builds, &runtime);

    assert_eq!(found.version.as_deref(), Some("0.1.57"));
    assert_eq!(found.features.state(ENGINE_BUILD), FeatureState::Present);
    assert_eq!(
        found.features.state(STAGED_CAPTURE),
        FeatureState::Unknown,
        "the sources the rule pins by digest are not in a release bundle: not read, so not absent"
    );
    assert_eq!(found.verification, BuildVerification::Unverified);
}
