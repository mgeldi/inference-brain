//! An install that does not end in a published runtime leaves no `runtimes/<id>` directory behind
//! (it was made at the start of the install and stayed, empty, after a failure or a cancel), and one
//! that ends well has it with the version in it. Strata's two archives stand in for any plan.
#![cfg(unix)]

use super::multi_archive_tests::{Fixture, Release, names};
use crate::product::archive::LoopbackHttp;
use crate::product::archive::strata_layout_tests::{ENGINE_BROKEN, ENGINE_OK, engine_members};
use crate::product::fetch::range_server_tests::Behavior;
use crate::testkit::{PATIENCE, wait_until};

#[test]
fn an_install_that_succeeds_has_the_directory_with_the_version_in_it() {
    let fixture = Fixture::new();
    let release = Release::new("one");

    fixture.install(&release.plan("0.2.9")).unwrap();

    assert_eq!(
        names(&fixture.paths.runtimes.join("strata")),
        ["0.2.9".to_string()]
    );
}

#[test]
fn a_bad_digest_leaves_no_directory_of_the_runtime() {
    let fixture = Fixture::new();
    let mut release = Release::new("one");
    release.digests[1] = "0".repeat(64);

    fixture.install(&release.plan("0.2.9")).unwrap_err();

    assert!(!fixture.paths.runtimes.join("strata").exists());
    assert!(
        fixture.paths.runtimes.is_dir(),
        "the runtimes folder itself stays"
    );
}

#[test]
fn a_failed_check_leaves_no_directory_of_the_runtime() {
    let fixture = Fixture::new();
    let release = Release::of(
        engine_members(ENGINE_BROKEN),
        "one",
        Behavior::Serve { cut: None },
    );

    fixture.install(&release.plan("0.2.9")).unwrap_err();

    assert!(!fixture.paths.runtimes.join("strata").exists());
}

#[test]
fn a_cancel_leaves_no_directory_of_the_runtime() {
    let fixture = Fixture::new();
    let release = Release::of(
        engine_members(ENGINE_OK),
        "one",
        Behavior::Gated { first: 16 },
    );
    let (service, plan, job) = (
        fixture.service.clone(),
        release.plan("0.2.9"),
        fixture.job(),
    );
    let cancel = job.clone();
    let installing = std::thread::spawn(move || {
        let _loopback = LoopbackHttp::allow();
        service.install_runtime(&service.binding(), &plan, &job)
    });
    wait_until("the second archive to be asked for", PATIENCE, || {
        !release.engine.requests().is_empty()
    });

    fixture.service.cancel_job(cancel.id()).unwrap();
    release.engine.release();
    let error = installing.join().unwrap().unwrap_err();

    assert!(error.is_cancelled(), "{error:?}");
    assert!(!fixture.paths.runtimes.join("strata").exists());
}

#[test]
fn a_failed_install_keeps_the_directory_of_a_version_that_is_installed() {
    let fixture = Fixture::new();
    fixture.install(&Release::new("one").plan("0.2.8")).unwrap();
    let mut release = Release::new("two");
    release.digests[1] = "0".repeat(64);

    fixture.install(&release.plan("0.2.9")).unwrap_err();

    assert_eq!(
        names(&fixture.paths.runtimes.join("strata")),
        ["0.2.8".to_string()]
    );
}
