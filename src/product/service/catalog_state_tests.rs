//! Whether the file the catalog is read from and written to is there, and what a service does
//! about it when it opens: `open` makes the empty catalog (a first run on a fresh machine), and
//! `open_existing` makes none and says so in the snapshot (the desktop shell's, where the daemon's
//! own file is not the service's to create). The file is the one `catalog_path` names: the service
//! is pointed at another catalog by its owner, and reads, writes and reports **that** file.

use super::*;
use crate::product::CatalogState;
use crate::testkit::TempDir;

fn paths_with_missing_catalog(tmp: &TempDir) -> ProductPaths {
    let mut paths = ProductPaths::from_root(tmp.join("data"));
    paths.catalog = tmp.join("typo/dir/inference-brain.models.toml");
    paths
}

#[test]
fn a_service_opened_on_an_existing_catalog_makes_none_and_names_the_missing_one() {
    let tmp = TempDir::new("catalog-state-missing");
    let paths = paths_with_missing_catalog(&tmp);
    let service = ProductService::open_existing(paths.clone(), "unused".into())
        .expect("a missing catalog is a state, not a failure");
    assert_eq!(
        service.snapshot().catalog_state,
        CatalogState::Missing {
            path: paths.catalog.clone()
        }
    );
    assert!(
        !paths.catalog.exists(),
        "no catalog is made at the path app.toml names"
    );
    assert!(
        !paths.catalog.parent().expect("a parent").exists(),
        "no directory is made for it either"
    );
    assert!(
        !service.snapshot().catalog.configured && service.snapshot().catalog.models.is_empty(),
        "the catalog of a missing file reads as an empty document"
    );
}

#[test]
fn a_service_opened_the_usual_way_still_makes_the_empty_catalog() {
    let tmp = TempDir::new("catalog-state-open");
    let paths = ProductPaths::from_root(tmp.join("data"));
    let service = ProductService::open(paths.clone(), "unused".into()).expect("open");
    assert!(
        paths.catalog.exists(),
        "a first run opens the catalog into being"
    );
    assert_eq!(service.snapshot().catalog_state, CatalogState::Present);
}

#[test]
fn a_service_opened_on_a_catalog_that_is_there_reads_it_as_present() {
    let tmp = TempDir::new("catalog-state-present");
    let paths = ProductPaths::from_root(tmp.join("data"));
    std::fs::create_dir_all(&paths.root).expect("root");
    std::fs::write(&paths.catalog, "[presets.balanced]\nargs = []\n").expect("a catalog");
    let service = ProductService::open_existing(paths, "unused".into()).expect("open");
    assert_eq!(service.snapshot().catalog_state, CatalogState::Present);
}

#[test]
fn the_state_follows_the_file_on_a_refresh_and_a_save() {
    let tmp = TempDir::new("catalog-state-follows");
    let paths = paths_with_missing_catalog(&tmp);
    let service = ProductService::open_existing(paths.clone(), "unused".into()).expect("open");
    std::fs::create_dir_all(paths.catalog.parent().expect("a parent")).expect("parent");
    std::fs::write(&paths.catalog, "[presets.balanced]\nargs = []\n").expect("a catalog");
    assert!(matches!(
        service.snapshot().catalog_state,
        CatalogState::Missing { .. }
    ));
    service.refresh_snapshot().expect("refresh");
    assert_eq!(
        service.snapshot().catalog_state,
        CatalogState::Present,
        "a refresh reads the file again"
    );
    std::fs::remove_file(&paths.catalog).expect("the file goes");
    service.refresh_snapshot().expect("refresh");
    assert_eq!(
        service.snapshot().catalog_state,
        CatalogState::Missing {
            path: paths.catalog
        },
        "a catalog that was deleted under the service is missing again"
    );
}

#[test]
fn a_service_pointed_at_another_catalog_reads_and_writes_that_file() {
    let tmp = TempDir::new("catalog-state-repoint");
    let paths = ProductPaths::from_root(tmp.join("data"));
    let daemon = tmp.join("daemon/inference-brain.models.toml");
    std::fs::create_dir_all(daemon.parent().expect("the daemon's directory"))
        .expect("the daemon's directory");
    std::fs::write(&daemon, "[presets.balanced]\nargs = []\n").expect("the daemon's catalog");
    let service = ProductService::open_existing(paths.clone(), "unused".into()).expect("open");
    assert_eq!(
        service.catalog_path(),
        paths.catalog,
        "the open leaves the service on the file it was given"
    );
    service.bind(CatalogBinding::of(&daemon));
    assert_eq!(service.catalog_path(), daemon);
    assert_eq!(
        service.snapshot().paths.catalog,
        daemon,
        "the window reads the path of the file the service is pointed at"
    );
    assert_eq!(
        service.snapshot().catalog_state,
        CatalogState::Present,
        "and its state is that file's"
    );
    service
        .save_catalog("[presets.balanced]\nargs = [\"-t\", \"4\"]\n")
        .expect("a save");
    assert!(
        std::fs::read_to_string(&daemon)
            .expect("the daemon's catalog")
            .contains("\"-t\""),
        "the write landed in the file the service was pointed at"
    );
    assert!(
        !paths.catalog.exists(),
        "the file of the open is neither made nor written"
    );
    service.refresh_snapshot().expect("a refresh");
    assert_eq!(
        service.snapshot().paths.catalog,
        daemon,
        "a refresh keeps speaking of the pointed file"
    );
    assert_eq!(service.snapshot().catalog_state, CatalogState::Present);
    // a path that is not there is the snapshot's state, made nothing
    let gone = tmp.join("typo/dir/inference-brain.models.toml");
    service.bind(CatalogBinding::of(&gone));
    assert_eq!(
        service.snapshot().catalog_state,
        CatalogState::Missing { path: gone.clone() }
    );
    assert!(
        !gone.exists() && !gone.parent().expect("a parent").exists(),
        "pointing the service at a path makes no file and no directory"
    );
}

#[test]
fn the_state_is_told_in_the_words_the_window_reads() {
    let present = serde_json::to_value(CatalogState::Present).expect("json");
    assert_eq!(present, serde_json::json!({"state": "present"}));
    let missing = serde_json::to_value(CatalogState::Missing {
        path: PathBuf::from("/x/ib.toml"),
    })
    .expect("json");
    assert_eq!(
        missing,
        serde_json::json!({"state": "missing", "path": "/x/ib.toml"})
    );
}
