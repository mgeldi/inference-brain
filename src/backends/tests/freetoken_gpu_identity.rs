//! The speed-history profile of a FreeToken launch when the overlay names a GPU. `--gpu` is a
//! performance input and in no identity ignore list, so the host setting is part of the launch the
//! profile id is taken from: setting or changing `gpu` starts a new history for every FreeToken
//! row (a register entry, T21), and a host without the key keeps the ids it had. The commands are
//! made machine-independent first, as the identity goldens do, so the ids are the same on every
//! host of this architecture.

use super::identity_goldens::{IDENTITY_GOLDENS, neutral};
use super::{catalog, model_mut, request, strings};
use crate::config::Config;
use crate::launcher::build_command;
use crate::model_profile::from_launch;
use crate::testkit::TempDir;
use std::path::Path;

const KEY: &str = "freetoken-test";

/// The id of the neutral FreeToken launch of `config` with a row that carries `row_args`.
fn profile_id(root: &TempDir, config: &Config, gpu: Option<u32>, row_args: &[&str]) -> String {
    let mut config = config.clone();
    config.host.gpu = gpu;
    model_mut(&mut config, KEY).args = strings(row_args);
    let command = build_command(&config, &request(KEY, "balanced", None, &[])).unwrap();
    let neutral = neutral(command, &root.path().display().to_string());
    from_launch(&neutral, Path::new("/synthetic/artifact"), None).id
}

#[test]
fn a_host_gpu_gives_the_freetoken_rows_a_new_speed_history_profile() {
    let root = TempDir::new("freetoken-gpu-identity");
    let config = catalog(&root);
    let id = |gpu, row: &[&str]| profile_id(&root, &config, gpu, row);

    // Without the key the id is the pinned one of the identity goldens.
    let pinned = IDENTITY_GOLDENS
        .iter()
        .find(|(name, _)| *name == "freetoken defaults")
        .map(|(_, golden)| golden.profile_id)
        .unwrap();
    assert_eq!(id(None, &[]), pinned);

    // With it the launch carries `--gpu N`, and the id is another one for each index.
    assert_eq!(id(Some(1), &[]), "286ea4a8189c4bf4b9cd3feb650c8a6d");
    assert_ne!(id(Some(1), &[]), id(Some(2), &[]));
    assert_ne!(id(Some(0), &[]), pinned);

    // A launch that carries its own `--gpu` gets nothing from the host: the same id as without it.
    let own = ["--gpu", "0"];
    assert_eq!(id(Some(1), &own), id(None, &own));
    assert_ne!(id(None, &own), pinned);
}
