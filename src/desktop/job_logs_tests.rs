//! The folder "Open logs" shows holds the logs of the product's jobs: the product service of the
//! desktop run keeps its log folder where the app keeps its own (`AppConfig::log_dir`), not below
//! the data root, so an install's log (`jobs/<name>.log`) is one click from the toast that says the
//! install failed.

use super::core_tests::attach;
use super::daemon_fixture_tests::{Answers, Harness};

#[test]
fn the_product_services_log_folder_is_the_folder_the_window_opens() {
    let harness = Harness::new("desktop-job-logs");
    let (core, _fake, _sink) = attach(&harness, Answers::up());

    let product = core.product_snapshot().paths.logs;

    assert_eq!(product, core.log_dir());
    assert_eq!(product, harness.dir.join("logs"));
    assert!(
        !product.starts_with(&harness.data_root),
        "the job logs are not below the data root"
    );
    core.force_quit();
}
