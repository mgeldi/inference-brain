---
type: interface
title: Control API contract and error mapping
description: The local control socket's wire contract - reads served from published snapshots, mutations run on one lifecycle worker, typed DTOs and golden fixtures, the ControlError-to-HTTP status mapping, request framing limits and the event stream.
tags: [control-api, protocol, http, routes, errors, snapshots]
sources:
  - id: openwiki-source-5faeb033550ea01c7f42dd85
    resource: repo://docs/control-api.md
  - id: openwiki-source-649a30ce49a21bc49b57e709
    resource: repo://src/control_error.rs
  - id: openwiki-source-a832f0da1e90bfc01a923831
    resource: repo://src/control_http.rs
  - id: openwiki-source-4ca5fd72b05540b817935a11
    resource: repo://src/control_plane/mod.rs
  - id: openwiki-source-88830e22096d3d4ba77bd5ee
    resource: repo://src/control_protocol/conditional_unload.rs
  - id: openwiki-source-682afe217703be0869922597
    resource: repo://src/control_protocol/mod.rs
  - id: openwiki-source-ead66b670844bbf5490a1528
    resource: repo://src/daemon/connection.rs
  - id: openwiki-source-bd395c49df9cb9a68e87526e
    resource: repo://src/protocol/gateway.rs
  - id: openwiki-source-ea1129e1e60be7790b284f15
    resource: repo://src/protocol/mod.rs
  - id: openwiki-source-ea1441856155dd25b57c7014
    resource: repo://src/supervisor/lifecycle.rs
  - id: openwiki-source-0aeaef8eb30ebd028ac1d44d
    resource: repo://tests/fixtures/protocol/status-ready.json
generated: { by: "dsh", at: "2026-12-06T17:06:24.581Z" }
verified:
  - by: openwiki/0.6.1
    at: 2026-12-06T17:06:24.581Z
---

# Control API contract and error mapping

The control interface is HTTP/1.1 over a local AF_UNIX socket, separate from the
model's inference endpoint. The default Linux path is per user:
`$XDG_RUNTIME_DIR/inference-brain/control.sock`, else the same under
`/run/user/<uid>/inference-brain/control.sock`, else
`/tmp/inference-brain-<uid>/control.sock`; the older shared
`/tmp/inference-brain/control.sock` counts as unset (`INFERENCE_BRAIN_SOCKET` or
`ib daemon --socket PATH` change it). Filesystem access to the socket is the only
access control; it is not a network service. The human reference is
`docs/control-api.md`; `tests/test_docs_drift.py` fails when a handled route is
not listed there.

## Where the code lives

| Piece | File | Role |
| --- | --- | --- |
| Wire contract | `src/protocol/` | Request bodies (`requests.rs`: `SwitchRequest`, `LeaseRequest`, `LeaseRelease`, `ModeRequest`, `ProbeRequest`), reply DTOs (`status.rs`, `models.rs`, `gpu.rs`, `host.rs`, `logs.rs`, `runtime.rs`, `stats.rs`, `hibernation.rs`, `context_probe.rs`, `history.rs`), the refusal JSON and `ControlClient`. L1: depends on `http_lite` and nothing above, so daemon and clients share it. Two modules of it serve the public inference port rather than the control socket: `routing.rs` (the routing view and `PublicModelRow`) and `gateway.rs` (`GatewayCode`, the `code` word of each gateway refusal, and `GatewayDto`, the body of `GET /gateway`). |
| Routes | `src/control_protocol/mod.rs` | `dispatch` turns (method, path, body) into a status and JSON body. |
| One route's logic | `src/control_protocol/conditional_unload.rs` | The pattern for new route logic. |
| Request framing | `src/control_http.rs` | Bounded reading of one request per connection. |
| Connections | `src/daemon/connection.rs` | The request loop, request history, event stream. |
| Errors | `src/control_error.rs` | `ControlError` categories and their statuses. |

Every client of the crate (CLI, TUI, tray, GUI service layer) reads the same
typed DTOs through `ControlClient`; the bodies of `/events` and `/requests` live
in `telemetry::wire` because L1 `protocol` cannot be used from L0.

## Request handling

`serve_connection` sets 10 s read and write timeouts, reads one request with
`control_http::read_request` (headers at most 64 KiB, body at most 1 MiB; a
duplicate or invalid `Content-Length`, a `Transfer-Encoding` or a non-UTF-8
header is a 400) and calls `control_protocol::dispatch`. A request carrying
`X-Inference-Brain-Client: tui-poll` is answered but kept out of the `/requests`
history so background polling does not crowd out other clients.

`dispatch` branches three ways:

- **Reads (`GET`).** `/requests` answers from the daemon's own request history
  (the last 200 calls). Everything else goes to `ControlPlane::read`, which
  answers from the published snapshot and never takes the Supervisor lock. An
  unknown path, or any method other than `GET` and `POST`, is `404 not found`.
