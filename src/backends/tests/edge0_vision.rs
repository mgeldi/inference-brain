//! Edge0's pictures as a launch states them: the engine word `--vision` behind `--strata-arg`, the
//! row's reader file (`mmproj`) and the request body the engine takes then. `launch::vision::reads`
//! is true for the wrapped flag only, the reader is off the card, a row that states images without
//! a reader file is refused when it renders, and `--max-body-bytes 268435456` is added to a launch
//! that reads images, once, unless a source states the option. Synthetic: nothing is started.

use super::edge0_command::catalog;
use super::request;
use crate::backends::builds::EngineBuilds;
use crate::config::Config;
use crate::launch::LaunchError;
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::launch::projector::{self, Projector, ProjectorBytes};
use crate::launch::vision::reads;
use crate::launcher::build_command;
use crate::launcher::preflight::projector_bytes;
use crate::testkit::TempDir;

const KEY: &str = "edge0-test";
const READER_FILE: &str = "Edge0-145B-q3k/mmproj-BF16.gguf";
const BODY: &str = "--max-body-bytes";

fn words(words: &[&str]) -> Vec<String> {
    words.iter().map(ToString::to_string).collect()
}

/// The catalog's Edge0 row with the reader file named and `args` added to its own arguments.
fn row_with(root: &TempDir, reader: Option<&str>, args: &[&str]) -> Config {
    let mut config = catalog(root);
    let model = &mut config.models[0];
    model.mmproj = reader.map(str::to_owned);
    model.args.extend(words(args));
    config
}

fn plan_of(config: &Config, extra: &[&str]) -> LaunchPlan {
    LaunchPlan::resolve(
        config,
        &EngineBuilds::static_only(),
        &request(KEY, "balanced", None, extra),
        LaunchRole::Preview,
    )
    .unwrap()
}

fn count(args: &[String], option: &str) -> usize {
    args.iter()
        .filter(|arg| *arg == option || arg.starts_with(&format!("{option}=")))
        .count()
}

#[test]
fn a_launch_reads_images_when_it_states_the_flag_behind_the_wrapper() {
    let root = TempDir::new("edge0-reads");
    let on = row_with(&root, Some(READER_FILE), &["--strata-arg", "--vision"]);
    assert_eq!(reads(&plan_of(&on, &[])), Some(true));

    let off = row_with(&root, Some(READER_FILE), &[]);
    assert_eq!(
        reads(&plan_of(&off, &[])),
        Some(false),
        "a reader file the launch does not state is not images"
    );

    // Any source of the launch states the flag: the request's counts as the row's does.
    assert_eq!(
        reads(&plan_of(&off, &["--strata-arg", "--vision"])),
        Some(true)
    );
}

#[test]
fn a_bare_vision_in_the_arguments_is_not_the_engines_flag() {
    let root = TempDir::new("edge0-bare");
    let bare = row_with(&root, Some(READER_FILE), &["--vision"]);
    let plan = plan_of(&bare, &[]);
    assert_eq!(reads(&plan), Some(false));
    assert_eq!(count(&plan.built().args, BODY), 0, "and no image budget");
}

#[test]
fn the_reader_is_off_the_card_and_weighs_nothing_there() {
    let root = TempDir::new("edge0-card");
    let on = plan_of(
        &row_with(&root, Some(READER_FILE), &["--strata-arg", "--vision"]),
        &[],
    );
    assert_eq!(projector::of(&on), Projector::OffCard);
    assert!(!projector::stands_on_card(&on));
    assert_eq!(projector_bytes(&on), ProjectorBytes::Absent);

    let off = plan_of(&row_with(&root, Some(READER_FILE), &[]), &[]);
    assert_eq!(projector::of(&off), Projector::None);
    assert!(!projector::stands_on_card(&off));
}

#[test]
fn a_launch_that_states_the_flag_without_a_reader_file_is_refused_when_it_renders() {
    let root = TempDir::new("edge0-no-reader");
    let config = row_with(&root, None, &["--strata-arg", "--vision"]);
    let error = build_command(&config, &request(KEY, "balanced", None, &[])).unwrap_err();
    assert!(
        matches!(
            error,
            LaunchError::VisionWithoutProjector {
                engine: "Edge0",
                ..
            }
        ),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        "Edge0 model `edge0-test` enables vision but has no mmproj"
    );

    // The same row without the flag renders: a reader file alone states nothing.
    let quiet = row_with(&root, None, &[]);
    build_command(&quiet, &request(KEY, "balanced", None, &[])).unwrap();
}

#[test]
fn the_body_option_is_added_only_with_images_and_never_twice() {
    let root = TempDir::new("edge0-body");
    let flag = ["--strata-arg", "--vision"];

    let off = plan_of(&row_with(&root, Some(READER_FILE), &[]), &[]);
    assert_eq!(count(&off.built().args, BODY), 0);

    let on = plan_of(&row_with(&root, Some(READER_FILE), &flag), &[]);
    let args = &on.built().args;
    assert_eq!(count(args, BODY), 1);
    let at = args.iter().position(|arg| arg == BODY).unwrap();
    assert_eq!(args[at + 1], "268435456", "the engine's own 256 MiB");

    // A source that states the option keeps its value, in either spelling, and nothing is added.
    let stated = row_with(
        &root,
        Some(READER_FILE),
        &["--strata-arg", "--vision", BODY, "1048576"],
    );
    let row = plan_of(&stated, &[]);
    assert_eq!(count(&row.built().args, BODY), 1);
    assert!(!row.built().args.iter().any(|arg| arg == "268435456"));

    let asked = plan_of(
        &row_with(&root, Some(READER_FILE), &flag),
        &["--max-body-bytes=2097152"],
    );
    assert_eq!(count(&asked.built().args, BODY), 1);
    assert!(
        asked
            .built()
            .args
            .iter()
            .any(|arg| arg == "--max-body-bytes=2097152")
    );

    // A launch that reads no images leaves a stated option as it is and adds none.
    let plain = plan_of(&row_with(&root, Some(READER_FILE), &[BODY, "1048576"]), &[]);
    assert_eq!(count(&plain.built().args, BODY), 1);
    assert!(!plain.built().args.iter().any(|arg| arg == "268435456"));
}

#[test]
fn mmproj_in_the_arguments_stays_a_llama_cpp_spelling_the_adapter_refuses() {
    let root = TempDir::new("edge0-mmproj-arg");
    let config = row_with(&root, None, &["--mmproj", "reader.gguf"]);
    let error = build_command(&config, &request(KEY, "balanced", None, &[])).unwrap_err();
    assert!(
        matches!(error, LaunchError::LlamaOnlyOption { .. }),
        "{error:?}"
    );
}
