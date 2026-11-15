//! `ProductAction::SetVision` while the service cannot switch images: the action is a known word
//! of the wire, and it ends as a failed job with a code of its own and writes nothing. It is never
//! a silent success.

use super::*;
use crate::product::{JobStatus, ProductPaths};
use crate::testkit::{PATIENCE, TempDir, wait_for};
use serde_json::json;

fn set_vision(on: bool) -> ProductAction {
    ProductAction::SetVision {
        key: "any".into(),
        on,
        file: None,
    }
}

#[test]
fn the_refusal_says_that_nothing_was_changed() {
    assert_eq!(
        ProductError::VisionNotAvailable.to_string(),
        "switching images is not available yet; nothing was changed"
    );
    assert_eq!(
        ProductError::VisionNotAvailable.job_result(),
        Some(json!({"error_code": "vision_not_available"}))
    );
}

#[test]
fn either_way_of_the_switch_ends_as_a_failed_job_and_leaves_the_catalog_alone() {
    let tmp = TempDir::new("product-set-vision");
    let paths = ProductPaths::from_root(tmp.join("app"));
    let service = ProductService::open(paths, "unused-control-binary".into()).expect("a service");
    let catalog = service.catalog_path();
    let before = std::fs::read(&catalog).ok();

    for on in [true, false] {
        let id = service
            .dispatch(set_vision(on))
            .expect("the action is accepted");
        let ended = wait_for("the job to end", PATIENCE, || {
            service.snapshot().jobs.into_iter().find(|job| {
                job.id == id && !matches!(job.status, JobStatus::Queued | JobStatus::Running)
            })
        });
        assert_eq!(ended.status, JobStatus::Failed);
        assert_eq!(
            ended.result,
            Some(json!({"error_code": "vision_not_available"}))
        );
    }

    assert_eq!(std::fs::read(&catalog).ok(), before, "nothing was written");
}
