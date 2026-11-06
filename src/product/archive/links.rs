//! Symbolic links in a hostile archive: which are kept, and how an entry is kept from being
//! written through one.
//!
//! A release such as Strata's Control bundle holds a thousand relative links, three hundred of
//! them `../x/name`, so a link is accepted **exactly when its target, followed from the link's own
//! place, stays inside the payload root**. Everything else is refused: an absolute target, a
//! target that climbs out of the root, a target that gets out through another link, a loop.
//!
//! Following means what the kernel does, not a lexical fold of `..`: a link `a/b -> ..` makes
//! `a/b/..` leave the root, and `c -> a/b/../..` would pass a lexical check and escape. [`resolve`]
//! therefore walks the path component by component and replaces every existing link it meets by
//! its target before going on, the way a path is opened; what does not exist yet is taken as the
//! plain directory it will be. Three checks use it:
//!
//! - [`admit`], before an entry is written: the folder it goes into must resolve inside the root,
//!   so a link an earlier entry made can never redirect a later file or folder out of it;
//! - [`check_symlink`], before a link is made: its target must resolve inside the root;
//! - [`audit`], after the last entry of the last part: every link of the payload is checked again
//!   against the finished tree, because a later entry can change where an earlier link leads (a
//!   target that did not exist yet).
//!
//! The walk **fails closed**. A path it cannot examine is a refusal, never "a plain folder": only
//! "there is nothing at this name" (`NotFound`, `NotADirectory`) means no link, and any other
//! answer of the file system (permission denied, a name or path too long, an I/O error, a link
//! that cannot be read) refuses the entry with a typed error. Without that the walk would fall
//! back to the text of the path in exactly the places where the system still follows links. The
//! length of the path being resolved is bounded well below the system's limit
//! ([`MAX_PATH_BYTES`]), so that no real archive is near it and no hostile one can reach a path
//! the walk is unable to look at.
//!
//! Hard links are never accepted (the extractor refuses them whole), so a link cannot name a file
//! outside the root by inode. Unix only: Windows keeps refusing every symbolic link in a tar
//! archive (`ArchiveError::TarSymlinkOnWindows`), and a zip's links are refused everywhere, so
//! there is nothing for the audit to find there. The functions read the staged tree and write
//! nothing. Start at [`admit`] and [`check_symlink`].

use super::ArchiveError;
use std::collections::VecDeque;
use std::ffi::OsString;
use std::io;
use std::path::{Component, Path, PathBuf};

/// The most links one path may pass through before it is called a loop; the kernel's own limit
/// is 40.
const MAX_HOPS: usize = 40;

/// The longest path, in bytes, the walk looks at: the payload's own path plus the folders below it.
/// The system refuses a path of 4096 bytes (`PATH_MAX`) in a call, so a walk that went on past it
/// could no longer look at the places it must keep track of. The deepest path of the Strata
/// bundles is a few hundred bytes below a payload path of about a hundred.
const MAX_PATH_BYTES: usize = 3072;

/// One step of a path being followed.
enum Step {
    Down(OsString),
    Up,
}

/// Why a path could not be followed inside the root.
#[derive(Debug)]
pub(super) enum Refusal {
    /// It climbs out of the root, or is absolute.
    Escapes,
    /// It passes through more links than a path may.
    Loops,
    /// It is longer than the walk looks at ([`MAX_PATH_BYTES`]).
    TooLong,
    /// The file system would not say what is at `at` (permission denied, an I/O error, a name
    /// too long): the walk does not guess.
    Unreadable { at: PathBuf, source: io::Error },
}

/// What the walk asks of the file system, so that a test can make it fail where a disk rarely
/// does.
pub(super) trait Probe {
    /// The target of the link at `path`; `None` when there is nothing at `path`, or what is there
    /// is not a link. Any other failure is an error.
    fn link_at(&self, path: &Path) -> io::Result<Option<PathBuf>>;
}

/// The staged tree on disk.
pub(super) struct Disk;

