//! What the engine builds read of a llama.cpp runtime, with the real rules of its spec against
//! synthetic servers: files in a `TempDir`, never a real `llama-server` and never a process. The
//! three features are `kv-turbo`, `load-mode` and `moe-expert-cache`; a row that needs one is read
//! as written whatever the build has, and says only that it could not be checked.

use super::{catalog, model_mut, request, strings};
use crate::backend_kind::BackendKind;
use crate::backend_kind::capabilities::{KV_TURBO, LOAD_MODE, MOE_EXPERT_CACHE};
use crate::backend_kind::engine::EngineBuild;
use crate::backend_kind::features::{BuildVerification, Feature, FeatureState};
use crate::backends::builds::{EngineBuilds, ProbeCtx, SystemProbeHost};
use crate::config::Config;
use crate::launch::LaunchError;
use crate::launch::knobs::Unverified;
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::testkit::{PATIENCE, TempDir, wait_until};
use std::path::PathBuf;
use std::sync::Arc;

const KEY: &str = "llama-test";

/// The catalog with the program of the `llama-cpp` runtime at `program`.
fn config_with_program(root: &TempDir, program: PathBuf) -> Config {
    let mut config = catalog(root);
    config.backends.get_mut("llama-cpp").unwrap().program = program;
    config
}

/// Builds that have read the runtimes of `config` with the system host (which no file rule uses).
fn read(config: &Config) -> Arc<EngineBuilds> {
    let builds = Arc::new(EngineBuilds::probing(Arc::new(SystemProbeHost)));
    refresh(&builds, config);
    builds
}

fn refresh(builds: &Arc<EngineBuilds>, config: &Config) {
    builds.refresh(config, &ProbeCtx::new(|| false));
    wait_until("the prober to be done", PATIENCE, || {
        !builds.is_refreshing()
    });
}

fn build_of(builds: &EngineBuilds, config: &Config) -> Arc<EngineBuild> {
    let model = config.resolve_model(KEY).unwrap();
    let runtime = config.backend_runtime(model).unwrap();
    builds.build_for(BackendKind::LlamaCpp, runtime)
}

fn states(build: &EngineBuild) -> [FeatureState; 3] {
    [KV_TURBO, LOAD_MODE, MOE_EXPERT_CACHE].map(|feature| build.features.state(feature))
}

fn plan_with(builds: &EngineBuilds, config: &Config, extra: &[&str]) -> LaunchPlan {
    LaunchPlan::resolve(
        config,
        builds,
        &request(KEY, "balanced", None, extra),
        LaunchRole::Preview,
    )
    .unwrap()
}

#[test]
fn file_contains_detects_the_needle_in_a_synthetic_server_binary() {
    let root = TempDir::new("llama-builds-synthetic");
    // A server that links in what it has: the strings of the options and of the types are in the
    // program itself, far from its start.
    let mut program = vec![b'x'; 3 * 1024 * 1024];
    program.extend_from_slice(b"\0turbo3\0--load-mode\0--moe-expert-cache-size\0");
    let path = root.write("static/llama-server", &program);
    let config = config_with_program(&root, path);

    let found = build_of(&read(&config), &config);

    let present = FeatureState::Present;
    assert_eq!(states(&found), [present; 3]);
    assert_eq!(found.verification, BuildVerification::Verified);
    assert_eq!(found.family, BackendKind::LlamaCpp.spec().family);
}

#[test]
fn a_server_without_the_strings_has_none_of_the_features_and_is_still_a_read_build() {
    let root = TempDir::new("llama-builds-plain");
    let path = root.write(
        "plain/llama-server",
        "the upstream options only: --ctx-size",
    );
    let config = config_with_program(&root, path);

    let found = build_of(&read(&config), &config);

    assert_eq!(states(&found), [FeatureState::Absent; 3]);
    assert_eq!(found.verification, BuildVerification::Verified);
}

#[test]
fn a_server_that_links_its_libraries_is_read_through_the_libraries_beside_it() {
    let root = TempDir::new("llama-builds-shared");
    let path = root.write("shared/llama-server", "a small program: it loads libraries");
    root.write("shared/libggml-base.so", "quantize_turbo3_0 turbo3 turbo4");
    root.write(
        "shared/libllama-common.so",
        "options: --ctx-size --load-mode --jinja",
    );
    let config = config_with_program(&root, path);

    let found = build_of(&read(&config), &config);

    // The type names are in the ggml library and the options in the common one; the cache of
    // experts is in neither: that build was read in full and does not have it.
    assert_eq!(
        states(&found),
        [
            FeatureState::Present,
            FeatureState::Present,
            FeatureState::Absent
        ]
    );
    assert_eq!(found.verification, BuildVerification::Verified);
}

