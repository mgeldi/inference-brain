//! The placement logic against a user manager the test answers for: what is asked, what is
//! proved, and every way it ends. No real unit is ever created (`bus_tests` holds the wire).

use super::*;
use crate::sync::LockExt;
use crate::testkit::TempDir;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// What the fake manager does with a scope it is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Behaviour {
    /// The process is in the scope when the call returns.
    MovesAtOnce,
    /// The process arrives after this many looks at its cgroup.
    MovesAfterLooks(u32),
    /// The call succeeds and the process stays where it was (a process the manager may not move).
    LeavesIt,
    /// The process ends while the call is made.
    ProcessEnds,
    /// The call fails.
    Refuses,
    /// The process is in the scope; the manager did not know `OOMPolicy` and left it out.
    DropsOomPolicy,
    /// The call times out although it worked: the process is in the scope.
    #[cfg(all(target_os = "linux", feature = "systemd-scope"))]
    MovesButTimesOut,
    /// The call times out and did nothing.
    #[cfg(all(target_os = "linux", feature = "systemd-scope"))]
    TimesOut,
}

/// Where a program that the desktop's launcher started lives: below the user manager.
fn launched() -> String {
    scope_path("app-launcher.scope")
}
/// Where a program started from a login shell lives: in the session's scope.
const SESSION: &str = "/user.slice/user-1000.slice/session-1.scope";

#[derive(Debug, Default)]
struct State {
    asked: Vec<TransientScope>,
    cgroups: HashMap<Pid, String>,
    looks: u32,
    pending: Option<(Pid, String, u32)>,
}

#[derive(Debug, Clone)]
struct FakeManager {
    behaviour: Behaviour,
    state: Arc<Mutex<State>>,
}

impl FakeManager {
    /// A manager that holds `pid` in `cgroup` until it is asked to move it.
    fn holding(behaviour: Behaviour, pid: u32, cgroup: &str) -> Self {
        let manager = Self {
            behaviour,
            state: Arc::default(),
        };
        manager
            .state
            .lock_recover()
            .cgroups
            .insert(Pid::from(pid), cgroup.to_owned());
        manager
    }

    fn asked(&self) -> Vec<TransientScope> {
        self.state.lock_recover().asked.clone()
    }

    fn looks(&self) -> u32 {
        self.state.lock_recover().looks
    }
}

/// Where the fake manager puts a scope: below itself, in `app.slice`.
fn scope_path(unit: &str) -> String {
    // the manager's own unit name is built, not written, so that no line reads as an e-mail address
    format!(
        "/user.slice/user-1000.slice/{}/app.slice/{unit}",
        manager_unit()
    )
}

fn manager_unit() -> String {
    format!("user@{}.service", 1000)
}

impl UserManager for FakeManager {
    fn start_scope(&self, scope: &TransientScope) -> Result<Vec<&'static str>, ScopeError> {
        let mut state = self.state.lock_recover();
        state.asked.push(scope.clone());
        match self.behaviour {
            Behaviour::Refuses => Err(Unavailable::Disabled.into()),
            Behaviour::MovesAtOnce => {
                state.cgroups.insert(scope.pid, scope_path(&scope.unit));
                Ok(Vec::new())
            }
            Behaviour::DropsOomPolicy => {
                state.cgroups.insert(scope.pid, scope_path(&scope.unit));
                Ok(vec!["OOMPolicy"])
            }
            Behaviour::MovesAfterLooks(looks) => {
                state.pending = Some((scope.pid, scope_path(&scope.unit), looks));
                Ok(Vec::new())
            }
            Behaviour::LeavesIt => Ok(Vec::new()),
            Behaviour::ProcessEnds => {
                state.cgroups.remove(&scope.pid);
                Ok(Vec::new())
            }
            #[cfg(all(target_os = "linux", feature = "systemd-scope"))]
            Behaviour::MovesButTimesOut => {
                state.cgroups.insert(scope.pid, scope_path(&scope.unit));
                Err(ScopeError::TimedOut {
                    limit: Duration::from_secs(2),
                })
            }
            #[cfg(all(target_os = "linux", feature = "systemd-scope"))]
            Behaviour::TimesOut => Err(ScopeError::TimedOut {
                limit: Duration::from_secs(2),
            }),
        }
    }

    fn cgroup_of(&self, pid: Pid) -> io::Result<String> {
        let mut state = self.state.lock_recover();
        state.looks += 1;
        if let Some((moved, path, after)) = state.pending.clone()
            && state.looks > after
        {
            state.cgroups.insert(moved, path);
            state.pending = None;
        }
        state
            .cgroups
            .get(&pid)
            .cloned()
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
    }
}

