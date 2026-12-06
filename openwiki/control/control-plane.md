---
type: subsystem
title: Daemon, control plane and published snapshot
description: How the daemon binds the control socket and runs its threads, how ControlPlane serializes lifecycle mutations on one worker, keeps reads lock-free through a typed PublishedSnapshot refreshed every 250 ms, observes the backend, and reloads the catalog.
tags: [daemon, control-plane, snapshot, worker, locking, observer]
sources:
  - id: openwiki-source-b637936c5e1c5da9895ea415
    resource: repo://src/control_plane/error.rs
  - id: openwiki-source-4ca5fd72b05540b817935a11
    resource: repo://src/control_plane/mod.rs
  - id: openwiki-source-fd57d612fcf762694cf1e4b5
    resource: repo://src/control_plane/observation.rs
  - id: openwiki-source-fcf4836f23cd5f86ff742598
    resource: repo://src/control_plane/snapshot.rs
  - id: openwiki-source-89ca09f9aa52abf5b5ec497f
    resource: repo://src/daemon/connections.rs
  - id: openwiki-source-07b621d9b420314585cfdf8c
    resource: repo://src/daemon/listener.rs
  - id: openwiki-source-de84113ef6ebd87b4908a141
    resource: repo://src/daemon/mod.rs
  - id: openwiki-source-ece84a26a1c13f4e5f7ba37c
    resource: repo://src/supervisor/mod.rs
generated: { by: "dsh", at: "2026-12-06T17:06:24.581Z" }
verified:
  - by: openwiki/0.6.1
    at: 2026-12-06T17:06:24.581Z
---

# Daemon, control plane and published snapshot

The daemon (`src/daemon/`, L8) accepts control connections; the control plane
(`src/control_plane/`, L6) serializes lifecycle work and publishes the
snapshots that serve reads; the routes (`src/control_protocol/`, L7) sit between
them (see [control API](control-api.md)). The design goal is that **no read ever
waits for slow lifecycle work**: cache saves, process teardown, GPU waits and
spawns hold the Supervisor lock, but `GET /status` and `GET /dashboard` do not
take it.

## Daemon runtime

`daemon::run_daemon` (`src/daemon/mod.rs`) wires everything (startup order is in
the [system overview](../architecture/overview.md)). The pieces that matter here:

- **Binding** (`daemon/listener.rs`, `daemon/lock.rs`). `prepare_daemon_listener`
  makes the socket's directory and refuses one somebody else could stand in for
  the daemon in: a per-user default location is created and verified link by link
  and must be exactly private; a directory the operator named is created private
  when it is missing, and an existing one must be a real directory (never a link),
  owned by this user or root, and not writable by the group or others unless it
  is sticky. Neither is repaired. It refuses to start if the socket still accepts
  connections, takes the daemon lock (one daemon per socket) and checks again,
  removes only a stale socket that the current user owns, binds and sets the
  socket to 0600. Every connection is checked for who serves it
  (`platform/ipc/peer`) before a byte is sent.
- **Accept loop** (the loop in `daemon/mod.rs`, its bookkeeping in
  `daemon/connections.rs`). Non-blocking accept with a 50 ms pause; one handler
  thread per connection, at most 64 (`MAX_CONNECTION_TASKS`); beyond the cap the
  connection is answered 503. Handlers are joined at shutdown.
- **Exit watchdog** (`supervisor::spawn_exit_watchdog_until`, every second). Under
  the Supervisor lock it runs `recover_exited_model`, `maintain_gpu_lease`,
  `maintain_approval_sidecar` and `maintain_hibernation`. It recovers a poisoned
  lock rather than stopping, since stopping would silently end exit recovery.
- **Performance collector** (`daemon/sampler.rs`, every 2 s) keeps the
  performance history fed while no client is connected.
- **Shutdown** is `Running::stop`: request shutdown, `Supervisor::shutdown`, join
  helpers, flush the model history, remove the socket.

## ControlPlane

`ControlPlane::start` (`src/control_plane/mod.rs`) takes the supervisor, the GPU
collector and the context-probe manager. It performs one `refresh` (reload the
catalog, publish) **before** the caller starts serving reads, so the first read
never sees an empty snapshot, then spawns two threads: the lifecycle worker and
the refresher.

### One lifecycle worker

- `submit` wraps a job in a `Command` and `try_send`s it on a `sync_channel` of
  capacity 8. A full queue answers 503 (`SubmitError::QueueFull`); a missing
  worker answers 503; the caller waits at most 120 s and then marks the command
  `abandoned` and answers 503 with a note that the operation may still be
  running. The worker skips an abandoned command that has not started.
- `Worker::run` pulls commands one at a time, so lifecycle work never overlaps.
  Once shutdown is set every job answers `ShuttingDown`. Each job runs under
  `catch_unwind`: a panic is turned into a 500 reply, recorded as an event, and
  counted in `WorkerHealth`, which `GET /status` shows as `degraded`
  (`lifecycle_worker_panics`, `last_panic`). Locks the job may have poisoned stay
  usable because every holder uses `lock_recover`
  ([decision 0002](../../docs/adr/0002-poison-recovering-locks.md)).

