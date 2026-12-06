---
type: architecture
title: Module map and layering rule
description: How the inference-brain library crate orders its modules into ten layers (L0 to L9), the single dependency rule, the seams that invert dependencies (GatewayHost, platform::host), and the Python test that enforces it.
tags: [architecture, layering, modules, dependency-rule, seams]
verified:
  - by: openwiki/0.6.1
    at: 2026-12-06T17:06:24.581Z
sources:
  - id: openwiki-source-651d1fb6c9e49916a916ab51
    resource: repo://Cargo.toml
  - id: openwiki-source-4ca5fd72b05540b817935a11
    resource: repo://src/control_plane/mod.rs
  - id: openwiki-source-006be1a9545446fc62000c7b
    resource: repo://src/inference_gateway.rs
  - id: openwiki-source-6f42b29dd86b405824543598
    resource: repo://src/inference_gateway/routing/view_cache.rs
  - id: openwiki-source-ed8bf05e307c6278442542c2
    resource: repo://src/lib.rs
  - id: openwiki-source-7c128ea8ab7a858044204f2a
    resource: repo://src/platform/host.rs
  - id: openwiki-source-75c6595535198c24dce53d6e
    resource: repo://src/protocol/routing.rs
  - id: openwiki-source-aac647f79370d45b5574f183
    resource: repo://src/supervisor/gateway_host.rs
  - id: openwiki-source-0960e264f37c8f52583c530c
    resource: repo://src/supervisor/host.rs
  - id: openwiki-source-f84c72498a1dc633d755f2da
    resource: repo://tests/test_architecture.py
  - id: openwiki-source-a65d1613b18c54ac88d1c01d
    resource: repo://tests/test_docs_drift.py
generated: { by: "dsh", at: "2026-12-06T17:06:24.581Z" }
---

# Module map and layering rule

`inference_brain` is one library crate with thin binaries (`src/lib.rs`). Inside
it, every module sits in exactly one of ten layers, **L0 to L9**, and one rule
orders them:

> An edge may only go to the same or a lower layer, and the module graph has no
> cycle.

The layer table is data in one file, `LAYERS` in `tests/test_architecture.py`.
It is the source of truth for the layers; `docs/architecture.md` repeats it with
a purpose per module, and [decision 0004](../../docs/adr/0004-layered-modules.md)
records why. Read this page for the shape, and `LAYERS` when you need to place a
module.

## The layers

| Layer | Modules | Role |
| --- | --- | --- |
| L0 | `sync`, `clock`, `args`, `ident`, `human`, `units`, `identity`, `platform`, `backend_kind`, `http_lite`, `backend_http`, `control_error`, `performance`, `telemetry`, `telemetry_history`, `request_history`, `host_power`, `credentials`, `daemon_launch`, `model_file`, `preflight_facts` | Foundations. Nothing here uses a higher layer. `platform` is the operating-system boundary and the only home of `unsafe`; `backend_kind` holds `BackendKind` and `EngineSpec`; `model_file` reads a model file's facts without reading it whole. |
| L1 | `launch`, `config`, `host_config`, `config_edit`, `profile_edit`, `runtime_modes`, `model_slots`, `electricity`, `raw_logs`, `gpu_lease`, `hibernation_policy`, `control_http`, `last_model`, `protocol` | The catalog, the launch description and small state files. `protocol` is the control API contract (request bodies and the status and models documents). |
| L2 | `backends`, `launcher`, `model_profile`, `model_history`, `active_energy`, `energy`, `doctor`, `gpu`, `host_performance`, `process_lifecycle`, `backend_shutdown`, `pre_start_hook`, `prompt_cache`, `cache_writeback`, `conversation_cache`, `hibernation` | Adapters and services built on the catalog and launch types. |
| L3 | `readiness`, `inference_gateway` | Startup readiness and the public inference port. |
| L4 | `supervisor` | The model lifecycle owner. It also implements the gateway's host trait. |
| L5 | `context_probe` | Context-size estimates and the measured search; restarts models through the supervisor. |
| L6 | `control_plane` | The serial lifecycle worker and the published snapshots that serve reads. |
| L7 | `control_protocol` | The routes of the control API. |
| L8 | `daemon` | The control-socket server and its runtime. |
| L9 | `app`, `tui`, `product`, `cli`, `desktop` | Front ends, the command line and the desktop shell's core. |

Outside the graph: `src/main.rs`, `src/lib.rs`, `src/test_ports.rs`, `src/bin/`,
`testkit` and `test_ports` (test builds only), and every `tests/` directory
(`EXCLUDED_FILES`, `EXCLUDED_DIRS` in the test).

