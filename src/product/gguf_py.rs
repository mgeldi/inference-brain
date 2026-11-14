//! llama.cpp's `gguf-py`, the Python package Strata's preparation tools import (`iq_pack.py
//! --compat-bf16` dequantizes with it), fetched pinned and file by file into the data folder. No
//! Strata release archive carries it, and upstream's own setup downloads a whole llama.cpp source
//! archive with no digest, whose bytes GitHub does not promise to keep. The product instead takes
//! the eleven files of one llama.cpp commit from raw.githubusercontent.com (the bytes of the Git
//! blobs), holds each to the size and SHA-256 written below, and publishes them as one folder,
//! `<root>/support/gguf-py-<commit>/gguf-py`, with the package's MIT `LICENSE` inside it.
//!
//! Start at [`ensure`]. What it keeps: a folder whose files all match and which holds nothing else
//! (no extra file, directory or link, such as a `__pycache__` or a module Python would import
//! beside the package) is used as it is, with no request; one that does not is replaced. The files are staged below `ProductPaths::staging`
//! (below the same root, so the move is a rename) and the folder is renamed into place only when
//! every file matched: a file of another size or digest stops the fetch with its name and both
//! digests, and nothing is published. One setup runs at a time, so two fetches never race; a
//! second one would fail at the rename, and the next try finds the folder in place. Every
//! platform.

use super::Cancelled;
use super::archive::{ToolLog, digest_of};
use super::fetch::{self, FetchError, Terms};
use super::jobs::JobHandle;
use super::paths::ProductPaths;
use super::types::JobStage;
use std::path::{Path, PathBuf};

/// The llama.cpp commit the files are taken from.
const COMMIT: &str = "3cf03257f219afbe7334045ff7c6a06ac68c627d";

/// Where the files of a commit are: `<BASE>/<commit>/gguf-py/<path>`.
const BASE: &str = "https://raw.githubusercontent.com/ggml-org/llama.cpp";

/// One file of the package: its path below `gguf-py/`, its size and its SHA-256.
#[derive(Clone, Copy, Debug)]
pub(super) struct Pinned {
    pub(super) path: &'static str,
    pub(super) bytes: u64,
    pub(super) sha256: &'static str,
}

/// The package at [`COMMIT`]: `gguf/__init__.py` imports the nine modules, so none can be left
/// out; the shim `gguf.py`, `py.typed`, the scripts and the tests are not needed.
const FILES: [Pinned; 11] = [
    pin(
        "LICENSE",
        1072,
        "ef78c7e6659e34c798194f0d344e807c722de70cbca1359ef54772661e11ca38",
    ),
    pin(
        "gguf/__init__.py",
        219,
        "3ccfc0104cd7ea88c6028743b7bf3f2c89b5f474425de03a217a6072320d7c2f",
    ),
    pin(
        "gguf/constants.py",
        233_683,
        "df0078c283a48061260ca4b3f35df36611230c3e7c2ac271bb8a11d2632839ba",
    ),
    pin(
        "gguf/gguf_reader.py",
        16_321,
        "d0ea743200e19d7ef0a4c969edcc4a6dba8e3656a790b217e3bdc7b31170718e",
    ),
    pin(
        "gguf/gguf_writer.py",
        70_929,
        "7e3ff8d04b290dde083ae30d1091b67c95299f6865958fe1cdcb7e35dd201766",
    ),
    pin(
        "gguf/lazy.py",
        12_015,
        "dbc98e3ee9ef8606df34e9d91f98ab29c2697e6824995f1dd8952938c135ad85",
    ),
    pin(
        "gguf/metadata.py",
        39_318,
        "7cedac3b8457271a3f58e5531a7e6958fdecb9ea072f7895ba5d7f6693c9db29",
    ),
    pin(
        "gguf/quants.py",
        64_946,
        "2c927a1b3d9f0920dcf4007fb686e1b0999333e9f65ce43dcc689900c0beae8b",
    ),
    pin(
        "gguf/tensor_mapping.py",
        134_036,
        "df97c2291dc1d8e8992ae91b800e0cf139f94d5173b9ed4705f5ef75a371d924",
    ),
    pin(
        "gguf/utility.py",
        13_534,
        "da920e2c62166ec9f30e407e9fb35ec29fda671310ffbf0f8ce856b62f1c70d7",
    ),
    pin(
        "gguf/vocab.py",
        42_431,
        "16cddd93700f86c8b72e6f9e741e2362189155b9f96aa9e3bbb0995060095f1a",
    ),
];

