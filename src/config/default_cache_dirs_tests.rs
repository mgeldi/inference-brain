//! The default prompt-cache directories on Unix: per user, below `/tmp/inference-brain-<uid>/`,
//! never the shared `/tmp/inference-brain/`. A catalog that names a directory still wins.
use super::parse_config;
use crate::platform::fs::effective_uid;
use std::path::PathBuf;

const CATALOG: &str = include_str!("../../tests/fixtures/supervisor-catalog.toml");

#[test]
fn the_default_slot_cache_and_staging_are_below_the_temp_root_of_the_user() {
    let config = parse_config(CATALOG).unwrap();

    let root = PathBuf::from(format!("/tmp/inference-brain-{}", effective_uid()));
    assert_eq!(config.settings.prompt_cache_dir, root.join("slot-cache"));
    assert_eq!(
        config.settings.prompt_cache_stage_dir,
        root.join("cache-staging")
    );
    assert!(
        !config
            .settings
            .prompt_cache_dir
            .starts_with("/tmp/inference-brain"),
        "the directory shared by every account is not a default any more"
    );
}

#[test]
fn a_directory_the_catalog_names_replaces_the_default() {
    let catalog = CATALOG.replacen(
        "prompt_cache_max_entries = 1",
        "prompt_cache_max_entries = 1\nprompt_cache_dir = \"/srv/ib/slots\"\nprompt_cache_stage_dir = \"/srv/ib/stage\"",
        1,
    );

    let config = parse_config(&catalog).unwrap();

    assert_eq!(
        config.settings.prompt_cache_dir,
        PathBuf::from("/srv/ib/slots")
    );
    assert_eq!(
        config.settings.prompt_cache_stage_dir,
        PathBuf::from("/srv/ib/stage")
    );
}