const PATIENCE: Duration = Duration::from_millis(100);

fn backend(pid: u32, memory_high: Option<Mib>) -> ScopeRequest<'static> {
    ScopeRequest {
        role: ScopeRole::Backend,
        label: "synthetic-model",
        pid: Pid::from(pid),
        memory_high,
    }
}

#[test]
fn a_backend_is_asked_for_its_own_named_scope_holding_its_process() {
    let manager = FakeManager::holding(Behaviour::MovesAtOnce, 4242, &launched());

    let placement = place(&manager, &backend(4242, None), PATIENCE).expect("placed");

    assert_eq!(
        placement.unit,
        "inference-brain-backend-synthetic-model-4242.scope"
    );
    assert_eq!(
        manager.asked(),
        vec![TransientScope {
            unit: "inference-brain-backend-synthetic-model-4242.scope".into(),
            description: "Inference Brain backend synthetic-model (pid 4242)".into(),
            pid: Pid::from(4242),
            memory_high_bytes: None,
        }]
    );
}

#[test]
fn the_daemon_is_asked_for_a_scope_without_a_model_in_its_name() {
    let manager = FakeManager::holding(Behaviour::MovesAtOnce, 900, &launched());
    let request = ScopeRequest {
        role: ScopeRole::Daemon,
        label: "",
        pid: Pid::from(900),
        memory_high: None,
    };

    let placement = place(&manager, &request, PATIENCE).expect("placed");

    assert_eq!(placement.unit, "inference-brain-daemon-900.scope");
}

#[test]
fn a_memory_level_goes_to_the_manager_in_bytes() {
    let manager = FakeManager::holding(Behaviour::MovesAtOnce, 7, &launched());

    place(&manager, &backend(7, Some(Mib::from(2048))), PATIENCE).expect("placed");

    assert_eq!(
        manager.asked()[0].memory_high_bytes,
        Some(2048 * 1024 * 1024)
    );
    assert_eq!(
        TransientScope::of(&backend(7, Some(Mib::from(u64::MAX)))).memory_high_bytes,
        Some(u64::MAX),
        "a level too large for bytes is the largest there is, not a wrapped small one"
    );
}

#[test]
fn a_manager_that_says_no_ends_the_placement_without_waiting_for_a_move() {
    let manager = FakeManager::holding(Behaviour::Refuses, 5, &launched());

    let error = place(&manager, &backend(5, None), PATIENCE).expect_err("refused");

    assert!(error.is_expected_absence(), "{error}");
    assert_eq!(manager.looks(), 0, "nothing to wait for after a refusal");
}

#[test]
fn a_move_that_arrives_late_is_waited_for() {
    let manager = FakeManager::holding(Behaviour::MovesAfterLooks(3), 11, &launched());

    let placement = place(&manager, &backend(11, None), Duration::from_secs(5)).expect("placed");

    assert!(placement.unit.ends_with("-11.scope"));
    assert!(manager.looks() > 3, "looked {} times", manager.looks());
}

#[test]
fn a_process_the_manager_did_not_move_is_named_with_the_cgroup_it_is_in() {
    let manager = FakeManager::holding(Behaviour::LeavesIt, 12, &launched());

    let error = place(&manager, &backend(12, None), PATIENCE).expect_err("not moved");

    assert!(!error.is_expected_absence());
    let text = error.to_string();
    assert!(
        text.contains("app-launcher.scope") && text.contains("process 12"),
        "{text}"
    );
    assert!(matches!(error, ScopeError::NotMoved { .. }), "{error:?}");
}

