---
type: subsystem
title: GPU leases, pre-start hooks and memory preflight
description: How a cooperating local process borrows the GPU through leases and the model reloads afterwards, how the daemon waits for device memory to return, how pre-start hooks free external tenants, and how a switch is checked against machine memory before the running model stops.
tags: [gpu, lease, preflight, pre-start-hook, oom, resume]
sources:
  - id: openwiki-source-7f43deefa736e04c06235337
    resource: repo://src/gpu_lease.rs
  - id: openwiki-source-66015fb9e89a4f2660f21e02
    resource: repo://src/gpu.rs
  - id: openwiki-source-006be1a9545446fc62000c7b
    resource: repo://src/inference_gateway.rs
  - id: openwiki-source-7e865391201c1d09c57d48ed
    resource: repo://src/inference_gateway/limits.rs
  - id: openwiki-source-acdf39f071e65d9874416045
    resource: repo://src/inference_gateway/reply.rs
  - id: openwiki-source-eb4e47abac298168e21cfdd4
    resource: repo://src/inference_gateway/routing.rs
  - id: openwiki-source-2f8c841f85ceaaf0ebf02cef
    resource: repo://src/inference_gateway/switching.rs
  - id: openwiki-source-dc05199005cd62b553bfd624
    resource: repo://src/launcher/preflight.rs
  - id: openwiki-source-9dfc2e0af9c94e937e6cef82
    resource: repo://src/pre_start_hook.rs
  - id: openwiki-source-ead9498e8b1b3f98ce7fbef3
    resource: repo://src/supervisor/lease.rs
  - id: openwiki-source-dd4b878a60e61c3a9ef1b240
    resource: repo://src/supervisor/preflight.rs
  - id: openwiki-source-bc35cb44dafab7863fd0fd85
    resource: repo://src/supervisor/start.rs
  - id: openwiki-source-d56a993eabd499454221ceae
    resource: repo://src/supervisor/stop.rs
generated: { by: "dsh", at: "2026-12-06T17:06:24.581Z" }
verified:
  - by: openwiki/0.6.1
    at: 2026-12-06T17:06:24.581Z
---

# GPU leases, pre-start hooks and memory preflight

Inference Brain holds the GPU for one model. These mechanisms let *other* GPU
work coexist with it without anyone stopping the daemon, and keep a switch from
starting a model that cannot work.

## GPU leases

A cooperating local process asks for the card with `POST /lease`
(`{"holder": ..., "pid": ..., "reason": ...}`) instead of stopping the daemon.
Bookkeeping is in `src/gpu_lease.rs` (L1, pure: time, free-memory samples and
liveness answers are fed in) and the lifecycle in `src/supervisor/lease.rs`
(`LeaseState`, held as `Supervisor::lease`).

**Acquire** (`Supervisor::acquire_gpu_lease`):

- Refused with a conflict if the daemon is not active or the primary lifecycle is
  reserved (a context probe holds it; the two leases are mutually exclusive).
- On the first lease, remembers whether the model was sleeping, then blocks
  inference admission with phase `Leased` and reason "GPU lease is active" (so
  gateway requests get a 503 `gpu_lease_active` with `Retry-After: 30`, refused
  when the gateway asks the gate for admission, after the request body has been
  read and scanned for a model name; a routed switch that finds the endpoint
  leased is answered with the lease's own words, starts no host call, arms no
  backoff and gives back its place in the switch rate-limit window, see
  [switching and slots](../gateway/switching-and-slots.md)).
- If the model is running, stops the primary **and** the approval sidecar with the
  restart-intent stop, so the launch's kept secrets travel with the parked reload
  (`UnloadedForLease`); the sidecar's secrets are dropped and its watchdog starts a
  sidecar afresh. The device memory freed is recorded as a `ResumeBudget`.
- Takes the holder's process birth time (`platform::process::birth`) so a recycled
  PID does not keep a dead holder's lease alive, and returns `lease_id` and
  `freed_mib`. Multiple holders can coexist; a reload still waiting for the card
  moves back behind a new lease.

**Release and resume.** `release_gpu_lease` ends one lease; when the last ends the
reload is armed. `POST /lease/revoke` is the owner's override: every lease ends and
the model reloads at once (`revoke_gpu_leases`). During a lease, conflicting model
controls answer 409. A lease taken while idle resumes nothing, and daemon shutdown
discards leases.

**Watchdog.** `maintain_gpu_lease_at` runs from the exit watchdog every second. It
drops leases whose holders are gone (`holder_alive`: the PID exists and its birth
time matches the recorded one) with a `LeaseHolderGone` warning, and, while a reload
is pending, feeds free-memory samples to a `ResumeTracker`. Its `observe` decision:

