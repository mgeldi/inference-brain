//! The `llama-server` options upstream removed, through the whole llama.cpp launch: a removed load
//! option in the row, the preset or the request refuses the plan and names its replacement, and
//! `--defrag-thold` is left out of the command with a note (`backends::llama_retired`).

use super::{catalog, model_mut, request, strings};
use crate::backends::builds::EngineBuilds;
use crate::config::Config;
use crate::launch::knobs::PrecedenceNote;
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::launch::{ArgSource, LaunchError, LaunchRequest};
use crate::testkit::TempDir;

const KEY: &str = "llama-test";

fn resolve(config: &Config, request: &LaunchRequest) -> Result<LaunchPlan, LaunchError> {
    LaunchPlan::resolve(
        config,
        &EngineBuilds::static_only(),
        request,
        LaunchRole::Preview,
    )
}

fn with_row(root: &TempDir, row: &[&str]) -> Config {
    let mut config = catalog(root);
    model_mut(&mut config, KEY).args = strings(row);
    config
}

#[test]
fn a_row_with_a_removed_load_option_is_refused_with_its_replacement() {
    let root = TempDir::new("llama-removed-row");
    let config = with_row(&root, &["-ngl", "99", "--no-mmap"]);
    let Err(refused) = resolve(&config, &request(KEY, "balanced", None, &[])) else {
        panic!("a row the server would refuse");
    };
    assert!(
        matches!(
            &refused,
            LaunchError::RemovedOption {
                origin: ArgSource::Model,
                name,
                instead: "--load-mode none",
                ..
            } if name == "--no-mmap"
        ),
        "{refused}"
    );
    // The request is read too, with its own source.
    let config = with_row(&root, &["-ngl", "99"]);
    let Err(refused) = resolve(&config, &request(KEY, "balanced", None, &["--mlock"])) else {
        panic!("a request the server would refuse");
    };
    assert_eq!(
        refused.to_string(),
        "request option `--mlock` was removed from llama.cpp: use `--load-mode mmap+mlock` instead"
    );
}

#[test]
fn the_defragmentation_threshold_is_left_out_of_the_command_and_noted() {
    let root = TempDir::new("llama-removed-defrag");
    let config = with_row(&root, &["-ngl", "99", "--defrag-thold", "0.1"]);
    let Ok(plan) = resolve(&config, &request(KEY, "balanced", None, &[])) else {
        panic!("the plan");
    };
    let args = &plan.command().args;
    assert!(
        !args
            .iter()
            .any(|arg| arg == "--defrag-thold" || arg == "0.1"),
        "{args:?}"
    );
    assert!(
        args.windows(2).any(|pair| pair == ["-ngl", "99"]),
        "{args:?}"
    );
    assert!(
        plan.precedence()
            .contains(&PrecedenceNote::RemovedOptionDropped {
                source: ArgSource::Model,
                option: "--defrag-thold".into(),
            }),
        "{:?}",
        plan.precedence()
    );
}
