//! The service's two doors over the Engines facts: the facts are made from the runtimes it holds,
//! and the opt-in for offers is kept in the state file beside them and survives a reopen.

use super::*;
use crate::backend_kind::BackendKind;
use crate::product::engine_facts::{NoFeed, Sources};
use crate::product::recipes::tested_version;
use crate::product::types::{ProductPlatform, RuntimeOwnership};
use crate::product::{ProductAction, ProductPaths, Verification};
use crate::testkit::{PATIENCE, TempDir, finishes};
use std::sync::mpsc;
use std::time::Duration;

/// A service on a fresh data root whose state file already registers `runtimes`.
fn service_with(temp: &TempDir, runtimes: &[RuntimeRegistration]) -> ProductService {
    let paths = ProductPaths::from_root(temp.join("app"));
    storage::ensure_private_layout(&paths).expect("the layout");
    storage::write_json_atomic(
        &paths.state,
        &PersistedState {
            runtimes: runtimes.to_vec(),
            autostart_enabled: true,
            offer_newer_engines: None,
        },
    )
    .expect("the state file");
    ProductService::open(paths, "unused-control-binary".into()).expect("a service")
}

fn llama(temp: &TempDir) -> RuntimeRegistration {
    temp.write("llama-server", b"usage: llama-server --ctx-size N\n");
    RuntimeRegistration {
        id: "llama-cpp".to_owned(),
        backend: BackendKind::LlamaCpp.as_str().to_owned(),
        label: "llama.cpp".to_owned(),
        version: tested_version(BackendKind::LlamaCpp, &ProductPlatform::Linux)
            .expect("llama.cpp has a pin")
            .to_owned(),
        program: temp.join("llama-server"),
        runtime_dir: None,
        ownership: RuntimeOwnership::Managed,
        source: None,
        integrity: None,
        previous: Vec::new(),
    }
}

#[test]
fn the_offers_are_on_until_the_person_turns_them_off_and_stay_off_after_a_reopen() {
    let temp = TempDir::new("service-engines-offers");
    let service = service_with(&temp, &[]);
    assert!(
        service.engine_facts().expect("facts").offers_enabled,
        "on by default"
    );

    service.set_engine_offers(false).expect("turn them off");
    assert!(!service.engine_facts().expect("facts").offers_enabled);

    let reopened = ProductService::open(service.snapshot().paths, "unused-control-binary".into())
        .expect("the same data root");
    assert!(
        !reopened.engine_facts().expect("facts").offers_enabled,
        "the setting is in the state file, not in the process"
    );

    reopened.set_engine_offers(true).expect("turn them on");
    assert!(service.engine_facts().expect("facts").offers_enabled);
}

#[test]
fn turning_the_offers_on_leaves_the_registered_runtimes_and_the_autostart_flag_alone() {
    let temp = TempDir::new("service-engines-state");
    let registered = llama(&temp);
    let service = service_with(&temp, std::slice::from_ref(&registered));
    service.set_engine_offers(true).expect("turn them on");

    let paths = service.snapshot().paths;
    let state: PersistedState = storage::read_json_or(&paths.state).expect("the state file");
    assert_eq!(state.runtimes.len(), 1);
    assert_eq!(state.runtimes[0].id, "llama-cpp");
    assert!(
        state.autostart_enabled,
        "the other setting of the file is kept"
    );
    assert!(state.offer_newer_engines == Some(true));
}

#[test]
fn the_facts_are_made_from_the_runtimes_the_service_holds() {
    let temp = TempDir::new("service-engines-facts");
    let service = service_with(&temp, &[llama(&temp)]);
    let facts = service.engine_facts().expect("facts");
    assert_eq!(facts.builds.len(), 1);
    assert_eq!(facts.builds[0].runtime_id, "llama-cpp");
    assert_eq!(
        facts.builds[0].verification,
        Verification::Tested,
        "the pin of the recipe is the version the product installed"
    );
    assert_eq!(facts.backends.len(), BackendKind::ALL.len());
    assert!(
        facts.offers_available,
        "the product installs llama.cpp on this system, so the switch has a feed behind it"
    );
}