| Condition | Decision |
| --- | --- |
| More than 30 minutes since the reload was armed | `GiveUp`: the model is not reloaded, an error event is recorded and the parked secrets are dropped |
| Free memory below the model's footprint plus a margin (at most 1,024 MiB) | `Wait` (the stability window resets) |
| Free memory enough and held within 150 MiB of the anchor for 10 s | `Launch`: `resume_after_lease` restarts the same built launch with the parked secrets (event `LeaseResumed`) |

If hibernation had the model asleep when the lease began and the lease ends with the
model not running, `settle_lease_hibernation` returns it to `Sleeping` (otherwise it
becomes `Unavailable` and an explicit start is required). `status.lease` reports
holders and pending resume progress.

## Waiting for device memory

After a stop, `gpu::wait_for_memory_return` (`src/gpu.rs`) blocks until the stopped
model's memory has come back, then lets the start go on. It polls free memory and
returns when free reaches the baseline plus 90 percent of what the model held, or
when free has plateaued for ten consecutive polls after rising at least half of
what was held (the half-back guard prevents mistaking an early plateau for
completion). It returns `Unavailable` for an unreadable GPU and `TimedOut` after the
deadline, which is 60 s in `supervisor/stop.rs`. **It never fails a switch**: a
timeout or unreadable GPU is recorded as an event and the start proceeds. The
`nvidia-smi` reads use a patient budget because a timeout would read as "nothing is
held" while the driver tears a context down. The collector tries NVML first
(`platform::gpu::nvml`) and `nvidia-smi` second, unless
`INFERENCE_BRAIN_GPU_BACKEND=nvidia-smi` forces the helper.

## Pre-start hooks

`[[settings.pre_start_hooks]]` entries (`src/pre_start_hook.rs`,
`src/config/pre_start_hook.rs`) ask a GPU tenant outside Inference Brain, such as a
voice assistant or tool, to let go before a primary model starts. A hook is one
best-effort `POST` to a validated loopback URL, sent **before the running model is
stopped** (`run_pre_start_hooks` in `supervisor/start.rs`, before
`stop_child_for_restart`). The daemon never waits on a broken tenant: a refused
connection means the tenant is not running, and a timeout, transport error or
non-2xx answer is reported as an event and ignored. Approval sidecars do not invoke
hooks.

## Memory preflight on /switch

Before a `POST /switch` stops anything, the request is checked against the memory
the new model will have (`launcher/preflight.rs`, `supervisor/preflight.rs`):

1. The route calls `ask_for_switch` **outside the Supervisor lock**. It returns
   `Skip` (and never reads the GPU) when the lifecycle is refused or the launch
   cannot be judged; otherwise it samples `MemoryFacts` (card total, free VRAM plus
   what the outgoing primary holds, total system RAM), which takes as long as
   `nvidia-smi` and delays the worker queue behind it.
2. A launch is judged only if its engine keeps weights in VRAM
   (`weights_in_vram`: llama.cpp and NInfer), the launch does not offload layers,
   and the local weights file is at least 1 MiB. Strata, PolyStrata, vLLM, FreeToken,
   offloading launches and remote artifacts are `Unknown`, and unknown never refuses.
3. `LaunchPlan::preflight` yields a `PreflightVerdict`: `Block` when the weights
   alone exceed total VRAM plus total RAM; `Warn` when the VRAM estimate
   (weights, a fixed 2,048 MiB allowance and the KV cache of the launch's slot
   shape) exceeds the VRAM the launch will have; `Fits`; or `Unknown`.
4. `Supervisor::preflight_launch` refuses a `Block` with `PreflightBlocked` (HTTP
   409, old model keeps serving) unless the request sent `"override": true`
   (`ib switch --override`). A `Warn`, or an overridden `Block`, is recorded as a
   `preflight_warning` event and returned as the `preflight` line of the switch
   reply. Only `/switch` asks; `/start`, `/restart`, `/fallback` and `/stop` start
   what the operator already chose.

`ib doctor` prints the same finding as a `note:` for models it gates, judged
against the whole card and all RAM (`MemoryFacts::emptied`).

## Conditional unload

`POST /unload-if-current` (`control_protocol/conditional_unload.rs`) lets a client
that took the GPU for its own work unload the model only while it is still the one
it expects, fencing admission with `Hibernation::reserve_manual_unload` so no
inference starts between the check and the teardown. Its refusal codes are listed in
the [control API](../control/control-api.md).

Related: [supervisor](supervisor.md), [switch sequence](switch-and-state-machines.md)
and [hibernation](../caches/hibernation-and-caches.md).