#[test]
fn a_library_upgraded_behind_an_unchanged_server_is_read_again() {
    let root = TempDir::new("llama-builds-upgrade");
    let path = root.write("shared/llama-server", "a small program");
    let library = root.write("shared/libllama-common.so", "options: --ctx-size --jinja");
    let config = config_with_program(&root, path);
    let builds = read(&config);
    assert_eq!(states(&build_of(&builds, &config))[2], FeatureState::Absent);

    // The program is not touched, as when a package behind a shim is upgraded.
    std::fs::write(
        &library,
        "options: --ctx-size --jinja --moe-expert-cache-size --load-mode",
    )
    .unwrap();
    refresh(&builds, &config);

    let found = build_of(&builds, &config);
    assert_eq!(states(&found)[1..], [FeatureState::Present; 2]);
}

#[test]
fn a_missing_server_binary_leaves_the_features_unverified_and_doctor_still_runs() {
    let root = TempDir::new("llama-builds-missing");
    // The libraries of a build are there, the program is not (a rebuild in progress), and so is
    // a program whose directory is gone.
    root.write("gone/libggml-base.so", "turbo3");
    root.write(
        "gone/libllama-common.so",
        "--load-mode --moe-expert-cache-size",
    );
    let directory = root.join("directory");
    std::fs::create_dir(&directory).unwrap();
    for program in [
        root.join("gone/llama-server"),
        root.join("nowhere/llama-server"),
        directory,
    ] {
        let config = config_with_program(&root, program.clone());
        let builds = read(&config);

        let found = build_of(&builds, &config);
        assert_eq!(states(&found), [FeatureState::Unknown; 3], "{program:?}");
        assert_eq!(found.verification, BuildVerification::Unverified);

        // A switch still resolves, and fails its check as it always did; nothing was refused for
        // want of features.
        let plan = plan_with(&builds, &config, &[]);
        assert!(matches!(
            plan.check(&config),
            Err(LaunchError::ExecutableMissing { .. })
        ));

        // Doctor still reports, with the verdict it always gave a missing program.
        let report = crate::doctor::report(
            &root.join("catalog.toml"),
            &config,
            &[],
            &crate::doctor::DaemonPlaces::of_testkit(),
        );
        let message = report.unwrap_err().to_string();
        assert!(
            message.contains("backend executable missing or not executable"),
            "{message}"
        );
    }
}

#[test]
fn turbo_kv_reading_needs_the_feature_and_is_only_unverified_when_absent() {
    let root = TempDir::new("llama-builds-turbo");
    let mut config = catalog(&root);
    model_mut(&mut config, KEY).args = strings(&[
        "-ctk",
        "q8_0",
        "-ctv",
        "turbo4",
        "--spec-draft-type-v",
        "turbo3",
    ]);
    let layouts = [
        ("with", "options: turbo3 turbo4"),
        ("without", "options: --ctx-size q8_0 only"),
    ];
    for (dir, content) in layouts {
        root.write(format!("{dir}/llama-server"), content);
    }
    let unverified = |program: PathBuf| -> (Vec<Unverified>, Vec<String>) {
        let mut config = config.clone();
        config.backends.get_mut("llama-cpp").unwrap().program = program;
        let builds = read(&config);
        let plan = plan_with(&builds, &config, &[]);
        (plan.knobs().unverified.clone(), plan.built().args.clone())
    };

    let (present, command) = unverified(root.join("with/llama-server"));
    assert!(present.is_empty(), "{present:?}");

    // The build was read and does not have the types: the readings are still there, and say so.
    let (absent, same) = unverified(root.join("without/llama-server"));
    assert_eq!(
        same, command,
        "the command is the same whatever the build has"
    );
    let flagged: Vec<(&str, &str, FeatureState)> = absent
        .iter()
        .map(|u| (u.field, u.value.as_str(), u.state))
        .collect();
    assert_eq!(
        flagged,
        [
            ("v", "turbo4", FeatureState::Absent),
            ("draft_type_v", "turbo3", FeatureState::Absent),
        ]
    );
    assert!(absent.iter().all(|u| u.feature == KV_TURBO));

    // The build could not be read (no program): nothing was found missing, only not checked.
    let (unknown, same) = unverified(root.join("nowhere/llama-server"));
    assert_eq!(same, command);
    assert!(unknown.iter().all(|u| u.state == FeatureState::Unknown));
    assert_eq!(unknown.len(), 2);

    // The static build every command line tool plans on is a build not yet read.
    let plan = LaunchPlan::resolve(
        &config,
        &EngineBuilds::static_only(),
        &request(KEY, "balanced", None, &[]),
        LaunchRole::Preview,
    )
    .unwrap();
    assert_eq!(plan.knobs().unverified, unknown);
}