### The published snapshot

`ControlPlane::published` is an `RwLock<PublishedSnapshot>`
(`src/control_plane/snapshot.rs`): one typed value holding `status: StatusDto`,
`models: ModelsDto` with its `models_revision`, `runtime`, `stats`, `events`
(a document), `telemetry` (a document), `gpu: GpuDto`, `host`, `context_probe`,
`gateway: GatewayDto` (the public inference port as the gateway last stood, the
body of `GET /gateway`; the supervisor fills it from the gateway's own leaf at
every publish, a daemon with no gateway publishes the idle value, and the token
is never in it), `role_usage: RoleUsageDto` (what the port counted of the current
local day, the body of `GET /gateway/usage`; nothing is persisted, so a restart
starts the day again), `energy: EnergyDto` (the energy ledger's own state: the
tariff in force, the sensors, whether it can keep what it records), the
`fit_ledger` and `rate_ledger` (the passes that changed a row's verdict or rate,
which move the revision the dashboard serves) and the `generation`, `revision`
and `sampled_at_ms` counters.

- **Publish.** `ControlPlane::publish` calls
  `Supervisor::control_snapshot` under the Supervisor lock to get the
  supervisor's parts, then fills the snapshot under the write lock. It keeps the
  observer's slots, board and load progress only while they still describe the
  same process (same pid, model, port, native port and lifecycle generation);
  otherwise the board resets to `GpuDto::pending`. It then attaches the launch's
  recent requests, its hour of history and its energy ledger, and increments
  `revision`.
- **Refresh.** `refresh_until_shutdown` re-publishes and runs the backend observer
  every 250 ms, and every mutation republishes after it runs, so the next read
  sees the result.
- **Reads.** `ControlPlane::read` serializes one part. Only `/status` and
  `/dashboard` are assembled at read time: `/status` is the published status plus
  `configuration` (generation, `last_error`, `pending`), the `transition` and the
  worker's `degraded`; `/dashboard` is the fields in `DASHBOARD_FIELDS` with the
  same three attached. They take `configuration` and `transition` first and
  only then read the snapshot, and nothing holding the snapshot for writing takes
  those, so a read cannot wait behind a publish it is waiting for. The document
  is assembled under the locks and serialized after they are released.
- **Two parts stay documents.** `telemetry` is written by three parties over its
  life (supervisor, plane, observer) whose merge order decides where keys stand,
  and `events` borrows the event log's text. Everything else is a typed DTO.
- **`models_rev`.** `/dashboard?models_rev=N` replaces `models` with
  `{"unchanged": true}` when the revision the dashboard serves still equals `N`:
  the cache's `models_revision` plus the passes that changed a row's fit verdict
  or its rate.

### The observer

`observe_with_gpu` (`src/control_plane/observation.rs`) runs one pass: it reads
the backend's slots, the GPU board and the energy counters, then merges them into
the snapshot unless the process they describe is gone. Every outside read is
passed in as a closure in `Sensors`, so tests substitute each. It uses
`try_lock_recover` on the supervisor before and after its reads and skips the tick
when the lock is busy, and re-checks that the process still runs and is the
published one before writing. It also updates the load-progress rate, request
tracking for llama.cpp slots, the telemetry-history ring and the active-energy
ledger (see [telemetry](../observability/telemetry-and-performance.md)).

### Locks

The module header fixes the order, outermost first: the Supervisor mutex, then
`configuration` (a reload installs under both), then `transition`; and the
Supervisor mutex, then `published`, then `llama_requests`, `telemetry_history`
`request_history` and `active_energy`, then the model history's locks.
`host_cpu`, `load_progress`, `events`, `logs` and `last_panic` are leaves held
for one statement. A read holds at most `configuration` and then `transition`.
The energy ledger takes its `writer` and then its `state`, a leaf, and the plane
copies what it needs from it before it takes `published`; the energy sampler
takes neither the Supervisor lock nor `published` for writing. Every lock is
taken with a `*_recover()` method.

### Catalog reload

Before each mutation, and in each refresh, `reload_config` compares the stamp of
the catalog, overlay and user catalog and, if it changed, parses and installs the
new catalog; details are in
[catalog and overlay](../configuration/catalog-and-overlay.md). A refresh ignores
the outcome (it is visible as `configuration.last_error`); a mutation on a route
that needs the installed catalog fails with 409 if a valid new catalog could not
be installed.

## The electricity checkpoint

At construction the plane gives `Supervisor::performance` an electricity
checkpoint closure that holds only a `Weak<ControlPlane>`, so the lower-layer
supervisor can have the final energy readings of a launch taken before another
launch resets the counters without depending on `control_plane`.

## Where to change things

- A new read that the snapshot can answer: add its part to `PublishedSnapshot`
  and `ControlPlane::read` (or `published_field`).
- A new mutation: add it to `control_protocol::mutation` so it runs on the
  worker; see [extension recipes](../development/extension-recipes.md).
- Anything that waits on the Supervisor lock must not be on a read path; use
  `try_lock_recover` or the snapshot.
