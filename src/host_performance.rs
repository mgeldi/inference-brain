//! Reference-counted PPD holds protect backend preparation and resident processes.
//! Never writes ActiveProfile: other applications' holds remain independent.
//!
//! A hold is a protection, not a precondition. [`HoldPolicy::BestEffort`] (the default, from
//! `[settings].performance_hold`) lets a PC that has no system bus or no power-profiles daemon
//! start its models anyway: the failed hold is said once, as a [`NoticeLevel::Degraded`] notice
//! in plain words (the cause is logged), and the next acquisition tries again.
//! [`HoldPolicy::Required`] is the old behaviour for a person who asked for it: a hold that
//! cannot be taken refuses the start. The protected runner (`ib performance-run`) always
//! requires its hold.

use crate::config::HoldPolicy;
use crate::platform::process;
use crate::platform::stdio::error_line;
use crate::sync::LockExt;
use crate::units::Pid;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

/// What a [`ProfileProvider`] reports when it fails. The provider is a trait object with
/// implementations that know nothing of each other, so its errors are as open as the trait.
pub(crate) type ProviderError = Box<dyn std::error::Error + Send + Sync>;

/// Why a performance hold could not be taken or kept, or a protected command could not run. The
/// `Display` text of each variant is the message this module reported before the type existed.
#[derive(Debug, thiserror::Error)]
pub(crate) enum HostPerfError {
    /// The provider refused to take the hold.
    #[error("performance hold required: {0}")]
    HoldRequired(#[source] ProviderError),
    /// The hold was taken but the provider's state does not show it in effect.
    #[error("performance hold ineffective: Ok(({active:?}, {cookies:?}))")]
    HoldIneffective { active: String, cookies: Vec<u32> },
    /// The hold was taken but the provider's state could not be read to confirm it.
    #[error("performance hold ineffective: Err({:?})", .0.to_string())]
    HoldStateUnreadable(#[source] ProviderError),
    /// The hold is in effect but the CPU or scheduler has not followed it.
    #[error(transparent)]
    NotReady(ProviderError),
    #[error("protected spawn: {0}")]
    ProtectedSpawn(#[source] std::io::Error),
    #[error("protected wait: {0}")]
    ProtectedWait(#[source] std::io::Error),
    #[cfg(target_os = "linux")]
    #[error("protected signal handler: {0}")]
    ProtectedSignalHandler(#[source] std::io::Error),
    #[cfg(target_os = "linux")]
    #[error("protected subreaper: {0}")]
    ProtectedSubreaper(#[source] std::io::Error),
}

/// What a notice of the host performance hold tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoticeLevel {
    /// A hold that was in force is gone and being retried. Only the monitor of a hold reports it
    /// (`Shared::maintain`), which a build without the D-Bus guard does not have.
    #[cfg_attr(
        not(any(
            all(test, unix),
            all(target_os = "linux", feature = "host-performance")
        )),
        expect(
            dead_code,
            reason = "only the monitor of a D-Bus hold reports a lost one"
        )
    )]
    Lost,
    /// A hold could not be taken and the start went ahead without it ([`HoldPolicy::BestEffort`]).
    Degraded,
    /// A hold that was lost is back.
    Restored,
}

/// The words of the one notice of a start that went ahead without the hold. The cause (the
/// system's own text: a bus that is not there, a daemon that does not answer) is logged and is
/// not part of it.
#[cfg_attr(
    not(any(
        all(test, unix),
        all(target_os = "linux", feature = "host-performance")
    )),
    expect(
        dead_code,
        reason = "only the monitor of a D-Bus hold reports a lost one"
    )
)]
const LOST_NOTICE: &str = "This PC dropped its performance power profile while a model runs, and the daemon is trying to get it back. The details are in the daemon log.";

/// The words of a hold that is back after it was lost.
const RESTORED_NOTICE: &str = "This PC is back on its performance power profile.";

const DEGRADED_NOTICE: &str = "This PC would not switch to its performance power profile, so the model started without it. It may run slower. The details are in the daemon log.";

pub(crate) trait ProfileProvider: std::fmt::Debug + Send {
    fn hold(&mut self) -> Result<u32, ProviderError>;
    fn release(&mut self, cookie: u32);
    fn state(&mut self) -> Result<(String, Vec<u32>), ProviderError>;
    fn ready(&mut self) -> Result<(), ProviderError> {
        Ok(())
    }
    fn register(&mut self, _owner: Weak<Shared>) {}
    fn idle(&mut self) {}
}

/// Re-checks the hold every 200 ms until the last guard drops.
#[cfg(all(target_os = "linux", feature = "host-performance", not(test)))]
fn monitor_holds(weak: &Weak<Shared>) {
    loop {
        std::thread::sleep(Duration::from_millis(200));
        let Some(shared) = weak.upgrade() else {
            break;
        };
        shared.maintain();
    }
}

#[derive(Debug)]
struct State {
    provider: Option<Box<dyn ProfileProvider>>,
    cookie: Option<u32>,
    leases: usize,
    /// The text of the failure last reported as a notice, so one that persists is reported once.
    reported: Option<String>,
    notices: Vec<(NoticeLevel, String)>,
    /// What a failed hold means; set once from the catalog by the supervisor.
    policy: HoldPolicy,
    /// A start went ahead without its hold and said so: no second notice until a hold works again.
    degraded: bool,
}
#[derive(Debug)]
pub(crate) struct Shared(Mutex<State>);
#[derive(Clone, Debug)]
pub(crate) struct HostPerformance(Arc<Shared>);
#[derive(Debug)]
pub(crate) struct PerformanceLease(HostPerformance, Option<(Pid, u64)>);

impl HostPerformance {
    pub(crate) fn host() -> Self {
        Self::for_application("inference-brain", "Resident LLM backend")
    }

