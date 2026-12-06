---
type: subsystem
title: "Supervisor: state, locking and kept secrets"
description: The Supervisor that owns the model process and approval sidecar - its state groups (ManagedModel, LeaseState, SleepState, PerformanceState, RecoveryState), the lifecycle lock and the slow work allowed under it, lock recovery policy, and how resolved secrets are kept and handed across a restart.
tags: [supervisor, lifecycle-lock, locking, secrets, state, shutdown]
sources:
  - id: openwiki-source-966c12a29841d9a21a3c1a55
    resource: repo://docs/adr/0002-poison-recovering-locks.md
  - id: openwiki-source-115b2dad781e2a2c5b5a980d
    resource: repo://docs/architecture.md
  - id: openwiki-source-b5c7b3fb9271d2b3c95b216b
    resource: repo://src/backends/builds.rs
  - id: openwiki-source-fd57d612fcf762694cf1e4b5
    resource: repo://src/control_plane/observation.rs
  - id: openwiki-source-faa81a0468b230404a8b1a1f
    resource: repo://src/credentials.rs
  - id: openwiki-source-ec349e2d81d402bcd4fded57
    resource: repo://src/process_lifecycle.rs
  - id: openwiki-source-00ffa57459b0d2573d2625e8
    resource: repo://src/readiness.rs
  - id: openwiki-source-ac4d6bc0a1bc4f8b253884d6
    resource: repo://src/supervisor/error.rs
  - id: openwiki-source-77112266d377e9db00771e34
    resource: repo://src/supervisor/failed_load.rs
  - id: openwiki-source-aac647f79370d45b5574f183
    resource: repo://src/supervisor/gateway_host.rs
  - id: openwiki-source-0252274ce609d55442b76584
    resource: repo://src/supervisor/hibernation.rs
  - id: openwiki-source-ead9498e8b1b3f98ce7fbef3
    resource: repo://src/supervisor/lease.rs
  - id: openwiki-source-ea1441856155dd25b57c7014
    resource: repo://src/supervisor/lifecycle.rs
  - id: openwiki-source-8d7dfbcc992ecd7e15bfcced
    resource: repo://src/supervisor/managed.rs
  - id: openwiki-source-ece84a26a1c13f4e5f7ba37c
    resource: repo://src/supervisor/mod.rs
  - id: openwiki-source-e887ab5ea7b3973c1606f917
    resource: repo://src/supervisor/performance.rs
  - id: openwiki-source-216d7a5eeae5b4f4bf0fd52d
    resource: repo://src/supervisor/prepared.rs
  - id: openwiki-source-435f3af163b3a772d6911a4b
    resource: repo://src/supervisor/recovery.rs
  - id: openwiki-source-bc35cb44dafab7863fd0fd85
    resource: repo://src/supervisor/start.rs
  - id: openwiki-source-d56a993eabd499454221ceae
    resource: repo://src/supervisor/stop.rs
  - id: openwiki-source-5b1fad98f7b3082039d72750
    resource: repo://src/sync.rs
generated: { by: "dsh", at: "2026-12-06T17:06:24.581Z" }
verified:
  - by: openwiki/0.6.1
    at: 2026-12-06T17:06:24.581Z
---

# Supervisor: state, locking and kept secrets

`Supervisor` (`src/supervisor/mod.rs`, L4) is the one object that owns the model
process and the optional approval sidecar, and everything the daemon knows about
them. It lives behind a single `Mutex` -- the **lifecycle lock** -- and every
operation that changes which model runs takes it: switch, unload, restart, mode
change, leases, hibernation, the context probe and the watchdog. Reads do not
(see [control plane](../control/control-plane.md)).

## Shape of the code

The struct is a state bag that is being split by responsibility. Its methods are
spread over several files that each add an `impl Supervisor` block; the header of
`supervisor/mod.rs` is the map:

