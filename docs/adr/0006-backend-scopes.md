# 0006. Backends run in their own systemd scope

Status: Accepted.

## Context

`systemd-oomd` is the first out-of-memory killer to act on a desktop, and it kills **cgroups**, not
processes: when the system passes its swap or memory-pressure limits, it picks a leaf cgroup below
a monitored one, by swap use or by reclaim activity, and sends SIGKILL to everything in it. The
kernel's killer, which `oom_score_adj` steers, comes later and picks a process.

A backend, the daemon that supervises it, the gateway in the daemon and the desktop session around
them all sat in one cgroup (the login session's scope). When a large model load pushed the machine
past the limit, the one candidate was that scope: about a thousand processes, the daemon and the
gateway among them, ended at once. Raising the backend's `oom_score_adj` (`ProcessHost::set_oom_score_adj`)
did nothing for it, because oomd does not read it.

## Decision

On Linux with a systemd user manager, each backend is moved into a transient scope of its own,
`inference-brain-backend-<model>-<pid>.scope`, right after it is spawned: the model, the approval
sidecar and the backend of every case of a context probe (which pushes memory on purpose and is
the likeliest to be picked). The daemon an app or the desktop window starts is moved into
`inference-brain-daemon-<pid>.scope` the same way (`daemon_launch::spawn_idle`).

- **A move, not a spawn.** The call is `StartTransientUnit` on the user manager with the child's
  process id in `PIDs`, made on the manager's private socket (`$XDG_RUNTIME_DIR/systemd/private`,
  the way `systemctl --user` reaches it): no bus daemon, nothing to activate, and the socket exists
  exactly when the manager runs. The child stays the owned child of the daemon (rules 5 and 6): same
  process group, same `die_with_owner`, same pipes, same `wait`. The move is checked in
  `/proc/<pid>/cgroup`, because the manager's reply says a job was queued.
- **The conversation is written out, not left to a D-Bus connection.** The manager stamps every reply
  on its private socket with the sender `org.freedesktop.systemd1`, a well-known name where the
  specification wants a unique one, and zbus panics on that header in its executor and never
  delivers the reply. The first run against a real manager showed it: the scope was made, the
  process moved, and the call timed out. `platform::scope::bus` does the SASL `EXTERNAL` handshake,
  has zbus encode the one method call (`ssa(sv)a(sa(sv))`, the marshalling worth reusing), and reads
  the reply itself, taking the three header fields it needs. The tests include a fake manager that
  writes replies with that stamp, and a zbus server that decodes the call independently.
- **One seam.** `platform::scope` holds the request, the typed `ScopeError` and the `UserManager`
  trait; `ProcessHost::place_in_scope` is what the supervisor calls. A test fakes the host or the
  manager; the real manager is refused in a test process (`Unavailable::TestProcess`), so a test can
  never create a unit in the session of whoever runs it.
- **Every failure is a fallback, as one event.** No user manager (a container, no systemd, a headless
  build, another system, `INFERENCE_BRAIN_SYSTEMD_SCOPES=off`), a refusal, a timeout or a process
  that cannot be moved leaves the backend in the daemon's cgroup, exactly as before, and records one
  `backend_scope_unavailable` event: `info` for an absence, `warn` for a refusal. A start is never
  refused because of a scope.
- **`OOMPolicy=continue` on every scope.** A scope stops, SIGTERM to all of it, when the kernel's
  killer ends one of its processes (`DefaultOOMPolicy=stop` in a user manager). That would end the
  daemon's scope with a backend that is still in it, or a backend that fell back to the daemon's
  cgroup, or a probe backend the kernel picked. With `continue` the daemon sees an exit, as it did
  before. systemd knows the property from 253: an older manager refuses the call (the error name is
  `PropertyReadOnly` for an unknown property, `InvalidArgs` is accepted as well), and the call is
  made once more without the optional properties, whose names the placement reports so that the
  event can say it. Scopes before 253 do not stop on a kill at all.
- **No `ManagedOOM*` property, and `MemoryHigh` only when the person sets it.** Checked against a
  real manager (`probe_tests`, once with the two properties added): both are accepted on a scope,
  `systemctl --user show` reports them, and `oomctl` then lists the scope under both its swap and
  its pressure rules as a watched cgroup.
  - `systemd-oomd(8)` says a unit set to `kill` is watched and not a candidate itself (only its
    leaf descendants are, unless an ancestor is set to kill), and a scope has none, so the
    properties do not make the engine a candidate where nothing above opts in. What does make it
    one is its place below a cgroup the distribution set to `kill`.
  - They would also put the scope under the pressure rule's own judgement (60 % for 30 s by
    default), which a big model load raises on purpose; whether oomd would then kill the load is
    not something to find out on a person's machine. They are left out.
  - The scope sets a description, the collection of a failed unit, the OOM policy, and
    `MemoryHigh` when the local overlay names `backend_memory_high_mib` (never a default: no
    level suits every model).