    pub(crate) fn for_application(application: &str, reason: &str) -> Self {
        #[cfg(all(target_os = "linux", feature = "host-performance", not(test)))]
        {
            let guard = Self::with_provider(Some(Box::new(SystemPpd {
                connection: None,
                owner: Weak::new(),
                application: application.into(),
                reason: reason.into(),
                sequence: 0,
                holds: std::collections::HashMap::new(),
                signal_owner: None,
                scheduler_pid: None,
            })));
            // Register recovery before the first hold; polling is only a fallback for
            // dropped D-Bus signals/service restarts, never the initial acquisition.
            let weak = Arc::downgrade(&guard.0);
            // Ends when the last guard drops and the weak reference no longer upgrades.
            let monitor = std::thread::Builder::new()
                .name("performance-hold-monitor".into())
                .spawn(move || monitor_holds(&weak));
            if let Err(error) = monitor {
                // The hold itself works without the monitor; only recovery after a D-Bus
                // restart is lost, so the model still starts.
                error_line!("[inference-brain] performance-hold monitor not started: {error}");
            }
            guard
        }
        #[cfg(not(all(target_os = "linux", feature = "host-performance", not(test))))]
        {
            // best effort: nothing is discarded, only the Linux build holds a power profile
            let _ = (application, reason);
            Self::with_provider(None)
        }
    }

    fn with_provider(provider: Option<Box<dyn ProfileProvider>>) -> Self {
        let guard = Self(Arc::new(Shared(Mutex::new(State {
            provider,
            cookie: None,
            leases: 0,
            reported: None,
            notices: Vec::new(),
            policy: HoldPolicy::Required,
            degraded: false,
        }))));
        if let Some(provider) = guard.0.0.lock_recover().provider.as_mut() {
            provider.register(Arc::downgrade(&guard.0));
        }
        guard
    }

    #[cfg(all(test, unix))]
    pub(crate) fn test_provider(provider: Box<dyn ProfileProvider>) -> Self {
        Self::with_provider(Some(provider))
    }

    pub(crate) fn acquire(&self) -> Result<PerformanceLease, HostPerfError> {
        let mut state = self.0.0.lock_recover();
        match state.ensure() {
            Ok(()) => state.degraded = false,
            Err(error) => {
                state.drop_unused_hold();
                if state.policy == HoldPolicy::Required {
                    return Err(error);
                }
                state.degrade(&error);
            }
        }
        state.leases += 1;
        Ok(PerformanceLease(self.clone(), None))
    }

    /// This host with `policy` as the meaning of a failed hold (the supervisor sets the
    /// catalog's `[settings].performance_hold`; the protected runner keeps `Required`).
    pub(crate) fn with_policy(self, policy: HoldPolicy) -> Self {
        self.0.0.lock_recover().policy = policy;
        self
    }

    /// What a failed hold means for this host.
    #[cfg(all(test, unix))]
    pub(crate) fn policy(&self) -> HoldPolicy {
        self.0.0.lock_recover().policy
    }

    pub(crate) fn notices(&self) -> Vec<(NoticeLevel, String)> {
        std::mem::take(&mut self.0.0.lock_recover().notices)
    }
}

impl State {
    fn ensure(&mut self) -> Result<(), HostPerfError> {
        let Some(provider) = self.provider.as_mut() else {
            return Ok(());
        };
        let previous = self.cookie;
        let observed = provider.state();
        if let Ok((active, cookies)) = &observed
            && active == "performance"
            && previous.is_some_and(|cookie| cookies.contains(&cookie))
        {
            provider.ready().map_err(HostPerfError::NotReady)?;
            self.reported = None;
            return Ok(());
        }
        // HoldProfile can fail or lose to a conflicting power-saver hold. Verify
        // both our cookie and the effective profile before admitting any work.
        let cookie = provider.hold().map_err(HostPerfError::HoldRequired)?;
        match provider.state() {
            Ok((active, cookies)) if active == "performance" && cookies.contains(&cookie) => {
                if let Err(error) = provider.ready() {
                    provider.release(cookie);
                    return Err(HostPerfError::NotReady(error));
                }
            }
            Ok((active, cookies)) => {
                provider.release(cookie);
                return Err(HostPerfError::HoldIneffective { active, cookies });
            }
            Err(error) => {
                provider.release(cookie);
                return Err(HostPerfError::HoldStateUnreadable(error));
            }
        }
        self.cookie = Some(cookie);
        if let Some(old) = previous {
            if observed
                .as_ref()
                .is_ok_and(|(_, cookies)| cookies.contains(&old))
            {
                provider.release(old);
            }
            error_line!("[inference-brain] performance hold restored (cookie {old} -> {cookie})");
            self.queue(NoticeLevel::Restored, RESTORED_NOTICE.to_owned());
        }
        self.reported = None;
        Ok(())
    }

    /// A hold that failed and has no lease behind it is forgotten and the provider told it may
    /// idle.
    fn drop_unused_hold(&mut self) {
        if self.leases != 0 {
            return;
        }
        self.cookie = None;
        if let Some(provider) = self.provider.as_mut() {
            provider.idle();
        }
    }

    /// A notice for the event log: its words are plain, and its cause is in the daemon log already.
    fn queue(&mut self, level: NoticeLevel, message: String) {
        // Bounded even when no supervisor (performance-run) consumes the notices.
        if self.notices.len() == 32 {
            self.notices.remove(0);
        }
        self.notices.push((level, message));
    }

