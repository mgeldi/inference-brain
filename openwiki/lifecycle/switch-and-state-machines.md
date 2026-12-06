---
type: workflow
title: Model switch sequence and state machines
description: The step-by-step order of a POST /switch (credential read, validation and preflight, prepare, cache save, stop, GPU wait, spawn, readiness and restore), fallback and recovery behavior, and the three status state machines startup.state, transition.phase and the hibernation phase.
tags: [switch, lifecycle, state-machine, readiness, fallback, recovery, transition]
sources:
  - id: openwiki-source-ec936990c4b0348483afdd8c
    resource: repo://src/config/mod.rs
  - id: openwiki-source-682afe217703be0869922597
    resource: repo://src/control_protocol/mod.rs
  - id: openwiki-source-3516e37687109b5182b7d170
    resource: repo://src/protocol/status.rs
  - id: openwiki-source-00ffa57459b0d2573d2625e8
    resource: repo://src/readiness.rs
  - id: openwiki-source-ea1441856155dd25b57c7014
    resource: repo://src/supervisor/lifecycle.rs
  - id: openwiki-source-435f3af163b3a772d6911a4b
    resource: repo://src/supervisor/recovery.rs
  - id: openwiki-source-bc35cb44dafab7863fd0fd85
    resource: repo://src/supervisor/start.rs
  - id: openwiki-source-d56a993eabd499454221ceae
    resource: repo://src/supervisor/stop.rs
generated: { by: "dsh", at: "2026-12-06T17:06:24.581Z" }
verified:
  - by: openwiki/0.6.1
    at: 2026-12-06T17:06:24.581Z
---

# Model switch sequence and state machines

`POST /switch` starts a replacement model. The reply returns once the
replacement is **spawned**, not once it serves; a client that needs a serving
model polls `GET /status` until `startup.state` is `ready`. `/restart`, `/mode`,
`/fallback` and `/start` use the same pipeline (`Supervisor::start_plan`).

This page is the **control-socket** switch. A request to the public inference port
that names another routable model reaches the same pipeline by a different door:
the gateway fences the endpoint itself, drains it, and makes one host call per round
that ends in `Supervisor::switch_to` (`gateway_host.rs`) and, from there, in
`switch_selected_model_ask` with a `SwitchAsk` that carries the role's mode. It adds
the dwell, backoff and rate limit of the gateway on top, and it cancels no queued
request (its fence advances no epoch), whereas this path's `Loading` mark advances
the epoch. See [gateway switching](../gateway/switching-and-slots.md).

## The switch, step by step

1. **Route.** `control_protocol::dispatch` submits the mutation to the one
   lifecycle worker, which reloads the catalog if its files changed. The routes that
   replace the running model first call `credentials_before_lock`: a short
   Supervisor lock snapshots the catalog, the plan is resolved from the snapshot, and
   the `@credential:` values it names are read into a `SecretEnv` with **no lock held**
   (bounded at 10 s). A credential that cannot be read answers the request and the old
   model keeps serving. It also calls `ask_for_switch` to measure memory outside the
   lock. See [supervisor](supervisor.md) and [GPU leases and preflight](gpu-leases.md).
2. **Validate.** `switch_outcome_unleased` builds the plan (`plan_for`, a 400 on
   failure), and `switch_prepared` runs the memory preflight first
   (`preflight_launch`): a launch whose weights cannot fit is refused with 409 before
   anything stops unless overridden. Then `start_plan` begins with `admit_launch`:
   the daemon is active, `LaunchPlan::check` (program and artifacts exist), an earlier
   staged release is reconfirmed, and a new backend port is free. A failure up to here
   never touches the running model and never selects a fallback.
3. **Prepare.** `read_before_stop` uses the route's secrets if they cover the command,
   else reads them under the lock, still before the stop. `bind_gateway` makes the
   public port listen (the first step that changes what the daemon listens on), the
   host performance hold is acquired, and `replace_running_model` bumps
   `transition.generation`, records the requested model, runs the pre-start hooks
   (best effort) and marks hibernation `Loading` (advancing the admission epoch, which
   cancels permits of the old generation; a routed gateway switch's fence advanced no
   epoch, and it is this launch that ends the wait of a request queued under it with
   503 `stale_authority`).
4. **Save the cache and stop.** `stop_child_for_restart` (`stop.rs`) checkpoints a
   request-timing session, publishes `saving_cache`, saves the prompt cache (see
   [caches](../caches/hibernation-and-caches.md)), waits for a restore still in flight
   (this wait is the last way a stop can fail with the old model still serving),
   publishes `stopping`, cancels the readiness watcher, asks the backend to shut down
   over HTTP if its capabilities declare it, terminates the process group, reaps it,
   and takes the kept secrets. Then `recovery.mark_passed_stop_point()`: failures from
   here on leave nothing serving.
5. **Wait for the GPU.** `await_gpu_release` publishes `releasing_gpu` and waits up to
   60 s for the outgoing model's device memory to return. It never fails a switch.
   With the old model gone, `settle_backend_port` then settles the port the engine
   listens on, since the one the old engine held may still linger.
6. **Spawn.** `prepare_launch` decorates the plan twice from the built command (see
   [launch pipeline](../launch/launch-pipeline.md)), the prompt cache and performance
   telemetry are prepared, `spawn_primary` publishes `spawning`, settles the secrets
   (`launch_secrets`), spawns the child through `process_lifecycle::backend_process`,
   publishes `loading`, and starts the log and readiness watchers. `install_primary`
   records the model, keeping its secrets for a later restart. The mode of the ask
   (`LaunchAsk::mode`, set by a routed switch to a role, by `/mode`) is installed with
   the launch, so the routing view, the hibernation target and a later wake all name
   the same model and mode. `start_plan` ends by publishing the routing view to the
   gateway, and a start that failed at any earlier step publishes nothing. The route
   replies.
