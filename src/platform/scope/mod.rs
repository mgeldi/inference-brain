//! A process in a transient systemd user scope of its own, so that a userspace out-of-memory
//! killer that picks a whole cgroup picks the engine and not the desktop around it.
//!
//! `systemd-oomd` kills cgroups, never single processes, and only leaf cgroups. A backend that
//! shares one cgroup with the daemon, the gateway and the desktop session makes the whole session
//! the victim (one big model load once ended a session of about a thousand processes): the oomd
//! choice falls on whatever holds the most memory, and one cgroup holding everything is one
//! choice. A backend in a scope of its own is its own leaf, so the choice can fall on it alone;
//! it does not have to (the session scope stays a candidate, see `docs/operation.md`), and
//! `MemoryHigh` is the lever that makes the engine the one the kernel takes from first. The scope
//! sets no `ManagedOOM*` property: a unit set to `kill` is watched, not a candidate itself, and a
//! leaf has no descendants to pick from. Every scope is made with `OOMPolicy=continue`, so that
//! the kernel's killer ending one process does not stop the scope and the daemon in it.
//!
//! This is the seam to the systemd user manager (rule 6; `docs/development/style.md`):
//!
//! - [`ScopeRequest`] says which process, what it is for and how much memory it may use before
//!   the kernel throttles it; [`place_in_system_scope`] puts it in a scope on this machine and
//!   [`place`] does the same through any [`UserManager`], which is what the tests hand a fake.
//! - The process is *moved*, after the spawn: `StartTransientUnit` with the process id of the
//!   child. The child stays the owned child of the daemon (rules 5 and 6), keeps its process group
//!   and dies with its owner as before; only its cgroup changes. A move is checked in
//!   `/proc/<pid>/cgroup` afterwards, because the manager's reply says a job was queued and not
//!   that the process arrived.
//! - A process may be anywhere in the cgroup tree, a login session's `session-N.scope` included:
//!   a user may not write `cgroup.procs` across the root-owned `user-<uid>.slice` itself, but the
//!   user manager does not move the process itself when it cannot, it asks the system manager to
//!   attach it, and that is allowed for a process of the same user (`systemd-run --user --scope`
//!   does the same call from a login shell). The placement is therefore always asked for, and
//!   only the manager's own answer decides (`probe_tests` checks it against a real manager).
//! - Every way it cannot be done is a [`ScopeError`]: [`Unavailable`] for a host that has nothing
//!   to ask (no systemd user manager, not Linux, a headless build, switched off), the others for a
//!   manager that was there and said no or did not answer. The caller
//!   records one event and goes on where it was: a start is never refused because of a scope.
//!
//! In a test process the real manager is refused ([`Unavailable::TestProcess`], the s03 guard of
//! `docs/development/style.md` rule 16): a test that runs the real placement would create a unit
//! in the person's own session. Windows and macOS have no user manager and say so.

mod name;

#[cfg(all(target_os = "linux", feature = "systemd-scope"))]
mod bus;
#[cfg(all(test, target_os = "linux", feature = "systemd-scope"))]
mod bus_tests;
/// Where the kernel says a process lives in the cgroup tree. Not gated on the D-Bus feature:
/// `platform::machine::resident` reads the scope's `memory.stat` in every Linux build.
#[cfg(target_os = "linux")]
pub(crate) mod cgroup;
#[cfg(all(test, target_os = "linux", feature = "systemd-scope"))]
mod probe_tests;
#[cfg(test)]
mod tests;

use crate::units::{Mib, Pid};
use std::ffi::OsStr;
use std::fmt::Debug;
use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// The environment variable that switches the scopes off: `0`, `off`, `false` or `no`.
pub(crate) const SCOPES_VARIABLE: &str = "INFERENCE_BRAIN_SYSTEMD_SCOPES";

/// How long the manager has to answer the call: it is a queue entry, a few milliseconds when the
/// manager is healthy.
#[cfg(all(target_os = "linux", feature = "systemd-scope"))]
const CALL_LIMIT: Duration = Duration::from_secs(2);
/// How long a process that the manager accepted has to show up in its scope.
const PLACEMENT_PATIENCE: Duration = Duration::from_secs(2);
/// The pause between two looks at the process's cgroup.
const PLACEMENT_POLL: Duration = Duration::from_millis(10);

/// What the process in the scope is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScopeRole {
    /// A model server or the approval sidecar: named after its model.
    Backend,
    /// The daemon an app or the desktop window starts.
    Daemon,
}