    /// A hold that could not be taken under [`HoldPolicy::BestEffort`]: the cause goes to the
    /// log, the plain words to the notices, and only the first of a run of failures says either
    /// — a PC without a power-profiles service fails the same way at every start.
    fn degrade(&mut self, cause: &HostPerfError) {
        if self.degraded {
            return;
        }
        self.degraded = true;
        error_line!("[inference-brain] performance hold unavailable, starting without it: {cause}");
        self.queue(NoticeLevel::Degraded, DEGRADED_NOTICE.to_owned());
    }
}

impl Shared {
    #[cfg(any(
        all(test, unix),
        all(target_os = "linux", feature = "host-performance")
    ))]
    fn maintain(&self) {
        let mut state = self.0.lock_recover();
        // A start that went ahead without its hold has none to keep; the next start tries again.
        if state.leases == 0 || (state.degraded && state.cookie.is_none()) {
            return;
        }
        if let Err(error) = state.ensure() {
            let text = error.to_string();
            if state.reported.as_ref() != Some(&text) {
                error_line!("[inference-brain] performance protection lost; retrying: {text}");
                state.queue(NoticeLevel::Lost, LOST_NOTICE.to_owned());
            }
            state.reported = Some(text);
        }
    }
}

impl Clone for PerformanceLease {
    fn clone(&self) -> Self {
        self.0.0.0.lock_recover().leases += 1;
        Self(self.0.clone(), self.1)
    }
}

impl Drop for PerformanceLease {
    fn drop(&mut self) {
        let mut state = self.0.0.0.lock_recover();
        state.leases -= 1;
        if state.leases == 0 {
            if let Some(cookie) = state.cookie.take()
                && let Some(provider) = state.provider.as_mut()
            {
                provider.release(cookie);
            }
            if let Some(provider) = state.provider.as_mut() {
                provider.idle();
            }
            state.reported = None;
        }
    }
}

impl PerformanceLease {
    pub(crate) fn bind_process(&mut self, pid: Pid) {
        self.1 = process::birth(pid).map(|birth| (pid, birth));
    }
    /// Delayed reap is not proof of teardown. Keep a hold alive independently of
    /// the supervisor until its owned PID/process family has actually disappeared.
    pub(crate) fn retire(self, pid: Pid, group: bool) {
        if process_gone(pid, group, self.1) {
            return;
        }
        let lease = Arc::new(self);
        let retained = lease.clone();
        if let Err(error) = std::thread::Builder::new()
            .name(format!("performance-retire-{pid}"))
            .spawn(move || {
                while !process_gone(pid, group, retained.1) {
                    std::thread::sleep(Duration::from_millis(100));
                }
                drop(retained);
            })
        {
            error_line!(
                "[inference-brain] retaining performance hold: retirement monitor failed: {error}"
            );
            // Conservative leak keeps protection rather than releasing during teardown.
            std::mem::forget(lease);
        }
    }
}

#[cfg(unix)]
fn process_gone(pid: Pid, group: bool, birth: Option<(Pid, u64)>) -> bool {
    // A PID serving as a live PGID cannot be reused. A new leader with this
    // identifier proves the original family ended between retirement polls.
    if birth.is_some_and(|(owned, original)| {
        owned == pid && process::birth(pid).is_some_and(|now| now != original)
    }) {
        return true;
    }
    !if group {
        process::group_alive(pid)
    } else {
        process::alive(pid)
    }
}