impl Probe for Disk {
    fn link_at(&self, path: &Path) -> io::Result<Option<PathBuf>> {
        match std::fs::symlink_metadata(path) {
            Ok(metadata) if metadata.file_type().is_symlink() => std::fs::read_link(path).map(Some),
            Ok(_) => Ok(None),
            // Nothing is there, or a file is in the way of the folders below it: the system finds
            // no link there either.
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }
}

/// The steps of `path`; an absolute path or a drive prefix is an escape.
fn steps(path: &Path) -> Result<VecDeque<Step>, Refusal> {
    let mut steps = VecDeque::new();
    for component in path.components() {
        match component {
            Component::Normal(name) => steps.push_back(Step::Down(name.to_owned())),
            Component::ParentDir => steps.push_back(Step::Up),
            Component::CurDir => {}
            Component::RootDir | Component::Prefix(_) => return Err(Refusal::Escapes),
        }
    }
    Ok(steps)
}

/// Follows `path`, which is relative to `root`, and returns where it ends, relative to `root`,
/// with no link left in it.
pub(super) fn resolve(root: &Path, path: &Path) -> Result<PathBuf, Refusal> {
    resolve_with(&Disk, root, path)
}

/// [`resolve`] over any [`Probe`].
pub(super) fn resolve_with(
    probe: &impl Probe,
    root: &Path,
    path: &Path,
) -> Result<PathBuf, Refusal> {
    // The string the system is later given is `root` and `path` as they are written.
    if root
        .as_os_str()
        .len()
        .saturating_add(path.as_os_str().len())
        >= MAX_PATH_BYTES
    {
        return Err(Refusal::TooLong);
    }
    let mut stack: Vec<OsString> = Vec::new();
    let mut pending = steps(path)?;
    let mut hops = 0usize;
    while let Some(step) = pending.pop_front() {
        match step {
            Step::Up => {
                stack.pop().ok_or(Refusal::Escapes)?;
            }
            Step::Down(name) => {
                stack.push(name);
                let here = root.join(stack.iter().collect::<PathBuf>());
                if here.as_os_str().len() > MAX_PATH_BYTES {
                    return Err(Refusal::TooLong);
                }
                let found = probe
                    .link_at(&here)
                    .map_err(|source| Refusal::Unreadable { at: here, source })?;
                let Some(target) = found else {
                    continue;
                };
                hops += 1;
                if hops > MAX_HOPS {
                    return Err(Refusal::Loops);
                }
                // The link is replaced by what it points at, and the walk goes on from the
                // folder it was in.
                stack.pop();
                for step in steps(&target)?.into_iter().rev() {
                    pending.push_front(step);
                }
            }
        }
    }
    Ok(stack.iter().collect())
}

/// What kind of entry is about to be written below `relative`.
#[derive(Clone, Copy)]
pub(super) enum Entry {
    /// A file or a link: only the folder it goes into is followed, the entry itself is created
    /// and never opened through a link of the same name.
    Leaf,
    /// A folder: it is followed to its end, because making it opens it.
    Folder,
}

/// Refuses an entry named `relative` (below the payload `root`) whose folder resolves outside the
/// root: an earlier link that leads out would redirect the write.
pub(super) fn admit(root: &Path, relative: &Path, entry: Entry) -> Result<(), ArchiveError> {
    let subject = match entry {
        Entry::Leaf => relative.parent().unwrap_or_else(|| Path::new("")),
        Entry::Folder => relative,
    };
    resolve(root, subject)
        .map(|_| ())
        .map_err(|refusal| refused(refusal, relative, None))
}

/// The error for a path the walk refused. `target` is the link target being checked, when the
/// entry is a link.
fn refused(refusal: Refusal, relative: &Path, target: Option<&Path>) -> ArchiveError {
    let name = relative.display().to_string();
    match (refusal, target) {
        (Refusal::Escapes, None) => ArchiveError::EntryThroughLink { name },
        (Refusal::Escapes, Some(target)) => ArchiveError::SymlinkEscapes {
            name,
            target: target.display().to_string(),
        },
        (Refusal::Loops, _) => ArchiveError::SymlinkLoop { name },
        (Refusal::TooLong, _) => ArchiveError::EntryPathTooLong { name },
        (Refusal::Unreadable { at, source }, _) => {
            ArchiveError::EntryUnchecked { name, at, source }
        }
    }
}

/// Refuses the link `relative` (below the payload `root`) pointing at `target` unless following
/// `target` from the link's own folder stays inside the root.
#[cfg(unix)]
pub(super) fn check_symlink(
    root: &Path,
    relative: &Path,
    target: &Path,
) -> Result<(), ArchiveError> {
    if target.as_os_str().is_empty() || target.is_absolute() || has_prefix(target) {
        return Err(ArchiveError::PathNotRelative {
            path: target.to_path_buf(),
        });
    }
    let folder = relative.parent().unwrap_or_else(|| Path::new(""));
    resolve(root, &folder.join(target))
        .map(|_| ())
        .map_err(|refusal| refused(refusal, relative, Some(target)))
}

#[cfg(unix)]
fn has_prefix(path: &Path) -> bool {
    path.components()
        .any(|component| matches!(component, Component::Prefix(_) | Component::RootDir))
}

/// Checks every link below `root` against the finished tree. A link is not followed into while
/// the tree is walked.
#[cfg(unix)]
pub(super) fn audit(root: &Path) -> Result<(), ArchiveError> {
    let mut folders = vec![PathBuf::new()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(root.join(&folder))? {
            let entry = entry?;
            let relative = folder.join(entry.file_name());
            let kind = entry.file_type()?;
            if kind.is_dir() {
                folders.push(relative);
            } else if kind.is_symlink() {
                let target = std::fs::read_link(entry.path())?;
                check_symlink(root, &relative, &target)?;
            }
        }
    }
    Ok(())
}

/// Windows makes no symbolic link from an archive, so the tree holds none to audit.
#[cfg(not(unix))]
pub(super) fn audit(_root: &Path) -> Result<(), ArchiveError> {
    Ok(())
}