## Public surface

Only four modules are `pub`: `backend_kind`, `cli`, `desktop` and `product`.
Every other module is `pub(crate)` (`src/lib.rs`).
`unreachable_pub` is denied crate-wide in `Cargo.toml`, so a stray `pub` on an
internal item fails the lint step. The practical consequence is that the Tauri
shell and the command line reach the daemon only through `product`, `cli`,
`desktop` and the control socket, never through internals.

## How the rule is enforced

`tests/test_architecture.py` reads Rust source as text:

- An edge is a `crate::<module>` path in non-test code, attributed to the first
  path component under `src/` that contains it.
- Comments, string literals and `#[cfg(test)]` or `#[cfg(all(test, ...))]`
  items are stripped first, so test code may reach any module.
- It fails on a dependency cycle, on an edge to a higher layer, on a module in no
  layer or in two layers, and on a `crate::<name>` path that is not a module (a
  reach-up into the crate root).
- `BASELINE`, the list of tolerated violations, is empty, and
  `test_baseline_is_empty` keeps it empty. A listed edge that stopped violating
  would itself fail as stale.
- It does not see `super::` paths or glob imports. Reviewers watch for those.

The layers are the intended architecture, not the minimum the current edges
need: some modules sit higher than their edges require so new code has room. A
module moves up a layer only with a one-line justification written beside its
name in `LAYERS`; an upward edge alone is no reason.

## Inverting a dependency

When a lower layer needs something that lives higher, the thing moves down, is
passed in as a parameter, or is reached through a trait the lower layer
declares. The code has three such seams:

- **`inference_gateway::GatewayHost`** (L3 declares, L4 implements). The gateway
  needs to prepare a request's conversation state, wake a hibernated model,
  promote a starting backend to ready, learn what the catalog routes and switch
  the endpoint to another model, but it cannot name `supervisor`. The trait has
  six methods: `prepare_context`, `complete_context`, `wake_hibernated`,
  `refresh_readiness`, `routing_view` and `switch_to`. It is implemented for
  `Mutex<Supervisor>` in `src/supervisor/gateway_host.rs`. Every method takes the
  lifecycle lock through `lock_recover`, except `refresh_readiness`, which only
  uses `try_lock` because the gateway calls it from an async task. The catalog
  knowledge crosses the seam as plain values that live at the bottom of the
  layering: the typed `RoutingView` of `src/protocol/routing.rs` (the models a
  client may name, their names, role names and slot facts, built by
  `supervisor::views`) and the `SwitchTarget`, `SwitchAnswer` and `SwitchRefusal`
  values of one routed switch. The gateway keeps the last view in a leaf cache
  (`src/inference_gateway/routing/view_cache.rs`) and never imports the catalog's
  owner. See
  [routing and models](../gateway/routing-and-models.md).
- **`platform::host::{ProcessHost, GpuProbe, HostClock}`** (L0 declares). The
  supervisor builds on a `Host` of these three trait objects. The system
  implementations live next to the code they wrap (`process_lifecycle`, `gpu`,
  `supervisor::host`), and `supervisor::host::system_host` composes them. A test
  substitutes a fake host, so lifecycle tests need no driver and no process that
  outlives SIGKILL. `host_performance` keeps its own seam,
  `ProfileProvider`.
- **A closure for the electricity checkpoint.** `control_plane` hands the
  supervisor a callback (`electricity_checkpoint` in `src/control_plane/mod.rs`)
  that takes the final readings of a launch's energy before another launch resets
  the counters, because the supervisor (L4) cannot reach `control_plane` (L6).

## Where the rule shows up when editing

- A new module must be added to `src/lib.rs` and to exactly one layer set in
  `LAYERS`; `docs/architecture.md` must name it and show the same layer in its
  module table, because `tests/test_docs_drift.py` fails on a top-level module
  that the architecture document does not mention and on a table row whose
  layer disagrees with `LAYERS`.
- If your change makes a low-level module import a high-level one, move the
  shared type down, pass the value in, or declare a trait as above; do not
  re-layer the module to make the edge legal.
- Per-concern submodules (for example `supervisor/lease.rs`,
  `control_protocol/conditional_unload.rs`, or `hibernation/fence.rs`, the
  routed switch's fence that moved out of `hibernation.rs`) stay inside their
  module's layer.

See also: [system overview](overview.md), [testing and the gate](../development/testing-and-gate.md)
and [extension recipes](../development/extension-recipes.md).
