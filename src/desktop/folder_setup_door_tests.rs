//! The setup of a model folder through the desktop core: it shares the gate of the pair setup (one
//! chain at a time, refused in words), and a request that is no repository or no commit is refused
//! before a job is made. The plan and the chain behind it are `product::service::hf::folder_setup_tests`
//! and `product::pairs::folder_offer_tests`; nothing here reaches the hub.

use super::daemon_fixture_tests::Harness;
use super::error::DesktopError;
use super::pair_setup_tests::{core_with_a_held_start, request, settled};
use crate::product::FolderSetupRequest;
use crate::testkit::{PATIENCE, wait_until};

const REPO: &str = "Edge0/Edge0-Test-NVFP4";
const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

#[test]
fn a_folder_is_refused_while_a_setup_runs_and_a_malformed_request_makes_no_job() {
    let harness = Harness::new("folder-setup-gate");
    let (core, _fake, gate) = core_with_a_held_start(&harness);
    let first = core.set_up_pair(&request()).expect("the first is started");
    wait_until("the start reaches the daemon", PATIENCE, || {
        gate.entered() == 1
    });
    let jobs = core.product_snapshot().jobs.len();

    let folder = core.set_up_model_folder(&FolderSetupRequest {
        repo: REPO.to_owned(),
        revision: COMMIT.to_owned(),
    });

    match folder {
        Err(DesktopError::Refused { action, reason }) => {
            assert_eq!(action, "setup_model_folder");
            assert_eq!(reason, "a setup is already running");
        }
        other => panic!("a folder setup beside a pair setup is refused: {other:?}"),
    }
    for (repo, revision) in [("not a repository", COMMIT), (REPO, "main"), (REPO, "")] {
        let refused = core.set_up_model_folder(&FolderSetupRequest {
            repo: repo.to_owned(),
            revision: revision.to_owned(),
        });
        assert!(
            matches!(refused, Err(DesktopError::Product { .. })),
            "{repo} at {revision}: {refused:?}"
        );
    }
    assert_eq!(core.product_snapshot().jobs.len(), jobs, "no job was made");
    gate.open();
    wait_until("the first ends", PATIENCE, || settled(&core, &first));
    core.force_quit();
}