| File | Responsibility |
| --- | --- |
| `lifecycle.rs` | unload, start, switch, restart, runtime-mode change; built on `start` and `stop` |
| `start.rs` | the launch pipeline: admit, bind the gateway, preflight, hooks, prepare, spawn, install |
| `stop.rs` | teardown: prompt-cache save, native shutdown, process-group termination, GPU release wait, staged release |
| `prepared.rs` | what a worker route reads before taking the lock (credentials) |
| `recovery.rs` | fallback, the approval sidecar, crash recovery and reaping |
| `lease.rs` | GPU leases and the context-probe lease |
| `hibernation.rs` | parking and waking; admission and the conversation archive |
| `performance.rs` | sampling and history of the running model, host-performance leases |
| `managed.rs` | the process and bookkeeping of one model, held twice (primary and sidecar) |
| `host.rs`, `gateway_host.rs` | machine seams; the gateway's host trait |
| `views.rs`, `history.rs`, `events.rs`, `error.rs`, `crash_bundle.rs`, `process_logs.rs`, `preflight.rs` | published documents, history writers, the event log, errors, crash bundles, log watchers, switch preflight |

Four groups of fields have already left the main struct and live in structs of
their own, with their fields private to one file and methods that touch only them
on the struct itself:

- **`ManagedModel`** (`managed.rs`), once for `primary` and once for `approval`:
  the child, model key, backend, port, label, the decorated `launch` command, the
  `plan` whose built command a restart starts from (set and cleared together with
  `launch`), the kept `secrets`, `parked` secrets, the shared `StartupProgress`,
  the readiness watcher and the start time. What a stop clears is deliberately not
  uniform (model identity and the cancelled startup outlive the process so status
  can say what died).
- **`LeaseState`** (`lease.rs`, `Supervisor::lease`): the lease book, what the first
  lease unloaded, the reload waiting for the card to settle, probe secrets, the
  device memory a stop left to come back, and the primary's lifecycle generation.
- **`SleepState`** (`hibernation.rs`, `Supervisor::sleep`): the admission gate, the
  gateway ports, the policy file, the conversation archive and what the current
  launch has shown about conversations, plus the secrets parked for a wake.
- **`PerformanceState`** (`performance.rs`, `Supervisor::performance`): the session
  sampling the running model, the electricity checkpoint, the model history, the
  profile id, the recorded history failure (a typed `HistoryErrorState`) and the
  host-performance (power profile) leases.
- **`RecoveryState`** (`recovery.rs`, `Supervisor::recovery`): the sidecar's last
  start attempt, whether the primary's unexpected exit still awaits its recovery,
  the last fallback recovery, the `RecoveryRecord` that `views`
  turns into the wire `RecoveryDto`, whether the last start passed the stop point,
  and an unresolved staged release.

A method that touches one group is on that struct; one that touches several stays
on `Supervisor` and reaches them through `self.lease`, `self.sleep`,
`self.performance` or `self.recovery`. None holds a wire type. The remaining debt
(documented in `docs/architecture.md`) is that about thirty fields still share one
privacy scope and that each side's launch bookkeeping should become its own type.

## Seams

The supervisor is built on a `Host` of `ProcessHost`, `GpuProbe` and `HostClock`
(`platform::host`, composed by `supervisor::host::system_host`), so tests answer GPU
reads and process teardown without a driver; the credential source is a `Keyring`
that a test replaces. The gateway reaches the supervisor only through
`GatewayHost`, implemented for `Mutex<Supervisor>` in `gateway_host.rs`
([module layering](../architecture/module-layering.md)). That file is the
supervisor's side of the gateway and is large because it carries the gateway's
three heavy host calls:

- `prepare_context` counts the client's body (one pass, no tree) **before** the
  lifecycle lock is taken, then has `prepare_inference_context` take room for the
  counted peak only where it will build a tree (see
  [access control and body budget](../gateway/auth-and-body-budget.md)).
- `routing_view` builds the catalog's routing view for the gateway's cache
  (`views.rs`); the supervisor also **publishes** a new version of it at every
  change of what the view describes: the gateway being configured, `start_plan`
  completing (a start that fails before the primary is installed publishes
  nothing, unless the failed load parks the model), a catalog reload in
  `replace_config`, and a model stopping, exiting or being reaped.