#[test]
fn a_service_asks_the_readers_it_was_given() {
    use crate::product::engine_facts::{Distribution, WslError, WslReader};
    struct Ubuntu;
    impl WslReader for Ubuntu {
        fn distributions(&self) -> Result<Vec<Distribution>, WslError> {
            Ok(vec![Distribution {
                name: "Ubuntu".to_owned(),
                version: 2,
            }])
        }
    }
    let temp = TempDir::new("service-engines-readers");
    let service = service_with(&temp, &[]).with_engine_sources(Sources::with(
        ProductPlatform::Windows,
        Box::new(NoFeed),
        Box::new(Ubuntu),
    ));
    let facts = service.engine_facts().expect("facts");
    let vllm = facts
        .backends
        .iter()
        .find(|backend| backend.backend == "vllm")
        .expect("vllm");
    let guided = vllm.guided.as_ref().expect("the Windows route");
    assert!(guided.steps[0].done, "{guided:?}");
}

/// The registration of `llama`, adopted through the service as the window does, so that the
/// catalog names it as well as the state file.
fn adopt(service: &ProductService, registration: RuntimeRegistration) {
    let job = service
        .inner
        .jobs
        .create("test", service.snapshot().paths.root.join("job.log"));
    service
        .run_action(ProductAction::AdoptRuntime { registration }, &job)
        .expect("adopt the runtime");
}

fn state_of(service: &ProductService) -> PersistedState {
    storage::read_json_or(&service.snapshot().paths.state).expect("the state file")
}

#[test]
fn turning_the_offers_does_not_wait_for_an_install_that_holds_the_operation_lock() {
    let temp = TempDir::new("service-engines-busy");
    let service = service_with(&temp, &[]);
    // An install holds this lock for its whole download.
    let install = service.lock_operations();

    let switch = service.clone();
    finishes("the offers switch beside an install", move || {
        switch.set_engine_offers(true).expect("turn them on");
    });

    drop(install);
    assert!(service.engine_facts().expect("facts").offers_enabled);
}

/// Runs `write` on a thread while this thread holds the state lock, and sees it finish only after
/// the lock is let go: `write` takes `state_lock` around its read and its write of the state file.
fn takes_the_state_lock(
    service: &ProductService,
    write: impl FnOnce(ProductService) + Send + 'static,
) {
    let held = service.lock_state();
    let (sender, receiver) = mpsc::channel();
    let writer = service.clone();
    let thread = std::thread::spawn(move || {
        write(writer);
        // best effort: the receiver only goes away when the test has already failed
        let _ = sender.send(());
    });
    // negative assertion: bounded observation window
    std::thread::sleep(Duration::from_millis(200));
    assert!(
        receiver.try_recv().is_err(),
        "the write finished while another writer held the state file"
    );
    drop(held);
    receiver
        .recv_timeout(PATIENCE)
        .expect("the write finishes once the state file is let go");
    thread.join().expect("the writer thread");
}

#[test]
fn every_writer_of_the_state_file_waits_for_the_state_lock() {
    let temp = TempDir::new("service-engines-lock");
    let registered = llama(&temp);
    let service = service_with(&temp, &[]);

    takes_the_state_lock(&service, |service| {
        service.set_engine_offers(true).expect("the offers");
    });
    let registration = registered.clone();
    takes_the_state_lock(&service, move |service| {
        service.upsert_registration(registration).expect("register");
    });
    adopt(&service, registered);
    takes_the_state_lock(&service, |service| {
        let job = service
            .inner
            .jobs
            .create("test", service.snapshot().paths.root.join("remove.log"));
        service
            .run_action(
                ProductAction::RemoveRuntime {
                    id: "llama-cpp".to_owned(),
                    delete_files: false,
                },
                &job,
            )
            .expect("remove the runtime");
    });
}

#[test]
fn the_other_writers_of_the_state_file_keep_the_offers_setting() {
    let temp = TempDir::new("service-engines-kept");
    let registered = llama(&temp);
    let service = service_with(&temp, &[]);
    service.set_engine_offers(true).expect("turn them on");

    service
        .upsert_registration(registered.clone())
        .expect("register");
    assert!(
        state_of(&service).offer_newer_engines == Some(true),
        "after a registration"
    );

    adopt(&service, registered);
    assert!(
        state_of(&service).offer_newer_engines == Some(true),
        "after an adoption"
    );

    let job = service.inner.jobs.create("test", temp.join("remove.log"));
    service
        .run_action(
            ProductAction::RemoveRuntime {
                id: "llama-cpp".to_owned(),
                delete_files: false,
            },
            &job,
        )
        .expect("remove the runtime");
    let state = state_of(&service);
    assert!(state.runtimes.is_empty());
    assert!(state.offer_newer_engines == Some(true), "after a removal");
}

