//! A portable export whose folder cannot be flushed to disk: the file is there, so the action
//! succeeds with a warning instead of failing and inviting a retry that "already exists".
use super::*;
use crate::platform::fs::injection::fail_directory_sync;
use crate::product::ProductPaths;
use crate::product::jobs::JobHandle;
use crate::testkit::{TempDir, entry_names};

struct AcceptAll;

impl CatalogValidator for AcceptAll {
    fn validate(&self, _candidate: &Path) -> Result<(), Cause> {
        Ok(())
    }
}

fn service_and_job(tmp: &TempDir) -> (ProductService, JobHandle) {
    let service = ProductService::open_with_validator(
        ProductPaths::from_root(tmp.join("app")),
        "unused-control-binary".into(),
        Arc::new(AcceptAll),
    )
    .unwrap();
    let job = service.inner.jobs.create("test", tmp.join("job.log"));
    (service, job)
}

fn export(
    service: &ProductService,
    job: &JobHandle,
    destination: &Path,
) -> Result<(serde_json::Value, String), ProductError> {
    service.run_action(
        ProductAction::ExportCatalog {
            destination: destination.to_path_buf(),
        },
        job,
    )
}

#[test]
fn a_folder_that_cannot_be_synchronized_after_the_rename_is_a_warning_not_a_failure() {
    let tmp = TempDir::new("export-dir-sync");
    let (service, job) = service_and_job(&tmp);
    let destination = tmp.join("shared/portable.toml");
    std::fs::create_dir(tmp.join("shared")).unwrap();

    let injection = fail_directory_sync();
    let (value, message) = export(&service, &job, &destination).unwrap();
    drop(injection);

    assert_eq!(value["destination"], serde_json::json!(destination));
    assert!(message.contains("was exported"), "{message}");
    assert!(message.contains("Warning:"), "{message}");
    assert!(message.contains("could not be synchronized"), "{message}");
    assert!(
        message.contains("injected directory sync failure"),
        "{message}"
    );
    let exported = std::fs::read_to_string(&destination).unwrap();
    assert!(!exported.is_empty());
    assert_eq!(entry_names(&tmp.join("shared")), ["portable.toml"]);

    // The file is there, so a second export to the same place is refused for that reason.
    let error = export(&service, &job, &destination)
        .unwrap_err()
        .to_string();
    assert!(error.contains("already exists"), "{error}");
}

#[test]
fn an_export_that_syncs_cleanly_carries_no_warning() {
    let tmp = TempDir::new("export-clean");
    let (service, job) = service_and_job(&tmp);
    std::fs::create_dir(tmp.join("shared")).unwrap();

    let (_value, message) = export(&service, &job, &tmp.join("shared/portable.toml")).unwrap();

    assert!(!message.contains("Warning"), "{message}");
}
