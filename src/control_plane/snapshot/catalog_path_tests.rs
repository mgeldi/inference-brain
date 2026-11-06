//! `GET /status` names the catalog the daemon runs on, so a desktop app that attached to a daemon
//! it did not start can edit **that** daemon's catalog (O-064): the catalog, the machine overlay it
//! loaded beside it and the user catalog it layers over the catalog, each as an absolute path as the
//! daemon resolved it.
//!
//! The keys are additive: the three that were there keep their place and spelling, and a client of
//! an older daemon reads them as `null`. They are on the local control socket only — the public
//! inference port publishes no path, which is pinned in `inference_gateway::identity_tests` and
//! `supervisor::gateway_host::tests`.

use super::{CatalogState, PATH_KEYS, configuration_dto, published};
use crate::config::{Config, parse_config};
use crate::control_plane::{Configuration, ControlPlane};
use crate::host_config::with_user_config_home;
use crate::protocol::status::ConfigurationDto;
use crate::supervisor::Supervisor;
use crate::testkit::TempDir;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

const CATALOG: &str = include_str!("../../../tests/fixtures/catalog.toml");

/// A daemon that loaded its catalog from a file, with a machine overlay beside it and a user
/// catalog in the configuration directory, and its control plane serving reads.
struct Daemon {
    dir: TempDir,
    plane: Arc<ControlPlane>,
    catalog: PathBuf,
    overlay: PathBuf,
    user: PathBuf,
}

impl Daemon {
    /// The daemon of the fixture catalog, started the way the daemon is started: `Config::load` of
    /// a catalog on disk, with the user catalog looked for in the configuration directory.
    fn started(label: &str) -> Self {
        let dir = TempDir::new(label);
        let catalog = dir.write("catalog.toml", CATALOG);
        let overlay = dir.write("inference-brain.local.toml", "[settings]\n");
        let user = dir.write("config-home/inference-brain/catalog.toml", "[roles]\n");
        let config_home = dir.join("config-home");
        let config = with_user_config_home(&config_home, || {
            Config::load(&catalog).expect("the fixture catalog loads")
        });
        let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
        let (plane, _receiver) = ControlPlane::new(
            &supervisor,
            Some(catalog.clone()),
            Arc::new(AtomicBool::new(false)),
        );
        plane.publish(&supervisor);
        Self {
            dir,
            plane,
            catalog,
            overlay,
            user,
        }
    }

    /// The `configuration` object `path` serves.
    fn configuration(&self, path: &str) -> Value {
        let (code, body) = self.plane.read(path).expect("the route exists");
        assert_eq!(code, 200, "{path}");
        let document: Value = serde_json::from_str(&body).expect("the route serves JSON");
        document["configuration"].clone()
    }

    /// The path of `key` in the `configuration` of `GET /status`, as the daemon published it.
    fn published(&self, key: &str) -> Option<String> {
        self.configuration("/status")[key]
            .as_str()
            .map(str::to_owned)
    }
}

/// BC-27: `GET /status` carries the catalog files the daemon runs on, absolute, for every file the
/// running catalog was layered from.
#[test]
fn the_status_names_the_files_the_daemon_runs_its_catalog_from() {
    let daemon = Daemon::started("control-plane-catalog-path");

    let configuration = daemon.configuration("/status");
    assert_eq!(
        configuration["catalog_path"],
        json!(daemon.catalog.display().to_string()),
        "the catalog the daemon loaded, not the one the app's own data root holds"
    );
    assert_eq!(
        configuration["local_config_path"],
        json!(daemon.overlay.display().to_string()),
        "the machine overlay the catalog was loaded with"
    );
    assert_eq!(
        configuration["user_catalog_path"],
        json!(daemon.user.display().to_string()),
        "the user catalog it was layered with"
    );
    for key in PATH_KEYS {
        let text = configuration[key]
            .as_str()
            .unwrap_or_else(|| panic!("`{key}` is a path: {configuration}"));
        assert!(
            Path::new(text).is_absolute(),
            "`{key}` is published absolute, as the daemon resolved it: {text}"
        );
    }
    // The keys that were there keep their place and their spelling.
    assert_eq!(configuration["generation"], json!(1));
    assert_eq!(configuration["pending"], json!(false));
    assert!(configuration["last_error"].is_null());
}

/// The `/dashboard` read the app polls carries the same object, at its top and inside its `status`.
#[test]
fn the_dashboard_carries_the_same_catalog_paths() {
    let daemon = Daemon::started("control-plane-dashboard-catalog-path");
    let status = daemon.configuration("/status");

    let (code, body) = daemon.plane.read("/dashboard").expect("the route exists");
    assert_eq!(code, 200, "{body}");
    let document: Value = serde_json::from_str(&body).expect("the route serves JSON");
    for (what, configuration) in [
        ("the dashboard", &document["configuration"]),
        (
            "the dashboard's status",
            &document["status"]["configuration"],
        ),
    ] {
        for key in PATH_KEYS {
            assert_eq!(
                configuration[key], status[key],
                "`{key}` of {what} is the one `/status` publishes"
            );
            assert!(
                configuration[key].is_string(),
                "`{key}` of {what} names the file this daemon runs on: {configuration}"
            );
        }
    }
}

/// A daemon told a catalog path relative to its working directory publishes the path it resolved,
/// the way the catalog load resolves the file it reads.
#[test]
fn a_relative_catalog_path_is_published_absolute() {
    let daemon = Daemon::started("control-plane-relative-catalog");
    let relative = PathBuf::from("nested/catalog.toml");
    daemon.plane.set_config_path(Some(&relative));

    let text = daemon
        .published("catalog_path")
        .expect("the daemon has a catalog path");
    let expected = std::env::current_dir()
        .expect("a working directory")
        .join(&relative);
    assert_eq!(
        Path::new(text.as_str()),
        expected.as_path(),
        "the file the daemon reads the catalog from, not the text it was handed"
    );
}