/// Why the system power-profiles service or the CPU and scheduler state behind it failed a
/// request. Only the Linux build talks to it.
#[cfg(all(target_os = "linux", feature = "host-performance"))]
#[derive(Debug, thiserror::Error)]
enum PpdError {
    #[error(transparent)]
    Bus(#[from] zbus::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("system bus connection is not open")]
    BusClosed,
    #[error("system D-Bus unavailable")]
    BusUnavailable,
    #[error("{} is {value}", .path.display())]
    CpuNotPerformance {
        path: std::path::PathBuf,
        value: String,
    },
    #[error("configured scx Loader is unavailable")]
    ScxLoaderUnavailable,
    #[error("scx_lavd transition is incomplete: current scheduler {current:?}")]
    ScxLavdTransition { current: String },
    #[error("scx_lavd mode is {mode}; Gaming required")]
    ScxLavdMode { mode: u32 },
    #[error("scx_lavd --performance is not running yet")]
    ScxLavdNotRunning,
    #[error("CPU/scheduler performance transition not ready: {0}")]
    TransitionNotReady(#[source] Box<PpdError>),
}

#[cfg(all(target_os = "linux", feature = "host-performance", not(test)))]
#[derive(Debug)]
struct SystemPpd {
    connection: Option<zbus::blocking::Connection>,
    owner: Weak<Shared>,
    application: String,
    reason: String,
    sequence: u64,
    holds: std::collections::HashMap<u32, (String, String)>,
    signal_owner: Option<String>,
    scheduler_pid: Option<Pid>,
}

#[cfg(all(target_os = "linux", feature = "host-performance", not(test)))]
impl SystemPpd {
    fn proxy(&mut self) -> Result<zbus::blocking::Proxy<'static>, PpdError> {
        self.ensure_connection()?;
        let Some(connection) = self.connection.as_ref() else {
            return Err(PpdError::BusClosed);
        };
        let dbus = bus_proxy(connection)?;
        let (owner, path, interface) = power_profiles_service(&dbus)?;
        if self
            .signal_owner
            .as_ref()
            .is_some_and(|previous| previous != &owner)
        {
            // Unique-owner streams do not watch NameOwnerChanged. Closing the
            // old connection wakes its blocked iterator and retires its listener.
            drop(dbus);
            self.close_connection();
            return self.proxy();
        }
        // Address the unique service instance: a restart cannot redirect a
        // stale numeric cookie to a foreign application's new hold.
        let proxy: zbus::blocking::Proxy<'static> = zbus::blocking::proxy::Builder::new(connection)
            .destination(owner.clone())
            .and_then(|builder| builder.path(path))
            .and_then(|builder| builder.interface(interface))
            .and_then(|builder| {
                builder
                    .cache_properties(zbus::proxy::CacheProperties::No)
                    .build()
            })?;
        if self.signal_owner.as_ref() != Some(&owner) {
            self.listen_for_releases(&proxy)?;
            self.signal_owner = Some(owner);
        }
        Ok(proxy)
    }

    /// Opens the system bus connection, replacing one that has closed.
    fn ensure_connection(&mut self) -> Result<(), PpdError> {
        if self
            .connection
            .as_ref()
            .is_some_and(|connection| connection.is_closed())
        {
            self.connection = None;
            self.signal_owner = None;
        }
        if self.connection.is_none() {
            self.connection = Some(
                zbus::blocking::connection::Builder::system()
                    .and_then(|builder| builder.method_timeout(Duration::from_secs(2)).build())?,
            );
        }
        Ok(())
    }

    fn close_connection(&mut self) {
        if let Some(old) = self.connection.take() {
            // best effort: a replaced bus connection has nothing left to report
            let _ = old.close();
        }
        self.signal_owner = None;
    }

    /// Starts the thread that re-checks the hold whenever the service says a profile was released.
    fn listen_for_releases(&self, proxy: &zbus::blocking::Proxy<'_>) -> Result<(), PpdError> {
        let signals = proxy.receive_signal("ProfileReleased")?;
        let weak = self.owner.clone();
        std::thread::Builder::new()
            .name("performance-hold-signals".into())
            .spawn(move || maintain_on_signals(signals, &weak))?;
        Ok(())
    }

    fn published_holds(
        proxy: &zbus::blocking::Proxy<'_>,
    ) -> Result<Vec<(String, String, String)>, PpdError> {
        let holds: Vec<std::collections::HashMap<String, zbus::zvariant::OwnedValue>> =
            proxy.get_property("ActiveProfileHolds")?;
        Ok(holds
            .iter()
            .filter_map(|hold| {
                Some((
                    <&str>::try_from(hold.get("ApplicationId")?).ok()?.into(),
                    <&str>::try_from(hold.get("Reason")?).ok()?.into(),
                    <&str>::try_from(hold.get("Profile")?).ok()?.into(),
                ))
            })
            .collect())
    }

    fn hardware_ready(&mut self) -> Result<(), PpdError> {
        cpu_policies_performing()?;
        if !self.lavd_selected()? {
            return Ok(());
        }
        self.confirm_lavd_performance()
    }

    /// Whether `scx_lavd` is the scheduler in use and so must run in performance mode. A loader
    /// that is configured or in use but absent, and a lavd that is on its way in or in the wrong
    /// mode, are not ready; no loader at all, or another scheduler, is nothing to check.
    fn lavd_selected(&self) -> Result<bool, PpdError> {
        let connection = self.connection.as_ref().ok_or(PpdError::BusUnavailable)?;
        let dbus = bus_proxy(connection)?;
        let present: bool = dbus.call("NameHasOwner", &("org.scx.Loader",))?;
        if !present {
            let configured = std::path::Path::new("/etc/scx_loader.toml").exists();
            let lavd_active = crate::platform::machine::sched_ext_scheduler()
                .is_some_and(|scheduler| scheduler.starts_with("lavd"));
            return if configured || lavd_active {
                Err(PpdError::ScxLoaderUnavailable)
            } else {
                Ok(false)
            };
        }
        let scheduler = zbus::blocking::Proxy::new(
            connection,
            "org.scx.Loader",
            "/org/scx/Loader",
            "org.scx.Loader",
        )?;
        let current: String = scheduler.get_property("CurrentScheduler")?;
        let expected: String = scheduler.get_property("DefaultScheduler")?;
        if current != "scx_lavd" {
            return if expected == "scx_lavd" {
                Err(PpdError::ScxLavdTransition { current })
            } else {
                Ok(false)
            };
        }
        let mode: u32 = scheduler.get_property("SchedulerMode")?;
        if mode != 1 {
            return Err(PpdError::ScxLavdMode { mode });
        }
        Ok(true)
    }

    /// Finds `scx_lavd --performance` among the running processes, starting with the one that
    /// was found last time.
    fn confirm_lavd_performance(&mut self) -> Result<(), PpdError> {
        if self.scheduler_pid.is_some_and(is_lavd_performance) {
            return Ok(());
        }
        self.scheduler_pid = crate::platform::process::running_pids()?
            .into_iter()
            .find(|pid| is_lavd_performance(*pid));
        if self.scheduler_pid.is_none() {
            return Err(PpdError::ScxLavdNotRunning);
        }
        Ok(())
    }
}

/// The system bus's own interface, which tells who owns a service name.
#[cfg(all(target_os = "linux", feature = "host-performance", not(test)))]
fn bus_proxy(
    connection: &zbus::blocking::Connection,
) -> Result<zbus::blocking::Proxy<'_>, zbus::Error> {
    zbus::blocking::Proxy::new(
        connection,
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
    )
}