#[test]
fn a_process_that_ends_during_the_placement_is_gone_not_unmoved() {
    let manager = FakeManager::holding(Behaviour::ProcessEnds, 13, &launched());

    let error = place(&manager, &backend(13, None), PATIENCE).expect_err("gone");

    assert!(matches!(error, ScopeError::Gone { .. }), "{error:?}");
}

#[test]
fn a_property_the_manager_left_out_is_named_in_the_placement() {
    let manager = FakeManager::holding(Behaviour::DropsOomPolicy, 16, &launched());

    let placement = place(&manager, &backend(16, None), PATIENCE).expect("placed");

    assert_eq!(placement.dropped, ["OOMPolicy"]);
    assert!(
        placement.dropped_note().contains("does not know OOMPolicy"),
        "{}",
        placement.dropped_note()
    );
    let whole = FakeManager::holding(Behaviour::MovesAtOnce, 17, &launched());
    let placed = place(&whole, &backend(17, None), PATIENCE).expect("placed");
    assert_eq!(
        placed.dropped_note(),
        "",
        "nothing to say when it took them all"
    );
}

#[cfg(all(target_os = "linux", feature = "systemd-scope"))]
#[test]
fn a_call_that_timed_out_but_worked_is_a_placement_not_a_warning() {
    // the manager acts on a call as it reads it; the answer may be lost after that
    let manager = FakeManager::holding(Behaviour::MovesButTimesOut, 18, &launched());

    let placement = place(&manager, &backend(18, None), PATIENCE).expect("the process is there");

    assert!(placement.unit.ends_with("-18.scope"));
}

#[cfg(all(target_os = "linux", feature = "systemd-scope"))]
#[test]
fn a_call_that_timed_out_and_did_nothing_is_reported_as_the_timeout() {
    let manager = FakeManager::holding(Behaviour::TimesOut, 19, &launched());

    let error = place(&manager, &backend(19, None), PATIENCE).expect_err("nothing moved");

    assert!(matches!(error, ScopeError::TimedOut { .. }), "{error:?}");
    assert!(error.may_have_landed());
}

#[test]
fn a_refusal_is_never_looked_into_for_a_move_that_may_have_happened() {
    let manager = FakeManager::holding(Behaviour::Refuses, 20, &launched());

    let error = place(&manager, &backend(20, None), PATIENCE).expect_err("refused");

    assert!(!error.may_have_landed());
    assert_eq!(manager.looks(), 0);
}

#[test]
fn a_process_in_a_login_sessions_scope_is_asked_for_a_scope_like_any_other() {
    // the user manager asks the system manager to attach a process it cannot move itself, so
    // where the process starts is no reason not to ask
    let manager = FakeManager::holding(Behaviour::MovesAtOnce, 14, SESSION);

    let placement = place(&manager, &backend(14, None), PATIENCE).expect("placed");

    assert!(placement.unit.ends_with("-14.scope"));
    assert_eq!(manager.asked().len(), 1);
}

#[test]
fn only_the_words_off_zero_false_and_no_switch_the_scopes_off() {
    for off in ["0", "off", "OFF", "false", "No", " off "] {
        assert!(switched_off(Some(OsStr::new(off))), "{off:?}");
    }
    for on in ["1", "on", "yes", "true", "", "disabled"] {
        assert!(!switched_off(Some(OsStr::new(on))), "{on:?}");
    }
    assert!(!switched_off(None), "unset is on");
}

fn surroundings(switch: Option<&str>, runtime_dir: Option<&Path>, test: bool) -> Surroundings {
    Surroundings {
        switch: switch.map(Into::into),
        runtime_dir: runtime_dir.map(Path::to_path_buf),
        test_process: test,
    }
}

fn refusal(surroundings: &Surroundings) -> Unavailable {
    match surroundings.manager() {
        Ok(manager) => panic!("a manager was handed out: {manager:?}"),
        Err(reason) => reason,
    }
}

#[test]
fn a_person_who_switched_the_scopes_off_is_told_so_before_a_manager_is_looked_for() {
    let temp = TempDir::new("scope-off");
    assert_eq!(
        refusal(&surroundings(Some("off"), Some(temp.path()), false)),
        Unavailable::Disabled
    );
    assert_eq!(
        refusal(&surroundings(Some("0"), None, false)),
        Unavailable::Disabled
    );
}