- **Where the process starts does not matter.** A user may move a process only where it may write
  `cgroup.procs` of the nearest common ancestor of the two cgroups, which for a login session's
  `session-N.scope` and the manager's tree is the root-owned `user-<uid>.slice`; a direct write is
  refused. The manager does not stop there: when it cannot move the process itself it asks the
  system manager to attach it, and that is allowed for a process of the same user (this is what
  `systemd-run --user --scope` does from a login shell). An earlier version of this change refused
  the placement up front for a process in a session scope, from the kernel rule alone; a real run
  showed the move works, and the refusal is gone. The placement is always asked for, and only the
  manager's answer decides. A check against the real manager is kept as an ignored test
  (`platform::scope::probe_tests`).

## Alternatives

- **`systemd-run --user --scope -- <backend>`.** It exec's the backend inside a scope it registers
  for itself, so the process is the same and the ownership holds. Rejected:
  - it makes the same call;
  - the scope name cannot carry the pid that is not known before the spawn;
  - a missing user manager makes `systemd-run` exit and the start fail with a status that a
    backend failure shares (the fallback would have to guess and spawn again);
  - the argument vector, environment and process-group set-up of every adapter would pass
    through one more program.
- **A transient service** (`systemd-run --user -- <backend>`). The manager forks the backend into a
  cgroup of its own. Rejected: the backend would not be the
  daemon's child (no `wait`, no process group to signal, no pipes for its output, no
  `die_with_owner`), which is the ownership model of rules 5 and 6.
- **Writing the cgroup ourselves** (`cgroup.procs`). Refused for a process in a session scope (see
  above), and it bypasses the manager's accounting.
- **The session bus** (`org.freedesktop.systemd1` on `$XDG_RUNTIME_DIR/bus`). Needs a bus daemon to
  exist and, without the name having an owner, may activate something; the private socket is the
  manager itself. A bus connection would also let zbus read the replies, which a direct connection
  to the manager does not; the cost of the private socket is the reader of the reply in `bus.rs`.
- **`ManagedOOMPreference=avoid` on the daemon scope.** The attribute is read for pressure kills only,
  and by oomd only when the cgroup's owner matches the monitored ancestor's (for swap kills only when
  root owns the cgroup), and a manager older than systemd 248 rejects the property and with it the
  whole call. A daemon that holds a few hundred megabytes is not what oomd picks.
- **Doing nothing but `oom_score_adj`.** That is the state this record replaces.

## Consequences

- The engine is a cgroup that holds nothing else, so an oomd decision can fall on it and leave the
  desktop, the daemon and the gateway. **It does not have to.** Which cgroups oomd considers depends
  on the distribution: `user-<uid>.slice` carries both rules on CachyOS (a vendor drop-in),
  `user@.service` the pressure rule and `-.slice` the swap rule on Fedora and Ubuntu, and plain Arch
  and Debian set nothing, so oomd watches nothing and only the kernel's killer acts. Where it acts
  the session scope stays a candidate, and the swap rule picks the largest swap holder: what swaps
  is the idle session's cold memory, while mapped weights are dropped and never swapped and pinned
  GPU buffers cannot be swapped, so a machine with its swap full can still lose the session. The
  pressure rule ranks by reclaim and more likely picks the engine.
- The lever is `MemoryHigh` on the backend scope (`backend_memory_high_mib`): the kernel then takes
  memory and swap from the engine first, which makes it the largest swap holder and the busiest
  reclaimer. It is documented with a worked example and has no default. Whether it makes oomd pick
  the engine on a real overloaded machine has not been qualified natively; the synthetic tests and
  the probe show the placement, not an oomd decision.
- Memory charged before the move stays with the old cgroup (cgroup v2 never moves charges). The
  window between the spawn and the move is tens of milliseconds with a healthy manager and up to
  about five seconds with one that does not answer, under the supervisor's lifecycle lock, with
  the backend's output already being read (the placement comes after the output watchers). A
  pre-exec gate (the child waits on a pipe until it is placed or given up) would close the window
  and the caveat about children forked in it; it is not built.
- A call that failed without a refusal (it timed out, or the answer was broken) may have worked, as
  the first run against a real manager showed. The placement looks at the process before it calls
  that a failure.
- A person stops a backend from outside with `systemctl --user stop`; the daemon sees an unexpected
  exit, as it does for a kill.
- A headless build (`--no-default-features`) has no D-Bus and keeps every backend where it is; the
  `systemd-scope` feature turns the call on alone.
- A child that forks within the first milliseconds after its spawn (a launcher script) leaves those
  children in the old cgroup, as it leaves them at the old `oom_score_adj`.
- zbus panics on the manager's replies (an upstream bug: it re-checks a sender it has accepted as
  a unique name). The reader in `bus.rs` stays until that is fixed upstream.