7. **Ready, restore, serve.** The watchers set the `ready` timestamp from a log marker
   or an HTTP health check. If the launch carries a prompt-cache restore, exactly one
   watcher claims it (`begin_cache_restore`), `restoring_cache` is published and the
   restore runs on its own thread; when it ends `startup.state` becomes `ready`.
   Therefore `ready` means warm.

## Failure, fallback and recovery

- **Failure before the stop** returns the error and the old model keeps serving,
  including a credential that cannot be read.
- **Failure after the stop** (`recovery.passed_stop_point()`): nothing is serving and
  no watchdog recovers a failed switch, so `switch_prepared` starts the fallback model
  (`fallback_request`) as an internal start that reads its credentials at spawn and
  records a `SwitchFailedFallback` event. The outcome carries `active_model` (the
  fallback) and `fallback_cause`, and the recovery record is `start_failure` with action
  `fallback`. If the requested model *is* the fallback, the error is returned instead.
  If the fallback also fails, `FallbackFailed` carries both errors. If the stop left an
  unconfirmed staged release, the supervisor refuses to load another model onto the GPU.
- **Unexpected exit.** The watchdog (every second) runs `recover_exited_model`: it
  reaps the dead child (cancelling its startup, publishing `failed`, writing a crash
  bundle and recording the exit), dropping the secrets that launch kept because the
  process may have died from a rotated credential. With
  `[settings].recovery_on_unexpected_exit = "stay_stopped"` (the default) the model stays
  stopped for the owner. With `"fallback"` it switches to the fallback, delayed by a
  30 s backoff (`MODEL_RECOVERY_BACKOFF`), and forgets the last-model file to avoid a
  crash loop. The approval sidecar has its own 30 s restart backoff.
- A **readiness deadline** (model's `readiness_timeout_ms`, else the setting, else the
  backend default) records a timeout and reports `failed` while the watcher keeps
  checking; nothing kills the backend, and a later ready observation recovers the
  state while `deadline_exceeded` keeps the history.

## State machines in the status document

Three different things, all published by the supervisor and readiness code. Their
words are the `wire_enum!` types in `src/protocol/status.rs`, and clients should treat
an unknown word as unknown.

### startup.state (one launch)

Words: `starting`, `main_loop`, `restoring_cache`, `ready`, `failed`, `unavailable`,
`cancelled`. It is **not stored**; `StartupProgress::snapshot` derives it from the facts
the launch has recorded, checking in this order so that a cancelled launch is
`cancelled` whatever else is true:

| Check | State |
| --- | --- |
| launch cancelled (stopped, crashed or lent) | `cancelled` (final for that launch) |
| a native runtime reported itself unavailable | `unavailable` (a ready backend that stopped serving; latched by a failed post-restore health check until the next launch) |
| no ready time yet and a readiness timeout recorded | `failed` |
| ready time set and a cache restore pending | `restoring_cache` |
| ready time set | `ready` |
| a main-loop marker seen | `main_loop` (llama.cpp's log marker; HTTP-ready backends go `starting` to `ready`) |
| otherwise | `starting` |

Only `starting`, `main_loop` and `restoring_cache` count as loading
(`StartupState::is_loading`), the only time `startup.progress` exists. Clients such as
the tray use the wider `StatusDto::is_loading_in`.

### transition.phase (the daemon's lifecycle work)

Words: `idle`, `spawning`, `loading`, `restoring_cache`, `ready`, `failed`, `stopping`,
`saving_cache`, `releasing_gpu`. The phases `spawning`, `loading`, `restoring_cache`,
`stopping`, `saving_cache` and `releasing_gpu` are *moving* (`TransitionPhase::is_moving`),
and `transition.state` is then `running`; `idle`, `ready` and `failed` are not.

Typical order of a switch: `saving_cache` -> `stopping` -> `releasing_gpu` (only when
device memory is pending) -> `spawning` -> `loading` -> `restoring_cache` (if a restore
is claimed) -> `ready`. A stop with no memory pending goes `stopping` -> `idle`; an
unload ends `idle`. `failed` is published by a spawn error, a readiness deadline, a
post-restore health failure, a restore that overran the stop deadline, an unconfirmed
staged release, and by the reaper when a child exits unexpectedly (from any phase).
Watchers publish only while `transition.generation` still equals the generation they
attached to (`StartupProgress::publish`), so a stale launch cannot overwrite a newer
launch's phase. `phase` and `startup.state` agree only loosely.

### hibernation phase (admission and parking)

Nine phases (`stopped`, `loading`, `loaded`, `saving`, `sleeping`, `waking`, `leased`,
`unavailable`, `shutdown`) in `src/hibernation.rs`; the status reports `hibernation.state`
(where `loading` and `waking` both read `waking`, and `loaded` reads `disabled` when the
policy is off). What each phase admits, how the epoch fences permits, and the sleep and
wake transitions are described in
[hibernation and caches](../caches/hibernation-and-caches.md) and the
[gateway](../gateway/inference-gateway.md).

## Where to read the code

`supervisor/lifecycle.rs` (`switch_prepared`, unload, restart, mode), `start.rs`
(the pipeline), `stop.rs` (teardown), `recovery.rs` (fallback, reaping, sidecar),
`readiness.rs` (watchers, `StartupProgress`) and `protocol/status.rs` (the enums).
Tests for each sit beside them under `src/supervisor/tests/` and the `*_tests.rs`
files.