- **Answered without the worker.** `POST /shutdown` sets the shutdown flag and
  asks the supervisor to shut down with `try_lock_recover` so it cannot wait
  behind a long operation (503 `shutdown unavailable` when the daemon has no
  shutdown flag). `POST /context-probe/cancel` cancels the probe directly.
  `POST /energy/tariff` sets or clears the electricity price, and
  `POST /gateway/token` makes the public port take up the bearer token the OS
  keyring holds now.
- **All other mutations** are submitted with `ControlPlane::submit` to the single
  lifecycle worker. The job reloads the catalog if its files changed, refuses
  with a 409 conflict if a valid edit could not be installed and the route is in
  `needs_installed_config` (`/switch`, `/stop`, `/fallback`, `/restart`, `/mode`,
  `/restart-if-current`, `/unload`, `/unload-if-current`, `/start`), runs
  `mutation`, and republishes the snapshots so the next read sees the result.

`GET /events/stream` is handled in the connection loop: it answers NDJSON
(`application/x-ndjson`), first a `snapshot` line with the current status, then
one line per event, until the client disconnects, the daemon shuts down or the
peer hangs up.

## Routes

Reads (`ControlPlane::read` and `published_field`):

| Route | Result |
| --- | --- |
| `GET /status` | Current model, startup, transition, configuration, recovery, lease and hibernation state. Assembled from the published status plus configuration, transition and worker health. |
| `GET /models` | Model inventory (typed `ModelsDto`). |
| `GET /runtime` | Launch facts of the primary and approval servers, and slot state. |
| `GET /dashboard` | Combined documents; `?models_rev=N` returns `{"unchanged": true}` for `models` while the list is unchanged. With `/energy/history`, whose `range` and `step` it reads, the only route that reads a query string. |
| `GET /telemetry`, `/telemetry/history`, `/stats`, `/events`, `/logs`, `/requests` | Telemetry, the last hour of samples, persistent model performance, lifecycle events, raw logs, call history. |
| `GET /telemetry/requests` | The launch's finished requests past the last few, newest first. |
| `GET /gpu`, `/host` | GPU and CPU-power observation. |
| `GET /gateway` | Where the public inference port stands: `listening`, `address` (the bound host), `port`, `auth` (`token` or `off`) and `lan_exposed` (the bind reaches beyond this machine). **Never the token.** A daemon that has bound no public port answers `listening: false` and `auth: token`, the mode its port is built in. Served by `ControlPlane::read` from the published `gateway` field the supervisor fills from the gateway's own leaf. |
| `GET /gateway/usage` | What the public port counted of the current local day: requests, the counts since the start, the routed switches. |
| `GET /slots` | Backend slot state; 503 when no model runs, 502 when the last read failed. |
| `GET /hibernation`, `GET /context-probe` | Effective hibernation policy and status; probe status. |
| `GET /energy/history`, `GET /energy/tariff` | The energy ledger's history and the electricity price. |
| `GET /events/stream` | NDJSON subscription described above. |

Mutations (the `mutation` match):

| Route | Effect |
| --- | --- |
| `POST /switch` | Replace the model. Reads `model`, `preset`, `port`, `override` only; extra fields are ignored and cannot add server arguments. Replies once the replacement is spawned. |
| `POST /start`, `/restart`, `/unload`, `/mode` | Start the last or default selection, restart the current one, stop owned resources without fallback, change runtime mode. |
| `POST /restart-if-current` | After saving a model, restart its current process with the saved settings, keeping its preset and port. |
| `POST /stop`, `POST /fallback` | Both bring up the configured fallback model. `/stop` stops the running model on purpose first and reads the fallback's credentials at spawn; `/fallback` reads them before the lock like `/switch`. |
| `POST /unload-if-current` | Compare-and-swap unload: strict body with `expected_model`, `expected_pid` (integer or null), `expected_pid_start_time`, optional `expected_generation`. Refusals carry an `error_code`. |
| `POST /lease`, `/lease/release`, `/lease/revoke` | Acquire, release one, or owner-revoke every GPU lease. |
| `POST /hibernation` | Set the machine-local hibernation policy. |
| `POST /context-probe/estimate`, `/start`, `/cancel`, `/apply` | The llama.cpp context probe; apply edits the catalog. |
| `POST /shutdown` | Shut down the daemon and its backends. |
| `POST /energy/tariff` | Set or clear the electricity price; answered without the lifecycle worker. |
| `POST /gateway/token` | No body. The public inference port takes up the bearer token the OS keyring holds now; answered without the lifecycle worker. |

`/switch` and `/start` also remember the loaded model for the next daemon start;
a remembered-model file that cannot be written does not fail the request and is
recorded as a `last_model_write_failed` event.

## Errors

A route answers with one of five `ControlError` categories, and the HTTP status
is a function of the category, never of the message
(`ControlError::status`):

