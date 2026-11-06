//! The per-user default locations on Unix: the control socket, the prompt slot cache and its
//! staging area. Windows derives its own per-user paths in the parent module.
//!
//! The control socket is small and must stay private, so it lives in
//! `$XDG_RUNTIME_DIR/inference-brain/` when that variable names an absolute directory this user
//! owns and nobody else can write to. Any other state of the variable (unset, empty, relative,
//! a link, someone else's, group or other writable, a socket path longer than `sun_path`) falls
//! to `/run/user/<uid>/inference-brain/` when that directory passes the same test, which is
//! where a login session puts the variable: a shell that lost it (ssh without a session, cron,
//! `su`) still meets the daemon the session started. Otherwise it is
//! `/tmp/inference-brain-<uid>/`. The slot cache and the staging area can hold many GiB and
//! `XDG_RUNTIME_DIR` is a small tmpfs, so they are always below the per-user temp root
//! `/tmp/inference-brain-<uid>/` (same file system as the shared directory they replace).
//!
//! The `*_in` / `*_for` functions take what they read (the variable, the user id, the verdict on
//! the runtime directory) as arguments, so a test names the environment instead of depending on
//! the real one. The shell defaults of `start-inference-brain.sh` and `scripts/install-app.sh`
//! compute the same control socket; `tests/runtime_defaults.rs` pins them against `ib`.
//!
//! [`ensure_default_directory`] is the one place that turns "this lies in a per-user default
//! location" into created and verified directories (`platform::fs::ensure_user_dir`); a path
//! outside those locations is an explicit setting and is not its business.

use crate::platform::fs::{UserDirError, effective_uid, ensure_user_dir, owned_by_current_user};
use std::env;
use std::ffi::OsStr;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

/// Where the shared temporary files of a Unix host are.
const TEMP_BASE: &str = "/tmp";
/// Where a login session keeps the runtime directory of user `<uid>`: `/run/user/<uid>`.
const USER_RUN_BASE: &str = "/run/user";
/// The directory below `XDG_RUNTIME_DIR` that holds the control socket.
const RUNTIME_LEAF: &str = "inference-brain";
const CONTROL_SOCKET: &str = "control.sock";
const SLOT_CACHE: &str = "slot-cache";
const CACHE_STAGING: &str = "cache-staging";
/// `sun_path` holds 108 bytes on Linux, the terminating NUL among them.
const SOCKET_PATH_LIMIT: usize = 108;
/// Mode bits that let the group or others change a directory.
const GROUP_OR_OTHER_WRITE: u32 = 0o022;

/// `/tmp/inference-brain-<uid>`: the per-user root of everything that does not fit in
/// `XDG_RUNTIME_DIR`, and the control directory when that is not usable.
pub(crate) fn temp_root_for(uid: u32) -> PathBuf {
    Path::new(TEMP_BASE).join(format!("inference-brain-{uid}"))
}

/// The directory that holds the control socket of user `uid`: `<dir>/inference-brain` for the
/// first of `runtime_dir` and `/run/user/<uid>` that is absolute, that `usable` accepts and
/// whose socket path fits `sun_path`; else the per-user temp root. The separators the value ends
/// in are dropped before the leaf is appended, as the shell's `${dir%/}` drops them, so that a
/// value of `dir//` names `dir/inference-brain` on both sides and the same number of bytes goes
/// into the `sun_path` check.
pub(crate) fn control_directory_in(
    runtime_dir: Option<&OsStr>,
    uid: u32,
    usable: impl Fn(&Path) -> bool,
) -> PathBuf {
    let session_dir = Path::new(USER_RUN_BASE).join(uid.to_string());
    runtime_dir
        .map(Path::new)
        .into_iter()
        .chain(std::iter::once(session_dir.as_path()))
        .filter(|dir| dir.is_absolute() && usable(dir))
        .map(|dir| without_trailing_separators(dir).join(RUNTIME_LEAF))
        .find(|dir| dir.join(CONTROL_SOCKET).as_os_str().len() < SOCKET_PATH_LIMIT)
        .unwrap_or_else(|| temp_root_for(uid))
}

