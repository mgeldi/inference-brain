//! Stable IPC paths independent of usernames, model paths or data directories.
//! Windows AF_UNIX stores a 107-byte UTF-8 path. Use a common short location
//! and a SID-derived name; the caller creates that leaf with a protected DACL.
//!
//! Also where the user catalog lives (`user_catalog_path`), derived from an injected environment
//! and only from absolute directories: a relative variable never names a place that depends on
//! where the program was started.
//!
//! On Unix the default control socket, slot cache and cache staging are per user
//! (`user_runtime`); on Windows `default_control_socket_path` derives the SID-based path above.
//!
//! `autostart` names the directory a desktop session reads its "Start at login" entries from, and
//! `test_process` is the guard that keeps a test away from it and from the person's other own
//! directories (`refuse_in_test_process`). The resolvers here that name such a place —
//! `default_socket_path`, `default_log_dir`, `default_last_model_file` — refuse a test process
//! that passes no value of its own, and take the value as an argument in an `_in` variant the
//! tests call directly.
//!
//! `installs` names the places the desktop shell's read-only scan may look at (another program's
//! models, runtimes and Hugging Face cache), derived from an injected environment the same way.

use std::env;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

#[cfg(unix)]
mod autostart;
#[cfg(unix)]
pub(crate) use autostart::session_autostart_dir;
#[cfg(unix)]
mod legacy_socket;
#[cfg(unix)]
pub(crate) use legacy_socket::resolve_socket_setting;
/// Windows has no old shared default: a setting is the socket.
#[cfg(windows)]
pub(crate) fn resolve_socket_setting(value: PathBuf) -> PathBuf {
    value
}
#[cfg(unix)]
mod user_runtime;
#[cfg(all(test, unix))]
pub(crate) use user_runtime::use_roots;
#[cfg(unix)]
pub(crate) use user_runtime::{
    default_cache_staging_dir, default_slot_cache_dir, ensure_default_directory,
};
mod app_dirs;
mod data_root;
mod installs;
mod test_process;
pub(crate) use app_dirs::{app_config_path, xdg_dir};
pub(crate) use data_root::{DataRootFault, RUNTIMES_LEAF, data_root_in};
pub(crate) use installs::{HUB_REPO_PREFIX, RUNTIME_BIN_LEAF, SERVER_NAMES, install_roots};
/// The resolver and its answer, for the tests that check each layout's shape on any host.
#[cfg(test)]
pub(crate) use installs::{InstallRoots, install_roots_in};
pub(crate) use test_process::{is_test_process, refuse_in_test_process};

/// A directory named `name` that cannot exist: on Unix it lies below `/dev/null`, a file, so no
/// one, root included, can create it, and a read or a write below it fails at once (`ENOTDIR`).
/// The defaults a test process sees name such a place, so that a test that reaches for one never
/// touches the person's own places or the root of the filesystem.
pub(crate) fn impossible_dir(name: &str) -> PathBuf {
    #[cfg(windows)]
    {
        PathBuf::from("C:\\").join(name)
    }
    #[cfg(not(windows))]
    {
        PathBuf::from("/dev/null").join(name)
    }
}

/// Why the private IPC location could not be derived.
#[derive(Debug, thiserror::Error)]
pub(crate) enum PathsError {
    /// The root is not absolute or the user key is not hexadecimal.
    #[error("invalid private IPC root or user key")]
    InvalidRoot,
    #[error("IPC root must be Unicode")]
    RootNotUnicode,
    #[error("common IPC root exceeds the AF_UNIX path limit")]
    RootTooLong,
    #[cfg(windows)]
    #[error("locate Windows private IPC root: {0}")]
    LocateWindowsRoot(#[source] std::io::Error),
    #[cfg(windows)]
    #[error("current-user IPC identity: {0}")]
    UserIdentity(#[source] std::io::Error),
}

// One signature on every target: only Windows derives its socket from a common root, and the
// unit test pins the mapping on every host.
#[cfg_attr(
    not(any(windows, test)),
    expect(
        dead_code,
        reason = "the common-root socket path is derived on Windows only"
    )
)]
pub(crate) fn socket_in_common_root(root: &Path, sid_key: &str) -> Result<PathBuf, PathsError> {
    if !root.is_absolute() || sid_key.is_empty() || !sid_key.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(PathsError::InvalidRoot);
    }
    let path = root.join(format!("IB-{sid_key}")).join("control.sock");
    if path.to_str().ok_or(PathsError::RootNotUnicode)?.len() >= 108 {
        return Err(PathsError::RootTooLong);
    }
    Ok(path)
}

