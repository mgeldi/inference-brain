#![allow(clippy::unwrap_used, clippy::expect_used)] // a failed unwrap is the test failing
//! The release feed of the Engines screen asks GitHub nothing from a test process of any kind.
//!
//! A test binary under `tests/` links the library as it ships, so the build flag that guards the
//! library's own unit tests (`cfg(test)`) is not set here. What the library can read for itself is
//! where its executable sits: a Cargo test binary, in a `deps` directory beside its profile's
//! `.fingerprint` (`platform::paths::is_test_process`), and that is the guard the check's runner
//! uses. This binary opens a product service on a data root of its own, turns the offers switch on
//! and reads the Engines facts: the facts say the switch has a feed behind it, and the data root
//! stays as the open left it — no `feeds` directory, because no check ran, no document was written
//! and not even the one line a refusal leaves was logged.
//!
//! `src/product/service/engines_tests.rs` pins the same rule from the unit-test build, where
//! `cfg(test)` is enough on its own; this is the half of it that a build flag cannot see. The data
//! root is a `TempDir`, so a regression of the guard writes there and not into the person's places.

mod common;

use common::tempdir::TempDir;
use inference_brain::product::{ProductPaths, ProductService};

#[test]
fn a_test_process_of_any_kind_asks_github_nothing() {
    let temp = TempDir::new("release-feed-guard");
    let paths = ProductPaths::from_root(temp.join("app"));
    let service = ProductService::open(paths.clone(), "unused-control-binary".into())
        .expect("a service on a data root of the test's own");

    service
        .set_engine_offers(true)
        .expect("the switch is the person's to turn on");
    let facts = service.engine_facts().expect("the facts answer");

    assert!(facts.offers_enabled, "the switch is on");
    // The recipes install llama.cpp on Linux and Windows on x86-64; elsewhere the switch has
    // nothing behind it.
    let installs_here = cfg!(all(
        target_arch = "x86_64",
        any(target_os = "linux", target_os = "windows")
    ));
    assert_eq!(
        facts.offers_available, installs_here,
        "where the product installs llama.cpp, the switch has a feed behind it"
    );
    assert!(
        facts.builds.is_empty(),
        "nothing is registered here, so there is nothing to offer over"
    );

    // The runner refused this process: no answer written, and not even a refusal logged. A test
    // binary under `tests/` has no door to join the service's check thread, so this is a bounded
    // observation window: with the guard in place the thread never starts and nothing is written at
    // all; without it, a check that was refused — which is what a test process reaches, the runner
    // asks its endpoint and answers in milliseconds on a refused connection — leaves its line in
    // `logs/` and, of a success, its document in `feeds/`, both inside this window.
    // negative assertion: bounded observation window
    std::thread::sleep(std::time::Duration::from_millis(1000));
    assert!(
        !paths.feeds.exists(),
        "no `feeds` directory: the check asked nothing, so it wrote nothing ({})",
        paths.feeds.display()
    );
    let document = paths.feeds.join("llama-cpp.json");
    assert!(
        !document.exists(),
        "no feed document at {}",
        document.display()
    );
    let log = paths.logs.join("engine-releases.log");
    assert!(
        !log.exists(),
        "no line of a refused check at {}: a test process is refused before a request, \
         not after one fails",
        log.display()
    );
}
