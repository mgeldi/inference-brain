//! The context probe plans its launches with the builds the daemon has read, as the daemon's own
//! launches do, and not with builds nothing has been read from.

use super::runner::probe_case_plan;
use super::*;
use crate::backend_kind::BackendKind;
use crate::backend_kind::capabilities::{KV_TURBO, LOAD_MODE, MOE_EXPERT_CACHE};
use crate::backend_kind::features::FeatureState;
use crate::backends::builds::{ProbeCtx, SystemProbeHost};
use crate::testkit::backend::config_with_fake_server;
use crate::testkit::{PATIENCE, TempDir, wait_until};

const MODEL: &str = "dense-test";

fn states(build: &crate::backend_kind::engine::EngineBuild) -> [FeatureState; 3] {
    [KV_TURBO, LOAD_MODE, MOE_EXPERT_CACHE].map(|feature| build.features.state(feature))
}

/// A catalog whose llama.cpp server is a file that holds the option parser's marker and the
/// strings of two of the features. It is only ever read, never run.
fn config(temp: &TempDir) -> Config {
    config_with_fake_server(
        temp,
        "#!/usr/bin/env bash\n# --ctx-size turbo3 --load-mode\n",
    )
}

fn read_by_the_daemon(config: &Config) -> Arc<EngineBuilds> {
    let builds = Arc::new(EngineBuilds::probing(Arc::new(SystemProbeHost)));
    builds.refresh(config, &ProbeCtx::new(|| false));
    wait_until("the prober to be done", PATIENCE, || {
        !builds.is_refreshing()
    });
    builds
}

fn job() -> ProbeJob {
    ProbeJob {
        id: 1,
        model: MODEL.to_string(),
        preset: "balanced".to_string(),
        profile: ProbeProfile::Quick,
        output_dir: PathBuf::from("out"),
    }
}

#[test]
fn a_probe_case_plans_on_the_build_the_daemon_read_and_not_on_a_static_one() {
    let temp = TempDir::new("probe-builds-case");
    let config = config(&temp);
    let builds = read_by_the_daemon(&config);
    let port = Port::from(18_081);

    let daemon = probe_case_plan(&config, &builds, &job(), 65_536, port).unwrap();
    let nothing_read =
        probe_case_plan(&config, &EngineBuilds::static_only(), &job(), 65_536, port).unwrap();

    assert_eq!(
        states(daemon.build()),
        [
            FeatureState::Present,
            FeatureState::Present,
            FeatureState::Absent
        ]
    );
    assert_eq!(states(nothing_read.build()), [FeatureState::Unknown; 3]);
    // The command is the same bytes either way: only what is known of the build differs.
    assert_eq!(daemon.built(), nothing_read.built());
    assert_eq!(daemon.build().family, BackendKind::LlamaCpp.spec().family);
}

#[test]
fn a_probe_start_takes_the_builds_of_the_supervisor() {
    let temp = TempDir::new("probe-builds-start");
    let config = config(&temp);
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config.clone(), None)));
    let builds = read_by_the_daemon(&config);
    supervisor
        .lock_recover()
        .set_engine_builds(Arc::clone(&builds));
    let request = ProbeRequest {
        model: MODEL.to_string(),
        preset: "balanced".to_string(),
        profile: Some(ProbeProfile::Quick),
    };

    let start = reserve_probe_start(&supervisor, &request).unwrap();

    assert!(Arc::ptr_eq(&start.builds, &builds));
    supervisor
        .lock_recover()
        .lease
        .release_context_probe_lease(&start.lease)
        .unwrap();
}
