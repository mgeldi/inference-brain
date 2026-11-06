//! A host the tests answer for: what the GPU reports, whether a lease holder runs, how a
//! teardown ends and which availability window the clock is in. Every call is recorded, so a
//! test can also see what the supervisor asked of its host.

use crate::platform::host::{CardMemory, GpuError, GpuProbe, Host, HostClock, ProcessHost};
use crate::platform::process::{Scope, Teardown, Termination};
use crate::platform::scope::{Placement, ScopeError, ScopeRequest, ScopeRole, TransientScope};
use crate::process_lifecycle::SystemProcessHost;
use crate::supervisor::Supervisor;
use crate::units::{Mib, Pid};
use std::io;
use std::process::Child;
use std::sync::{Arc, Mutex};

/// One question the supervisor put to its host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::supervisor) enum HostCall {
    Terminate {
        pid: Pid,
        scope: Scope,
    },
    FreeMib,
    MemoryMib,
    ReleaseSample {
        pid: Pid,
    },
    HolderAlive {
        pid: Pid,
    },
    OomScoreAdj {
        pid: Pid,
        adj: i32,
    },
    PlaceInScope {
        pid: Pid,
        role: ScopeRole,
        memory_high: Option<Mib>,
    },
}

/// How the fake host answers a request for a systemd scope.
pub(in crate::supervisor) type ScopeAnswer = fn(&ScopeRequest<'_>) -> Result<Placement, ScopeError>;

#[derive(Debug)]
struct Answers {
    release_sample: fn(Pid) -> Option<(Mib, Mib)>,
    free_mib: fn() -> Result<Mib, GpuError>,
    memory_mib: fn() -> Result<CardMemory, GpuError>,
    oom_score_adj: fn(Pid, i32) -> io::Result<()>,
    place_in_scope: ScopeAnswer,
    holder_alive: fn(Pid, Option<u64>) -> bool,
    terminate: fn(Child, Teardown) -> Termination,
    calls: Vec<HostCall>,
}

/// The shared state behind the three seams of one fake host. Cloning it shares the answers.
#[derive(Clone, Debug)]
pub(in crate::supervisor) struct FakeHost(Arc<Mutex<Answers>>);

impl Default for FakeHost {
    /// A host that never asks the machine the tests run on: the GPU is unreadable and held
    /// nothing, the availability window never moves, and a teardown or a lease holder is
    /// answered by the system, because the fixtures run real (fake-server) processes. A fixture
    /// that needs a number sets it.
    fn default() -> Self {
        Self(Arc::new(Mutex::new(Answers {
            release_sample: |_| None,
            free_mib: || {
                Err(GpuError::Failed(
                    "unit tests do not read the host GPU".to_string(),
                ))
            },
            memory_mib: || {
                Err(GpuError::Failed(
                    "unit tests do not read the host GPU".to_string(),
                ))
            },
            // The fixtures spawn the processes themselves, so the real adjustment only ever
            // touches a child of the test.
            oom_score_adj: |pid, adj| SystemProcessHost.set_oom_score_adj(pid, adj),
            // A host with a systemd user manager that accepts every scope: the real placement
            // would create a unit in the session of whoever runs the tests (`platform::scope`
            // refuses a test process the real manager), so a fixture that wants another answer
            // sets it.
            place_in_scope: |request| {
                Ok(Placement {
                    unit: TransientScope::of(request).unit,
                    dropped: Vec::new(),
                })
            },
            holder_alive: |pid, birth| SystemProcessHost.holder_alive(pid, birth),
            terminate: |child, teardown| SystemProcessHost.terminate(child, teardown),
            calls: Vec::new(),
        })))
    }
}

impl Supervisor {
    /// The fake host this supervisor was built on (`Supervisor::new` and
    /// `with_terminal_output`).
    pub(in crate::supervisor) fn fake(&self) -> &FakeHost {
        self.fake_host
            .as_ref()
            .expect("this supervisor was not built on a fake host")
    }
}

impl FakeHost {
    pub(in crate::supervisor) fn host(&self) -> Host {
        Host {
            process: Arc::new(self.clone()),
            gpu: Arc::new(self.clone()),
            clock: Arc::new(self.clone()),
        }
    }

    fn answers(&self) -> std::sync::MutexGuard<'_, Answers> {
        use crate::sync::LockExt;
        self.0.lock_recover()
    }

    pub(in crate::supervisor) fn on_release_sample(&self, answer: fn(Pid) -> Option<(Mib, Mib)>) {
        self.answers().release_sample = answer;
    }

    pub(in crate::supervisor) fn on_free_mib(&self, answer: fn() -> Result<Mib, GpuError>) {
        self.answers().free_mib = answer;
    }

    pub(in crate::supervisor) fn on_memory_mib(
        &self,
        answer: fn() -> Result<CardMemory, GpuError>,
    ) {
        self.answers().memory_mib = answer;
    }

    pub(in crate::supervisor) fn on_oom_score_adj(&self, answer: fn(Pid, i32) -> io::Result<()>) {
        self.answers().oom_score_adj = answer;
    }

    pub(in crate::supervisor) fn on_place_in_scope(&self, answer: ScopeAnswer) {
        self.answers().place_in_scope = answer;
    }

    pub(in crate::supervisor) fn on_holder_alive(&self, answer: fn(Pid, Option<u64>) -> bool) {
        self.answers().holder_alive = answer;
    }

    pub(in crate::supervisor) fn on_terminate(&self, answer: fn(Child, Teardown) -> Termination) {
        self.answers().terminate = answer;
    }

    pub(in crate::supervisor) fn calls(&self) -> Vec<HostCall> {
        self.answers().calls.clone()
    }
}