/// A process to put in a scope of its own.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ScopeRequest<'a> {
    pub role: ScopeRole,
    /// The model key of a backend; read for [`ScopeRole::Backend`] only.
    pub label: &'a str,
    pub pid: Pid,
    /// The level above which the kernel throttles the scope (`MemoryHigh`); `None` sets none.
    pub memory_high: Option<Mib>,
}

/// What the manager is asked for, owned so that the call can leave the caller's thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TransientScope {
    pub unit: String,
    pub description: String,
    pub pid: Pid,
    pub memory_high_bytes: Option<u64>,
}

impl TransientScope {
    pub(crate) fn of(request: &ScopeRequest<'_>) -> Self {
        Self {
            unit: name::unit_name(request),
            description: name::description(request),
            pid: request.pid,
            memory_high_bytes: request
                .memory_high
                .map(|level| level.get().saturating_mul(1024 * 1024)),
        }
    }
}

/// The scope a process is in now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Placement {
    /// The unit name, as `systemctl --user status <unit>` takes it.
    pub unit: String,
    /// The optional properties (`OOMPolicy`, which systemd knows from version 253) that this
    /// manager refused and the scope was made without. Empty when it took them all.
    pub dropped: Vec<&'static str>,
}

impl Placement {
    /// The words that follow the unit in an event or a line when the manager did not take every
    /// property: empty when it took them all.
    pub(crate) fn dropped_note(&self) -> String {
        if self.dropped.is_empty() {
            String::new()
        } else {
            format!(
                " (this systemd does not know {}, so the scope is made without it)",
                self.dropped.join(", ")
            )
        }
    }
}

/// Why the host has no user manager to ask, which is not a failure of anything.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum Unavailable {
    #[error("switched off with {SCOPES_VARIABLE}")]
    Disabled,
    #[cfg(not(target_os = "linux"))]
    #[error("systemd user scopes exist on Linux only")]
    Platform,
    #[cfg(all(target_os = "linux", not(feature = "systemd-scope")))]
    #[error("this build has no D-Bus support (the systemd-scope feature)")]
    NotBuilt,
    #[cfg(all(target_os = "linux", feature = "systemd-scope"))]
    #[error("no runtime directory (XDG_RUNTIME_DIR) to find a user manager in")]
    NoRuntimeDir,
    #[cfg(all(target_os = "linux", feature = "systemd-scope"))]
    #[error("no systemd user manager listens at {}", .socket.display())]
    NoUserManager { socket: PathBuf },
    #[error("a test process never reaches the real user manager")]
    TestProcess,
}

