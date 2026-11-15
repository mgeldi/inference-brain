//! The `--mtp` folder a Strata launch leaves off the line is told apart from the launches that lose
//! nothing (`strata_mtp::dropped`): a folder that is missing or incomplete is named with what is
//! wrong with it, and a complete folder, a row without `--mtp` and a relative folder say nothing.

use super::{model_mut, request, strata_config, strings};
use crate::backends::strata_mtp::dropped;
use crate::config::Config;
use crate::launch::LaunchCommand;
use crate::launch::argv::{has_option, last_stated_value};
use crate::launcher::build_command;
use crate::testkit::TempDir;
use std::path::{Path, PathBuf};

const KEY: &str = "llama-test";

fn built(config: &Config) -> LaunchCommand {
    build_command(config, &request(KEY, "balanced", Some(18082), &[])).unwrap()
}

/// The `--mtp` folder of the fixture row, which the fixture's runtime fills completely.
fn mtp_folder(config: &Config) -> PathBuf {
    let row = config.model(KEY).unwrap();
    PathBuf::from(last_stated_value(&row.args, "--mtp").unwrap())
}

/// What `dropped` says of the launch the catalog builds, as the sentence it records.
fn said(config: &Config) -> Option<String> {
    dropped(config, &built(config)).map(|dropped| dropped.to_string())
}

fn sentence(folder: &Path, problem: &str) -> String {
    format!(
        "model {KEY}: the --mtp folder {} {problem}, so the model starts without its draft layers and runs slower",
        folder.display()
    )
}

#[test]
fn a_complete_folder_stays_on_the_line_and_says_nothing() {
    let root = TempDir::new("mtp-dropped-complete");
    let config = strata_config(&root);
    let command = built(&config);
    assert!(has_option(&command.args, "--mtp"), "{:?}", command.args);
    assert_eq!(dropped(&config, &command).map(|d| d.to_string()), None);
}

#[test]
fn a_folder_that_is_missing_or_incomplete_is_named_with_what_is_wrong() {
    let root = TempDir::new("mtp-dropped-incomplete");
    let config = strata_config(&root);
    let folder = mtp_folder(&config);
    let experts = folder.join("experts.bin");
    std::fs::write(&experts, b"").unwrap();
    assert_eq!(
        said(&config),
        Some(sentence(&folder, "has an empty experts.bin"))
    );
    std::fs::remove_file(&experts).unwrap();
    assert_eq!(said(&config), Some(sentence(&folder, "has no experts.bin")));
    std::fs::remove_dir_all(&folder).unwrap();
    assert_eq!(said(&config), Some(sentence(&folder, "is missing")));
    let command = built(&config);
    for option in ["--mtp", "--spec-min-p"] {
        assert!(!has_option(&command.args, option), "{:?}", command.args);
    }
}

#[test]
fn a_row_without_mtp_or_with_a_relative_folder_says_nothing() {
    let root = TempDir::new("mtp-dropped-none");
    let mut config = strata_config(&root);
    let args = &mut model_mut(&mut config, KEY).args;
    let at = args.iter().position(|arg| arg == "--mtp").unwrap();
    args.drain(at..at + 2);
    assert!(!has_option(&built(&config).args, "--mtp"));
    assert_eq!(said(&config), None);
    model_mut(&mut config, KEY)
        .args
        .extend(strings(&["--mtp", "relative/mtp"]));
    assert!(has_option(&built(&config).args, "--mtp"));
    assert_eq!(said(&config), None);
}