- `switch_to` is the one host call of one routed switch round. It does its cheap
  state reads under a short lock, answers `Served` or `Waiting` without touching a
  credential or the machine, reads the keyring and measures the machine **before**
  retaking the lifecycle lock (the `credentials_before_lock` order), takes that lock
  with `lock_recover_within(target.lock_budget)` so a long control operation costs
  the attempt its answer and not a worker stuck forever, and launches only if the
  endpoint is still `Ready` under the gateway's fence. The fence is the gateway's
  token and this host never hands one back. A credential refused before anything
  stopped is the class `CredentialBeforeStop`, which gives the switch's rate-limit
  place back. See [switching and slots](../gateway/switching-and-slots.md).

## The lifecycle lock

### Locks recover from poison

Every lock is taken through `LockExt` / `RwLockExt` (`src/sync.rs`):
`lock_recover`, `try_lock_recover`, `read_recover`, `write_recover` return the guard
whether or not an earlier holder panicked. The daemon catches panics at thread
boundaries, so a poisoned lock only records a dead holder and the data behind it
is the only copy; unwrapping would turn one caught panic into a panic in every later
caller. `lock_recover_within(budget)` is the bounded variant: a `try_lock_recover`
loop with a 2 ms pause that gives up with `None` when the budget is spent, for a
blocking-thread caller (the gateway's switch host call) that must not stand behind
a long lifecycle operation forever. `clippy::disallowed_methods` forbids the std
methods everywhere else, and a section that writes several fields computes first and
assigns after
([decision 0002](../../docs/adr/0002-poison-recovering-locks.md)).

### Lock order

Outermost first; a lock is never taken while one to its right is held:

- the Supervisor mutex, with one exception: `ContextProbeManager::state` is taken
  *before* it;
- Supervisor, then `configuration` (a reload installs under both), then
  `transition`, which `readiness` shares;
- Supervisor, then `published`, then `llama_requests`, `telemetry_history`,
  `active_energy`, then the model history's locks;
- Supervisor, then the hibernation `State` mutex (which takes no other lock and
  runs only the injected clock; the gateway takes it without the Supervisor lock);
- Supervisor, then the gateway's leaf locks (`listeners`, `connections`, `events`,
  `notices`, `peers`, the slot ledger, the routing cache and the switch
  registries); the routed switch's fence is the hibernation `State`, which the
  gateway takes on its async side without the Supervisor lock, and the host takes
  the Supervisor lock once per round, bounded by what the switch has left;
- a launch's `StartupProgress` lock, then `transition`.

Readers, watchers and the observer must not wait on the Supervisor lock. The
backend observer and the gateway's `refresh_readiness` use `try_lock_recover` and
skip the tick when busy; the engine-build prober asks with `try_lock` right before
it would start a process; the readiness and log watchers update `StartupProgress`
and `transition` and never take the Supervisor lock (`readiness` is a lower layer
and cannot reach it).

### The documented exception: slow work under the lock

Style rule 2 forbids holding a lock across file I/O, network, DNS or `.await`. The
Supervisor mutex is the exception because stopping a model, saving and restoring
its cache, waiting for device memory and spawning the replacement are the lifecycle
work, and they must not interleave. Each step has its own bound; nothing caps their
sum. The bounds a shutdown or switch runs through, in order:

| Step | Bound |
| --- | --- |
| Performance checkpoint of a request-timing backend | at most five reads of 250 ms |
| Prompt-cache save of a ready model | `prompt_cache_timeout_ms` (default 30 s); with `prompt_cache_writeback`, a failed staged capture adds engine check up to 2 s, headroom wait up to 5 s and a second save |
| Wait for a restore still in flight | the same timeout plus 1 s |
| Native shutdown request (Strata, PolyStrata) | 25 s |
| Process-group termination | 2 s grace, then up to 60 s to reap a killed process; past that the background reaper owns it |
| Wait for device memory (`GPU_RELEASE_DEADLINE`) | 60 s, never fails the stop |
| Approval sidecar termination | 2 s plus up to 60 s again |

