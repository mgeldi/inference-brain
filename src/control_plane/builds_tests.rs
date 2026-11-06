//! The control plane and the engine builds. The plane shares the supervisor's builds. A catalog
//! reload asks them to refresh, once per accepted parse of a changed catalog, and never waits
//! for the probe that starts. The question the prober asks before it starts a process reads the
//! supervisor live.

use super::builds::{model_serving, probe_ctx};
use super::*;
use crate::backend_kind::BackendKind;
use crate::backend_kind::engine::EngineSpec;
use crate::backend_kind::features::{Detect, Feature, FeatureDecl};
use crate::backends::builds::tests::gate::Gate;
use crate::config::parse_config;
use crate::testkit::{PATIENCE, TempDir, wait_until};
use std::sync::atomic::AtomicUsize;

const CATALOG: &str = include_str!("../../tests/fixtures/catalog.toml");

fn supervisor() -> Arc<Mutex<Supervisor>> {
    let config = parse_config(CATALOG).unwrap();
    Arc::new(Mutex::new(Supervisor::new(config, None)))
}

#[test]
fn the_plane_shares_the_builds_the_supervisor_holds() {
    let supervisor = supervisor();
    let shared = Arc::new(EngineBuilds::static_only());
    supervisor
        .lock_recover()
        .set_engine_builds(Arc::clone(&shared));
    let (plane, _receiver) = ControlPlane::new(&supervisor, None, Arc::new(AtomicBool::new(false)));
    assert!(Arc::ptr_eq(&plane.builds, &shared));
    assert!(Arc::ptr_eq(
        &supervisor.lock_recover().engine_builds(),
        &shared
    ));
}

#[test]
fn an_idle_supervisor_is_not_serving() {
    assert!(!model_serving(&supervisor()));
}

#[test]
fn a_busy_lifecycle_lock_counts_as_serving_and_is_not_waited_for() {
    let supervisor = supervisor();
    let _lifecycle = supervisor.lock_recover();
    assert!(model_serving(&supervisor));
}

#[test]
fn a_lent_card_and_a_context_probe_count_as_serving() {
    let supervisor = supervisor();
    let lease = supervisor
        .lock_recover()
        .acquire_gpu_lease("a-tool", Pid::from(std::process::id()), None)
        .unwrap();
    assert!(model_serving(&supervisor), "a GPU lease holds the card");
    assert!(supervisor.lock_recover().release_gpu_lease(&lease.lease_id));
    assert!(!model_serving(&supervisor));

    let probe = supervisor
        .lock_recover()
        .acquire_context_probe_lease()
        .unwrap();
    assert!(model_serving(&supervisor), "a context probe runs a server");
    supervisor
        .lock_recover()
        .lease
        .release_context_probe_lease(&probe)
        .unwrap();
    assert!(!model_serving(&supervisor));
}

#[test]
fn the_probe_context_asks_the_supervisor_each_time_and_holds_it_weakly() {
    let supervisor = supervisor();
    let ctx = probe_ctx(&supervisor);
    assert!(!ctx.model_serving());
    {
        let _lifecycle = supervisor.lock_recover();
        assert!(ctx.model_serving(), "a lifecycle operation is in flight");
    }
    assert!(!ctx.model_serving(), "the same context, asked again");
    drop(supervisor);
    assert!(
        ctx.model_serving(),
        "no supervisor to protect: nothing starts"
    );
}

/// A plane over a catalog file, whose engine builds read one process rule per runtime through a
/// gated host, so that a test can look at the world while a probe is in flight.
struct Reloading {
    _dir: TempDir,
    path: PathBuf,
    supervisor: Arc<Mutex<Supervisor>>,
    plane: Arc<ControlPlane>,
    builds: Arc<EngineBuilds>,
    gate: Gate,
    /// How many times the builds looked up the rules of a runtime: once per runtime per pass.
    lookups: Arc<AtomicUsize>,
    _receiver: mpsc::Receiver<Command>,
}

impl Reloading {
    fn new() -> Self {
        static RULES: [FeatureDecl; 1] = [FeatureDecl {
            feature: Feature("serves"),
            detect: Detect::VersionOutput {
                args: &["--version"],
                at_least: "0.1.44",
            },
        }];
        let mut spec = *BackendKind::Strata.spec();
        spec.features = &RULES;
        let spec: &'static EngineSpec = Box::leak(Box::new(spec));

        let dir = TempDir::new("control-plane-builds");
        let path = dir.write("catalog.toml", CATALOG);
        let supervisor = Arc::new(Mutex::new(Supervisor::new(
            Config::load(&path).unwrap(),
            None,
        )));
        let gate = Gate::new();
        let lookups = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&lookups);
        let builds = Arc::new(EngineBuilds::probing_specs(gate.host(), move |_| {
            counted.fetch_add(1, Ordering::SeqCst);
            spec
        }));
        supervisor
            .lock_recover()
            .set_engine_builds(Arc::clone(&builds));
        let (plane, receiver) = ControlPlane::new(
            &supervisor,
            Some(path.clone()),
            Arc::new(AtomicBool::new(false)),
        );
        Self {
            _dir: dir,
            path,
            supervisor,
            plane,
            builds,
            gate,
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

    fn reload(&self) {
        self.plane.reload_config(&self.supervisor).unwrap();
    }

    /// Waits until the builds have read every refresh asked for, and says how many runtimes that
    /// was in all so far.
    fn lookups_once_read(&self) -> usize {
        wait_until("the builds to be read", PATIENCE, || {
            !self.builds.is_refreshing()
        });
        self.lookups.load(Ordering::SeqCst)
    }
}

#[test]
fn a_reload_asks_for_a_refresh_and_does_not_wait_for_the_probe_it_starts() {
    let t = Reloading::new();
    assert!(t.runtimes() > 0);

    // The plane has never parsed the file: this reload does, asks for a refresh and installs.
    t.reload();
    t.gate.wait_for_probe();
    assert_eq!(t.gate.inside(), 1, "the reload waited for its own probe");
    assert!(t.builds.is_refreshing());
    // The catalog is installed, and nothing is locked while the probe runs.
    assert_eq!(t.plane.configuration.lock_recover().generation, 2);
    assert!(t.plane.configuration.try_lock_recover().is_some());
    assert!(t.supervisor.try_lock_recover().is_some());

    t.gate.release(t.runtimes());
    assert_eq!(t.lookups_once_read(), t.runtimes());
}

#[test]
fn only_a_catalog_that_changed_and_parses_asks_for_a_refresh() {
    let t = Reloading::new();
    t.reload();
    t.gate.release(t.runtimes());
    let first = t.lookups_once_read();
    assert_eq!(first, t.runtimes());

    // the same file again
    t.reload();
    assert_eq!(t.lookups_once_read(), first);

    // a file that does not parse leaves the running catalog authoritative
    std::fs::write(&t.path, "this is = not [a catalog").unwrap();
    t.reload();
    assert_eq!(t.lookups_once_read(), first);

    // an edit that parses
    std::fs::write(
        &t.path,
        CATALOG.replace("context = 153600", "context = 4096"),
    )
    .unwrap();
    t.reload();
    assert_eq!(t.lookups_once_read(), first + t.runtimes());
}