/// The owner, object path and interface of the power-profiles service: the freedesktop name if
/// it is taken, else the older one.
#[cfg(all(target_os = "linux", feature = "host-performance", not(test)))]
fn power_profiles_service(
    dbus: &zbus::blocking::Proxy<'_>,
) -> Result<(String, &'static str, &'static str), PpdError> {
    let canonical: Result<String, _> =
        dbus.call("GetNameOwner", &("org.freedesktop.UPower.PowerProfiles",));
    Ok(match canonical {
        Ok(owner) => (
            owner,
            "/org/freedesktop/UPower/PowerProfiles",
            "org.freedesktop.UPower.PowerProfiles",
        ),
        Err(_) => (
            dbus.call::<_, _, String>("GetNameOwner", &("net.hadess.PowerProfiles",))?,
            "/net/hadess/PowerProfiles",
            "net.hadess.PowerProfiles",
        ),
    })
}

/// Re-checks the hold on every signal, until the shared state is gone.
#[cfg(all(target_os = "linux", feature = "host-performance", not(test)))]
fn maintain_on_signals(signals: impl IntoIterator, weak: &Weak<Shared>) {
    for _signal in signals {
        let Some(shared) = weak.upgrade() else {
            break;
        };
        shared.maintain();
    }
}

/// Every CPU frequency policy of an `amd-pstate-epp` driver must run the performance governor
/// and preference.
#[cfg(all(target_os = "linux", feature = "host-performance", not(test)))]
fn cpu_policies_performing() -> Result<(), PpdError> {
    for policy in crate::platform::machine::cpu_policies() {
        policy_performing(&policy)?;
    }
    Ok(())
}

#[cfg(all(target_os = "linux", feature = "host-performance", not(test)))]
fn policy_performing(policy: &crate::platform::machine::CpuPolicy) -> Result<(), PpdError> {
    if policy.read("scaling_driver")? != "amd-pstate-epp" {
        return Ok(());
    }
    for name in ["scaling_governor", "energy_performance_preference"] {
        let value = policy.read(name)?;
        if value != "performance" {
            return Err(PpdError::CpuNotPerformance {
                path: policy.file(name),
                value,
            });
        }
    }
    Ok(())
}

/// Whether `pid` is `scx_lavd` started with `--performance`.
#[cfg(all(target_os = "linux", feature = "host-performance", not(test)))]
fn is_lavd_performance(pid: Pid) -> bool {
    let Some(arguments) = crate::platform::process::command_line(pid) else {
        return false;
    };
    arguments.first().is_some_and(|program| {
        std::path::Path::new(program)
            .file_name()
            .is_some_and(|name| name == "scx_lavd")
    }) && arguments.iter().any(|argument| argument == "--performance")
}

#[cfg(all(target_os = "linux", feature = "host-performance", not(test)))]
impl ProfileProvider for SystemPpd {
    fn register(&mut self, owner: Weak<Shared>) {
        self.owner = owner;
    }
    fn hold(&mut self) -> Result<u32, ProviderError> {
        self.sequence += 1;
        let reason = format!(
            "{} (PID {}, hold {})",
            self.reason,
            std::process::id(),
            self.sequence
        );
        let application = self.application.clone();
        let proxy = self.proxy()?;
        let cookie = proxy.call("HoldProfile", &("performance", &reason, application))?;
        self.holds
            .insert(cookie, (reason, proxy.destination().as_str().into()));
        Ok(cookie)
    }
    fn release(&mut self, cookie: u32) {
        let Some((reason, owner)) = self.holds.remove(&cookie) else {
            return;
        };
        let application = self.application.clone();
        let result = (|| -> Result<(), PpdError> {
            let proxy = self.proxy()?;
            if proxy.destination().as_str() != owner {
                return Ok(());
            }
            let holds = Self::published_holds(&proxy)?;
            if !holds.iter().any(|(app, held_reason, profile)| {
                app == &application && held_reason == &reason && profile == "performance"
            }) {
                return Ok(());
            }
            Ok(proxy.call::<_, _, ()>("ReleaseProfile", &(cookie,))?)
        })();
        if let Err(error) = result {
            error_line!("[inference-brain] performance hold release: {error}");
        }
    }
    fn state(&mut self) -> Result<(String, Vec<u32>), ProviderError> {
        let proxy = self.proxy()?;
        let active = proxy.get_property("ActiveProfile")?;
        let holds = Self::published_holds(&proxy)?;
        let owner = proxy.destination().as_str();
        self.holds.retain(|_, (reason, held_owner)| {
            owner == held_owner
                && holds.iter().any(|(app, held_reason, profile)| {
                    app == &self.application && held_reason == reason && profile == "performance"
                })
        });
        Ok((active, self.holds.keys().copied().collect()))
    }
    fn idle(&mut self) {
        if let Some(connection) = self.connection.take() {
            // best effort: the bus connection is being dropped, there is no retry
            let _ = connection.close();
        }
        self.holds.clear();
        self.signal_owner = None;
    }
    fn ready(&mut self) -> Result<(), ProviderError> {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            match self.hardware_ready() {
                Ok(()) => return Ok(()),
                Err(error) if std::time::Instant::now() >= deadline => {
                    return Err(PpdError::TransitionNotReady(Box::new(error)).into());
                }
                Err(_) => std::thread::sleep(Duration::from_millis(25)),
            }
        }
    }
}

#[cfg(all(target_os = "linux", feature = "host-performance", not(test)))]
impl Drop for SystemPpd {
    fn drop(&mut self) {
        self.idle();
    }
}

