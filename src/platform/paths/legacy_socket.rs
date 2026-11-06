//! The control socket of an older install: `/tmp/inference-brain/control.sock`, a directory the
//! first account to use it owned and any account could have made first.
//!
//! The scripts of an older installer wrote that path into `app.toml` as an explicit setting, and
//! shell profiles and units copied it from the old documentation. Honouring it would keep every
//! such install in the shared directory, so a setting that is exactly that path is read as "the
//! default" and resolved to the per-user default socket, with one notice per process. Nothing is
//! rewritten: the file or variable still says what it said. Any other path is the operator's and
//! is used as written (it is held to the owner and write checks of the daemon, as every named
//! socket directory is).
//!
//! The mapping resolves to the live control socket of the person's session, so a test process is
//! refused a setting that is exactly the old shared default, as every other place a test process
//! is refused (rule 16).

use super::test_process::refuse_in_test_process;
use super::user_runtime::default_control_socket;
use crate::platform::stdio::error_line;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Once;

/// The old shared default, as an older `scripts/install-app.sh` wrote it.
const LEGACY_SHARED_SOCKET: &str = "/tmp/inference-brain/control.sock";

static NOTICED: Once = Once::new();

/// `value` as the socket the program uses: the per-user default when it is the old shared
/// default, else `value` itself. A test process is refused the mapping, which resolves to the
/// live socket of the person's session.
pub(crate) fn resolve_socket_setting(value: PathBuf) -> PathBuf {
    if value == Path::new(LEGACY_SHARED_SOCKET) {
        refuse_in_test_process(
            "control socket (the old shared default, which maps to the live socket of the \
             person's session)",
            "name a socket in a directory of the test's own (INFERENCE_BRAIN_SOCKET, or the \
             file's `socket`)",
        );
    }
    socket_of(value)
}

/// The mapping alone, for the tests that pin its target: the per-user default when `value` is
/// the old shared default, else `value` itself.
pub(super) fn socket_of(value: PathBuf) -> PathBuf {
    if value != Path::new(LEGACY_SHARED_SOCKET) {
        return value;
    }
    let replacement = default_control_socket();
    // the notice is reached on the daemon's own path, where standard error is the pipe its owner
    // read: a line nobody can read is dropped, never a panic
    NOTICED.call_once(|| error_line!("[inference-brain] {}", notice(&replacement)));
    replacement
}

/// The socket `INFERENCE_BRAIN_SOCKET` names, if it is set.
pub(super) fn socket_from(variable: Option<OsString>) -> Option<PathBuf> {
    variable.map(PathBuf::from).map(resolve_socket_setting)
}

/// The text of the one notice.
pub(super) fn notice(replacement: &Path) -> String {
    format!(
        "{LEGACY_SHARED_SOCKET} is the old shared default control socket; using {} instead \
         (the setting is left as it is; remove it from app.toml or INFERENCE_BRAIN_SOCKET, or \
         name a socket in a directory of your own to keep a path of your choice)",
        replacement.display()
    )
}