/// `dir` without the separators it ends in (a value that is only separators is kept): the
/// kernel resolves a link in `link/`, so a check of the last component has to see `link`.
fn without_trailing_separators(dir: &Path) -> &Path {
    use std::os::unix::ffi::OsStrExt;
    let bytes = dir.as_os_str().as_bytes();
    let kept = bytes
        .iter()
        .rposition(|byte| *byte != b'/')
        .map_or(0, |last| last + 1);
    if kept == 0 {
        dir
    } else {
        Path::new(OsStr::from_bytes(&bytes[..kept]))
    }
}

/// Whether `dir` is a runtime directory the control socket may go in: a real directory (not a
/// link, also when the value ends in a separator) owned by this user that neither the group nor
/// others can write to.
pub(crate) fn runtime_dir_usable(dir: &Path) -> bool {
    std::fs::symlink_metadata(without_trailing_separators(dir)).is_ok_and(|metadata| {
        metadata.is_dir()
            && owned_by_current_user(&metadata)
            && metadata.mode() & GROUP_OR_OTHER_WRITE == 0
    })
}

/// The default control socket of this process's user, read from the real environment.
pub(crate) fn default_control_socket() -> PathBuf {
    control_directory().join(CONTROL_SOCKET)
}

/// The default slot cache directory of this process's user.
pub(crate) fn default_slot_cache_dir() -> PathBuf {
    temp_root_for(effective_uid()).join(SLOT_CACHE)
}

/// The default cache staging directory of this process's user.
pub(crate) fn default_cache_staging_dir() -> PathBuf {
    temp_root_for(effective_uid()).join(CACHE_STAGING)
}

fn control_directory() -> PathBuf {
    control_directory_in(
        env::var_os("XDG_RUNTIME_DIR").as_deref(),
        effective_uid(),
        runtime_dir_usable,
    )
}

/// Creates and verifies the per-user default directories that `dir` lies in, from the
/// outermost default location down to `dir` itself, each created 0700 and refused (not
/// repaired) when it is a link, another user's, or has group or other bits. `Ok(false)` when
/// `dir` is not in a default location: it is an explicit setting, and nothing is touched.
pub(crate) fn ensure_default_directory(dir: &Path) -> Result<bool, UserDirError> {
    ensure_below_roots(dir, &default_roots())
}

/// The per-user default locations, outermost first.
fn default_roots() -> Vec<PathBuf> {
    #[cfg(test)]
    if let Some(roots) = test_roots::current() {
        return roots;
    }
    vec![control_directory(), temp_root_for(effective_uid())]
}

/// Lets a test of a consumer name the default locations, so it never creates anything below the
/// real `/tmp` or `XDG_RUNTIME_DIR`. The roots hold for the calling thread until the guard drops.
#[cfg(test)]
pub(crate) use test_roots::use_roots;

/// [`ensure_default_directory`] for the given roots. A `dir` that reaches its root through a
/// `.` or `..` component is not below it.
pub(crate) fn ensure_below_roots(dir: &Path, roots: &[PathBuf]) -> Result<bool, UserDirError> {
    for root in roots {
        let Ok(rest) = dir.strip_prefix(root) else {
            continue;
        };
        if rest
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
        {
            continue;
        }
        let mut current = root.clone();
        ensure_user_dir(&current)?;
        for part in rest {
            current.push(part);
            ensure_user_dir(&current)?;
        }
        return Ok(true);
    }
    Ok(false)
}

#[cfg(test)]
mod test_roots {
    use std::cell::RefCell;
    use std::path::PathBuf;

    thread_local! {
        static ROOTS: RefCell<Option<Vec<PathBuf>>> = const { RefCell::new(None) };
    }

    pub(super) fn current() -> Option<Vec<PathBuf>> {
        ROOTS.with(|roots| roots.borrow().clone())
    }

    /// Restores the real default locations when dropped.
    pub(crate) struct RootsGuard;

    impl Drop for RootsGuard {
        fn drop(&mut self) {
            ROOTS.with(|roots| *roots.borrow_mut() = None);
        }
    }

    pub(crate) fn use_roots(new: Vec<PathBuf>) -> RootsGuard {
        ROOTS.with(|roots| *roots.borrow_mut() = Some(new));
        RootsGuard
    }
}

#[cfg(test)]
mod tests;
