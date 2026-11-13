//! The starter catalog the setup's first write makes: where it is made, what it holds, and what
//! it never overwrites.

use super::*;
use crate::product::CatalogState;
use crate::testkit::TempDir;

fn missing_service(tmp: &TempDir) -> (ProductService, ProductPaths) {
    let mut paths = ProductPaths::from_root(tmp.join("data"));
    paths.catalog = tmp.join("workdir/inference-brain.models.toml");
    let service = ProductService::open_existing(paths.clone(), "unused".into())
        .expect("a missing catalog is a state");
    (service, paths)
}

#[test]
fn the_starter_catalog_is_made_at_the_pinned_path_and_the_snapshot_says_so() {
    let tmp = TempDir::new("starter-made");
    let (service, paths) = missing_service(&tmp);
    assert!(matches!(
        service.snapshot().catalog_state,
        CatalogState::Missing { .. }
    ));

    service
        .make_starter_catalog(&service.binding())
        .expect("the starter catalog is made");

    let text = std::fs::read_to_string(&paths.catalog).expect("the file is there");
    assert_eq!(text, catalog::empty_catalog(&paths.models));
    assert!(text.contains("schema = 2") && text.contains("__setup_required__"));
    assert_eq!(service.snapshot().catalog_state, CatalogState::Present);
    assert!(
        !service.snapshot().catalog.configured,
        "it holds no model, so the setup is not done"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&paths.catalog)
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "private, as every file of the product");
    }
}

#[test]
fn the_starter_catalog_is_a_setup_to_come_and_no_configuration_error() {
    let tmp = TempDir::new("starter-no-error");
    let (service, _) = missing_service(&tmp);
    service
        .make_starter_catalog(&service.binding())
        .expect("the starter catalog is made");

    let facts = service.engine_facts().expect("facts");

    assert_eq!(
        facts.configuration_error, None,
        "a fresh install has no model yet, which is no unreadable configuration"
    );
}

#[test]
fn a_catalog_that_is_there_is_left_as_it_is() {
    let tmp = TempDir::new("starter-kept");
    let (service, paths) = missing_service(&tmp);
    std::fs::create_dir_all(paths.catalog.parent().expect("a parent")).expect("the directory");
    std::fs::write(&paths.catalog, "# somebody else's catalog\n").expect("a catalog");

    service
        .make_starter_catalog(&service.binding())
        .expect("a catalog that appeared first is not an error");

    assert_eq!(
        std::fs::read_to_string(&paths.catalog).expect("the file"),
        "# somebody else's catalog\n",
        "nothing is written over a file that is there"
    );
}

#[test]
fn a_service_that_moved_off_the_file_does_not_make_the_one_it_was_asked_for() {
    let tmp = TempDir::new("starter-moved");
    let (service, paths) = missing_service(&tmp);
    let asked = service.binding();
    let elsewhere = CatalogBinding {
        catalog: tmp.join("elsewhere/inference-brain.models.toml"),
        user_catalog: UserCatalog::Unknown,
        local_config: None,
    };
    service.bind(elsewhere);

    let refused = service.make_starter_catalog(&asked);

    assert!(
        matches!(refused, Err(ProductError::CatalogMoved { .. })),
        "{refused:?}"
    );
    assert!(
        !paths.catalog.exists(),
        "the file it was made for is not made"
    );
}
