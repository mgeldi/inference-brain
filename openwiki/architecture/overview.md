---
type: architecture
title: System overview and process model
description: What inference-brain builds, which process owns which (tray app or GUI owns the daemon, the daemon owns the model server and the approval sidecar), the control socket versus the public inference port, build features, and the invariants that hold across the system.
tags: [overview, process-model, daemon, ownership, features]
sources:
  - id: openwiki-source-651d1fb6c9e49916a916ab51
    resource: repo://Cargo.toml
  - id: openwiki-source-bfb18881ea868cdaf85cf9bf
    resource: repo://desktop/src-tauri/Cargo.toml
  - id: openwiki-source-115b2dad781e2a2c5b5a980d
    resource: repo://docs/architecture.md
  - id: openwiki-source-f9a97df6afb4dd8c285f0b2c
    resource: repo://docs/configuration.md
  - id: openwiki-source-f0187bff0fd12571ee76047b
    resource: repo://src/app/daemon_child.rs
  - id: openwiki-source-5c1f426063dbbe63e892f4d3
    resource: repo://src/cli/session.rs
  - id: openwiki-source-ec936990c4b0348483afdd8c
    resource: repo://src/config/mod.rs
  - id: openwiki-source-d55c2f9efaaed9b828aa26d3
    resource: repo://src/daemon_launch.rs
  - id: openwiki-source-89ca09f9aa52abf5b5ec497f
    resource: repo://src/daemon/connections.rs
  - id: openwiki-source-de84113ef6ebd87b4908a141
    resource: repo://src/daemon/mod.rs
  - id: openwiki-source-b55a21a31ede1b56cd31a6a6
    resource: repo://src/main.rs
  - id: openwiki-source-025dbaa499755e515e2d521b
    resource: repo://src/platform/paths.rs
  - id: openwiki-source-2efbb7029c55475dddc964e4
    resource: repo://src/platform/paths/legacy_socket.rs
  - id: openwiki-source-4b37e39776b4e7957e75118a
    resource: repo://src/platform/process/mod.rs
  - id: openwiki-source-9b07d66a9151ca861b37c98c
    resource: repo://src/product/service.rs
  - id: openwiki-source-0252274ce609d55442b76584
    resource: repo://src/supervisor/hibernation.rs
generated: { by: "dsh", at: "2026-12-06T17:06:24.581Z" }
verified:
  - by: openwiki/0.6.1
    at: 2026-12-06T17:06:24.581Z
---

# System overview and process model

Inference Brain supervises **one local model server at a time on one GPU**. A
daemon owns the server process. A control socket carries commands and reads. A
loopback gateway fronts the server's inference port so a client keeps one
address across model switches. The tray app, the desktop GUI, the terminal UI
and the command line are front ends that talk to the daemon over the control
socket.

## What the crate builds

`Cargo.toml` defines one library, `inference_brain` (`src/lib.rs`), and one
binary:

| Binary | Source | What it is |
| --- | --- | --- |
| `ib` | `src/main.rs` | One call, `inference_brain::cli::main()`. It is the daemon (`ib daemon`), the command line, the terminal UI (`ib` with no arguments) and the tray app (`ib app`). |
| `inference-brain` | `desktop/src-tauri` | The Tauri desktop shell, a second workspace member (`inference-brain-desktop`) that links the same library; its core is the library's `desktop` module. |

Logic lives in the library; `src/main.rs` stays thin (style rule 13). The
features `tray`, `host-performance` and `systemd-scope` are on by default;
`--no-default-features` builds the headless daemon and command line,
`host-performance` alone keeps the D-Bus CPU-performance guard in a headless
build, and `systemd-scope` puts each backend and a started daemon in a
transient systemd user scope of its own.

## Who owns whom

```mermaid
flowchart LR
    gui["Desktop shell (Tauri)"]
    tray["Tray app (ib app)"]
    cli["ib CLI and TUI"]
    clients["Local clients: lease holders, agents"]
    infer["Inference clients"]
    daemon["Daemon (ib daemon)"]
    backend["Backend (own process group)"]
    sidecar["Approval sidecar (optional)"]

    gui ==>|owns or attaches| daemon
    tray ==>|owns or attaches| daemon
    daemon ==>|owns| backend
    daemon ==>|owns| sidecar
    cli -.->|control socket| daemon
    clients -.->|control socket| daemon
    infer -.->|gateway port| daemon
    daemon -.->|private backend port| backend
```

- **The tray app or the desktop shell owns the daemon.** Each starts
  `ib daemon --idle` as a child. The command line comes from
  `daemon_launch::daemon_command`, shared by `app::daemon_child` and
  `product::service`, and the child is spawned with
  `platform::process::spawn_owned`, so it leads its own process group (Unix) or
  runs in a private job object (Windows) and dies with its owner
  (`PR_SET_PDEATHSIG` on Linux, `KILL_ON_JOB_CLOSE` on Windows). On Linux with a
  systemd user manager the daemon is then moved into a transient scope of its
  own, so an out-of-memory kill of the session's control group does not take
  the gateway down. If a daemon already answers on the socket, the tray app
  attaches to it instead. Quit waits up to `QUIT_TIMEOUT` (150 s) for the
  daemon.
- **The terminal UI attaches or hosts.** `ib` with no arguments attaches to a
  running daemon; when none runs it hosts one on a thread of its own process for
  the length of the session (`cli::session` calling `daemon::run_daemon`).