The worst case is therefore a sum and can exceed the tray app's 150 s
`QUIT_TIMEOUT`; when that passes, the tray kills the model and sidecar groups named
in the last status and then the daemon, and a save interrupted that way leaves a
state with no fingerprint that is never restored, so the next start is cold. A
`Quit` that arrives during a switch first waits for that command.

## Kept secrets: `KeptSecrets` and `SecretEnv`

A resolved credential is a `SecretEnv`: no `Clone`, no `Display`, `Debug` prints
variable names only. The rule is **forget by default; hand over only when the type
says a restart follows.**

- `ManagedModel::secrets` keeps the secrets the launch put into the process,
  paired with the model they were read for (`KeptSecrets { model, secrets }`).
- Every stop takes them out of the slot and drops them, unless it is entered
  through a name that says a restart of that model follows. `supervisor/stop.rs`
  has one entry per intent -- `stop_child` / `stop_child_for_restart`,
  `stop_approval_child` / `stop_approval_child_for_restart`,
  `stop_primary_and_approval` / `stop_primary_and_approval_for_restart` -- built on
  `StopIntent::{Forget, RestartFollows}`, never a boolean, so a stop path added later
  cannot keep a secret by forgetting to ask.
- A restart-intent stop returns `KeptSecrets` (the primary) or parks them in the
  sidecar's `ManagedModel::parked`. The callers that restart the same model are a
  switch/restart pipeline, a GPU lease that ends (`UnloadedForLease`), a wake from
  hibernation (`SleepState::wake_secrets`) and the context probe's restore
  (`LeaseState::probe_secrets`).
- A start uses carried secrets only through `KeptSecrets::into_secrets_for(model,
  env)`: the value must be for that model and `SecretEnv::covers` exactly the
  credentials the command names. A value for another model is dropped, so what one
  model read never starts another.
- `Supervisor::launch_secrets` settles a spawn's secrets in order: read-ahead
  secrets that cover the command, else carried secrets, else a keyring read under
  the lock (`SECRET_TOOL_TIMEOUT`, 10 s for all values of a start).
- `Supervisor::replace_config` and `forget_all_kept_secrets` clear everything kept
  or parked: a catalog reload, the daemon's own stop, and the unload of a model
  that is not running.

**Reading before the stop.** Routes that replace the running model (`/switch`,
`/mode`, `/restart`, `/fallback`) read credentials *before* taking the lock, via
`LaunchInputs::credentials_for` in `prepared.rs`, so a slow or locked keyring never
blocks the Supervisor while the old model serves, and a credential that cannot be
read refuses the request with the old model still serving. The locked switch uses
those secrets only if they are for this request and this catalog generation
(`Prepared::fits`) and cover the command (`read_before_stop` in `start.rs`);
otherwise it reads again, still before anything stops. `/stop` is the exception: it
stops on purpose and its fallback reads at spawn (`Credentials::AtSpawn`). Starts
that read the keyring themselves are the first start of a model or sidecar, a
fallback to a different model, the start after a plain stop or catalog reload, and
the fallback after an unexpected exit, because the process may have died precisely
because its credential was rotated or revoked.

## Shutdown

`Supervisor::shutdown` requests shutdown (phase `Shutdown`, retention protection
released, recovery ended), runs `stop_child` then `stop_approval_child`, drops all
kept secrets, finishes any pending prompt-cache write, and returns the
`StopFailure`s the daemon turns into its exit result. `Drop for Supervisor` calls
`shutdown` and retires host-performance leases of children it still owns.

See [switch sequence](switch-and-state-machines.md) for the order of a start and
stop, [GPU leases](gpu-leases.md) for `LeaseState`, and
[credentials](../security/credentials-and-process-safety.md) for the keyring.
