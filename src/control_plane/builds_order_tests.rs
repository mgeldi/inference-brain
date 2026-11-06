//! The order in which catalogs reach the engine builds, and when the daemon counts as busy for a
//! probe. A reload hands its catalog over only once its parse is accepted as the newest, so a
//! parse the plane has moved past never reaches the builds; the ask is the **reload's**, made after
//! the install, because a lifecycle lock held by the install is "a model serves" for the prober and
//! would put off every rule of the catalog the reload came for; a daemon that is going down starts
//! no probe.

use super::builds::{model_serving, probe_ctx};
use super::*;
use crate::backend_kind::BackendKind;
use crate::backend_kind::engine::EngineSpec;
use crate::backends::builds::{ProbeCtx, SystemProbeHost};
use crate::testkit::{PATIENCE, TempDir, wait_until};
use std::sync::atomic::AtomicUsize;

const CATALOG: &str = include_str!("../../tests/fixtures/catalog.toml");

/// A plane over a catalog file whose builds count the runtimes they were asked to read. The spec
/// they read declares no rule, so nothing is probed.
struct Counting {
    dir: TempDir,
    path: PathBuf,
    supervisor: Arc<Mutex<Supervisor>>,
    plane: Arc<ControlPlane>,
    builds: Arc<EngineBuilds>,
    lookups: Arc<AtomicUsize>,
    _receiver: mpsc::Receiver<Command>,
}

impl Counting {
    fn new() -> Self {
        let dir = TempDir::new("control-plane-builds-order");
        let path = dir.write("catalog.toml", CATALOG);
        let supervisor = Arc::new(Mutex::new(Supervisor::new(
            Config::load(&path).unwrap(),
            None,
        )));
        let lookups = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&lookups);
        let spec: &'static EngineSpec = BackendKind::Strata.spec();
        let builds = Arc::new(EngineBuilds::probing_specs(
            Arc::new(SystemProbeHost),
            move |_| {
                counted.fetch_add(1, Ordering::SeqCst);
                spec
            },
        ));
        supervisor
            .lock_recover()
            .set_engine_builds(Arc::clone(&builds));
        let (plane, receiver) = ControlPlane::new(
            &supervisor,
            Some(path.clone()),
            Arc::new(AtomicBool::new(false)),
        );
        Self {
            dir,
            path,
            supervisor,
            plane,
            builds,
            lookups,
            _receiver: receiver,
        }
    }

    fn runtimes(&self) -> usize {
        self.supervisor
            .lock_recover()
            .config_snapshot()
            .backends
            .len()
    }

    /// How many runtimes the builds have read in all, once every refresh asked for was read.
    fn lookups_once_read(&self) -> usize {
        wait_until("the builds to be read", PATIENCE, || {
            !self.builds.is_refreshing()
        });
        self.lookups.load(Ordering::SeqCst)
    }

    fn parse(&self, checked: Option<Value>, stamp: &str) -> Parsed {
        Parsed {
            path: self.path.clone(),
            stamp: json!(stamp),
            checked,
            loaded: Some(Config::load(&self.path)),
        }
    }
}

fn idle() -> ProbeCtx {
    ProbeCtx::new(|| false)
}

#[test]
fn a_parse_the_plane_has_moved_past_asks_for_no_refresh() {
    let t = Counting::new();
    t.plane.reload_config(&t.supervisor).unwrap();
    let first = t.lookups_once_read();
    assert_eq!(first, t.runtimes());
    let seen = t.plane.configuration.lock_recover().checked.clone();
    assert!(seen.is_some());

    // A reload that parsed the file before the one above was accepted: its view of the last stamp
    // is older, so its catalog is dropped and the builds never see it.
    let stale = t.parse(None, "older");
    let staged = t
        .plane
        .stage_parse(stale)
        .expect("the plane follows this file");
    assert!(
        !staged.has_pending && staged.refresh.is_none(),
        "a parse the plane moved past installs nothing and hands the builds nothing"
    );
    assert_eq!(
        t.lookups_once_read(),
        first,
        "a stale parse was handed over"
    );
    assert_eq!(t.plane.configuration.lock_recover().checked, seen);

    // One that saw the plane as it is stays, and is handed over once: the catalog it accepted, and
    // the ask the **caller** makes — after the install, with the lifecycle lock the prober reads
    // let go. A parse the plane moved past leaves neither.
    let newest = t.parse(seen, "newer");
    let staged = t
        .plane
        .stage_parse(newest)
        .expect("the plane follows this file");
    assert!(
        staged.has_pending,
        "a parse that saw the plane as it is is staged"
    );
    let accepted = staged
        .refresh
        .expect("the accepted catalog goes to the builds");
    assert_eq!(
        t.lookups_once_read(),
        first,
        "the staging alone asks the builds nothing: the ask is the reload's, made **after** the \
         install, with the lifecycle lock the prober reads let go"
    );
    t.plane.builds.refresh(&accepted, &idle());
    assert_eq!(t.lookups_once_read(), first + t.runtimes());
    assert_eq!(
        t.plane.configuration.lock_recover().checked,
        Some(json!("newer"))
    );
}

#[test]
fn a_parse_for_a_file_the_plane_no_longer_follows_is_dropped() {
    let t = Counting::new();
    let mut elsewhere = t.parse(None, "x");
    elsewhere.path = t.dir.join("other.toml");
    assert!(
        t.plane.stage_parse(elsewhere).is_none(),
        "a parse of a file the plane no longer follows is dropped"
    );
    assert_eq!(t.lookups_once_read(), 0);
}

#[test]
fn a_daemon_that_is_going_down_counts_as_serving() {
    let t = Counting::new();
    assert!(!model_serving(&t.supervisor));
    let ctx = probe_ctx(&t.supervisor);
    assert!(!ctx.model_serving());

    t.supervisor.lock_recover().request_shutdown();

    assert!(model_serving(&t.supervisor), "no probe starts at teardown");
    assert!(ctx.model_serving());
}
