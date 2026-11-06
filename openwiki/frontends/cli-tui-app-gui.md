---
type: subsystem
title: "Front ends: ib CLI, terminal UI, tray app and desktop GUI"
description: How the ib command line parses and dispatches commands, the shared ControlClient, the terminal dashboard, the tray app that owns the daemon, the egui desktop window and the ProductService layer behind it, and the launcher script.
tags: [cli, tui, tray-app, gui, product-service, control-client]
sources:
  - id: openwiki-source-f0187bff0fd12571ee76047b
    resource: repo://src/app/daemon_child.rs
  - id: openwiki-source-a43ecd76250acdab98621877
    resource: repo://src/app/mod.rs
  - id: openwiki-source-394bd3458d95f9be16d30ad5
    resource: repo://src/bin/inference-brain.rs
  - id: openwiki-source-2c8aa892c88f6fa95518e3db
    resource: repo://src/cli/error.rs
  - id: openwiki-source-039b9f5dac5bbd57bcb73250
    resource: repo://src/cli/gateway.rs
  - id: openwiki-source-b9d54129bf6a43a039f3129c
    resource: repo://src/cli/help.rs
  - id: openwiki-source-2d189e28b5edbe9715440baf
    resource: repo://src/cli/mod.rs
  - id: openwiki-source-5c1f426063dbbe63e892f4d3
    resource: repo://src/cli/session.rs
  - id: openwiki-source-b492f8f9a67a26de5b20a00b
    resource: repo://src/gui/mod.rs
  - id: openwiki-source-9b07d66a9151ca861b37c98c
    resource: repo://src/product/service.rs
  - id: openwiki-source-ead85b5cff84591cdc5d29ef
    resource: repo://src/product/types.rs
  - id: openwiki-source-700293957b45a7b60c4efc63
    resource: repo://src/protocol/client.rs
  - id: openwiki-source-27cb69e3c457de87b04e29a6
    resource: repo://src/tui/dashboard.rs
  - id: openwiki-source-344d0ae26e653accaaef1142
    resource: repo://src/tui/mod.rs
  - id: openwiki-source-214b90275b2b5e9b772a027d
    resource: repo://start-inference-brain.sh
generated: { by: "claude-code", at: "2026-10-29T10:32:43.265Z" }
verified:
  - by: openwiki/0.6.1
    at: 2026-10-29T10:32:43.265Z
---

# Front ends: ib CLI, terminal UI, tray app and desktop GUI

All front ends sit at L9 and talk to the daemon over the control socket through
the same typed client; none of them reaches supervisor internals. See the
[overview](../architecture/overview.md) for who owns the daemon.

## The ib command line

`inference_brain::cli::main` (`src/cli/mod.rs`) is the whole `ib` binary:

1. It disables core dumps (so prompts and KV state do not reach disk), then parses
   arguments by hand (`args` module filters).
2. `performance-run` must be the first argument and reads no catalog; combining it
   with `--config` is an error. Otherwise `--config PATH` (default
   `./inference-brain.models.toml`) is taken before or after the command.
3. `invocation_mode` picks: no command is the **one-shot TUI session**, `help`
   prints `HELP_TEXT`, anything else is a command.
4. `run_command` answers the commands that need no catalog first: `app`,
   `migrate`, `profile` (they read the catalog as text), `gateway` (reads the OS
   keyring, see below), `hibernation settings`,
   `tui`, the plain reads (`status`, `telemetry`, `stats`, `events`, `requests`,
   `logs`, `hibernation`), `switch`, `mode`, and the plain posts (`stop`,
   `fallback`, `restart`, `shutdown`, `unload`, `start`). These connect to the
   socket named by `INFERENCE_BRAIN_SOCKET`, or the default path.
5. Commands that need the catalog load it with `Config::load`: `daemon`,
   `launch`, `dry-run`, `models`, `doctor`, `health`, `print-env`.

The command modules are `client.rs` (the control commands), `gateway.rs`
(`ib gateway token`), `launch.rs` (`launch`, `dry-run`, `performance-run`),
`health.rs`, `migrate.rs`, `profile.rs` and `session.rs` (the one-shot TUI
session). Commands that print
end quietly when stdout closes (restored SIGPIPE); the daemon, `tui`, `app` and
`hibernation settings` keep running. `HELP_TEXT` is in `cli/help.rs`; changing a
command means changing it, the usage text in `start-inference-brain.sh` and the
command table in `docs/operation.md` in the same commit.

**`ib gateway token`** (`src/cli/gateway.rs`) is the one sanctioned door through
which the public inference port's bearer token passes: it reads the token from the
OS keyring (`daemon::gateway_token::token_for_operator`) and prints it to the
operator's terminal, so a person can hand it to a client. It contacts no daemon
and reads no catalog. When the keyring has no token it prints nothing and fails
with a sentence saying that no daemon has stored one (`CliError::NoGatewayToken`);
any other keyring failure (locked store, unreachable service) is reported in the
keyring's own words. The token never reaches an argument list, a log, a plan or a
control answer, and `start-inference-brain.sh` does not forward the command (run it
with the `ib` binary). The control socket's `GET /gateway` shows only the auth
*mode*, never the value; see
[access control and body budget](../gateway/auth-and-body-budget.md).

