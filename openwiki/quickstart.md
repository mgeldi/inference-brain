---
type: guide
title: Quickstart and task routing
description: Entry point for coding agents working on inference-brain - what the product is, the commands that matter, the invariants not to break, and a task-to-page-and-source routing table covering every wiki page.
tags: [quickstart, routing, overview, commands, invariants]
sources:
  - id: openwiki-source-8037e2358a2c4f9b2c722a11
    resource: repo://AGENTS.md
  - id: openwiki-source-115b2dad781e2a2c5b5a980d
    resource: repo://docs/architecture.md
  - id: openwiki-source-d37bb090eddfcd3c233c8f14
    resource: repo://docs/integrations/README.md
  - id: openwiki-source-23775c3de52f3ab95a13cb8b
    resource: repo://README.md
  - id: openwiki-source-006be1a9545446fc62000c7b
    resource: repo://src/inference_gateway.rs
  - id: openwiki-source-5ea960a1339199dac811d8f2
    resource: repo://src/inference_gateway/auth.rs
  - id: openwiki-source-ed8bf05e307c6278442542c2
    resource: repo://src/lib.rs
  - id: openwiki-source-a65d1613b18c54ac88d1c01d
    resource: repo://tests/test_docs_drift.py
generated: { by: "dsh", at: "2026-12-06T17:06:24.581Z" }
verified:
  - by: openwiki/0.6.1
    at: 2026-12-06T17:06:24.581Z
---

# Quickstart and task routing

**Inference Brain** (`inference-brain`, one Rust crate with library
`inference_brain`) is a local multi-backend inference manager. It supervises **one
model server at a time on one GPU** for llama.cpp, Strata, Edge0, vLLM, FreeToken,
PolyStrata, NInfer and Basalt. A daemon (`ib daemon`) owns the server process, a Unix-socket HTTP
control API carries commands and reads, and a token-guarded gateway keeps one
inference address across model switches, routing each request by the model it names. The tray app, the desktop window, the terminal
UI and the `ib` command line are front ends over the daemon: the desktop app speaks
to the library's `desktop` module, the others talk to the control socket. The repository ships no
model weights or inference runtime. Treat source code and tests as authoritative;
these pages are a map, and each states what holds at HEAD with file references.

## Commands that matter

```bash
git config core.hooksPath .githooks                  # once per clone
scripts/check.sh                                     # the full local gate (one hosted workflow only builds Windows packages)
cargo test --locked <name>                           # one test, or all whose path contains <name>
cargo test --locked --no-default-features            # headless build: no GUI, tray, D-Bus guard
cargo run --locked --bin ib -- doctor --inventory    # the CLI from source; reads ./inference-brain.models.toml
python3 -B -m unittest tests.test_docs_drift         # one Python check
bash scripts/privacy-gate.sh                         # personal-identifier and secret scan
```

Run `scripts/check.sh` once before handing work over, not after every edit. Live
model launches, GPU tests, daemon restarts and installer actions need explicit
authorization; a configuration check or build is enough for an ordinary backend
update. See [testing and the gate](development/testing-and-gate.md).

## Invariants not to break

- **The module graph is layered L0 to L9** and enforced by
  `tests/test_architecture.py`; an edge goes only to the same or a lower layer
  ([module layering](architecture/module-layering.md)).
- **Backends differ through data**, `BackendKind::capabilities()` / `spec()` plus one
  adapter per backend, never an `if` chain on the kind
  ([backends](backends/backends.md)).
- **The public port checks who may ask before it reads a body**: the bearer token,
  `Host` and `Origin` come first, a tokenless port binds the loopback only, and the
  token value never reaches an event, answer or document
  ([access control](gateway/auth-and-body-budget.md)).
- **Reads never wait for the lifecycle lock**: mutations run on one worker, reads
  come from a published snapshot ([control plane](control/control-plane.md),
  [supervisor](lifecycle/supervisor.md)).
- **Nothing restarts a model on its own** (`recovery_on_unexpected_exit` defaults to
  `stay_stopped`); a client that needs the GPU takes a lease
  ([GPU leases](lifecycle/gpu-leases.md)).
- **Secrets exist only in `SecretEnv`, at spawn**; signals go only to processes the
  product spawned; all `unsafe` is under `src/platform/`
  ([credentials and process safety](security/credentials-and-process-safety.md)).
- **No `unwrap`/`expect`/`panic!` outside tests; locks through `LockExt`; typed
  `thiserror` errors; functions of at most 60 lines** and further style rules
  ([extension recipes](development/extension-recipes.md)).
- **Docs change with behavior** in the same change, and the drift test fails when a
  route, environment variable, command or catalog key is undocumented.
- **Do not grow the huge files** (`performance/mod.rs`, `context_probe.rs`,
  `control_plane/mod.rs`, ...); put new logic in a new module.
- **Keep the repository public-safe**: no machine paths, personal identifiers,
  weights, logs or captured conversations.

## Task routing

