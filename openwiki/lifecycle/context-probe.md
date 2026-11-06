---
type: subsystem
title: Context probe
description: How the llama.cpp context-size probe estimates and measures the largest usable context - the manager and its lock order, the lifecycle lease that stops and restores the primary model, per-case backend processes, quick and deep search profiles, and applying a recommendation to the catalog.
tags: [context-probe, llama-cpp, gguf, kv-cache, lifecycle, lease]
sources:
  - id: openwiki-source-5c66c7317c0f1a35d79ee9b8
    resource: repo://src/backend_kind/capabilities.rs
  - id: openwiki-source-8ff8a8a9fa4228df4661d371
    resource: repo://src/context_probe.rs
  - id: openwiki-source-e3a4a1615f25844a728f1452
    resource: repo://src/context_probe/child.rs
  - id: openwiki-source-4e5401f1c71c64acc5c0db0a
    resource: repo://src/context_probe/estimate.rs
  - id: openwiki-source-f70d03d3f7271a2fd50b9338
    resource: repo://src/context_probe/gguf.rs
  - id: openwiki-source-eb5a1428fecc765a8f5ddf03
    resource: repo://src/context_probe/runner.rs
  - id: openwiki-source-ead9498e8b1b3f98ce7fbef3
    resource: repo://src/supervisor/lease.rs
generated: { by: "claude-code", at: "2026-10-27T16:02:58.026Z" }
verified:
  - by: openwiki/0.6.1
    at: 2026-10-29T10:32:43.265Z
---

# Context probe

The context probe answers "how large a context fits this model on this card?" It
has two parts: a cheap **estimate** from model metadata and current VRAM, and a
**measured search** that stops the primary model, runs a private backend at
growing contexts and restores the primary afterwards. It is L5
(`src/context_probe.rs` plus `src/context_probe/`), above the supervisor because
it restarts models through it, and below the control plane that exposes it
([control API](../control/control-api.md): `POST /context-probe/estimate`,
`/start`, `/cancel`, `/apply`; `GET /context-probe`). It runs real inference, so
it is started only on explicit request and never as part of setup validation.

It works only for backends whose capabilities declare `context_probe`, which today
is llama.cpp (`probe_target_model` refuses the others; see
[backends](../backends/backends.md)).

## Module layout

`context_probe.rs` keeps the manager (`ContextProbeManager`), the state it guards
and the lifecycle guard of a run. One submodule per concern:

| Module | Concern |
| --- | --- |
| `gguf` | Reads the model file's GGUF metadata (supported context length, attention dimensions) and derives KV MiB per token from them and the catalog's `kv` label (`K=q8_0,V=turbo4`). The bytes are untrusted: a short read, unsupported version or type, over-long string or negative integer is a `GgufError`, never a panic. |
| `estimate` | `estimate_for_probe_model` builds the input for pure arithmetic (`estimate_context`) from the model file, the KV size and GPU memory as it is now. `quick_candidates` and `deep_next_context` pick which contexts the two profiles try. Starts no process and takes no lock. |
| `runner` | The worker: `run_probe_job` re-estimates, stops the primary, runs one backend per candidate context on its own port (`run_probe_case`), and writes `results.tsv` and `results.md` under the probe output directory. |
| `child` | Starts the case's backend like the primary (`process_lifecycle`): own process group when the backend asks, dies with the daemon, torn down as a group when the case ends. |
| `scrape` | Reads back what a llama.cpp backend reports: the context it loaded, decode speed and draft acceptance from its log, slot contexts from `/slots`, model memory from a GPU snapshot. A missing line or field is `None`, never an error. |
| `wire`, `status`, `error` | The JSON views (`protocol::context_probe` DTOs), the state words, and typed errors. |

## State and lock order

`ContextProbeState` holds the next id, a shutdown flag, the `active` probe, the
cancel flag, the last estimate and the last result. **Lock order: the manager's
`state` first, then the Supervisor mutex.** Starting a probe, finishing one
(deciding restore versus release and doing it under `state`), shutdown, and
applying a recommendation all follow it, so a probe and a configuration edit win
or lose as one step. `hooks`, `worker` and the spawned-child record are leaves.
The worker itself never holds the Supervisor lock and `state` together and holds
neither while it waits on a backend.

## Reserving and restoring the primary

A measured probe borrows the primary's lifecycle:

1. `start_json` refuses if a probe is active, then, with `state` held,
   `reserve_probe_start` calls `Supervisor::acquire_context_probe_lease`. That
   checks the primary lifecycle is available, reserves it (so a concurrent
   `/switch` or lease gets a conflict), and captures a `ContextProbeLease` holding
   the primary's launch state (`restore_state`). The probe validates the preset,
   artifact and executable **before** stopping anything, so an invalid request
   leaves the primary running.
2. A worker thread runs `run_probe_job`. `stop_primary_for_probe` stops the
   primary with the restart-intent stop, so what the launch kept (its credentials)
   is parked for the restore instead of being dropped.
3. `ProbeLifecycleGuard::finish` runs at the end and on `Drop`, even if the worker
   panics: unless the daemon is shutting down it calls
   `Supervisor::restore_primary_after_probe`, which restarts the captured launch
   from its built command with the parked secrets (event `ContextProbeRestored`);
   otherwise it only releases the lease. A restore or release failure is appended
   to the run's status. If the worker exits without completing, the guard records
   a failure summary.
4. A probe-case backend is never adjusted by the out-of-memory score tweak, since
   it exists to push memory.

`POST /context-probe/cancel` sets the cancel flag and is answered without the
lifecycle worker; `shutdown` sets `shutting_down` (so the primary is not
restarted), cancels and joins the worker.

## Profiles

The **quick** profile tries a small set of contexts (`quick_candidates`): the
configured one, and when the estimate is higher the estimate, 8,192 tokens below
and above it, all capped by the metadata maximum. The **deep** profile is a search
(`deep_next_context`): it starts at the configured context, then bisects between
the highest context that worked and the lowest that failed above it, in steps of
8,192 tokens, probing the safe upper bound first when nothing has failed.
`recommended_context` in the run summary is the highest passing case.

## Applying a recommendation

`apply_last_recommendation_json` edits the catalog with the same
state-then-Supervisor order. It refuses while a probe is active, with nothing to
apply, when the last run did not complete, or with no recommendation. It builds
`PreparedConfigEdit::context`, validates the candidate catalog, checks the edit
takes effect (refusing when the user catalog shadows the row), installs the new
config into the supervisor and commits atomically; if the commit fails before
publication it restores the previous config. The reply carries `applied_context`
(for a schema 2 row that states `context_per_slot` the total is divided among
slots and rounded down, so it can be slightly below the recommendation) and
`restart_required: true`: the running model is not restarted. See
[catalog and overlay](../configuration/catalog-and-overlay.md).

## Tests

Tests pin the invariants with fake backends and hooks: preflight rejection leaves
the primary running, an active probe rejects `/switch` and restores the primary,
shutdown wins over a pending restore, a worker panic before or after a case spawn
still releases the lease or kills the child and restores the primary, and a
concurrent editor change is preserved by apply. They live in
`src/context_probe.rs` and the `src/context_probe/*_tests.rs` files.