/// How an operating system names the directory of a user's configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ConfigLayout {
    /// `$XDG_CONFIG_HOME`, else `$HOME/.config`.
    Xdg,
    /// `%APPDATA%`.
    WindowsAppData,
}

impl ConfigLayout {
    /// The layout of the platform this build runs on.
    pub(crate) const HOST: Self = if cfg!(windows) {
        Self::WindowsAppData
    } else {
        Self::Xdg
    };
}

/// The user catalog on this host: `inference-brain/catalog.toml` in the user's configuration
/// directory, if the environment names one.
pub(crate) fn user_catalog_path<F>(environment: F) -> Option<PathBuf>
where
    F: Fn(&str) -> Option<OsString>,
{
    user_catalog_path_in(ConfigLayout::HOST, environment)
}

/// The user catalog for `layout`, derived from `environment` alone: no file is looked at and no
/// process variable is read, so each layout can be checked on any host. An empty or relative
/// variable counts as unset (a catalog names programs to run, so which directory it is read from
/// must not depend on the current directory); `XDG_CONFIG_HOME` then falls back to
/// `HOME/.config`. The Windows path is built with Windows separators whatever the host.
pub(crate) fn user_catalog_path_in<F>(layout: ConfigLayout, environment: F) -> Option<PathBuf>
where
    F: Fn(&str) -> Option<OsString>,
{
    let set = |name: &str| environment(name).filter(|value| !value.is_empty());
    let absolute = |value: &OsString| Path::new(value).is_absolute();
    match layout {
        ConfigLayout::Xdg => {
            let base = set("XDG_CONFIG_HOME")
                .filter(absolute)
                .map(PathBuf::from)
                .or_else(|| {
                    set("HOME")
                        .filter(absolute)
                        .map(|home| PathBuf::from(home).join(".config"))
                })?;
            Some(base.join("inference-brain").join("catalog.toml"))
        }
        ConfigLayout::WindowsAppData => windows_catalog_path(set("APPDATA")?),
    }
}

/// `%APPDATA%\inference-brain\catalog.toml`, for an `APPDATA` that is a Windows absolute path
/// (a drive letter or a UNC share), whatever the host: `Path::is_absolute` answers for the host.
fn windows_catalog_path(appdata: OsString) -> Option<PathBuf> {
    const LEAF: &str = "\\inference-brain\\catalog.toml";
    let Some(text) = appdata.to_str() else {
        // Not Unicode: only a Windows host can have it, and `Path` answers for that host.
        let mut path = appdata;
        let absolute = Path::new(&path).is_absolute();
        path.push(LEAF);
        return absolute.then(|| PathBuf::from(path));
    };
    windows_absolute(text)
        .then(|| PathBuf::from(format!("{}{LEAF}", text.trim_end_matches(['\\', '/']))))
}

/// Is `text` an absolute Windows path: a drive letter, or a UNC share? `installs` builds the
/// vendor paths the same way, so the shape test is one function for both.
fn windows_absolute(text: &str) -> bool {
    let bytes = text.as_bytes();
    let drive = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/');
    drive || text.starts_with("\\\\")
}