| If you are working on | Read | Start in source |
| --- | --- | --- |
| What runs where; who owns the daemon, backend and ports; build features | [Overview and process model](architecture/overview.md) | `src/daemon/mod.rs`, `src/app/daemon_child.rs` |
| Adding a module, or "why can't I import X here" | [Module map and layering](architecture/module-layering.md) | `tests/test_architecture.py`, `src/lib.rs` |
| `/switch`, `/restart`, stop, fallback, `startup.state`, `transition.phase`, readiness | [Switch sequence and state machines](lifecycle/switch-and-state-machines.md) | `src/supervisor/lifecycle.rs`, `start.rs`, `stop.rs`, `src/readiness.rs` |
| The `Supervisor` struct, lock order, what may run under the lock, kept secrets | [Supervisor](lifecycle/supervisor.md) | `src/supervisor/mod.rs`, `managed.rs`, `prepared.rs` |
| GPU leases, resume, waiting for device memory, pre-start hooks, the 409 memory preflight | [GPU leases and preflight](lifecycle/gpu-leases.md) | `src/gpu_lease.rs`, `src/supervisor/lease.rs`, `src/launcher/preflight.rs` |
| Context-size estimate and measured search | [Context probe](lifecycle/context-probe.md) | `src/context_probe.rs` |
| How a request becomes a command: adapters, `LaunchPlan`, knobs, lift, migrate, `profile set` | [Launch pipeline](launch/launch-pipeline.md) | `src/launcher/plan.rs`, `src/launch/plan.rs`, `src/backends/adapter.rs` |
| One backend's behaviour, capabilities, readiness, engine-build detection | [Backends](backends/backends.md) | `src/backend_kind/capabilities.rs`, `src/backends/<name>.rs` |
| Catalog keys, overlay, user catalog, schema 2, reload, `ib doctor`, env variables | [Catalog and overlay](configuration/catalog-and-overlay.md) | `src/config/mod.rs`, `src/host_config.rs`, `src/config_edit.rs` |
| A control route, a DTO, error statuses, the event stream, golden fixtures | [Control API](control/control-api.md) | `src/control_protocol/mod.rs`, `src/protocol/` |
| Daemon threads, the lifecycle worker, the published snapshot, the observer | [Daemon and control plane](control/control-plane.md) | `src/control_plane/mod.rs`, `snapshot.rs`, `observation.rs` |
| The public inference port: the request path, admission, request limits, forwarding, refusal codes | [Inference gateway](gateway/inference-gateway.md) | `src/inference_gateway.rs`, `limits.rs`, `reply.rs`, `error.rs` |
| What a request's `model` means: key, alias, served id, role, family ids; `GET /v1/models`; the routing view | [Gateway routing and the model list](gateway/routing-and-models.md) | `src/inference_gateway/routing.rs`, `model_list.rs`, `src/protocol/routing.rs` |
| A request that switches the model; parallel streams, `id_slot`, `slots_full`; the switch rate limit and deadline | [Gateway switch and slot ledger](gateway/switching-and-slots.md) | `src/inference_gateway/switching.rs`, `switch_limit.rs`, `slots.rs`, `src/hibernation/fence.rs` |
| The bearer token, `Host`/`Origin`, `gateway_auth`, the keyring token, the body budget and the parse cost | [Gateway access control and body budget](gateway/auth-and-body-budget.md) | `src/inference_gateway/auth.rs`, `budget.rs`, `src/daemon/gateway_token.rs` |
| Pointing a chat client or an agent harness at the port | `docs/integrations/` (`openai-clients.md`, `agent-harnesses.md`) | `docs/control-api.md` "The inference endpoint" |
| Idle hibernation, wake, the switch fence, prompt-cache save/restore, conversation archive | [Hibernation and caches](caches/hibernation-and-caches.md) | `src/hibernation.rs`, `src/hibernation/fence.rs`, `src/prompt_cache/`, `src/conversation_cache.rs` |
| Credentials, `@credential:`, process spawning, signals, `unsafe`, socket permissions | [Credentials and process safety](security/credentials-and-process-safety.md) | `src/credentials.rs`, `src/platform/` |
| Events, request history, backend throughput, speed history, energy | [Telemetry and performance](observability/telemetry-and-performance.md) | `src/telemetry.rs`, `src/performance/mod.rs`, `src/model_history/mod.rs` |
| `ib` commands, the terminal UI, the tray app, the desktop GUI, the launcher script | [Front ends](frontends/cli-tui-app-gui.md) | `src/cli/mod.rs`, `src/tui/`, `src/app/`, `src/product/` |
| Tests, fixtures, the gate, the privacy gate, Unix gating | [Testing and the gate](development/testing-and-gate.md) | `scripts/check.sh`, `src/testkit/` |
| Adding a backend, route, environment variable or catalog field; style rules | [Extension recipes](development/extension-recipes.md) | `docs/architecture.md` checklists |

## Authoritative human documents

`docs/architecture.md` (modules, process model, locks), `docs/operation.md`
(commands, runtime data, GPU leases), `docs/control-api.md` (wire contract),
`docs/configuration.md` (every key and variable), `docs/hibernation.md`,
`docs/development.md`, `docs/development/style.md` and the decision records in
`docs/adr/`. `AGENTS.md` is the contributor brief and links them.