// --- the background check of the release feed ---------------------------------------------------------

use super::engines::CHECKS_PER_HOUR;
use crate::product::engine_facts::{
    FeedAsset, FeedDocument, FeedError, ReleasesDocument, archives_document_path, document_path,
    read_archives_document, read_document,
};
use crate::testkit::wait_for;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// An hour and a day, in the milliseconds the document stamps.
const HOUR: u64 = 3_600_000;
const DAY: u64 = 24 * HOUR;
/// The moment the test's clock stands at: a fixed one, because the age is what is judged.
const NOW: u64 = 1_762_000_000_000;

/// The variant, the backend library that marks it and the release file of the GPU build the
/// recipes install on the system the test runs on: CUDA 13 on Linux (its folder as an install of
/// the former pin named it, its file as the pin names it now), Vulkan on Windows, whose recipe has
/// no CUDA file. The service reads the system's platform, so the fixture follows it.
#[cfg(not(windows))]
const GPU_BUILD: (&str, &str, &str) = (
    "cuda-13.4",
    "libggml-cuda.so",
    "ubuntu-cuda-13.5-x64.tar.gz",
);
#[cfg(windows)]
const GPU_BUILD: (&str, &str, &str) = ("vulkan", "ggml-vulkan.dll", "win-vulkan-x64.zip");

/// The document of the stable release `v0.9.0` standing for `build`, checked at `checked_ms`,
/// pinning the file of that build for [`GPU_BUILD`].
fn feed_document(build: &str, checked_ms: u64) -> FeedDocument {
    let name = format!("llama-{build}-bin-{}", GPU_BUILD.2);
    FeedDocument {
        checked_ms,
        stable_version: "v0.9.0".to_owned(),
        build: build.to_owned(),
        assets: vec![FeedAsset {
            name: name.clone(),
            sha256: "a".repeat(64),
            size: Some(163_957_335),
            url: format!("https://github.com/ggml-org/llama.cpp/releases/download/{build}/{name}"),
        }],
    }
}

/// The document the feed reads, written where the service reads it.
fn write_feed(paths: &ProductPaths, found: &FeedDocument) {
    storage::write_json_atomic(&document_path(paths), found).expect("the feed document");
}

/// The document of the release archives of the engines that publish them: no engine in it, which
/// is what a check that found nothing newer writes.
fn archives_document(checked_ms: u64) -> ReleasesDocument {
    ReleasesDocument {
        checked_ms,
        engines: BTreeMap::new(),
        refused: None,
    }
}

/// The registration of a managed GPU build ([`GPU_BUILD`]) of `version`: its folder names the
/// build and carries the backend library, which is what tells the feed which file to offer.
fn cuda_build(temp: &TempDir, version: &str) -> RuntimeRegistration {
    let (variant, library, _) = GPU_BUILD;
    let rel = format!("runtimes/llama-cpp/{version}-{variant}");
    temp.write(format!("{rel}/{library}"), b"not a library\n");
    let program = temp.write(
        format!("{rel}/llama-server"),
        b"usage: llama-server --ctx-size N\n",
    );
    RuntimeRegistration {
        id: "llama-cpp".to_owned(),
        backend: BackendKind::LlamaCpp.as_str().to_owned(),
        label: format!("llama.cpp {} ({version})", GPU_BUILD.0),
        version: version.to_owned(),
        program,
        runtime_dir: Some(temp.join(rel)),
        ownership: RuntimeOwnership::Managed,
        source: None,
        integrity: None,
        previous: Vec::new(),
    }
}

/// A service on a fresh data root, with the offers set as `enabled` and the release check answered
/// by `check`: no test of this file asks GitHub, and the writing of the document, the slot and the
/// log line stay the service's own work.
fn feed_service(
    temp: &TempDir,
    runtimes: &[RuntimeRegistration],
    enabled: bool,
    check: impl Fn() -> Result<FeedDocument, FeedError> + Send + Sync + 'static,
) -> ProductService {
    let paths = ProductPaths::from_root(temp.join("app"));
    storage::ensure_private_layout(&paths).expect("the layout");
    storage::write_json_atomic(
        &paths.state,
        &PersistedState {
            runtimes: runtimes.to_vec(),
            autostart_enabled: false,
            offer_newer_engines: Some(enabled),
        },
    )
    .expect("the state file");
    // The document of the release archives: the feed of the engines that publish them answers from
    // it, and its age is judged beside the age of the llama.cpp document.
    storage::write_json_atomic(&archives_document_path(&paths), &archives_document(NOW))
        .expect("the archives document");
    ProductService::open(paths, "unused-control-binary".into())
        .expect("a service")
        .with_release_clock(|| NOW)
        .with_release_check(check)
        .with_archives_check(|| Ok(archives_document(NOW)))
}