| Category | Status |
| --- | --- |
| `RequestValidation` | 400 |
| `LifecycleConflict` | 409 |
| `ShuttingDown` | 503 |
| `Launch` | 502 |
| `Io` | 500 |

The body is `{"ok": false, "error": "<text>"}`; `coded_reply` adds a
machine-readable `error_code` (used by `/unload-if-current`: `invalid_request`,
`lifecycle_conflict`, `identity_mismatch`, `approval_active`, `resume_pending`,
`transition_busy`, `inference_busy`, `activity_unknown`, `unload_failed`).
`coded_reply_with_facts` adds the typed `preflight_facts` beside the code. A
switch reply names its refusal by code as well: `preflight_blocked` with the
figures of the memory check, `model_archived`, `member_missing`, and
`port_in_use` with the port another program holds.
Four of the five categories wrap the lower layer's typed error whole as a
`Cause`, so its `Display` is the `error` field and its `source()` chain stays
reachable. A full lifecycle queue (8 commands) or a caller waiting more than 120 s
answers 503. Success replies carry `"ok": true`.

Switch semantics worth knowing: success after spawn is **not** inference
readiness, so clients poll `GET /status` until `startup.state` is `ready`; a
request timeout does not cancel an accepted command; invalid requests keep the
running model; and a failure after teardown can start the fallback, so read
`active_model` and `fallback_cause` instead of assuming the requested model is
active. `/switch`, `/mode`, `/restart` and `/fallback` read the replacement's
`@credential:` values before the running model stops, so an unreadable
credential answers 502 and the old model keeps serving (see
[switch sequence](../lifecycle/switch-and-state-machines.md) and
[credentials](../security/credentials-and-process-safety.md)).

## Typed documents and golden fixtures

`StatusDto` and `ModelsDto` are built by the daemon and read by every client. The
wire bytes of each situation (idle, loading, loading with progress, ready,
failed, recovered, a GPU lease, a lease waiting to resume, an approval sidecar,
four model catalogs) are pinned by files in `tests/fixtures/protocol/`, and so
are the two replies of a switch the memory preflight had something to say about,
the energy history and tariff, and the day figures of the public port
(`GET /gateway/usage`). A change to a fixture is a change to the wire for
external clients: regenerate with
`cargo test --locked regenerate_protocol_goldens -- --ignored` and review the diff.
Closed word sets (`startup.state`, `transition.phase`, `hibernation.state`,
`recovery.cause`, model row `availability`, `engine_family`, `slot_policy`) are
listed in a table in `docs/control-api.md` that a drift test compares with the
Rust enums; a client should treat an unknown word as `unknown` rather than fail,
and keys it does not know are ignored.

Snapshots carry `generation` (identifies one model launch), `revision` (counts
publications) and `sampled_at_ms`, so a client can tell launches and staleness
apart.

## The inference endpoint is not part of this API

Clients use the gateway's public port for inference; it has its own limits and
refuses control paths such as `/load` and `/models/unload`. See
[inference gateway](../gateway/inference-gateway.md). `docs/control-api.md`
(section "The inference endpoint") is the written spec of that port: its limits,
the token, Host and Origin rules, how a request's `model` is resolved, the slot
ledger and the gateway's own model list. A refusal of the port is JSON
`{"error":{"message","type":"inference_gateway","code"}}`, and a client matches on
the `code`. `protocol::gateway::GatewayCode` has one variant per word and no
word is ever renamed, only added. The words fall into groups: the model a request
names (`model_not_found`, `model_not_served`, `mode_not_applied`,
`vision_unavailable`, `duplicate_model_key`, `malformed_json`,
`identity_mismatch`); the state of the
launch (`stopped_by_user`, `gpu_lease_active`, `model_switching`, `switch_dwell`,
`switch_backoff`, `shutting_down`, `model_unavailable`, `model_not_loaded`,
`queue_timeout`, `daemon_stopped`, `stale_authority`, `conflict`, `unavailable`,
`internal`, `lifecycle_owned`, `slot_mutation_needs_loaded`); who may ask
(`not_authorised`, `host_forbidden`, `switch_rate_limited`,
`gateway_token_unavailable`); what the client sent (`body_too_large`,
`body_buffer_full`, `body_share_full`, `connections_full`,
`peer_connections_full`, `slots_full`, `invalid_request`, `target_too_long`,
`headers_too_large`, `upload_timed_out`, `client_disconnected`,
`body_unreadable`, `invalid_conversation_header`, `invalid_target`); and the
backend behind the gateway (`backend_connect`, `backend_handshake`,
`backend_closed`, `backend_request`, `upstream_stopped`,
`cancelled_before_dispatch`). See also
[routing](../gateway/routing-and-models.md),
[switching and slots](../gateway/switching-and-slots.md) and
[access control and body budget](../gateway/auth-and-body-budget.md). Adding a route is described
in [extension recipes](../development/extension-recipes.md); how the plane runs
the worker and snapshot is in [control plane](control-plane.md).