/// Why a process is not in a scope of its own.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ScopeError {
    /// The host has nothing to ask. Transparent: the reason is the whole message.
    #[error(transparent)]
    Unavailable(#[from] Unavailable),
    /// The request could not be put into a D-Bus message.
    #[cfg(all(target_os = "linux", feature = "systemd-scope"))]
    #[error("cannot encode the request for the systemd user manager: {0}")]
    Encode(#[source] zbus::Error),
    /// The manager answered with an error (an unknown property, a unit of that name).
    #[cfg(all(target_os = "linux", feature = "systemd-scope"))]
    #[error("the systemd user manager did not accept the scope: {name}: {message}")]
    Refused { name: String, message: String },
    /// The conversation with the manager broke: the handshake was refused, the socket closed, the
    /// answer made no sense.
    #[cfg(all(target_os = "linux", feature = "systemd-scope"))]
    #[error("cannot talk to the systemd user manager: {0}")]
    Wire(#[source] io::Error),
    /// The thread of the call could not be started.
    #[cfg(all(target_os = "linux", feature = "systemd-scope"))]
    #[error("cannot start the thread that asks the systemd user manager: {0}")]
    Thread(#[source] io::Error),
    #[cfg(all(target_os = "linux", feature = "systemd-scope"))]
    #[error("the systemd user manager did not answer within {} ms", .limit.as_millis())]
    TimedOut { limit: Duration },
    /// The process ended before the check could see it in its scope.
    #[error("process {pid} ended before it was seen in {unit}")]
    Gone { pid: Pid, unit: String },
    /// The cgroup of the process cannot be read.
    #[error("cannot read the cgroup of process {pid}: {source}")]
    Unreadable {
        pid: Pid,
        #[source]
        source: io::Error,
    },
    /// The manager queued the scope, and the process is still in another cgroup after the wait:
    /// the move was refused (the scope's job failed; the manager says why in its journal).
    #[error("the systemd user manager accepted {unit} but process {pid} is still in {found}")]
    NotMoved {
        unit: String,
        pid: Pid,
        found: String,
    },
}

impl ScopeError {
    /// Whether the call may have taken effect although it failed: the answer did not come, or came
    /// broken. The manager acts on a call as it reads it, so the scope can exist with the process
    /// in it, and the placement looks at the process before it reports the failure.
    pub(crate) fn may_have_landed(&self) -> bool {
        #[cfg(all(target_os = "linux", feature = "systemd-scope"))]
        return matches!(self, Self::TimedOut { .. } | Self::Wire(_));
        #[cfg(not(all(target_os = "linux", feature = "systemd-scope")))]
        return false;
    }

    /// Whether this is the expected absence of a user manager rather than a failure: the event
    /// that tells the person is an `info` for it and a `warn` for the rest.
    pub(crate) fn is_expected_absence(&self) -> bool {
        matches!(self, Self::Unavailable(_))
    }

    /// The platform has no systemd at all (Windows, macOS): there is nothing to say about scopes on
    /// it, at every start (WIN-139).
    #[cfg(not(target_os = "linux"))]
    pub(crate) fn is_platform_absence(&self) -> bool {
        matches!(self, Self::Unavailable(Unavailable::Platform))
    }

    /// Linux has systemd, or says why not in its own words: every outcome is told.
    #[cfg(target_os = "linux")]
    pub(crate) fn is_platform_absence(&self) -> bool {
        false
    }
}

/// The systemd user manager as the placement needs it: the one call, and what it reads of the
/// kernel afterwards.
pub(crate) trait UserManager: Debug + Send + Sync {
    /// Asks for a transient scope holding exactly `scope.pid`. A manager that does not know an
    /// optional property is asked again without it, once; the names it did not take are the
    /// answer.
    fn start_scope(&self, scope: &TransientScope) -> Result<Vec<&'static str>, ScopeError>;
    /// The cgroup path (`/user.slice/.../name.scope`) `pid` is in now.
    fn cgroup_of(&self, pid: Pid) -> io::Result<String>;
}

/// Puts the process of `request` in a transient scope through `manager`, and returns once the
/// process is seen in it (for at most `patience`). Nothing is undone on failure: a process that
/// did not move stays where it is, which is where it would have been without the call.
///
/// # Errors
///
/// [`ScopeError`], see its variants.
pub(crate) fn place(
    manager: &dyn UserManager,
    request: &ScopeRequest<'_>,
    patience: Duration,
) -> Result<Placement, ScopeError> {
    place_scope(manager, &TransientScope::of(request), patience)
}

/// How long the process is looked at after a call that failed without a refusal (it timed out, or
/// the answer was broken) before the failure is reported.
const LANDED_PATIENCE: Duration = Duration::from_millis(500);

/// [`place`] for a scope that is already described: the probe of the real manager names its own.
pub(crate) fn place_scope(
    manager: &dyn UserManager,
    scope: &TransientScope,
    patience: Duration,
) -> Result<Placement, ScopeError> {
    match manager.start_scope(scope) {
        Ok(dropped) => seen_in_scope(manager, scope, patience, dropped),
        Err(error) if error.may_have_landed() => {
            // the call may have worked although the answer did not come: the process says
            seen_in_scope(manager, scope, LANDED_PATIENCE.min(patience), Vec::new()).or(Err(error))
        }
        Err(error) => Err(error),
    }
}

/// Waits up to `patience` for the process of `scope` to be listed in it.
fn seen_in_scope(
    manager: &dyn UserManager,
    scope: &TransientScope,
    patience: Duration,
    dropped: Vec<&'static str>,
) -> Result<Placement, ScopeError> {
    let deadline = Instant::now() + patience;
    loop {
        let found = cgroup_seen(manager, scope)?;
        if cgroup_unit(&found) == scope.unit {
            return Ok(Placement {
                unit: scope.unit.clone(),
                dropped,
            });
        }
        if Instant::now() >= deadline {
            return Err(ScopeError::NotMoved {
                unit: scope.unit.clone(),
                pid: scope.pid,
                found: cgroup_unit(&found).to_owned(),
            });
        }
        std::thread::sleep(PLACEMENT_POLL);
    }
}

/// The cgroup path `scope.pid` is in now, or why that cannot be said.
fn cgroup_seen(manager: &dyn UserManager, scope: &TransientScope) -> Result<String, ScopeError> {
    manager.cgroup_of(scope.pid).map_err(|source| {
        if source.kind() == io::ErrorKind::NotFound {
            ScopeError::Gone {
                pid: scope.pid,
                unit: scope.unit.clone(),
            }
        } else {
            ScopeError::Unreadable {
                pid: scope.pid,
                source,
            }
        }
    })
}

/// The unit a cgroup path ends in; the path itself for the root.
fn cgroup_unit(path: &str) -> &str {
    path.rsplit('/')
        .find(|part| !part.is_empty())
        .unwrap_or(path)
}

/// What the placement reads of the process around it, so that a test names all of it.
#[derive(Clone, Debug)]
pub(crate) struct Surroundings {
    /// The value of [`SCOPES_VARIABLE`].
    pub switch: Option<std::ffi::OsString>,
    /// `XDG_RUNTIME_DIR`: where the user manager's socket is.
    pub runtime_dir: Option<PathBuf>,
    /// Whether this process is a test (`platform::paths::is_test_process`).
    pub test_process: bool,
}

impl Surroundings {
    /// This process's own: its environment, and whether it is a test.
    pub(crate) fn of_process() -> Self {
        Self {
            switch: std::env::var_os(SCOPES_VARIABLE),
            runtime_dir: std::env::var_os("XDG_RUNTIME_DIR")
                .filter(|dir| !dir.is_empty())
                .map(PathBuf::from),
            test_process: crate::platform::paths::is_test_process(),
        }
    }

    /// The manager of this machine, or why there is none. Every refusal is decided here, before
    /// any socket is opened.
    pub(crate) fn manager(&self) -> Result<Box<dyn UserManager>, Unavailable> {
        // A test is refused before the person's switch is read: the gate switches the scopes off
        // for the programs its tests start, and the test process itself is still told what it is.
        if self.test_process {
            return Err(Unavailable::TestProcess);
        }
        if switched_off(self.switch.as_deref()) {
            return Err(Unavailable::Disabled);
        }
        system_manager(self.runtime_dir.as_deref())
    }
}

/// Whether the value of [`SCOPES_VARIABLE`] turns the scopes off.
fn switched_off(value: Option<&OsStr>) -> bool {
    value.is_some_and(|value| {
        let value = value.to_string_lossy();
        ["0", "off", "false", "no"]
            .iter()
            .any(|off| value.trim().eq_ignore_ascii_case(off))
    })
}

/// Puts the process of `request` in a transient scope of the user manager of this machine.
///
/// # Errors
///
/// [`ScopeError`]; [`Unavailable`] for every host without a user manager, a test process and a
/// person who switched it off.
pub(crate) fn place_in_system_scope(request: &ScopeRequest<'_>) -> Result<Placement, ScopeError> {
    let manager = Surroundings::of_process().manager()?;
    place(&*manager, request, PLACEMENT_PATIENCE)
}

#[cfg(all(target_os = "linux", feature = "systemd-scope"))]
fn system_manager(
    runtime_dir: Option<&std::path::Path>,
) -> Result<Box<dyn UserManager>, Unavailable> {
    let runtime_dir = runtime_dir.ok_or(Unavailable::NoRuntimeDir)?;
    Ok(Box::new(SystemManager {
        socket: runtime_dir.join("systemd").join("private"),
    }))
}

#[cfg(all(target_os = "linux", not(feature = "systemd-scope")))]
fn system_manager(
    _runtime_dir: Option<&std::path::Path>,
) -> Result<Box<dyn UserManager>, Unavailable> {
    Err(Unavailable::NotBuilt)
}

#[cfg(not(target_os = "linux"))]
fn system_manager(
    _runtime_dir: Option<&std::path::Path>,
) -> Result<Box<dyn UserManager>, Unavailable> {
    Err(Unavailable::Platform)
}

/// The user manager of the person this process runs as, reached on its private socket.
#[cfg(all(target_os = "linux", feature = "systemd-scope"))]
#[derive(Debug)]
struct SystemManager {
    socket: PathBuf,
}

#[cfg(all(target_os = "linux", feature = "systemd-scope"))]
impl UserManager for SystemManager {
    fn start_scope(&self, scope: &TransientScope) -> Result<Vec<&'static str>, ScopeError> {
        bus::start_within(&self.socket, scope, CALL_LIMIT)
    }

    fn cgroup_of(&self, pid: Pid) -> io::Result<String> {
        cgroup::path_of(pid)
    }
}
