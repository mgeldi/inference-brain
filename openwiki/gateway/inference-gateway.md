---
type: subsystem
title: "Inference gateway: request path, admission and limits"
description: The loopback inference endpoint inside the daemon - how a request is classified, received whole, charged to a body budget, admitted by the hibernation gate, forwarded to the private backend port, and what limits, refusals and host callbacks apply.
tags: [gateway, admission, inference, limits, hyper, hibernation]
sources:
  - id: openwiki-source-006be1a9545446fc62000c7b
    resource: repo://src/inference_gateway.rs
  - id: openwiki-source-5ea960a1339199dac811d8f2
    resource: repo://src/inference_gateway/auth.rs
  - id: openwiki-source-a7649200fa77a7e90f8dd8a7
    resource: repo://src/inference_gateway/bind.rs
  - id: openwiki-source-cb05b9cdda9b8df4b1caa40f
    resource: repo://src/inference_gateway/body.rs
  - id: openwiki-source-3fa3d5abb58859d8f8bac4d1
    resource: repo://src/inference_gateway/budget.rs
  - id: openwiki-source-9c399dd5be3b89912b504543
    resource: repo://src/inference_gateway/error.rs
  - id: openwiki-source-aa6b1c2883010dd6b019fbdb
    resource: repo://src/inference_gateway/forward.rs
  - id: openwiki-source-7e865391201c1d09c57d48ed
    resource: repo://src/inference_gateway/limits.rs
  - id: openwiki-source-1df26b050fbef35943200bc1
    resource: repo://src/inference_gateway/listen.rs
  - id: openwiki-source-acdf39f071e65d9874416045
    resource: repo://src/inference_gateway/reply.rs
  - id: openwiki-source-fd6760d5923716e99b4ab85c
    resource: repo://src/inference_gateway/routes.rs
  - id: openwiki-source-eb4e47abac298168e21cfdd4
    resource: repo://src/inference_gateway/routing.rs
  - id: openwiki-source-2f8c841f85ceaaf0ebf02cef
    resource: repo://src/inference_gateway/switching.rs
generated: { by: "dsh", at: "2026-12-06T17:06:24.581Z" }
verified:
  - by: openwiki/0.6.1
    at: 2026-12-06T17:06:24.581Z
---

# Inference gateway: request path, admission and limits

Clients talk to a model through a stable **public** port that the daemon binds
(`src/inference_gateway.rs`). The backend listens on a private loopback port, so a
model switch does not change the client's address. The gateway is built on hyper
and tokio: `GatewayPorts` owns a multi-thread runtime with two worker threads, and
each client connection is a task on it. It reaches the model lifecycle only through
the `GatewayHost` trait (see [module layering](../architecture/module-layering.md));
the supervisor implements it for `Mutex<Supervisor>`.

Since the M3 milestone the port does more than proxy. It authenticates every peer,
**routes** a request by the `model` it names, **switches** the one loaded model when
another routable one is named, admits parallel streams **per slot**, charges a
**counted** parse cost to the body budget and answers `GET /v1/models` from its own
allowlist. This page is the overview of the request path and its limits; the depth
is on three sibling pages:

- [Routing and the model list](routing-and-models.md): names, roles, family ids,
  the verified answer and `/v1/models`.
- [Switching and the slot ledger](switching-and-slots.md): the fenced switch and
  parallel streams.
- [Access control and body budget](auth-and-body-budget.md): the token, Host and
  Origin rules, the budget and the parse cost.

The client-facing guide is `docs/integrations/` (`README.md`, `openai-clients.md`,
`agent-harnesses.md`): generic examples of one chat client and one agent harness,
using a placeholder token and the starter catalog's names. The written spec of the
port is the "inference endpoint" section of `docs/control-api.md`.

## Ports

`private_port(public)` is a fixed permutation of the nonzero ports
(`(public - 1 + 10000) % 65535 + 1`), stable across daemon and model restarts;
port 0 is refused. `GatewayPorts::ensure_host(public, host)` makes the public port
listen on the launch's public host: a live listener on that host is left alone, a
public port that collides with another listener's private port is refused
(`PortCollision`), name resolution and the **publish rule** are checked before the
old accept task is touched (an open, tokenless port may only bind a loopback host,
`ListenError::NotPublished`), a dead listener or one on another host is replaced,
and a rebind retries `EADDRINUSE` five times at 50 ms. If a new bind fails, the
previous host's listener is restored. Callers are serialised by the Supervisor
lifecycle lock. The accept loop backs off from 50 ms to 1 s on errors and logs each
failure kind at most once a minute.

`LaunchPlan::physical` is the last stage of a launch plan: it rewrites the
listen options of the decorated command to the private port, replacing whatever
host and port the row said (see the [launch pipeline](../launch/launch-pipeline.md)).

## The request path

`serve` and `deliver` (in `inference_gateway.rs`) process a request in a fixed order:

1. **Head check** (`auth.rs`). The bearer token, the `Host` and the `Origin` are
   checked right after the head and **before any body is read**, so a refused peer
   never charges the body budget, takes a queue place or dials the backend. See
   [access control](auth-and-body-budget.md).
2. **Classify** (`classify`, `routes.rs`). The path is canonicalised the way the
   backend resolves it (percent escapes decoded, backslash read as slash, `.` and
   empty segments dropped, `..` applied), so `//unload`, `/./unload`, `/%75nload`
   and `/models\unload` cannot step around a refusal. Any method on a path at or
   under `/load`, `/unload`, `/models/load` or `/models/unload` is a **409**
   `lifecycle_owned`: lifecycle belongs to the control socket. A `POST` to
   `/slots` while the phase is not `Loaded` is 503 `slot_mutation_needs_loaded`.
3. **Refuse early.** A `Content-Length` over the body limit is a 413 before a byte
   is read.
4. **The port's own routes.** `GET /v1/models` and everything strictly below it
   (`GET /v1/models/{id}`) are answered from the routing view in every phase,
   with no body read, no queue place and no backend dialed
   ([routing](routing-and-models.md)).
5. **Head refusal or own answer.** For an inference request,
   `refuse_at_the_head` turns away a request that admission is certain to refuse
   (stopped, leased, unavailable, shutdown) from its head alone, except under the
   fence of a routed switch in flight, whose joiners must reach the attempt. For
   other requests, while the model is not loaded the gateway answers
   `GET /health` itself (`unloaded_reply`: `loaded: false`, `ready: false`,
   `can_wake` when sleeping) and returns the 503 document `unavailable_reply`
   builds for the rest.
6. **Receive the whole body** (`body::read_body`) before admission, charging the
   body budget first. A slow or stalled client therefore holds a (capped)
   connection and never a place in the admission queue.
7. **Route** (`routing::route`; the routing module is `routing.rs` for the flow of
   one request, `routing/scan.rs` for the body scan, `routing/decide.rs` for the
   decision table and `routing/view_cache.rs` for the routing cache). A body that
   is JSON is scanned at its top level
   for `model`, `stream` and `id_slot`; the name is resolved; the `model` of the
   forwarded body is spliced to the id the backend serves. The result is forward,
   switch, refused (404, 409 `mode_not_applied`, 400) or unrouted.
8. **Switch** (`switch_landing::switch`, on the attempt of `switching`) when the
   name is a routable model or mode this port does not answer for: fence, drain,
   one host call per round, then the
   request continues on the new launch ([switching](switching-and-slots.md)).
9. **Admit.** `is_inference` marks every `POST` as inference except discovery and
   utility paths (`/tokenize`, `/detokenize`, `/apply-template`, `/props`,
   `/settings`, `/load`, `/unload`), so unknown POST dialects are conservatively
   admitted and discovery does not wake an idle model. `counters::admit_metered`
   admits the request under the lifecycle epoch the routing read and returns a
   metered `RequestPermit`.
10. **Wait for the gate's turn** (`take_turn`, `wait_for_turn`). The loop polls
    every 20 ms for up to 1,800 s: it claims a wake if the model sleeps
    (`wake_hibernated` through the host on a blocking thread), asks the host to
    `refresh_readiness`, and tries `try_start`; a timeout is 504 `queue_timeout`.
11. **Take a slot** (`routing::claim`, `pinning::write`). Only after the gate has
    given the turn does the request take its place in the slot ledger's line; on a
    pinned launch the chosen slot number is written into the body.
12. **Prepare the conversation** (`routing::prepare_context`). The host receives the
    path, the optional `X-Inference-Brain-Conversation-ID` header (a non-text
    header is a 400), the body, the epoch and the body's reservation handle; if the
    permit is no longer current afterwards the request is cancelled.
13. **Forward** (`forward::proxy`). Hop-by-hop headers and the gateway's override
    header are removed, the gateway's **own** bearer value is stripped from
    `Authorization` (every other value passes), and the target is made
    origin-form. A fresh HTTP/1 connection goes to the private port on
    `127.0.0.1`. A permit that is no longer current at dispatch cancels the request
    (502 `cancelled_before_dispatch`). If the backend request fails after dispatch,
    the permit is marked `uncertain` so automatic unload is blocked until an
    explicit launch, because completion is unknown.
14. **Relay and drain.** A request that asked for a single answer has it read whole
    and its `model` verified against the routed id (502 `identity_mismatch`);
    every other answer, and every stream, is relayed frame by frame
    (`relay.rs`). `ResponseDrain` **keeps the permit and the slot until the backend
    has finished**, whatever the client does; a `Completion` then lets the host
    finish the conversation context. A client that stops reading is cut off by
    `client_socket` (a write the socket will not take starts a clock; 120 s to read
    4 KiB), while the backend keeps being drained, so the model's place is
    released when the backend is done.