#[test]
fn a_test_process_is_a_test_process_whatever_the_switch_says() {
    // the gate exports the switch for the programs its tests start; the tests themselves keep
    // being refused as what they are
    let temp = TempDir::new("scope-off-test");
    assert_eq!(
        refusal(&surroundings(Some("off"), Some(temp.path()), true)),
        Unavailable::TestProcess
    );
}

#[cfg(unix)]
#[test]
fn a_test_process_is_refused_the_real_manager_and_opens_no_socket() {
    let temp = TempDir::new("scope-guard");
    let socket = temp.join("systemd/private");
    std::fs::create_dir_all(socket.parent().expect("has a parent")).expect("directory");
    let listener = std::os::unix::net::UnixListener::bind(&socket).expect("a listening socket");
    listener.set_nonblocking(true).expect("non-blocking");

    assert_eq!(
        refusal(&surroundings(None, Some(temp.path()), true)),
        Unavailable::TestProcess
    );

    // The refusal is decided before any socket is opened, and a connection to a listening
    // socket completes at once: if one had been made it would be waiting in the backlog.
    let accepted = listener.accept();
    assert_eq!(
        accepted.expect_err("nobody connected").kind(),
        io::ErrorKind::WouldBlock
    );
}

#[test]
fn this_very_test_process_is_refused_by_the_real_entry_point() {
    // a pid no process can have: were the guard ever to misfire, the runner would not be moved
    let error = place_in_system_scope(&backend(u32::MAX, None)).expect_err("a test");

    assert!(
        matches!(error, ScopeError::Unavailable(Unavailable::TestProcess)),
        "{error:?}"
    );
    assert!(error.is_expected_absence());
}

#[cfg(all(target_os = "linux", feature = "systemd-scope"))]
#[test]
fn without_a_runtime_directory_there_is_no_manager_to_find() {
    assert_eq!(
        refusal(&surroundings(None, None, false)),
        Unavailable::NoRuntimeDir
    );
}

#[cfg(all(target_os = "linux", feature = "systemd-scope"))]
#[test]
fn the_manager_is_looked_for_at_the_private_socket_of_the_runtime_directory() {
    let temp = TempDir::new("scope-find");
    let manager = surroundings(None, Some(temp.path()), false)
        .manager()
        .expect("a manager value; nothing is opened until it is asked");

    // nothing listens there: the first question finds that out, and says where it looked
    let error = manager
        .start_scope(&TransientScope::of(&backend(1, None)))
        .expect_err("no manager");
    let socket = temp.join("systemd/private");
    assert!(
        matches!(
            &error,
            ScopeError::Unavailable(Unavailable::NoUserManager { socket: looked }) if *looked == socket
        ),
        "{error:?}"
    );
}

#[cfg(not(all(target_os = "linux", feature = "systemd-scope")))]
#[test]
fn a_build_or_a_system_without_the_feature_has_no_manager() {
    let reason = refusal(&surroundings(None, Some(Path::new("/nonexistent")), false));
    assert!(
        reason.to_string().contains("Linux only") || reason.to_string().contains("no D-Bus"),
        "{reason}"
    );
}

/// WIN-139: a platform with no systemd at all records no scope event at every start; every other
/// absence (switched off, a test process, a Linux host without a manager) is still told.
#[test]
fn only_a_platform_without_systemd_is_an_absence_that_is_not_told() {
    for reason in [Unavailable::Disabled, Unavailable::TestProcess] {
        let error = ScopeError::from(reason);
        assert!(error.is_expected_absence(), "{error}");
        assert!(!error.is_platform_absence(), "{error} is told");
    }
    #[cfg(not(target_os = "linux"))]
    {
        let temp = TempDir::new("scope-platform");
        let reason = refusal(&surroundings(None, Some(temp.path()), false));
        assert_eq!(reason, Unavailable::Platform);
        let error = ScopeError::from(reason);
        assert!(error.is_platform_absence() && error.is_expected_absence());
    }
    #[cfg(all(target_os = "linux", feature = "systemd-scope"))]
    {
        let error = ScopeError::from(refusal(&surroundings(None, None, false)));
        assert!(!error.is_platform_absence(), "{error} is told on Linux");
    }
}