const fn pin(path: &'static str, bytes: u64, sha256: &'static str) -> Pinned {
    Pinned {
        path,
        bytes,
        sha256,
    }
}

/// Where the files come from and what they must be: the product's pin, or a test's.
pub(super) struct Source<'a> {
    pub(super) base: &'a str,
    pub(super) commit: &'a str,
    pub(super) files: &'a [Pinned],
}

/// Why the package is not in place. Every text names the file and, for a fetch, the URL.
#[derive(Debug, thiserror::Error)]
pub(super) enum GgufPyError {
    #[error("llama.cpp's gguf-py could not be fetched from {url}: {source}")]
    Fetch {
        url: String,
        #[source]
        source: FetchError,
    },
    #[error(
        "llama.cpp's gguf-py file {file} is {found_bytes} bytes with SHA-256 {found}, and the \
         pinned one is {bytes} bytes with SHA-256 {expected}; nothing was installed"
    )]
    Mismatch {
        file: String,
        bytes: u64,
        expected: String,
        found_bytes: u64,
        found: String,
    },
    #[error("llama.cpp's gguf-py: {} could not be written: {source}", .path.display())]
    Files {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error(transparent)]
    Cancelled(#[from] Cancelled),
}

/// The folder of the pinned package, fetched first when it is missing or does not match; the
/// job's log, when one is given, says which. This is the value of `STRATA_GGUF_PY`.
pub(super) fn ensure(
    paths: &ProductPaths,
    job: &JobHandle,
    log: Option<&ToolLog>,
) -> Result<PathBuf, GgufPyError> {
    let source = Source {
        base: BASE,
        commit: COMMIT,
        files: &FILES,
    };
    // A test thread fetches what `UseSource` names, else from a port nothing listens on: never
    // from the network.
    #[cfg(test)]
    let (base, files) = TEST_SOURCE
        .with_borrow(Clone::clone)
        .unwrap_or_else(|| ("http://127.0.0.1:1".to_owned(), FILES.to_vec()));
    #[cfg(test)]
    let source = Source {
        base: &base,
        files: &files,
        ..source
    };
    ensure_from(&source, paths, job, log)
}

#[cfg(test)]
thread_local! {
    static TEST_SOURCE: std::cell::RefCell<Option<(String, Vec<Pinned>)>> =
        const { std::cell::RefCell::new(None) };
}

/// Makes [`ensure`] on the thread that holds it fetch `files` from `base` instead of the pinned
/// package (test builds only), so that a test of a caller needs no network.
#[cfg(test)]
pub(super) struct UseSource;

#[cfg(test)]
impl UseSource {
    pub(super) fn new(base: String, files: Vec<Pinned>) -> Self {
        TEST_SOURCE.set(Some((base, files)));
        Self
    }
}

#[cfg(test)]
impl Drop for UseSource {
    fn drop(&mut self) {
        TEST_SOURCE.set(None);
    }
}

/// Where [`ensure`] puts the pinned package: the value of `STRATA_GGUF_PY` for a step that needs
/// it, known before the package is there (each such step is preceded by an [`ensure`]).
pub(super) fn folder(paths: &ProductPaths) -> PathBuf {
    folder_of(paths, COMMIT)
}

/// `<root>/support/gguf-py-<first 7 of commit>/gguf-py`.
fn folder_of(paths: &ProductPaths, commit: &str) -> PathBuf {
    let short = commit.get(..7).unwrap_or(commit);
    (paths.root.join("support"))
        .join(format!("gguf-py-{short}"))
        .join("gguf-py")
}

/// [`ensure`] for the package `source` names.
pub(super) fn ensure_from(
    source: &Source<'_>,
    paths: &ProductPaths,
    job: &JobHandle,
    log: Option<&ToolLog>,
) -> Result<PathBuf, GgufPyError> {
    let note = |line: String| {
        if let Some(log) = log {
            log.note(&line);
        }
    };
    let short = source.commit.get(..7).unwrap_or(source.commit);
    let target = folder_of(paths, source.commit);
    if holds(&target, source.files, job)? {
        note(format!(
            "llama.cpp's gguf-py {short} is in place: {}",
            target.display()
        ));
        return Ok(target);
    }
    let count = source.files.len();
    note(format!(
        "Fetching llama.cpp's gguf-py {} from {}/{}/gguf-py ({count} files)",
        source.commit, source.base, source.commit
    ));
    job.running(JobStage::Downloading, "Fetching llama.cpp's gguf-py");
    let stage = paths.staging.join(format!("gguf-py-{short}-{}", job.id()));
    let staged = stage.join("gguf-py");
    let result = fetch_all(source, &staged, job).and_then(|()| publish(&staged, &target));
    // best effort: the stage is a scratch folder below staging, and its name is this job's alone
    let _ = std::fs::remove_dir_all(&stage);
    result?;
    note(format!(
        "Installed llama.cpp's gguf-py {short} ({count} files checked) in {}",
        target.display()
    ));
    Ok(target)
}

