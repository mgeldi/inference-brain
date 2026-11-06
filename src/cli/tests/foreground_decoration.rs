//! What `ib launch` decorates: the foreground plan takes the slot-cache options out when the
//! prompt cache directory turns out to be unusable (S4), and is otherwise the command the adapter
//! built. It is not asked for the metrics endpoint (S2): that feeds the daemon's performance
//! session, which a foreground launch has none of.
use crate::backends::builds::EngineBuilds;
use crate::cli::launch::cache_decoration;
use crate::config::{Config, parse_config};
use crate::launch::LaunchRequest;
use crate::launch::argv::has_option;
use crate::launch::plan::{EditKind, LaunchPlan, LaunchRole};
use crate::testkit::TempDir;
use crate::testkit::isolate_cache_dirs;

fn fixture(temp: &TempDir) -> Config {
    let mut config = parse_config(include_str!("../../../tests/fixtures/catalog.toml")).unwrap();
    config.settings.model_dir = temp.join("models");
    isolate_cache_dirs(&mut config, temp);
    config
}

/// A cache directory that cannot be made: it lies below a regular file.
fn make_cache_unusable(config: &mut Config, temp: &TempDir) {
    let blocker = temp.write("blocker", b"a file, not a directory");
    config.settings.prompt_cache_dir = blocker.join("cache");
}

fn foreground(config: &Config, model: &str) -> LaunchPlan {
    let request = LaunchRequest {
        model: model.into(),
        preset: "balanced".into(),
        port: None,
        extra_args: Vec::new(),
    };
    LaunchPlan::resolve(
        config,
        &EngineBuilds::static_only(),
        &request,
        LaunchRole::Foreground,
    )
    .unwrap()
}

#[test]
fn an_unusable_cache_directory_takes_the_slot_path_out_of_the_foreground_launch() {
    let temp = TempDir::new("cli-foreground");
    let mut config = fixture(&temp);
    make_cache_unusable(&mut config, &temp);
    let plan = foreground(&config, "llama-test");
    assert!(has_option(&plan.built().args, "--slot-save-path"));

    let decorated = plan.decorate(&cache_decoration(&config, &plan));

    assert!(!has_option(&decorated.command().args, "--slot-save-path"));
    let removed: Vec<_> = decorated
        .edits()
        .iter()
        .map(|edit| (edit.kind, edit.option.as_str()))
        .collect();
    assert_eq!(removed, [(EditKind::Removed, "--slot-save-path")]);
}

#[test]
fn a_usable_cache_directory_leaves_the_foreground_launch_as_built() {
    let temp = TempDir::new("cli-foreground");
    let config = fixture(&temp);
    let plan = foreground(&config, "llama-test");

    let decorated = plan.decorate(&cache_decoration(&config, &plan));

    assert_eq!(decorated.command(), plan.built());
    assert!(decorated.edits().is_empty(), "{:?}", decorated.edits());
}

#[test]
fn a_slot_path_the_row_wrote_stays_where_the_backend_reports_it() {
    let temp = TempDir::new("cli-foreground");
    let mut config = fixture(&temp);
    let blocker = temp.write("blocker", b"a file, not a directory");
    let own = blocker.join("slots").display().to_string();
    let model = config
        .models
        .iter_mut()
        .find(|model| model.key == "llama-test")
        .unwrap();
    model.args.extend(["--slot-save-path".into(), own.clone()]);
    let plan = foreground(&config, "llama-test");

    let decorated = plan.decorate(&cache_decoration(&config, &plan));

    assert!(decorated.command().args.contains(&own));
}

#[test]
fn a_model_that_keeps_no_prompt_cache_is_decorated_with_nothing() {
    let temp = TempDir::new("cli-foreground");
    let mut config = fixture(&temp);
    make_cache_unusable(&mut config, &temp);
    config.settings.prompt_cache = false;
    let plan = foreground(&config, "llama-test");

    let decorated = plan.decorate(&cache_decoration(&config, &plan));

    assert_eq!(decorated.command(), plan.built());
}
