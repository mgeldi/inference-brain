//! The daemon's start log is not in the diagnostic package. It is the daemon's standard error from
//! its first moments, and the parser's report of a catalog it could not read quotes the line it
//! choked on, which is where a key pasted without its quotes sits: the package never quotes a
//! configuration error (`docs/operation.md`, "What is redacted"). The test writes the real report of
//! the real loader into the start log, in the folder the logs are taken from.
use super::diagnostics_tests::{Asked, Fixture, names, part, whole};
use crate::config::Config;
use crate::daemon_launch::last_words;
use crate::daemon_launch::start_log::{FILE_NAME, KEPT_NAME};

const SECRET: &str = "abc_SECRETVALUE_123";

/// What `ib daemon` prints for a catalog with a pasted key on one line: `error: ` and the loader's
/// report.
fn the_daemons_words(fixture: &Fixture) -> String {
    let catalog = fixture.tmp.write(
        "bad/catalog.toml",
        format!("[settings]\ndefault_model = \"m\"\nhf_note = {SECRET}\n"),
    );
    let report = Config::load(&catalog).unwrap_err().to_string();
    assert!(
        report.contains(SECRET),
        "the loader's report quotes the line, which is the case this test is about: {report}"
    );
    format!("error: {report}\n")
}

#[test]
fn a_catalog_line_quoted_in_the_start_log_does_not_reach_the_package() {
    let fixture = Fixture::new("start-log-excluded");
    let words = the_daemons_words(&fixture);
    fixture
        .tmp
        .write(format!("app/logs/{FILE_NAME}"), words.as_bytes());
    fixture
        .tmp
        .write(format!("app/logs/{KEPT_NAME}"), words.as_bytes());
    fixture
        .tmp
        .write("app/logs/nested/daemon-start.log", words.as_bytes());
    fixture.tmp.write(
        format!("app/logs/{}", last_words::FILE_NAME),
        words.as_bytes(),
    );
    fixture
        .tmp
        .write("app/logs/model.log", b"a line a backend wrote\n".as_slice());

    let (_, bytes) = fixture.package(Asked::LOGS, "out");

    let listed = names(&bytes);
    assert!(
        listed.contains("logs/model.log"),
        "the other logs stay: {listed:?}"
    );
    for name in [
        FILE_NAME,
        KEPT_NAME,
        "nested/daemon-start.log",
        last_words::FILE_NAME,
    ] {
        assert!(
            !listed.contains(&format!("logs/{name}")),
            "{name} is in the package: {listed:?}"
        );
    }
    assert!(
        !whole(&bytes).contains(SECRET),
        "the pasted value is in the package"
    );
    assert!(
        !String::from_utf8_lossy(&bytes).contains(SECRET),
        "the pasted value is in the archive bytes"
    );
    assert_eq!(
        part(&bytes, "logs/model.log").trim_end(),
        "a line a backend wrote"
    );
}
