//! A download that carries the row it will add is a write to the catalog, and takes the
//! door every write takes: the catalog the daemon names now, refused when there is none. A download
//! that carries none writes no catalog and takes no door. The service half (the row written
//! through the pin, no row replaced) is `product::service::hf::add_tests`.

use super::dispatch::{allow, writes_catalog, writes_user_catalog};
use crate::product::{DownloadAdd, ProductAction};
use serde_json::json;

fn download(add: Option<DownloadAdd>) -> ProductAction {
    ProductAction::DownloadModel {
        repo: "owner/repo".into(),
        file: "model.gguf".into(),
        expected_sha256: "0".repeat(64),
        add,
        parts: Vec::new(),
    }
}

fn row() -> DownloadAdd {
    DownloadAdd {
        key: "model".into(),
        display_name: "Model".into(),
        backend: "llama-cpp".into(),
        runtime_id: "llama-cpp-1".into(),
        context: 32_768,
        fields: json!({}),
    }
}

#[test]
fn a_download_with_a_row_is_a_catalog_write_and_one_without_is_not() {
    assert!(writes_catalog(&download(Some(row()))));
    assert!(!writes_catalog(&download(None)));
    assert!(
        !writes_user_catalog(&download(Some(row()))),
        "the row goes to the catalog, never to the user catalog of the roles"
    );
    for action in [download(Some(row())), download(None)] {
        assert!(allow(&action).is_ok(), "the window may send either");
    }
}

#[cfg(unix)]
mod door {
    use super::{download, row};
    use crate::desktop::catalog_tests::mistyped;
    use crate::desktop::daemon_fixture_tests::RecordingSink;
    use crate::desktop::error::DesktopError;

    #[test]
    fn without_a_catalog_a_download_that_would_add_a_row_is_refused_before_it_starts() {
        let (harness, nested) = mistyped("download-add-missing");
        let sink = RecordingSink::shared();
        let core = harness
            .start(harness.options(), &sink)
            .expect("a missing catalog is a state, not a failed start");

        match core.dispatch(download(Some(row()))) {
            Err(DesktopError::CatalogMissing { path }) => assert_eq!(path, nested),
            other => panic!("a download that adds needs the catalog it adds to: {other:?}"),
        }
        assert!(
            core.product_snapshot().jobs.is_empty(),
            "nothing was queued, so nothing was asked of the hub"
        );
        core.force_quit();
    }
}