pub(crate) fn default_control_socket_path() -> Result<PathBuf, PathsError> {
    #[cfg(unix)]
    {
        Ok(user_runtime::default_control_socket())
    }
    #[cfg(windows)]
    {
        let key = user_key()?;
        if let Some(root) = std::env::var_os("ProgramData")
            && let Ok(path) = socket_in_common_root(Path::new(&root), &key)
        {
            return Ok(path);
        }
        use windows_sys::Win32::System::SystemInformation::GetWindowsDirectoryW;
        let mut buffer = vec![0u16; 32768];
        // SAFETY: `buffer` is valid for the `buffer.len()` UTF-16 units the call is told it may
        // write.
        let count = unsafe {
            GetWindowsDirectoryW(
                buffer.as_mut_ptr(),
                crate::units::saturating_u32_from_usize(buffer.len()),
            )
        };
        if count == 0 || count as usize >= buffer.len() {
            return Err(PathsError::LocateWindowsRoot(
                std::io::Error::last_os_error(),
            ));
        }
        use std::os::windows::ffi::OsStringExt;
        let windows = PathBuf::from(std::ffi::OsString::from_wide(&buffer[..count as usize]));
        socket_in_common_root(&windows.join("Temp"), &key)
    }
}
#[cfg(windows)]
fn user_key() -> Result<String, PathsError> {
    use crate::platform::windows::CurrentUser;
    use sha2::{Digest, Sha256};
    use windows_sys::Win32::Security::GetLengthSid;
    let user = CurrentUser::query().map_err(PathsError::UserIdentity)?;
    let sid = user.sid();
    // SAFETY: `sid` is the valid SID of `user`, which is alive for the call.
    let length = unsafe { GetLengthSid(sid) } as usize;
    // SAFETY: the SID is valid for the `length` bytes `GetLengthSid` reported, inside `user`'s
    // record, which outlives `bytes`; nothing writes to it meanwhile.
    let bytes = unsafe { std::slice::from_raw_parts(sid.cast::<u8>(), length) };
    Ok(Sha256::digest(bytes)[..12]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}
pub(crate) fn default_socket_path() -> PathBuf {
    default_socket_path_in(env::var_os("INFERENCE_BRAIN_SOCKET"))
}

/// The socket `socket` names, if it is set; `None` resolves the default this user's daemon
/// listens on, which a test process is refused: it is the live daemon's own socket.
pub(crate) fn default_socket_path_in(socket: Option<OsString>) -> PathBuf {
    if socket.is_none() {
        refuse_in_test_process(
            "control socket (the default, where the user's live daemon listens)",
            "set INFERENCE_BRAIN_SOCKET (or pass --socket) to a socket in a directory of the test's own",
        );
    }
    socket_setting(socket).unwrap_or_else(platform_socket_path)
}

/// The socket `INFERENCE_BRAIN_SOCKET` names, if it is set; the old shared default is read as
/// the per-user default.
fn socket_setting(variable: Option<OsString>) -> Option<PathBuf> {
    #[cfg(unix)]
    return legacy_socket::socket_from(variable);
    #[cfg(windows)]
    return variable.map(PathBuf::from);
}

/// The last-model file `INFERENCE_BRAIN_LAST_MODEL_FILE` names, if it is set; `None` resolves
/// the person's own place, which a test process is refused: the live session's last-model
/// record would be read or written.
pub(crate) fn default_last_model_file() -> Option<PathBuf> {
    default_last_model_file_in(env::var_os("INFERENCE_BRAIN_LAST_MODEL_FILE"))
}

/// The last-model file `last_model_file` names, if it is set and not empty; `None` resolves the
/// person's own place, which a test process is refused.
pub(crate) fn default_last_model_file_in(last_model_file: Option<OsString>) -> Option<PathBuf> {
    let named = last_model_file
        .filter(|path| !path.is_empty())
        .map(PathBuf::from);
    if named.is_none() {
        refuse_in_test_process(
            "last-model file (~/.cache/inference-brain/last-model, Windows %LOCALAPPDATA%\\InferenceBrain\\last-model)",
            "pass --last-model-file (or set INFERENCE_BRAIN_LAST_MODEL_FILE) to a file in a directory of the test's own",
        );
    }
    if let Some(path) = named {
        return Some(path);
    }
    #[cfg(windows)]
    return windows_data_dir().map(|path| path.join("last-model"));
    #[cfg(unix)]
    {
        env::var_os("XDG_CACHE_HOME")
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))
            .map(|cache| cache.join("inference-brain").join("last-model"))
    }
}

pub(crate) fn default_log_dir() -> Option<PathBuf> {
    default_log_dir_in(env::var_os("INFERENCE_BRAIN_LOG_DIR"))
}

/// The log directory `log_dir` names, if it is set and not empty; `None` resolves the directory
/// of the person's own state, which a test process is refused: the daemon's logs of the live
/// session would be read or written.
pub(crate) fn default_log_dir_in(log_dir: Option<OsString>) -> Option<PathBuf> {
    let named = log_dir.filter(|path| !path.is_empty()).map(PathBuf::from);
    if named.is_none() {
        refuse_in_test_process(
            "log directory (~/.local/state/inference-brain/logs, Windows %LOCALAPPDATA%\\InferenceBrain\\logs)",
            "set INFERENCE_BRAIN_LOG_DIR (or pass --log-dir) to a directory of the test's own",
        );
    }
    if let Some(path) = named {
        return Some(path);
    }
    #[cfg(windows)]
    return windows_data_dir().map(|path| path.join("logs"));
    #[cfg(unix)]
    {
        env::var_os("XDG_STATE_HOME")
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                env::var_os("HOME").map(|home| PathBuf::from(home).join(".local").join("state"))
            })
            .map(|state| state.join("inference-brain").join("logs"))
    }
}

