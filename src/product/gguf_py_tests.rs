//! The pinned fetch of gguf-py against a loopback server with a table of the test's own: a whole
//! package is published, a file that is not the pinned one publishes nothing and names itself, a
//! package in place costs no request, and a changed file has the package fetched again.

use super::archive::{ToolLog, digest_of};
use super::fetch::range_server_tests::{Behavior, RangeServer};
use super::gguf_py::{GgufPyError, Pinned, Source, ensure_from};
use super::jobs::{JobHandle, JobStore};
use super::paths::ProductPaths;
use crate::testkit::TempDir;
use std::path::PathBuf;

/// What the server serves for every path.
const BODY: &[u8] = b"# a module of the package\n";

const COMMIT: &str = "0123456789abcdef";

fn sha256_of(bytes: &[u8]) -> &'static str {
    let found = digest_of(bytes, || false).unwrap().unwrap();
    Box::leak(found.into_boxed_str())
}

/// Two files of [`BODY`]; with `wrong`, a third whose pin is other bytes.
fn table(wrong: bool) -> Vec<Pinned> {
    let body = sha256_of(BODY);
    let len = BODY.len() as u64;
    let mut files = vec![
        Pinned {
            path: "LICENSE",
            bytes: len,
            sha256: body,
        },
        Pinned {
            path: "gguf/__init__.py",
            bytes: len,
            sha256: body,
        },
    ];
    if wrong {
        files.push(Pinned {
            path: "gguf/constants.py",
            bytes: len,
            sha256: sha256_of(b"other bytes"),
        });
    }
    files
}

struct Fixture {
    temp: TempDir,
    paths: ProductPaths,
    server: RangeServer,
    job: JobHandle,
}

impl Fixture {
    fn new(label: &str) -> Self {
        let temp = TempDir::new(label);
        let paths = ProductPaths::from_root(temp.join("app"));
        let job = JobStore::default().create("prepare", temp.join("job.log"));
        let server = RangeServer::start(BODY, vec![Behavior::Serve { cut: None }]);
        Self {
            temp,
            paths,
            server,
            job,
        }
    }

    fn ensure(&self, files: &[Pinned]) -> Result<PathBuf, GgufPyError> {
        let base = format!("http://127.0.0.1:{}", self.server.port);
        let source = Source {
            base: &base,
            commit: COMMIT,
            files,
        };
        let log = ToolLog::open(&self.job).unwrap();
        ensure_from(&source, &self.paths, &self.job, Some(&log))
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.temp.join("job.log")).unwrap()
    }
}

#[test]
fn the_files_of_the_pinned_commit_are_published_as_one_folder() {
    let fixture = Fixture::new("gguf-py-whole");
    let files = table(false);

    let folder = fixture.ensure(&files).unwrap();

    let wanted = fixture.paths.root.join("support/gguf-py-0123456/gguf-py");
    assert_eq!(folder, wanted);
    for pinned in &files {
        assert_eq!(std::fs::read(folder.join(pinned.path)).unwrap(), BODY);
    }
    let asked = fixture.server.requests();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert!(asked[0].starts_with("GET /0123456789abcdef/gguf-py/LICENSE "));
    assert!(asked[1].starts_with("GET /0123456789abcdef/gguf-py/gguf/__init__.py "));
    // No record of a partial is left beside a file, and the stage is gone.
    assert_eq!(std::fs::read_dir(folder.join("gguf")).unwrap().count(), 1);
    assert_eq!(
        std::fs::read_dir(&fixture.paths.staging).unwrap().count(),
        0
    );
    assert!(
        fixture
            .log()
            .contains("Fetching llama.cpp's gguf-py 0123456 (2 files)")
    );
}

#[test]
fn a_file_that_is_not_the_pinned_one_names_itself_and_nothing_is_published() {
    let fixture = Fixture::new("gguf-py-wrong");

    let error = fixture.ensure(&table(true)).unwrap_err();

    assert!(
        matches!(&error, GgufPyError::Mismatch { file, .. } if file == "gguf/constants.py"),
        "{error}"
    );
    let words = error.to_string();
    assert!(words.contains(sha256_of(BODY)) && words.contains(sha256_of(b"other bytes")));
    assert!(!fixture.paths.root.join("support").exists());
    assert_eq!(
        std::fs::read_dir(&fixture.paths.staging).unwrap().count(),
        0
    );
}

#[test]
fn a_package_in_place_is_used_without_a_request_and_a_changed_file_is_fetched_again() {
    let fixture = Fixture::new("gguf-py-again");
    let files = table(false);
    let folder = fixture.ensure(&files).unwrap();
    assert_eq!(fixture.server.requests().len(), 2);

    assert_eq!(fixture.ensure(&files).unwrap(), folder);
    assert_eq!(fixture.server.requests().len(), 2, "no request");
    assert!(fixture.log().contains("is in place"));

    std::fs::write(folder.join("gguf/__init__.py"), b"changed").unwrap();
    assert_eq!(fixture.ensure(&files).unwrap(), folder);
    assert_eq!(fixture.server.requests().len(), 4);
    assert_eq!(
        std::fs::read(folder.join("gguf/__init__.py")).unwrap(),
        BODY
    );
}

#[test]
fn a_server_that_refuses_names_the_url() {
    let fixture = Fixture::new("gguf-py-refused");
    let base = format!("http://127.0.0.1:{}", fixture.server.port);
    drop(fixture.server);
    let source = Source {
        base: &base,
        commit: COMMIT,
        files: &table(false),
    };
    let log = ToolLog::open(&fixture.job).unwrap();

    let error = ensure_from(&source, &fixture.paths, &fixture.job, Some(&log)).unwrap_err();

    let words = error.to_string();
    assert!(
        words.contains(&format!("{base}/{COMMIT}/gguf-py/LICENSE")),
        "{words}"
    );
    assert!(!fixture.paths.root.join("support").exists());
}
