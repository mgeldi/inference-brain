//! The daemon's reload watches the user catalog like the catalog and the overlay: a file that
//! appears, changes or goes away is a new stamp, and a quiet one is not.

use super::*;
use crate::host_config::with_user_config_home;
use crate::testkit::TempDir;

const CATALOG: &str = include_str!("../../tests/fixtures/catalog.toml");

struct Watched {
    dir: TempDir,
    supervisor: Arc<Mutex<Supervisor>>,
    plane: Arc<ControlPlane>,
    user_catalog: PathBuf,
    _receiver: mpsc::Receiver<Command>,
}

impl Watched {
    /// A plane over a catalog whose user catalog would be in `dir/config-home`. Every load of the
    /// test thread looks there (`with_user_config_home`).
    fn new(dir: TempDir) -> Self {
        let path = dir.write("catalog.toml", CATALOG);
        let supervisor = Arc::new(Mutex::new(Supervisor::new(
            Config::load(&path).unwrap(),
            None,
        )));
        let (plane, receiver) =
            ControlPlane::new(&supervisor, Some(path), Arc::new(AtomicBool::new(false)));
        let user_catalog = dir.join("config-home/inference-brain/catalog.toml");
        Self {
            dir,
            supervisor,
            plane,
            user_catalog,
            _receiver: receiver,
        }
    }

    /// The stamp after a reload.
    fn reload(&self) -> Option<Value> {
        self.plane.reload_config(&self.supervisor).unwrap();
        self.plane.configuration.lock_recover().checked.clone()
    }

    fn write_user_catalog(&self, text: &str) {
        self.dir
            .write("config-home/inference-brain/catalog.toml", text);
    }
}

#[test]
fn the_plane_takes_the_place_of_the_user_catalog_from_the_config() {
    let dir = TempDir::new("control-plane-user-catalog-place");
    let config_home = dir.join("config-home");

    with_user_config_home(&config_home, || {
        let watched = Watched::new(dir);

        assert_eq!(
            watched.plane.configuration.lock_recover().user_path,
            Some(watched.user_catalog.clone())
        );
    });
}

#[test]
fn a_user_catalog_that_appears_changes_or_goes_away_is_a_reload_and_a_quiet_one_is_not() {
    let dir = TempDir::new("control-plane-user-catalog");
    let config_home = dir.join("config-home");

    with_user_config_home(&config_home, || {
        let watched = Watched::new(dir);
        let first = watched.reload();
        assert!(first.is_some());
        assert_eq!(
            watched.reload(),
            first,
            "nothing changed, nothing was read again"
        );

        watched.write_user_catalog("[roles]\n");
        let created = watched.reload();
        assert_ne!(created, first, "a user catalog that appeared");
        assert_eq!(watched.reload(), created);

        watched.write_user_catalog("[roles]\n# a longer file\n");
        let changed = watched.reload();
        assert_ne!(changed, created, "a user catalog that changed");

        std::fs::remove_file(&watched.user_catalog).unwrap();
        let removed = watched.reload();
        assert_ne!(removed, changed, "a user catalog that went away");
        assert_eq!(
            removed, first,
            "and the stamp is the one of the file that never was"
        );
    });
}