## Limits

Every wait on a client has an end, because the port may be reachable beyond the
machine (`src/inference_gateway/limits.rs`):

| Limit | Value |
| --- | --- |
| Request head, and idle time between requests | 30 s |
| No byte of the body | 30 s (408) |
| Whole body | 300 s (408) |
| One body | 64 MiB, `[settings].gateway_max_body_mib` (never above the per-address share); 413 |
| All bodies held at once | 512 MiB (`BodyBudget`); 503 with `Retry-After: 1`, body unread; not a queue |
| Bodies held by one remote address | 128 MiB (a quarter); none for loopback clients |
| Open connections | 256 over all listeners; 503 and close |
| Connections of one remote address | 32; none for loopback beyond the 256 |
| Client not reading its response | 120 s to read 4 KiB |
| Wait for the gate's turn and readiness | 1,800 s (504 `queue_timeout`) |
| Line of requests waiting for a slot | 64; a full line is 503 `slots_full`, `Retry-After: 1` |
| Routed switch: drain bound, host-call deadline, dwell, backoff, rate | 60 s, 600 s, 30 s, 30 s, 6 a minute (see [switching](switching-and-slots.md)) |

A body reserves its declared length before the first byte is read (a chunked
body as it grows) and keeps it while queued and until sent to the backend or
answered or abandoned; the parse a prepared conversation needs is charged on top,
counted from the body's shape. Per-address accounting is `peers.rs`.
Refused-connection and abandoned-upload notices to the event log are throttled to
once per interval (`notices.rs`) so whoever can reach the port cannot fill the log.

## Answers the gateway gives itself

Every gateway-made answer is JSON
`{"error":{"message":"...","type":"inference_gateway","code":"..."}}` (`reply.rs`),
including the 400, 414 and 431 that hyper would otherwise write with an empty body
(`client_socket` and `raw_reply` rewrite those). A refusal from the backend itself
passes through untouched, so clients can tell them apart by `type`, and a client
acts on the `code` (`protocol::gateway::GatewayCode`, one variant per word, never
renamed). A refusal that is a state of the launch is named from the **reason the
refusal carries** (a fenced switch, a lease, a shutdown, a stop), not from a second
look at the gate, so a switch's fence never answers `stopped_by_user`. The 503 for
a request that cannot wait for a model keeps its `status` and `ready` fields and
carries the `hibernation` document.

`Retry-After` values: 30 s for the two states that end by themselves (a GPU lease
and a switch), the computed seconds for a dwell, a backoff or the switch rate
limit, 1 s for a capacity that is soon free (bodies held, connections open, slots
running), none for a stop or a missing token. The refusals of the head (401, 403
and the token-less 503) carry `Connection: close`, and the 401 carries
`WWW-Authenticate: Bearer`.

`GatewayError::status()` maps each variant: 409 for lifecycle-owned, conflict,
a model not served, a switch the host rejected and `mode_not_applied`; 404
`model_not_found`; 401 and 403 for the head; 503 for admission, capacity, the
switch words (`model_switching`, `switch_dwell`, `switch_backoff`,
`switch_rate_limited`, `switch_failed`, `switch_fell_back`), a refused credential,
a missing token, `slots_full` and a slot mutation while nothing is loaded; a
switch refusal answers the status its own reason names; 408 upload timeout; 413
oversize; 400 for unreadable or malformed bodies, a repeated `model` key, a bad
conversation header, an invalid target, invalid messages and a vision projector
the port has none of; 499 for a vanished client (log only, never on the wire); 504
queue timeout; 502 for backend failures, a dispatch cancelled before it was sent
and `identity_mismatch`; 500 for a host worker failure. The full table is in
`docs/control-api.md`.

## Locking

The host's lifecycle lock is outermost and is held inside every `GatewayHost`
call (`refresh_readiness` uses `try_lock`). The gateway's own `listeners`,
`connections`, `events`, `notices`, `peers`, `slots` ledger, `counters`,
`role_usage` day figures, `routing` cache and the `switches`, `switch_backoffs`,
`switch_fences`, `switch_starts` and `switch_limit` leaves are leaves: each is
taken for one statement, none is held while another is taken, and none across an
`.await`, DNS, disk, network, a bind, the switch or the wait for a slot. The head
policy `Auth` is an `Arc` whose token sits behind an `RwLock` taken for one
statement and swapped by `POST /gateway/token`. The body budget counts in an
atomic and keeps its per-address map under a leaf lock. The routed switch's fence is the
hibernation `State`, a leaf the gateway takes on the async side without the
Supervisor lock. See [hibernation and caches](../caches/hibernation-and-caches.md)
for the admission phases and the fence module, and the
[switch sequence](../lifecycle/switch-and-state-machines.md) for how a
control-socket switch cancels permits of the old generation.