/// The file a refused check leaves.
fn release_log(temp: &TempDir) -> PathBuf {
    temp.join("app/logs/engine-releases.log")
}

/// A runner that counts its runs and answers with `found`.
fn counting(
    runs: &Arc<AtomicUsize>,
    found: FeedDocument,
) -> impl Fn() -> Result<FeedDocument, FeedError> + Send + Sync + 'static {
    let runs = Arc::clone(runs);
    move || {
        runs.fetch_add(1, Ordering::AcqRel);
        Ok(found.clone())
    }
}

/// The count of the checks this service started, once every thread it started has finished: a join,
/// never a sleep, so a check that ran is counted and a check that did not run cannot appear later.
fn counted(service: &ProductService, runs: &Arc<AtomicUsize>) -> usize {
    service.wait_release_check();
    runs.load(Ordering::Acquire)
}

/// Waits until the injected runner has been reached `wanted` times. `PATIENCE` is a ceiling that
/// costs nothing on a passing run. It does **not** join: a gated runner is held by the test, and
/// joining before the release would wait for the release itself.
fn started(runs: &Arc<AtomicUsize>, wanted: usize) -> usize {
    wait_for("the injected check to run", PATIENCE, move || {
        (runs.load(Ordering::Acquire) >= wanted).then_some(runs.load(Ordering::Acquire))
    })
}

#[test]
fn a_facts_read_starts_no_check_and_answers_from_the_document() {
    let temp = TempDir::new("service-feed-fresh");
    let runs = Arc::new(AtomicUsize::new(0));
    let paths = ProductPaths::from_root(temp.join("app"));
    write_feed(&paths, &feed_document("b99000", NOW - HOUR));
    let service = feed_service(
        &temp,
        std::slice::from_ref(&cuda_build(&temp, "b11960")),
        true,
        counting(&runs, feed_document("b14000", NOW)),
    );
    let facts = service.engine_facts().expect("facts");
    assert!(facts.offers_available, "a feed is there to offer from");
    assert_eq!(
        facts.builds[0]
            .newer
            .as_ref()
            .expect("the offer the document names")
            .version,
        "b99000"
    );
    assert_eq!(
        counted(&service, &runs),
        0,
        "a read asks GitHub nothing: a check is asked for"
    );
    assert_eq!(
        facts.feed.checked_ms,
        Some(NOW - HOUR),
        "and it says when the document it answered from was written"
    );
    assert!(!facts.feed.checking, "with no check running");
}

#[test]
fn a_request_starts_one_check_whose_answer_the_next_read_shows() {
    let temp = TempDir::new("service-feed-stale");
    let runs = Arc::new(AtomicUsize::new(0));
    let (release, gate) = std::sync::mpsc::channel::<()>();
    let gate = Arc::new(Mutex::new(gate));
    let counter = Arc::clone(&runs);
    let waiting = Arc::clone(&gate);
    let paths = ProductPaths::from_root(temp.join("app"));
    write_feed(&paths, &feed_document("b99000", NOW - DAY - HOUR));
    let service = feed_service(
        &temp,
        std::slice::from_ref(&cuda_build(&temp, "b11960")),
        true,
        move || {
            let first = counter.fetch_add(1, Ordering::AcqRel) == 0;
            if first {
                // The check is held by the test, with its own deadline: the request that started
                // it is answered at once, and the facts read from the file that is there.
                waiting
                    .lock_recover()
                    .recv_timeout(PATIENCE)
                    .expect("the test releases the check");
            }
            Ok(feed_document("b14000", NOW))
        },
    );
    service.request_release_check();
    assert_eq!(started(&runs, 1), 1, "the request started one check");
    let facts = service
        .engine_facts()
        .expect("the facts answer while a check runs");
    assert!(facts.feed.checking, "and say that a check is running");
    assert_eq!(
        facts.builds[0]
            .newer
            .as_ref()
            .expect("the offer of the round that was kept")
            .version,
        "b99000",
        "the read answers from the file it had, at once"
    );
    release.send(()).expect("release the check");
    service.wait_release_check();
    assert_eq!(
        read_document(&document_path(&paths))
            .expect("the document of the new check")
            .build,
        "b14000",
        "the check wrote its answer where the feed reads it"
    );
    assert_eq!(
        service.engine_facts().expect("facts").builds[0]
            .newer
            .as_ref()
            .expect("the offer the new round wrote")
            .version,
        "b14000"
    );
    assert_eq!(
        counted(&service, &runs),
        1,
        "and nothing asked for a second check"
    );
}