impl ProcessHost for FakeHost {
    fn terminate(&self, child: Child, teardown: Teardown) -> Termination {
        let terminate = {
            let mut answers = self.answers();
            answers.calls.push(HostCall::Terminate {
                pid: Pid::from(child.id()),
                scope: teardown.scope,
            });
            answers.terminate
        };
        // The lock is released: a teardown takes as long as the process needs.
        terminate(child, teardown)
    }

    fn holder_alive(&self, pid: Pid, birth: Option<u64>) -> bool {
        let alive = {
            let mut answers = self.answers();
            answers.calls.push(HostCall::HolderAlive { pid });
            answers.holder_alive
        };
        alive(pid, birth)
    }

    fn set_oom_score_adj(&self, pid: Pid, adj: i32) -> io::Result<()> {
        let answer = {
            let mut answers = self.answers();
            answers.calls.push(HostCall::OomScoreAdj { pid, adj });
            answers.oom_score_adj
        };
        answer(pid, adj)
    }

    fn place_in_scope(&self, request: &ScopeRequest<'_>) -> Result<Placement, ScopeError> {
        let answer = {
            let mut answers = self.answers();
            answers.calls.push(HostCall::PlaceInScope {
                pid: request.pid,
                role: request.role,
                memory_high: request.memory_high,
            });
            answers.place_in_scope
        };
        answer(request)
    }
}

impl GpuProbe for FakeHost {
    fn free_mib(&self) -> Result<Mib, GpuError> {
        let free_mib = {
            let mut answers = self.answers();
            answers.calls.push(HostCall::FreeMib);
            answers.free_mib
        };
        free_mib()
    }

    fn memory_mib(&self) -> Result<CardMemory, GpuError> {
        let memory_mib = {
            let mut answers = self.answers();
            answers.calls.push(HostCall::MemoryMib);
            answers.memory_mib
        };
        memory_mib()
    }

    fn release_sample(&self, pid: Pid) -> Option<(Mib, Mib)> {
        let release_sample = {
            let mut answers = self.answers();
            answers.calls.push(HostCall::ReleaseSample { pid });
            answers.release_sample
        };
        release_sample(pid)
    }
}

impl HostClock for FakeHost {
    fn availability_epoch(&self) -> u64 {
        // One availability window for the whole test: a wall-clock tick in the middle of an
        // assertion about cache reuse would be a flake. Not recorded: the views read the clock
        // on every poll, and no test asks about it.
        0
    }
}