- **The daemon owns the model server.** The supervisor spawns the backend through
  `process_lifecycle`, into its own process group when the backend's
  `process_group` capability says so. The approval sidecar is a second backend
  owned the same way, as is each case of a context probe. Signalling the
  daemon's group alone would leave the model server behind, so teardown signals
  the backend's group.
- **Signals go only to what the product spawned.** All signalling sits in
  `platform::process`, and a PID read from JSON, a file or a socket is never
  signalled without an identity check (style rules 5 and 6). The only unowned
  spawn is `spawn_detached`, for terminal and file-manager windows the tray
  opens for the user.

## Two ports serve a model

Control and inference are separate surfaces:

- **Control socket.** HTTP over a local AF_UNIX socket. Its default is per user:
  `$XDG_RUNTIME_DIR/inference-brain/control.sock` on Linux (else the same under
  `/run/user/<uid>`, else `/tmp/inference-brain-<uid>/control.sock`) and a
  SID-derived path under `%ProgramData%` on Windows. `INFERENCE_BRAIN_SOCKET` or
  `ib daemon --socket` names another one, and the older shared default
  `/tmp/inference-brain/control.sock` counts as unset. Filesystem access to the
  socket is the control boundary. See [control API](../control/control-api.md).
- **Public inference port.** Bound by the gateway inside the daemon
  (`inference_gateway`). The backend listens on a private loopback port derived
  from it, so a switch does not change a client's address. By default every
  client presents a bearer token that the daemon keeps in the OS keyring. The
  gateway routes a request by the `model` it names (key, alias, served id or
  role), switches the one loaded model when another routable one is named,
  answers `GET /v1/models` from its own allowlist, and admits, queues or refuses
  requests by the hibernation phase and the slots of the launch. See
  [inference gateway](../gateway/inference-gateway.md),
  [routing](../gateway/routing-and-models.md),
  [switching and slots](../gateway/switching-and-slots.md) and
  [access control and body budget](../gateway/auth-and-body-budget.md).

## Daemon startup and shutdown

`daemon::run_daemon` (`src/daemon/mod.rs`) is the loop behind `ib daemon`:

1. Decide the initial launch request from the last-model file or the default
   model (`last_model::initial_launch_request`).
2. Take the daemon lock and bind the control socket non-blocking
   (`prepare_daemon_listener`).
3. Build the `Supervisor` behind one `Mutex`, install the engine-build prober,
   and configure the gateway (`configure_gateway`). The gateway keys of
   `[settings]` (body limit, switch dwell, switch rate limit, switch deadline,
   `gateway_auth`, allowed hosts) are read in one short statement under the
   lifecycle lock. The bearer token is prepared **after** that guard is
   released, because the keyring is never touched under the lock
   (`daemon::gateway_token::prepare`). The gateway is built from that catalog
   and the token, handed to `Supervisor::configure_gateway` with the
   hibernation policy file, and the supervisor publishes the first routing view
   (every model of the catalog named, none loaded).
4. With `--idle`, record an idle start and park the remembered model on its
   endpoint, so the first request loads it, unless the owner unloaded it on
   purpose. An idle daemon that resumes the remembered model
   (`[settings].load_last_model`) hands the load back until it serves. Without
   `--idle`, start the approval sidecar and load the initial model. A failed
   initial start serves nothing and forgets the remembered model.
5. Spawn the exit watchdog (every second), the performance collector (every 2
   s) and the energy sampler, build the `ControlPlane`, start the load the idle
   daemon handed back, and accept connections (an idle turn waits up to 50 ms,
   at most 64 handler threads) until a shutdown request or signal.
6. `Running::stop` requests shutdown, runs `Supervisor::shutdown` (stop model,
   then sidecar), joins the helper threads (watchdog, performance collector,
   energy sampler, the resumed load and the connection handlers), flushes the
   energy ledger and the model history and removes the socket file. Failures to
   stop children become a non-zero exit.

## Invariants across the system

- **Nothing restarts a model on its own.** `[settings].recovery_on_unexpected_exit`
  defaults to `stay_stopped` (`RecoveryPolicy` in `src/config/mod.rs`). A client
  that needs the GPU takes a lease instead of stopping the daemon.
- **One lifecycle change at a time.** All model-changing operations take the
  Supervisor lock through a single lifecycle worker; reads come from a published
  snapshot and do not wait for it. See [control plane](../control/control-plane.md)
  and [supervisor](../lifecycle/supervisor.md).
- **Backends differ through data.** `BackendKind::capabilities()` and one adapter
  module per backend carry every difference; call sites ask a capability rather
  than branch on the kind. See [backends](../backends/backends.md).
- **The module graph is layered** and checked by a test. See
  [module layering](module-layering.md).
- **Secrets stay out of plans, events and errors.** See
  [credentials and process safety](../security/credentials-and-process-safety.md).
- **Preserve running state in maintenance.** Building or checking a configuration
  never starts a model; live launches, GPU tests and daemon restarts need explicit
  authorization (`AGENTS.md`).

## Where to go next

Model switching and the status state machines are in
[switch and state machines](../lifecycle/switch-and-state-machines.md). The
front ends are in [CLI, TUI, tray app and GUI](../frontends/cli-tui-app-gui.md).