The terminal dashboard and the app read the same typed documents as every client;
the `roles` table of `GET /models` (and its synthetic rows in
`scripts/generate-tui-fixtures.py`, which the gate's `--check` step compares with
`tests/fixtures/tui/`) is part of the models document they decode.

`ib doctor`, `ib dry-run`, `ib migrate` and `ib profile set` read no daemon and
start nothing, so they are safe to use during maintenance. `dry-run` prints the
command with `@credential:` markers and reads no credential.

## ControlClient

`protocol::client::ControlClient` makes one request per call on a fresh
connection to the control socket. Reads wait up to 3 s, mutations up to 120 s,
replies are size-capped, and a client may name itself with the
`X-Inference-Brain-Client` header (the TUI's background polls use `tui-poll`).
The CLI, TUI, tray app and `ProductService` all use it, so they read the same
`StatusDto` and `ModelsDto` types the daemon builds
([control API](../control/control-api.md)).

## Terminal UI

`ib` with no arguments (`cli/session.rs`) attaches to a running daemon, or hosts
one on a thread of its own process for the length of the session and shuts it
down when the session ends. `ib tui` attaches to an existing daemon only.

`tui::run` (`src/tui/`) starts the cockpit (`tui/cockpit/`). A refresh worker
polls the daemon's `/dashboard` document on its own thread (falling back to the
separate routes of an older daemon) and hands the newest `DashboardData` over
through a one-slot mailbox, using `?models_rev=N` so an unchanged model list is
not resent. Each part is a `Fetch`: loaded, failed, or unreadable; a negative or
non-numeric figure makes its record untrusted rather than partly shown. Mutations
(switch, mode, context probe, fallback, stop, restart, taking the GPU back) are
`PendingAction`s sent one at a time by an `ActionWorker`, so neither input nor
rendering waits on the daemon. Dashboard settings live in `tui.toml`; the color
mode can be forced with `INFERENCE_BRAIN_TUI_COLORS` or `NO_COLOR`.

## Tray app

`ib app` (`src/app/mod.rs`, `run_app`) is a desktop process that **owns the
daemon**. It reads its own flags (`--no-tray`, `--autostart`, `--check-config`,
`--app-config`), loads `app.toml`, takes a per-user single-instance lock
(`app.lock` in the state directory), installs shutdown handlers, and starts the
daemon as a child that dies with the app (`DaemonChild::start` through
`spawn_owned`, with the command from `daemon_launch`). `--check-config`
validates the app configuration and the catalog without starting anything.
`--autostart` is what the session-start hook passes; the app then exits at once
unless the "Start at login" toggle is on. The app always starts the daemon idle:
no GPU is used until a model is selected.

With the `tray` feature on Unix it hands over to `tray::run`, a
StatusNotifierItem over D-Bus (the tray host draws everything; the process owns no
window or GPU context). With `--no-tray`, and in every build without the feature,
`run_headless` polls status every second and prints notices to stderr. The tray's
state (`model.rs`, the menu as data in `menu.rs`) is pure and derived from status
snapshots, so it builds and tests without D-Bus. Quit asks the daemon to shut
down and waits up to 150 s; an attached daemon (one the app did not start) is
only waited for. The Hibernation menu edits the machine-local policy file.

## Desktop GUI and the product service

`ProductService` (`src/product/`, public API) holds the operations the desktop
window and the command line share, over one data root (`ProductPaths`).
Opening the service never starts a model. Every change is a `ProductAction`
(refresh, find an install plan, preflight, save catalog, save settings, register,
edit, remove or adopt a model or runtime, control actions, ...) handed to
`dispatch`, which makes it a job on its own thread and returns a job id at once;
the front end polls `snapshot`. A catalog with models is written only after a
validator (by default `InProcessValidator`, the library's `doctor`) accepts it as
a candidate file. The service can start an idle supervisor and then owns it
(`shutdown_owned` asks it to stop and kills its process group at the deadline);
the lifecycle controls of a supervisor it only found running are used only when
the user allowed it. Pinned install recipes live in `product::recipes`
([backends](../backends/backends.md)).

`inference-brain` (`src/gui/mod.rs`, feature `gui`) is the egui window over
`ProductService`, with a screen each for overview, setup, models, backends,
operations, settings, diagnostics and privacy. Its module header says it is being
replaced by another desktop app and that the layer is frozen: it gets only the
edits its compile errors need. It keeps its own working catalog in its data
directory, separate from the checkout's catalog, and quitting the window stops
the supervisor it started. `--demo` and `--screenshot` capture the window
without a service.

## The launcher script

`start-inference-brain.sh` runs `ib` with the checkout's catalog
(`INFERENCE_BRAIN_CONFIG`) and the user's state, cache and log directories,
preferring `target/release/ib`, then `target/debug/ib`, then `cargo run`
(`INFERENCE_BRAIN_CONTROL_BIN` overrides). It also disables core dumps. It
forwards the common controls but not `start`, `unload` and `shutdown`, which are
run with `ib` itself. `scripts/install-app.sh` installs the tray app for the
current user (executable, desktop entry, `app.toml`) and keeps an existing app
configuration; Inference Brain uses app ownership rather than a systemd service.

Related: [configuration](../configuration/catalog-and-overlay.md) for `app.toml`
and `tui.toml`, and [launch pipeline](../launch/launch-pipeline.md) for what
`launch`, `dry-run` and `profile set` print.