/// CLI-only owner: Linux subreaping follows only this command's descendants,
/// including launchers that double-fork or leave the original process group.
#[cfg(target_os = "linux")]
pub(crate) fn run_protected(
    mut command: std::process::Command,
    _lease: PerformanceLease,
) -> Result<std::process::ExitStatus, HostPerfError> {
    use std::os::unix::process::CommandExt;
    let _signals =
        process::RunnerSignals::install().map_err(HostPerfError::ProtectedSignalHandler)?;
    let _subreaper = process::Subreaper::install().map_err(HostPerfError::ProtectedSubreaper)?;
    // A controlling terminal belongs to the caller's shell job. Inheriting its
    // group preserves foreground reads, pipeline siblings and bg/fg transitions.
    // Non-terminal commands keep the dedicated group used by protected runners.
    if crate::platform::tty::open_controlling_terminal().is_err() {
        command.process_group(0);
    }
    // Allowed by rule 6 (docs/development/style.md), which names this runner: it chooses its
    // process group itself (above; `spawn_owned` would always add one and break the terminal's
    // job control), arms the death signal below, and forks right here, on the main thread of
    // this command, which lives as long as the process, so the signal fires with the process.
    crate::platform::process::die_with_owner(&mut command, crate::platform::process::Signal::Kill);
    let mut child = command.spawn().map_err(HostPerfError::ProtectedSpawn)?;
    let mut forwarding = process::SignalForwarder::default();
    let root_status = loop {
        forwarding.forward();
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => {
                process::kill_descendants(Pid::from(std::process::id()));
                crate::platform::process::kill_and_reap(&mut child);
                break Err(HostPerfError::ProtectedWait(error));
            }
        }
    };
    loop {
        forwarding.forward();
        // This CLI process has no unrelated child jobs; as subreaper, every adopted child
        // belongs to the protected command's family.
        match process::reap_any_child() {
            Ok(process::Reaped::One) => continue,
            Ok(process::Reaped::NoChildren) => break,
            Ok(process::Reaped::NoneYet) => {}
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => error_line!(
                "[inference-brain] retaining performance hold while descendant wait retries: {error}"
            ),
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    root_status
}

pub(crate) fn exit_like_child(status: std::process::ExitStatus) -> ! {
    #[cfg(unix)]
    use std::os::unix::process::ExitStatusExt;
    #[cfg(unix)]
    if let Some(signal) = status.signal() {
        process::raise_default(signal);
        std::process::exit(128 + signal);
    }
    std::process::exit(status.code().unwrap_or(1));
}

#[cfg(all(test, unix))]
mod limits_tests;

#[cfg(all(test, unix))]
mod degrade_tests;

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    #[derive(Debug, Default)]
    struct FakeState {
        holds: usize,
        releases: Vec<u32>,
        cookies: Vec<u32>,
        fail: bool,
    }
    #[derive(Debug)]
    struct Fake(Arc<Mutex<FakeState>>);
    impl ProfileProvider for Fake {
        fn hold(&mut self) -> Result<u32, ProviderError> {
            let mut state = self.0.lock_recover();
            if state.fail {
                return Err("PPD unavailable".into());
            }
            state.holds += 1;
            let cookie = crate::units::saturating_u32_from_usize(state.holds);
            state.cookies.push(cookie);
            Ok(cookie)
        }
        fn release(&mut self, cookie: u32) {
            let mut state = self.0.lock_recover();
            state.releases.push(cookie);
            state.cookies.retain(|held| *held != cookie);
        }
        fn state(&mut self) -> Result<(String, Vec<u32>), ProviderError> {
            let state = self.0.lock_recover();
            Ok(("performance".into(), state.cookies.clone()))
        }
    }
    #[test]
    fn error_text_is_unchanged() {
        let io = || std::io::Error::other("denied");
        let provider = || -> ProviderError { "PPD unavailable".into() };
        #[allow(unused_mut)] // best-effort variants are added per platform below
        let mut cases = vec![
            (
                HostPerfError::HoldRequired(provider()),
                "performance hold required: PPD unavailable",
            ),
            (
                HostPerfError::HoldIneffective {
                    active: "balanced".into(),
                    cookies: vec![3, 7],
                },
                "performance hold ineffective: Ok((\"balanced\", [3, 7]))",
            ),
            (
                HostPerfError::HoldStateUnreadable(provider()),
                "performance hold ineffective: Err(\"PPD unavailable\")",
            ),
            (
                HostPerfError::NotReady("scheduler still Auto".into()),
                "scheduler still Auto",
            ),
            (
                HostPerfError::ProtectedSpawn(io()),
                "protected spawn: denied",
            ),
            (HostPerfError::ProtectedWait(io()), "protected wait: denied"),
        ];
        #[cfg(target_os = "linux")]
        cases.push((
            HostPerfError::ProtectedSignalHandler(io()),
            "protected signal handler: denied",
        ));
        #[cfg(target_os = "linux")]
        cases.push((
            HostPerfError::ProtectedSubreaper(io()),
            "protected subreaper: denied",
        ));
        for (error, text) in cases {
            assert_eq!(error.to_string(), text);
        }
    }

    #[cfg(all(target_os = "linux", feature = "host-performance"))]
    #[test]
    fn ppd_error_text_is_unchanged() {
        let cases = [
            (
                PpdError::Bus(zbus::Error::Failure("no reply".into())),
                zbus::Error::Failure("no reply".into()).to_string(),
            ),
            (PpdError::Io(std::io::Error::other("denied")), "denied".into()),
            (
                PpdError::BusClosed,
                "system bus connection is not open".into(),
            ),
            (PpdError::BusUnavailable, "system D-Bus unavailable".into()),
            (
                PpdError::CpuNotPerformance {
                    path: "/sys/devices/system/cpu/cpufreq/policy0/scaling_governor".into(),
                    value: "powersave".into(),
                },
                "/sys/devices/system/cpu/cpufreq/policy0/scaling_governor is powersave".into(),
            ),
            (
                PpdError::ScxLoaderUnavailable,
                "configured scx Loader is unavailable".into(),
            ),
            (
                PpdError::ScxLavdTransition {
                    current: "scx_rusty".into(),
                },
                "scx_lavd transition is incomplete: current scheduler \"scx_rusty\"".into(),
            ),
            (
                PpdError::ScxLavdMode { mode: 2 },
                "scx_lavd mode is 2; Gaming required".into(),
            ),
            (
                PpdError::ScxLavdNotRunning,
                "scx_lavd --performance is not running yet".into(),
            ),
            (
                PpdError::TransitionNotReady(Box::new(PpdError::ScxLavdNotRunning)),
                "CPU/scheduler performance transition not ready: scx_lavd --performance is not running yet"
                    .into(),
            ),
        ];
        for (error, text) in cases {
            assert_eq!(error.to_string(), text);
        }
    }

    #[cfg(all(target_os = "linux", feature = "host-performance"))]
    #[test]
    fn a_pass_through_ppd_error_prints_its_message_once() {
        for error in [
            PpdError::Bus(zbus::Error::Failure("distinctive bus failure".into())),
            PpdError::Io(std::io::Error::other("distinctive io failure")),
        ] {
            let message = error.to_string();
            let chain = crate::testkit::error_chain(&error);
            assert_eq!(chain, message, "the chain repeats the message of {error:?}");
        }
    }

    #[test]
    fn performance_hold_shared_lifetimes_release_only_after_last_lease() {
        let state = Arc::new(Mutex::new(FakeState::default()));
        let guard = HostPerformance::test_provider(Box::new(Fake(state.clone())));
        let first = guard.acquire().unwrap();
        let second = guard.acquire().unwrap();
        assert_eq!(state.lock_recover().holds, 1);
        drop(first);
        assert!(state.lock_recover().releases.is_empty());
        drop(second);
        assert_eq!(state.lock_recover().releases, vec![1]);
    }
    #[test]
    fn performance_hold_unavailable_fails_closed() {
        let state = Arc::new(Mutex::new(FakeState {
            fail: true,
            ..Default::default()
        }));
        let guard = HostPerformance::test_provider(Box::new(Fake(state)));
        assert!(guard.acquire().is_err());
    }
    #[test]
    fn performance_runner_keeps_hold_after_detached_parent_exits() {
        let temp = crate::testkit::TempDir::new("hold-descendant");
        let marker = temp.join("marker");
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "host_performance::tests::performance_runner_fixture",
                "--nocapture",
            ])
            .env("INFERENCE_BRAIN_PERFORMANCE_TEST_MARKER", &marker)
            .status()
            .unwrap();
        assert!(status.success());
        assert!(marker.exists());
    }
    #[test]
    fn performance_runner_fixture() {
        let Some(marker) = std::env::var_os("INFERENCE_BRAIN_PERFORMANCE_TEST_MARKER") else {
            return;
        };
        let state = Arc::new(Mutex::new(FakeState::default()));
        let guard = HostPerformance::test_provider(Box::new(Fake(state.clone())));
        let mut command = std::process::Command::new("sh");
        command
            .args([
                "-c",
                r#"setsid sh -c 'sleep 0.25; touch "$1"' sh "$1" & exit 7"#,
                "sh",
            ])
            .arg(&marker);
        let status = run_protected(command, guard.acquire().unwrap()).unwrap();
        assert_eq!(status.code(), Some(7));
        assert!(
            std::path::Path::new(&marker).exists(),
            "guard must await the detached descendant"
        );
        assert_eq!(state.lock_recover().releases, vec![1]);
    }

    #[test]
    fn performance_hold_recovers_canceled_cookie_without_releasing_other_application() {
        let state = Arc::new(Mutex::new(FakeState::default()));
        let guard = HostPerformance::test_provider(Box::new(Fake(state.clone())));
        let lease = guard.acquire().unwrap();
        state.lock_recover().cookies = vec![900]; // Independent game/desktop hold.
        guard.0.maintain();
        assert_eq!(state.lock_recover().cookies, vec![900, 2]);
        assert!(state.lock_recover().releases.is_empty());
        drop(lease);
        assert_eq!(state.lock_recover().cookies, vec![900]);
        assert_eq!(state.lock_recover().releases, vec![2]);
        assert!(
            guard
                .notices()
                .iter()
                .any(|(level, message)| *level == NoticeLevel::Restored
                    && message.contains("back on"))
        );
    }
    /// A provider whose profile is in effect but whose scheduler transition finishes later.
    #[derive(Debug)]
    struct Transition {
        profile: Fake,
        ready: Arc<std::sync::atomic::AtomicBool>,
    }
    impl ProfileProvider for Transition {
        fn hold(&mut self) -> Result<u32, ProviderError> {
            self.profile.hold()
        }
        fn release(&mut self, cookie: u32) {
            self.profile.release(cookie);
        }
        fn state(&mut self) -> Result<(String, Vec<u32>), ProviderError> {
            self.profile.state()
        }
        fn ready(&mut self) -> Result<(), ProviderError> {
            if self.ready.load(std::sync::atomic::Ordering::SeqCst) {
                Ok(())
            } else {
                Err("scheduler still Auto".into())
            }
        }
    }
    #[test]
    fn performance_hold_does_not_admit_work_before_cpu_scheduler_transition() {
        let state = Arc::new(Mutex::new(FakeState::default()));
        let ready = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let guard = HostPerformance::test_provider(Box::new(Transition {
            profile: Fake(state.clone()),
            ready: ready.clone(),
        }));
        assert!(
            guard.acquire().is_err(),
            "no child/hook may start before hardware transition"
        );
        assert_eq!(state.lock_recover().releases, vec![1]);
        ready.store(true, std::sync::atomic::Ordering::SeqCst);
        let lease = guard.acquire().unwrap();
        drop(lease);
        assert_eq!(state.lock_recover().releases, vec![1, 2]);
    }
    #[test]
    fn performance_runner_forwards_termination_to_thread_forked_detached_child() {
        use std::process::{Command, Stdio};
        let temp = crate::testkit::TempDir::new("hold-signal");
        let marker = temp.join("marker");
        let mut wrapper = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "host_performance::tests::performance_runner_signal_fixture",
                "--nocapture",
            ])
            .env("INFERENCE_BRAIN_PERFORMANCE_SIGNAL_MARKER", &marker)
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        // The fixture's forked child creates the marker and writes its pid as two steps, so the
        // file exists before it holds a number: the test waits for the pid to read, not for the
        // file. Reading the empty one is the `ParseIntError { kind: Empty }` this test showed on
        // a loaded gate, where the gap between the two writes is the scheduler's.
        let child = crate::testkit::wait_for(
            "the fixture child to write its pid",
            crate::testkit::PATIENCE,
            || {
                std::fs::read_to_string(&marker)
                    .ok()?
                    .trim()
                    .parse::<u32>()
                    .ok()
            },
        );
        process::signal_pid(
            Pid::from(wrapper.id()),
            process::Scope::Process,
            process::Signal::Terminate,
        )
        .unwrap();
        // The runner's own exit is the effect asked for, so it is waited for up to `PATIENCE`.
        // The loop keeps the test's cleanup on the way out, so a failure leaves no detached
        // child behind; the sleep is the poll between two `try_wait`s.
        let deadline = std::time::Instant::now() + crate::testkit::PATIENCE;
        let status = loop {
            if let Some(status) = wrapper.try_wait().unwrap() {
                break status;
            }
            if std::time::Instant::now() >= deadline {
                // best effort: the detached child may have exited since the last look
                let _ = process::signal_pid(
                    Pid::from(child),
                    process::Scope::Process,
                    process::Signal::Kill,
                );
                wrapper.kill().unwrap();
                wrapper.wait().unwrap();
                panic!("protected termination did not finish for threaded detached child");
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        assert!(status.success());
        // The runner's guard kills the detached child's group on its way out, and the death of a
        // process this test does not own is observable only after the fact: an instant `alive`
        // probe of a child that is on its way out is a negative assertion the scheduler decides.
        crate::testkit::wait_until(
            "the detached child to be gone",
            crate::testkit::PATIENCE,
            || !process::alive(Pid::from(child)),
        );
    }
    #[test]
    fn performance_runner_signal_fixture() {
        use std::os::unix::process::ExitStatusExt;
        let Some(marker) = std::env::var_os("INFERENCE_BRAIN_PERFORMANCE_SIGNAL_MARKER") else {
            return;
        };
        let state = Arc::new(Mutex::new(FakeState::default()));
        let guard = HostPerformance::test_provider(Box::new(Fake(state.clone())));
        // The fork belongs to a live non-leader task; the child leaves its group.
        let script = "import os, threading, time, sys\ndef worker():\n    pid = os.fork()\n    if pid == 0:\n        os.setsid()\n        open(sys.argv[1], 'w').write(str(os.getpid()))\n    while True: time.sleep(1)\nthreading.Thread(target=worker).start()\nwhile True: time.sleep(1)\n";
        let mut command = std::process::Command::new("python3");
        command
            .args(["-W", "ignore::DeprecationWarning", "-c", script])
            .arg(marker);
        let status = run_protected(command, guard.acquire().unwrap()).unwrap();
        assert_eq!(status.signal(), Some(libc::SIGTERM));
        assert_eq!(state.lock_recover().releases, vec![1]);
    }
    #[test]
    fn performance_hold_disconnects_idle_provider_after_failed_last_release() {
        #[derive(Debug)]
        struct FailingRelease(Arc<Mutex<Vec<&'static str>>>);
        impl ProfileProvider for FailingRelease {
            fn hold(&mut self) -> Result<u32, ProviderError> {
                self.0.lock_recover().push("hold");
                Ok(1)
            }
            fn state(&mut self) -> Result<(String, Vec<u32>), ProviderError> {
                Ok(("performance".into(), vec![1]))
            }
            fn release(&mut self, _: u32) {
                self.0.lock_recover().push("release failed");
            }
            fn idle(&mut self) {
                self.0.lock_recover().push("disconnect");
            }
        }
        let events = Arc::new(Mutex::new(Vec::new()));
        let guard = HostPerformance::test_provider(Box::new(FailingRelease(events.clone())));
        let lease = guard.acquire().unwrap();
        drop(lease);
        assert_eq!(
            *events.lock_recover(),
            vec!["hold", "release failed", "disconnect"]
        );
    }
}

#[cfg(windows)]
fn process_gone(pid: Pid, _group: bool, birth: Option<(Pid, u64)>) -> bool {
    !crate::platform::process::alive(pid)
        || birth
            .is_some_and(|(_, stamp)| process::birth(pid).is_some_and(|current| current != stamp))
}
#[cfg(windows)]
pub(crate) fn run_protected(
    mut command: std::process::Command,
    _lease: PerformanceLease,
) -> Result<std::process::ExitStatus, HostPerfError> {
    let mut child =
        crate::platform::process::spawn(&mut command).map_err(HostPerfError::ProtectedSpawn)?;
    let status = child.wait().map_err(HostPerfError::ProtectedWait);
    crate::platform::process::release_owned(Pid::from(child.id()));
    status
}