#[test]
fn a_row_needs_the_features_its_options_name_and_only_those() {
    let root = TempDir::new("llama-builds-needs");
    let mut config = config_with_program(&root, root.join("plain/llama-server"));
    root.write("plain/llama-server", "options: --ctx-size");
    model_mut(&mut config, KEY).args = strings(&[
        "--load-mode",
        "mmap",
        "--moe-expert-cache-size",
        "128",
        "-ctk",
        "q8_0",
        "--cache-type-v",
        "f16",
    ]);
    let builds = read(&config);

    let plan = plan_with(&builds, &config, &[]);

    let needs: Vec<(&str, Feature)> = plan
        .knobs()
        .unverified
        .iter()
        .map(|u| (u.field, u.feature))
        .collect();
    assert_eq!(
        needs,
        [
            ("load_mode", LOAD_MODE),
            ("moe_cache_size", MOE_EXPERT_CACHE)
        ]
    );
    // The command is as written.
    let args = &plan.built().args;
    assert!(args.windows(2).any(|pair| pair == ["--load-mode", "mmap"]));
}

#[test]
fn a_launcher_whose_libraries_are_not_beside_it_reads_unknown_and_never_absent() {
    let root = TempDir::new("llama-builds-unknown-layout");
    // A launcher and nothing it loads: a wrapper, a distribution's layout, a platform whose
    // libraries the rule does not name. The build may well have every feature.
    let path = root.write("odd/llama-server", "a small program that loads libraries");
    let config = config_with_program(&root, path);

    let found = build_of(&read(&config), &config);

    assert_eq!(states(&found), [FeatureState::Unknown; 3]);
    assert_eq!(found.verification, BuildVerification::Unverified);

    // The type library alone has the types but not the option parser: the options are unknown.
    root.write("odd/libggml-base.so", "turbo3");
    let found = build_of(&read(&config), &config);
    assert_eq!(
        states(&found),
        [
            FeatureState::Present,
            FeatureState::Unknown,
            FeatureState::Unknown
        ]
    );
}

#[test]
fn the_libraries_of_other_platforms_are_read_by_their_names() {
    let root = TempDir::new("llama-builds-platform-names");
    for (dir, types, common) in [
        ("windows", "ggml-base.dll", "llama-common.dll"),
        ("macos", "libggml-base.dylib", "libllama-common.dylib"),
    ] {
        let path = root.write(format!("{dir}/llama-server"), "a small program");
        root.write(format!("{dir}/{types}"), "turbo3");
        root.write(format!("{dir}/{common}"), "--ctx-size --load-mode");
        let config = config_with_program(&root, path);

        let found = build_of(&read(&config), &config);

        assert_eq!(
            states(&found),
            [
                FeatureState::Present,
                FeatureState::Present,
                FeatureState::Absent
            ],
            "{dir}"
        );
    }
}

#[cfg(unix)]
#[test]
fn a_launcher_reached_through_a_link_is_read_through_the_libraries_beside_the_real_file() {
    let root = TempDir::new("llama-builds-link");
    let real = root.write("build/bin/llama-server", "a small program");
    root.write("build/bin/libggml-base.so", "turbo3");
    root.write("build/bin/libllama-common.so", "--ctx-size --load-mode");
    std::fs::create_dir_all(root.join("local/bin")).unwrap();
    let link = root.join("local/bin/llama-server");
    std::os::unix::fs::symlink(real, &link).unwrap();
    let config = config_with_program(&root, link);

    let found = build_of(&read(&config), &config);

    assert_eq!(
        states(&found),
        [
            FeatureState::Present,
            FeatureState::Present,
            FeatureState::Absent
        ]
    );
    assert_eq!(found.verification, BuildVerification::Verified);
}
