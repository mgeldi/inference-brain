//! The edges of the prober's schedule: a thread that cannot start, and a pass that panics while
//! a newer catalog waits behind it. Neither may let an older catalog be read after a newer one,
//! or lose the newest.

use super::*;
use crate::backend_kind::BackendKind;
use crate::backend_kind::engine::EngineSpec;
use crate::backend_kind::features::{Detect, Feature, FeatureDecl, FeatureState};
use crate::config::{Config, parse_config};
use crate::testkit::{PATIENCE, TempDir, wait_until};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, mpsc};
use std::time::Duration;

use super::super::{ProbeHost, ProbeOutput};

const KIND: BackendKind = BackendKind::Strata;
const SERVES: Feature = Feature("serves");

fn idle() -> ProbeCtx {
    ProbeCtx::new(|| false)
}

fn request() -> Request {
    Request {
        runtimes: Vec::new(),
        ctx: idle(),
    }
}

#[test]
fn a_thread_that_cannot_start_leaves_no_request_behind() {
    let builds = Arc::new(EngineBuilds::static_only());

    submit_via(&builds, request(), |builds, _| {
        // A refresh that arrives while the thread is being started waits behind it.
        submit_via(builds, request(), |_, _| {
            panic!("a pass is already marked as running")
        });
        assert!(builds.schedule.lock_recover().waiting());
        Err(io::Error::other("no thread left"))
    });

    let schedule = builds.schedule.lock_recover();
    assert!(!schedule.running(), "the prober is not running");
    assert!(
        !schedule.waiting(),
        "the request that waited would be read after a newer one"
    );
}

#[test]
fn a_failed_start_says_whether_a_newer_catalog_went_with_it() {
    let mut schedule = Schedule {
        running: true,
        waiting: None,
    };
    assert!(!schedule.spawn_failed(), "nothing was waiting");
    assert!(!schedule.running());

    schedule = Schedule {
        running: true,
        waiting: Some(request()),
    };
    assert!(schedule.spawn_failed(), "a catalog was waiting");
    assert!(!schedule.running() && !schedule.waiting());

    let error = io::Error::other("no thread left");
    let alone = not_started(&error, false);
    let with_newer = not_started(&error, true);
    assert!(alone.ends_with("no thread left"), "{alone}");
    assert!(
        with_newer.ends_with("no thread left; the catalog asked for after it was not read either"),
        "{with_newer}"
    );
}

#[test]
fn a_refresh_after_a_failed_start_starts_the_prober_again() {
    let builds = Arc::new(EngineBuilds::static_only());
    submit_via(&builds, request(), |_, _| {
        Err(io::Error::other("no thread"))
    });
    assert!(!builds.schedule.lock_recover().running());

    submit(&builds, request());

    wait_until("the prober to be done", PATIENCE, || {
        !builds.schedule.lock_recover().running()
    });
}

/// The first probe tells the test it has started, waits to be let go and then panics; every
/// later probe prints a version.
struct PanicsWhenReleased {
    entered: Mutex<mpsc::Sender<()>>,
    release: Mutex<mpsc::Receiver<()>>,
    calls: AtomicUsize,
}

impl ProbeHost for PanicsWhenReleased {
    fn run(&self, _: &Path, _: &[&str], _: Duration) -> io::Result<ProbeOutput> {
        if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
            self.entered.lock_recover().send(()).unwrap();
            let released = self.release.lock_recover().recv_timeout(PATIENCE);
            assert!(released.is_ok(), "the test never let the probe go");
            panic!("the first pass fails");
        }
        Ok(ProbeOutput {
            success: true,
            text: "strata 0.1.50".to_owned(),
        })
    }
}

fn config_with(runtime: &BackendRuntime) -> Config {
    let mut config = parse_config(include_str!("../../../../tests/fixtures/catalog.toml")).unwrap();
    config.backends = BTreeMap::from([("engine".to_owned(), runtime.clone())]);
    config
}

#[test]
fn a_pass_that_panics_hands_the_catalog_waiting_behind_it_to_a_new_thread() {
    static RULES: [FeatureDecl; 1] = [FeatureDecl {
        feature: SERVES,
        detect: Detect::VersionOutput {
            args: &["--version"],
            at_least: "0.1.44",
        },
    }];
    let mut spec = *KIND.spec();
    spec.features = &RULES;
    let spec: &'static EngineSpec = Box::leak(Box::new(spec));
    let (entered_tx, entered) = mpsc::channel();
    let (release, release_rx) = mpsc::channel();
    let host = Arc::new(PanicsWhenReleased {
        entered: Mutex::new(entered_tx),
        release: Mutex::new(release_rx),
        calls: AtomicUsize::new(0),
    });
    let builds = Arc::new(EngineBuilds::probing_specs(host, move |_| spec));
    let dir = TempDir::new("schedule-panic");
    let [first, newest] =
        ["first", "newest"].map(|name| BackendRuntime::declared(KIND, dir.write(name, "x")));

    builds.refresh(&config_with(&first), &idle());
    entered.recv_timeout(PATIENCE).unwrap();
    // The first pass is inside its probe: the newest catalog waits behind it.
    builds.refresh(&config_with(&newest), &idle());
    assert!(builds.schedule.lock_recover().waiting());
    release.send(()).unwrap();

    wait_until("the prober to be done", PATIENCE, || {
        !builds.is_refreshing()
    });
    let state = |runtime| builds.build_for(KIND, runtime).features.state(SERVES);
    assert_eq!(
        state(&newest),
        FeatureState::Present,
        "the newest catalog was lost"
    );
    assert_eq!(state(&first), FeatureState::Unknown);
}
