//! Durable atomic replacement of one file: write a sibling, fsync it, rename it over the
//! target, fsync the directory. A reader sees the old content or the new, and a crash leaves
//! one of the two (and at worst a stale `.name.tmp-pid-seq` sibling).
use super::{PrivateOpen, private_directory, private_file, publish_new, replace, sync_directory};
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// How many temporary names are tried before giving up; a name is taken only by the leftover
/// of a crashed process that had the same pid.
const TEMP_ATTEMPTS: usize = 16;

static NEXT_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Who may open the file that is published.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Owner only: the file is 0600 (an owner-only ACL on Windows) and directories created for
    /// it are 0700. An existing directory keeps the permissions it has.
    Private,
    /// The platform's default permissions for a new file, as `File::create` gives them. The
    /// directory must exist.
    Shared,
}

/// A process-wide counter for names that must not repeat within one run.
pub(crate) fn next_sequence() -> u64 {
    NEXT_SEQUENCE.fetch_add(1, Ordering::Relaxed)
}

/// A name next to `path` that no other writer of this process uses: `.{name}.tmp-{pid}-{seq}`.
pub(crate) fn temp_sibling(path: &Path) -> PathBuf {
    let mut name = OsString::from(".");
    name.push(path.file_name().unwrap_or_default());
    name.push(format!(".tmp-{}-{}", std::process::id(), next_sequence()));
    path.with_file_name(name)
}

/// Where a write to `path` has to go for a symlink to survive: what it points to (through a
/// chain of links), else `path` itself. Replacing `path` with [`write_atomic`] would swap the
/// link for a regular file, which breaks a file kept in a dotfiles repository. Only files the
/// user may well have linked take this detour; state the program owns is replaced where it
/// stands.
///
/// A link to a file that is not there yet is followed too, but only into a directory that
/// exists: the file is then created where the user keeps it. When that directory is missing as
/// well (a dotfiles checkout not restored yet, an unmounted share) the link path itself is
/// returned and replaced: writing there must never create a directory tree the user's own
/// tooling is about to create.
pub(crate) fn resolve_symlink(path: &Path) -> PathBuf {
    if !std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_symlink()) {
        return path.to_path_buf();
    }
    if let Ok(resolved) = std::fs::canonicalize(path) {
        return resolved;
    }
    // A link to a file that is not there yet: follow it by hand, a bounded number of hops.
    let mut current = path.to_path_buf();
    for _ in 0..16 {
        let Ok(target) = std::fs::read_link(&current) else {
            break;
        };
        current = match current.parent() {
            Some(parent) => parent.join(target),
            None => target,
        };
    }
    if parent_of(&current).is_ok_and(Path::is_dir) {
        current
    } else {
        path.to_path_buf()
    }
}

/// `bytes` become the content of `path` in one step, durably. See [`write_atomic_guarded`].
pub(crate) fn write_atomic(path: &Path, bytes: &[u8], mode: Mode) -> io::Result<()> {
    write_atomic_guarded(path, bytes, mode, |_| Ok(()))
}

/// [`write_atomic`] with a last word before publication: `guard` gets the finished, fsynced
/// temporary file and decides whether it replaces `path`. A guard error leaves `path` as it was.
/// It can also adjust the temporary file, its permissions for one.
///
/// The temporary file is gone on every error path. When the replacement happened and only the
/// final directory sync failed, the error says so: see [`was_published`].
pub(crate) fn write_atomic_guarded(
    path: &Path,
    bytes: &[u8],
    mode: Mode,
    guard: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    write_staged(path, bytes, mode, Publish::Replace, guard)
}

/// [`write_atomic_guarded`] for a file that must not exist yet: a file that is at `path` when the
/// content is published, whether it was there before or appeared meanwhile, is never replaced; the
/// error is `AlreadyExists` and `path` is as it was.
pub(crate) fn write_new_guarded(
    path: &Path,
    bytes: &[u8],
    mode: Mode,
    guard: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    write_staged(path, bytes, mode, Publish::CreateOnly, guard)
}

/// What publishing the staged file does with a file that is already at the target.
#[derive(Clone, Copy)]
enum Publish {
    Replace,
    CreateOnly,
}

fn write_staged(
    path: &Path,
    bytes: &[u8],
    mode: Mode,
    publish: Publish,
    guard: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let parent = parent_of(path)?;
    if mode == Mode::Private && !parent.exists() {
        private_directory(parent)?;
    }
    let (mut file, staged) = create_staged(
        mode,
        std::iter::repeat_with(|| temp_sibling(path)).take(TEMP_ATTEMPTS),
    )?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    #[cfg(all(test, unix))]
    super::injection::staged(staged.path());
    guard(staged.path())?;
    match publish {
        Publish::Replace => replace(staged.path(), path)?,
        Publish::CreateOnly => publish_new(staged.path(), path)?,
    }
    staged.renamed();
    sync_parent(parent).map_err(|error| io::Error::new(error.kind(), NotSynced(error)))
}

fn sync_parent(parent: &Path) -> io::Result<()> {
    #[cfg(all(test, unix))]
    super::injection::directory_sync()?;
    sync_directory(parent)
}

/// Whether an error from [`write_atomic_guarded`] came after the new content was already in
/// place: the rename went through and only syncing the directory failed.
pub(crate) fn was_published(error: &io::Error) -> bool {
    error.get_ref().is_some_and(|inner| inner.is::<NotSynced>())
}

/// The replacement is done; making it survive a crash is what failed.
#[derive(Debug)]
struct NotSynced(io::Error);

impl std::fmt::Display for NotSynced {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(formatter)
    }
}

impl std::error::Error for NotSynced {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

/// A temporary file that is removed unless it was renamed away.
pub(super) struct Staged {
    path: PathBuf,
    renamed: bool,
}

impl Staged {
    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    fn renamed(mut self) {
        self.renamed = true;
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        if !self.renamed {
            // best effort: the write already failed; a stale temporary is the lesser harm.
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Creates the first of `candidates` that does not exist yet. Creation is exclusive: a leftover
/// of a crashed run is skipped, and a link planted at a name is neither followed nor replaced.
pub(super) fn create_staged(
    mode: Mode,
    candidates: impl Iterator<Item = PathBuf>,
) -> io::Result<(File, Staged)> {
    for candidate in candidates {
        let created = match mode {
            Mode::Private => private_file(&candidate, PrivateOpen::CreateNew),
            Mode::Shared => std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&candidate),
        };
        match created {
            Ok(file) => {
                let staged = Staged {
                    path: candidate,
                    renamed: false,
                };
                return Ok((file, staged));
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => {
                // best effort: the file may exist half set up (Windows ACLs) or not at all.
                let _ = std::fs::remove_file(&candidate);
                return Err(error);
            }
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "no free name for a temporary file next to the target",
    ))
}

fn parent_of(path: &Path) -> io::Result<&Path> {
    let parent = path.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "target path has no parent directory",
        )
    })?;
    Ok(if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    })
}