#[test]
fn a_request_starts_no_check_while_the_switch_is_off() {
    let temp = TempDir::new("service-feed-off");
    let runs = Arc::new(AtomicUsize::new(0));
    let paths = ProductPaths::from_root(temp.join("app"));
    write_feed(&paths, &feed_document("b99000", NOW - DAY - HOUR));
    let service = feed_service(
        &temp,
        &[],
        false,
        counting(&runs, feed_document("b14000", NOW)),
    );
    let facts = service.engine_facts().expect("facts");
    assert!(!facts.offers_enabled, "the switch is the person\u{2019}s");
    assert!(
        facts.builds.is_empty(),
        "with the switch off no build is read for an offer"
    );
    service.request_release_check();
    assert_eq!(
        counted(&service, &runs),
        0,
        "nothing is asked of the network while the switch is off, however old the document"
    );
}

#[test]
fn turning_the_offers_on_starts_a_check() {
    let temp = TempDir::new("service-feed-switch-on");
    let runs = Arc::new(AtomicUsize::new(0));
    let service = feed_service(
        &temp,
        std::slice::from_ref(&cuda_build(&temp, "b11960")),
        false,
        counting(&runs, feed_document("b14000", NOW)),
    );
    assert_eq!(
        counted(&service, &runs),
        0,
        "the facts read of a closed switch asks nothing"
    );
    service.set_engine_offers(true).expect("turn them on");
    started(&runs, 1);
    service.wait_release_check();
    assert_eq!(
        runs.load(Ordering::Acquire),
        1,
        "the switch starts the check itself"
    );
}

#[test]
fn on_a_fresh_root_the_switch_is_offered_and_turning_it_on_starts_one_check() {
    // The loop the window depends on: with no document at all the switch is still offered, and
    // turning it on is what makes the first check.
    let temp = TempDir::new("service-feed-first-check");
    let runs = Arc::new(AtomicUsize::new(0));
    let service = feed_service(
        &temp,
        std::slice::from_ref(&cuda_build(&temp, "b11960")),
        false,
        counting(&runs, feed_document("b14000", NOW)),
    );
    let facts = service.engine_facts().expect("facts");
    assert!(!facts.offers_enabled, "off until the person turns it on");
    assert!(
        facts.offers_available,
        "this product installs llama.cpp, so the switch has a feed behind it"
    );
    assert!(
        facts.builds[0].newer.is_none(),
        "and there is nothing to offer before the first check answered"
    );
    assert_eq!(
        counted(&service, &runs),
        0,
        "the closed switch asked nothing"
    );
    service.set_engine_offers(true).expect("turn them on");
    started(&runs, 1);
    service.wait_release_check();
    assert_eq!(
        runs.load(Ordering::Acquire),
        1,
        "the switch's own check ran"
    );
    assert_eq!(
        service.engine_facts().expect("facts").builds[0]
            .newer
            .as_ref()
            .expect("the first offer the switch can show")
            .version,
        "b14000"
    );
}

