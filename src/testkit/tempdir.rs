//! A temporary directory that goes away with the test, however the test ends.
//!
//! This file depends on `std` and `tempfile` only, so integration tests may include it with
//! `#[path = "../src/testkit/tempdir.rs"]`, as they do `test_ports.rs`.

use std::fs;
use std::path::{Path, PathBuf};

/// The repository's `target/` directory, created if missing: the disk-backed base for
/// `TempDir::new_in` when the code under test refuses tmpfs (`TMPDIR` may be one).
pub(crate) fn target_dir() -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
    fs::create_dir_all(&dir).expect("create the target directory");
    dir
}

/// A directory under the system temporary directory (`TMPDIR` on Unix) with a random name,
/// removed with everything in it when the value is dropped, on a panic as well.
///
/// The directory lives exactly as long as this value. A path copied out of it
/// (`path().to_path_buf()`, `join(..)`) does not keep it alive, so a helper that creates a
/// `TempDir` and returns only a path hands back a directory that is already gone. Return the
/// `TempDir` itself, or keep it in the test until the end.
#[derive(Debug)]
pub(crate) struct TempDir {
    inner: tempfile::TempDir,
}

impl TempDir {
    /// A new empty directory named `{label}-{random}`. The label says which test owns it and
    /// must not contain a path separator (`/` or a backslash); it panics if it does.
    pub(crate) fn new(label: &str) -> Self {
        Self::build(label, None)
    }

    /// Like `new`, below `base` instead of the system temporary directory. For code under test
    /// that refuses a tmpfs location, which `TMPDIR` may be: pass a directory on disk, such as
    /// the repository's `target/`. `base` must exist; only the new directory is removed.
    pub(crate) fn new_in(base: &Path, label: &str) -> Self {
        Self::build(label, Some(base))
    }

    fn build(label: &str, base: Option<&Path>) -> Self {
        assert!(
            !label.contains(['/', '\\']),
            "a TempDir label names a directory, not a path: {label:?}"
        );
        let prefix = format!("{label}-");
        let mut builder = tempfile::Builder::new();
        builder.prefix(&prefix);
        let inner = match base {
            Some(base) => builder.tempdir_in(base),
            None => builder.tempdir(),
        }
        .expect("create a temporary test directory");
        Self { inner }
    }

    pub(crate) fn path(&self) -> &Path {
        self.inner.path()
    }

    /// `rel` below the directory. Creates nothing.
    pub(crate) fn join(&self, rel: impl AsRef<Path>) -> PathBuf {
        self.path().join(rel)
    }

    /// Writes `bytes` to `rel` below the directory, creating missing parent directories, and
    /// returns the file's path.
    pub(crate) fn write(&self, rel: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> PathBuf {
        let path = self.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create the parent directories of a test file");
        }
        fs::write(&path, bytes).expect("write a test file");
        path
    }
}