/// A daemon handed no catalog file, whose catalog came from no overlay and no user catalog,
/// publishes the keys and `null` for each: an empty plane answers with the same shape.
#[test]
fn a_daemon_with_no_catalog_file_publishes_null_paths() {
    let config = parse_config(CATALOG).expect("the fixture catalog parses");
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let (plane, _receiver) = ControlPlane::new(&supervisor, None, Arc::new(AtomicBool::new(false)));
    plane.publish(&supervisor);

    let (code, body) = plane.read("/status").expect("the route exists");
    assert_eq!(code, 200, "{body}");
    let document: Value = serde_json::from_str(&body).expect("the route serves JSON");
    let configuration = &document["configuration"];
    for key in PATH_KEYS {
        assert!(
            configuration.get(key).is_some_and(Value::is_null),
            "`{key}` is a key of the document and `null` where the daemon has no file: {configuration}"
        );
    }
}

/// A reload of another catalog moves what the read publishes: the app edits the file the daemon
/// runs on, and after a mutation that changed that file the read names the new one.
#[test]
fn the_published_path_follows_the_catalog_the_plane_now_runs_on() {
    let daemon = Daemon::started("control-plane-catalog-path-follow");
    let before = daemon.published("catalog_path").expect("a catalog path");

    let moved = daemon.dir.write("elsewhere/other-catalog.toml", CATALOG);
    daemon.plane.set_config_path(Some(&moved));
    let after = daemon.published("catalog_path").expect("a catalog path");

    assert_eq!(Path::new(before.as_str()), daemon.catalog.as_path());
    assert_eq!(
        Path::new(after.as_str()),
        moved.as_path(),
        "the read follows"
    );
}

/// The additive rule, read from the client's side: a `configuration` document of an older daemon,
/// with none of the three keys, reads as `None` paths and every key that was there keeps its value.
#[test]
fn a_status_without_the_paths_reads_as_null_paths() {
    let old = r#"{"generation":7,"last_error":"reload failed","pending":true}"#;
    let parsed: ConfigurationDto = serde_json::from_str(old).expect("an older document reads");

    assert_eq!(parsed.generation, 7);
    assert_eq!(parsed.last_error.as_deref(), Some("reload failed"));
    assert!(parsed.pending);
    assert_eq!(parsed.catalog_path, None);
    assert_eq!(parsed.local_config_path, None);
    assert_eq!(parsed.user_catalog_path, None);
}

/// No path, and an empty path — the shape of an overlay of a catalog that came from no file —
/// publish as `null`: never an empty string a client would open as a file.
#[test]
fn no_path_and_an_empty_path_publish_as_null() {
    assert_eq!(published(None), None);
    assert_eq!(published(Some(Path::new(""))), None);
}

/// An absolute path is published as the daemon resolved it: the same text, unchanged.
#[test]
fn an_absolute_path_is_published_as_it_stands() {
    let path = Path::new("/etc/inference-brain/catalog.toml");

    assert_eq!(published(Some(path)), Some(path.display().to_string()));
}

/// A relative path is published beside the working directory, the way the catalog load resolves
/// the file it reads.
#[test]
fn a_relative_path_is_published_beside_the_working_directory() {
    let cwd = std::env::current_dir().expect("a working directory");

    assert_eq!(
        published(Some(Path::new("nested/catalog.toml"))),
        Some(cwd.join("nested/catalog.toml").display().to_string())
    );
}

/// A state with no files is the document of an idle plane: the keys are there, each `null`, and the
/// three that were there keep the values the plane keeps.
#[test]
fn a_state_of_no_files_writes_the_keys_null() {
    let state = CatalogState {
        generation: 4,
        error: Some("reload failed".to_owned()),
        pending: true,
        catalog: None,
        overlay: PathBuf::new(),
        user: None,
    };

    let dto = configuration_dto(&state);

    assert_eq!(dto.generation, 4);
    assert_eq!(dto.last_error.as_deref(), Some("reload failed"));
    assert!(dto.pending);
    assert_eq!(
        [
            dto.catalog_path.as_deref(),
            dto.local_config_path.as_deref(),
            dto.user_catalog_path.as_deref()
        ],
        [None, None, None]
    );
}

/// The copy out of the plane's lock carries every field of the `configuration` the read serves, so
/// the resolution of the paths happens with no lock held (style rule 2).
#[test]
fn the_capture_copies_every_field_of_the_planes_state() {
    let kept = Configuration {
        path: Some(PathBuf::from("/etc/inference-brain/catalog.toml")),
        local_path: PathBuf::from("/etc/inference-brain/inference-brain.local.toml"),
        user_path: Some(PathBuf::from("/etc/xdg/inference-brain/catalog.toml")),
        generation: 9,
        error: Some("reload failed".to_owned()),
        pending: None,
        ..Configuration::default()
    };

    let dto = configuration_dto(&CatalogState::capture(&kept));

    assert_eq!(dto.generation, 9);
    assert_eq!(dto.last_error.as_deref(), Some("reload failed"));
    assert!(!dto.pending, "nothing waits to be installed");
    assert_eq!(
        [
            dto.catalog_path.as_deref(),
            dto.local_config_path.as_deref(),
            dto.user_catalog_path.as_deref()
        ],
        [
            Some("/etc/inference-brain/catalog.toml"),
            Some("/etc/inference-brain/inference-brain.local.toml"),
            Some("/etc/xdg/inference-brain/catalog.toml")
        ]
    );
}
