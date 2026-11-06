//! Where the history profile of a model comes from: the plan of its launch. A started launch is
//! recorded under the profile of its built command, and a listing resolves one plan per model,
//! shared by the row's facts and the profile.

use super::*;
use crate::backends::builds::EngineBuilds;
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::launcher::{fallback_request, resolved_plans};

#[test]
fn the_recorded_profile_of_a_started_launch_is_the_built_profile() {
    let temp = TempDir::new("supervisor");
    let log = temp.join("fake.log");
    let config = config_with_fake_server(&temp, &ready_script(&log));
    let request = fallback_request(&config);
    let built = LaunchPlan::resolve(
        &config,
        &EngineBuilds::static_only(),
        &request,
        LaunchRole::Preview,
    )
    .unwrap();
    let model = config.resolve_model(&request.model).unwrap();
    let expected = built.profile_identity(
        &config.settings.model_dir.join(&model.file),
        model.mmproj_path(&config.settings.model_dir).as_deref(),
    );
    assert!(
        !built.built().args.iter().any(|arg| arg == "--metrics"),
        "precondition: the adapter does not add the telemetry flag"
    );

    let mut supervisor = Supervisor::with_terminal_output(config, None, false);
    supervisor.start_fallback().unwrap();
    wait_for_file_contains(&log, "--port");

    // The launch that started carries decoration the built command does not, and is recorded
    // under the profile of the built one.
    let spawned = fs::read_to_string(&log).unwrap();
    assert!(spawned.contains("--metrics"), "{spawned}");
    assert_eq!(supervisor.performance.profile(), Some(expected));
    supervisor.shutdown();
}

#[test]
fn a_listing_resolves_one_plan_per_model_per_epoch() {
    let temp = TempDir::new("supervisor");
    let config = config_with_fake_server(&temp, &ready_script(&temp.join("fake.log")));
    let models = config.models.len();
    let supervisor = Supervisor::new(config, None);

    // The row's facts and its history profile come from the same plan.
    let start = resolved_plans();
    let _ = supervisor.models_json();
    assert_eq!(resolved_plans() - start, models);
    // The same epoch is served from the cache.
    let _ = supervisor.models_json();
    assert_eq!(resolved_plans() - start, models);
    // A new epoch builds the list again, with one plan per model again.
    supervisor.expire_availability_for_test();
    let _ = supervisor.models_json();
    assert_eq!(resolved_plans() - start, 2 * models);

    // The statistics document is its own cache, and costs one plan per model as well.
    let start = resolved_plans();
    let _ = supervisor.stats_json();
    assert_eq!(resolved_plans() - start, models);
    let _ = supervisor.stats_json();
    assert_eq!(resolved_plans() - start, models);
}