#[cfg(windows)]
fn windows_data_dir() -> Option<PathBuf> {
    env::var_os("LOCALAPPDATA")
        .filter(|value| !value.is_empty())
        .map(|path| PathBuf::from(path).join("InferenceBrain"))
}

// INVARIANT: the default IPC path is infallible on unix, and `cli::run` rejects an unusable
// one on Windows before it dispatches any command that reaches this function.
#[allow(clippy::expect_used)]
fn platform_socket_path() -> PathBuf {
    default_control_socket_path()
        .expect("the default IPC path was validated before command dispatch")
}

#[cfg(all(test, unix))]
mod legacy_socket_tests;
#[cfg(test)]
mod user_catalog_path_tests;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_of_long_unicode_data_and_profile_paths() {
        // Data and profile paths never enter this mapping; common root + SID
        // stays identical for long CJK names and relocated model/data storage.
        let root = std::env::current_dir()
            .unwrap()
            .ancestors()
            .last()
            .unwrap()
            .to_path_buf();
        let normal = socket_in_common_root(&root, "0123456789abcdef01234567").unwrap();
        let _profile = PathBuf::from(format!("使用者 {}", "資料".repeat(100)));
        let _data = PathBuf::from(format!("模型 {}", "配置".repeat(100)));
        assert_eq!(
            normal,
            socket_in_common_root(&root, "0123456789abcdef01234567").unwrap()
        );
        assert!(normal.to_str().unwrap().len() < 108);
        assert_ne!(
            normal,
            socket_in_common_root(&root, "fedcba9876543210fedcba98").unwrap()
        );
        assert!(socket_in_common_root(&root.join("資料".repeat(100)), "aabbcc").is_err());
    }

    #[test]
    fn error_text_is_unchanged() {
        let relative = Path::new("relative");
        assert_eq!(
            socket_in_common_root(relative, "abc")
                .unwrap_err()
                .to_string(),
            "invalid private IPC root or user key"
        );
        // A root that is absolute on the host: `/` is only rooted, not absolute, on Windows.
        let root = if cfg!(windows) {
            Path::new("C:\\")
        } else {
            Path::new("/")
        };
        let long = root.join("x".repeat(120));
        assert_eq!(
            socket_in_common_root(&long, "abc").unwrap_err().to_string(),
            "common IPC root exceeds the AF_UNIX path limit"
        );
        assert_eq!(
            PathsError::RootNotUnicode.to_string(),
            "IPC root must be Unicode"
        );
    }

    #[test]
    #[should_panic(expected = "a test reached the person's real control socket")]
    fn a_test_process_is_refused_the_live_daemon_socket() {
        default_socket_path_in(None);
    }

    #[test]
    fn a_socket_named_by_the_test_is_the_default_socket() {
        let named = PathBuf::from("/tmp/inference-brain-test-socket.sock");
        assert_eq!(default_socket_path_in(Some(OsString::from(&named))), named);
    }

    #[test]
    #[should_panic(expected = "a test reached the person's real log directory")]
    fn a_test_process_is_refused_the_persons_own_log_directory() {
        default_log_dir_in(None);
    }

    #[test]
    fn a_log_directory_named_by_the_test_is_the_default_log_directory() {
        let named = PathBuf::from("/tmp/inference-brain-test-logs");
        assert_eq!(
            default_log_dir_in(Some(OsString::from(&named))),
            Some(named)
        );
    }

    #[test]
    #[should_panic(expected = "a test reached the person's real last-model file")]
    fn a_test_process_is_refused_the_persons_own_last_model_file() {
        default_last_model_file_in(None);
    }

    #[test]
    fn a_last_model_file_named_by_the_test_is_the_default_last_model_file() {
        let named = PathBuf::from("/tmp/inference-brain-test-last-model");
        assert_eq!(
            default_last_model_file_in(Some(OsString::from(&named))),
            Some(named)
        );
    }
}