#[test]
fn requests_while_a_check_runs_do_not_stack() {
    let temp = TempDir::new("service-feed-one");
    let runs = Arc::new(AtomicUsize::new(0));
    let (release, gate) = std::sync::mpsc::channel::<()>();
    let gate = Arc::new(Mutex::new(gate));
    let counter = Arc::clone(&runs);
    let waiting = Arc::clone(&gate);
    let paths = ProductPaths::from_root(temp.join("app"));
    write_feed(&paths, &feed_document("b99000", NOW - DAY - HOUR));
    let service = feed_service(&temp, &[], true, move || {
        let runs = counter.fetch_add(1, Ordering::AcqRel);
        if runs == 0 {
            // The first check waits for the test, with its own deadline: a slot that let a second
            // check start is seen as a second run, and a hang is a failed test, not a wedged one.
            waiting
                .lock_recover()
                .recv_timeout(PATIENCE)
                .expect("the test releases the check");
        }
        // The age of the document is not what this test judges: it judges how many checks a burst
        // of requests starts.
        Ok(feed_document("b14000", 1))
    });
    service.request_release_check();
    started(&runs, 1);
    for _ in 0..8 {
        service.request_release_check();
    }
    assert_eq!(
        runs.load(Ordering::Acquire),
        1,
        "nine requests, one check: the running one holds the slot"
    );
    assert!(
        service.inner.release.pending.load(Ordering::Acquire),
        "and one request is remembered behind it"
    );
    release.send(()).expect("release the check");
    started(&runs, 2);
    assert!(
        service.release_check_idle(PATIENCE),
        "the check that waited ran and ended"
    );
    assert_eq!(
        runs.load(Ordering::Acquire),
        2,
        "nine requests were two checks, and nothing is left to run"
    );
}

#[test]
fn a_refused_check_keeps_the_document_and_leaves_one_line_of_log() {
    let temp = TempDir::new("service-feed-refused");
    let runs = Arc::new(AtomicUsize::new(0));
    let paths = ProductPaths::from_root(temp.join("app"));
    write_feed(&paths, &feed_document("b99000", NOW - DAY - HOUR));
    let counter = Arc::clone(&runs);
    let service = feed_service(
        &temp,
        std::slice::from_ref(&cuda_build(&temp, "b11960")),
        true,
        move || {
            counter.fetch_add(1, Ordering::AcqRel);
            Err(FeedError::OffEndpoint {
                target: "example.com/releases/latest".to_owned(),
            })
        },
    );
    service.request_release_check();
    started(&runs, 1);
    let facts = service
        .engine_facts()
        .expect("the facts answer despite the check");
    assert_eq!(
        facts.builds[0]
            .newer
            .as_ref()
            .expect("the offer the last round proved")
            .version,
        "b99000"
    );
    started(&runs, 1);
    service.wait_release_check();
    let log = release_log(&temp);
    let words = std::fs::read_to_string(&log).expect("the one line of the refusal");
    assert_eq!(words.lines().count(), 1, "{words}");
    assert!(words.contains("example.com"), "{words}");
    assert_eq!(
        read_document(&document_path(&paths))
            .expect("the document of the round before")
            .build,
        "b99000",
        "a refusal changes nothing the feed reads"
    );
    let facts = service.engine_facts().expect("facts");
    assert!(
        facts
            .feed
            .refused
            .as_deref()
            .is_some_and(|words| words.contains("example.com")),
        "the facts say what the last check refused with: {:?}",
        facts.feed.refused
    );
    assert_eq!(
        facts.feed.checked_ms,
        Some(NOW - DAY - HOUR),
        "and when the document it kept was written"
    );
}

#[test]
fn a_check_that_panics_leaves_the_slot_free() {
    let temp = TempDir::new("service-feed-panic");
    let runs = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&runs);
    let paths = ProductPaths::from_root(temp.join("app"));
    write_feed(&paths, &feed_document("b99000", NOW - DAY - HOUR));
    let service = feed_service(&temp, &[], true, move || {
        if counter.fetch_add(1, Ordering::AcqRel) == 0 {
            // The check dies on its own thread. Its guard runs on the way out, so the slot must
            // not stay named for a thread that is gone: no later read may be blocked by it.
            panic!("the first check dies");
        }
        Ok(feed_document("b14000", NOW))
    });
    service.request_release_check();
    started(&runs, 1);
    assert_eq!(
        runs.load(Ordering::Acquire),
        1,
        "the first check ran and died"
    );
    // The thread is gone with its panic, and what is under test is the **slot** it left: it must be
    // emptied by the thread's guard, on the way out. Joining here would empty the slot by hand and
    // hide the fault, so the test waits for the slot to free itself, with `PATIENCE` as its ceiling.
    wait_for(
        "the dead check's slot to be freed by its guard",
        PATIENCE,
        || {
            matches!(
                *service.inner.release.slot.lock_recover(),
                ReleaseSlot::Idle
            )
            .then_some(ReleaseSlot::Idle)
        },
    );
    service.request_release_check();
    started(&runs, 2);
    assert!(service.release_check_idle(PATIENCE));
    assert_eq!(
        runs.load(Ordering::Acquire),
        2,
        "a later request asks again"
    );
    assert_eq!(
        read_document(&document_path(&paths))
            .expect("the document")
            .build,
        "b14000",
        "and the round after it writes what it found"
    );
}