/// Whether `folder` is exactly the package: every file of `files` in it with its size and digest,
/// and nothing else below it. A file that cannot be read is a file that does not match; only a
/// cancel is an error.
fn holds(folder: &Path, files: &[Pinned], job: &JobHandle) -> Result<bool, GgufPyError> {
    for pinned in files {
        match facts(&folder.join(pinned.path), Some(pinned.bytes), job) {
            Ok((bytes, found)) if matches(pinned, bytes, &found) => {}
            Err(GgufPyError::Cancelled(cancelled)) => return Err(cancelled.into()),
            Ok(_) | Err(_) => return Ok(false),
        }
    }
    Ok(matches!(only_the_package(folder, files, ""), Ok(true)))
}

/// Whether the directory `folder/<below>` holds nothing but files of `files` and the directories
/// on their way to them. A link counts as an extra entry, whatever it points at.
fn only_the_package(folder: &Path, files: &[Pinned], below: &str) -> std::io::Result<bool> {
    for entry in std::fs::read_dir(folder.join(below))? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let relative = if below.is_empty() {
            name
        } else {
            format!("{below}/{name}")
        };
        let kind = entry.file_type()?;
        let known = if kind.is_file() {
            files.iter().any(|pinned| pinned.path == relative)
        } else {
            let prefix = format!("{relative}/");
            kind.is_dir() && files.iter().any(|pinned| pinned.path.starts_with(&prefix))
        };
        if !known || (kind.is_dir() && !only_the_package(folder, files, &relative)?) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn matches(pinned: &Pinned, bytes: u64, sha256: &str) -> bool {
    bytes == pinned.bytes && sha256.eq_ignore_ascii_case(pinned.sha256)
}

/// The size and SHA-256 of the file at `path`. When `expected` is given and the size differs, the
/// digest is empty: the file cannot match, so it is not read.
fn facts(
    path: &Path,
    expected: Option<u64>,
    job: &JobHandle,
) -> Result<(u64, String), GgufPyError> {
    let unreadable = |source| GgufPyError::Files {
        path: path.to_path_buf(),
        source,
    };
    let file = std::fs::File::open(path).map_err(unreadable)?;
    let bytes = file.metadata().map_err(unreadable)?.len();
    if expected.is_some_and(|wanted| wanted != bytes) {
        return Ok((bytes, String::new()));
    }
    match digest_of(file, || job.is_cancelled()).map_err(unreadable)? {
        Some(found) => Ok((bytes, found)),
        None => Err(Cancelled.into()),
    }
}

/// Fetches every file of `source` into `staged` and holds it to its pin.
fn fetch_all(source: &Source<'_>, staged: &Path, job: &JobHandle) -> Result<(), GgufPyError> {
    for pinned in source.files {
        // a file larger than its pin says is refused while it downloads
        let terms = Terms::installer(pinned.bytes);
        let path = staged.join(pinned.path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| GgufPyError::Files {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let url = format!("{}/{}/gguf-py/{}", source.base, source.commit, pinned.path);
        match fetch::get_file(&url, &path, &terms, job) {
            Ok(_) => fetch::forget(&path),
            Err(FetchError::Cancelled(cancelled)) => return Err(cancelled.into()),
            Err(source) => return Err(GgufPyError::Fetch { url, source }),
        }
        let (found_bytes, found) = facts(&path, None, job)?;
        if !matches(pinned, found_bytes, &found) {
            return Err(GgufPyError::Mismatch {
                file: pinned.path.to_owned(),
                bytes: pinned.bytes,
                expected: pinned.sha256.to_owned(),
                found_bytes,
                found,
            });
        }
    }
    Ok(())
}

/// Puts the staged folder in the place of `target`, removing what was there.
fn publish(staged: &Path, target: &Path) -> Result<(), GgufPyError> {
    let failed = |source| GgufPyError::Files {
        path: target.to_path_buf(),
        source,
    };
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(failed)?;
    }
    match std::fs::remove_dir_all(target) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(failed(error)),
        Ok(()) | Err(_) => {}
    }
    std::fs::rename(staged, target).map_err(failed)
}