#[test]
fn a_check_writes_the_document_of_the_release_archives_where_the_feed_reads_it() {
    let temp = TempDir::new("service-archives-check");
    let runs = Arc::new(AtomicUsize::new(0));
    let paths = ProductPaths::from_root(temp.join("app"));
    write_feed(&paths, &feed_document("b99000", NOW - DAY - HOUR));
    let service = feed_service(
        &temp,
        &[],
        true,
        counting(&runs, feed_document("b14000", NOW)),
    )
    .with_archives_check(|| {
        Ok(ReleasesDocument {
            checked_ms: NOW,
            engines: BTreeMap::new(),
            refused: None,
        })
    });
    service.request_release_check();
    service.wait_release_check();
    let document = read_archives_document(&archives_document_path(&paths)).expect("the document");
    assert_eq!(
        document.checked_ms, NOW,
        "the check of the release archives wrote what it found"
    );
}

#[test]
fn a_refusal_of_the_release_archives_leaves_the_answer_of_llama_cpp_where_it_is() {
    let temp = TempDir::new("service-archives-refused");
    let runs = Arc::new(AtomicUsize::new(0));
    let paths = ProductPaths::from_root(temp.join("app"));
    write_feed(&paths, &feed_document("b99000", NOW - DAY - HOUR));
    let service = feed_service(
        &temp,
        &[],
        true,
        counting(&runs, feed_document("b14000", NOW)),
    )
    .with_archives_check(|| {
        Err(FeedError::OffEndpoint {
            target: "example.com/releases".to_owned(),
        })
    });
    service.request_release_check();
    service.wait_release_check();
    assert_eq!(
        read_document(&document_path(&paths))
            .expect("the document of llama.cpp")
            .build,
        "b14000",
        "the refusal of one feed does not take the answer of the other with it"
    );
    let log = temp.join("app/logs/engine-archives.log");
    let words = std::fs::read_to_string(&log).expect("the one line of the refusal");
    assert_eq!(words.lines().count(), 1, "{words}");
    assert!(words.contains("example.com"), "{words}");
}

#[test]
fn the_hour_bounds_the_checks_and_the_facts_say_when_the_next_may_start() {
    let temp = TempDir::new("service-feed-budget");
    let runs = Arc::new(AtomicUsize::new(0));
    let service = feed_service(
        &temp,
        &[],
        true,
        counting(&runs, feed_document("b14000", NOW)),
    );
    for _ in 0..CHECKS_PER_HOUR {
        service.request_release_check();
        assert!(service.release_check_idle(PATIENCE));
    }
    assert_eq!(
        runs.load(Ordering::Acquire),
        CHECKS_PER_HOUR,
        "this hour's share of checks ran"
    );
    service.request_release_check();
    assert_eq!(
        runs.load(Ordering::Acquire),
        CHECKS_PER_HOUR,
        "and one more is not started"
    );
    let facts = service.engine_facts().expect("facts");
    assert_eq!(
        facts.feed.retry_at_ms,
        Some(NOW + HOUR),
        "the facts say when the next check may start"
    );
}

#[test]
fn waiting_for_a_check_ends_with_it_and_not_before() {
    let temp = TempDir::new("service-feed-wait");
    let runs = Arc::new(AtomicUsize::new(0));
    let (release, gate) = std::sync::mpsc::channel::<()>();
    let gate = Arc::new(Mutex::new(gate));
    let counter = Arc::clone(&runs);
    let waiting = Arc::clone(&gate);
    let service = feed_service(&temp, &[], true, move || {
        if counter.fetch_add(1, Ordering::AcqRel) == 0 {
            waiting
                .lock_recover()
                .recv_timeout(PATIENCE)
                .expect("the test releases the check");
        }
        Ok(feed_document("b14000", NOW))
    });
    service.request_release_check();
    started(&runs, 1);
    assert!(
        !service.release_check_idle(Duration::from_millis(200)),
        "a check that is held is not waited out"
    );
    release.send(()).expect("release the check");
    assert!(
        service.release_check_idle(PATIENCE),
        "and the wait ends with it"
    );
}
