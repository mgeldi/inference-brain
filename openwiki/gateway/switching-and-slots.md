---
type: subsystem
title: "Gateway model switch and slot ledger"
description: How a request naming another routable model (or another mode of the loaded one) switches the endpoint with a fence, a drain and one host call per round under a deadline, dwell, backoff and a per-minute rate limit, and how the slot ledger admits parallel streams per slot and pins id_slot on llama.cpp-style launches.
tags: [gateway, switch, fence, drain, rate-limit, slots, id-slot, admission]
sources:
  - id: openwiki-source-1d56747fa12f2635d5bc2fb0
    resource: repo://src/config/gateway.rs
  - id: openwiki-source-ec936990c4b0348483afdd8c
    resource: repo://src/config/mod.rs
  - id: openwiki-source-d454449ed9eea93dd24be851
    resource: repo://src/hibernation/fence.rs
  - id: openwiki-source-7e865391201c1d09c57d48ed
    resource: repo://src/inference_gateway/limits.rs
  - id: openwiki-source-50517dd5e6baafce74274f1f
    resource: repo://src/inference_gateway/pinning.rs
  - id: openwiki-source-879d3eaf2d32842c38b3b1db
    resource: repo://src/inference_gateway/routing/decide.rs
  - id: openwiki-source-4c86de5c06b4ff971837dbf8
    resource: repo://src/inference_gateway/slots.rs
  - id: openwiki-source-d0192ac06598570f9b73e5b1
    resource: repo://src/inference_gateway/switch_limit.rs
  - id: openwiki-source-2f8c841f85ceaaf0ebf02cef
    resource: repo://src/inference_gateway/switching.rs
  - id: openwiki-source-75c6595535198c24dce53d6e
    resource: repo://src/protocol/routing.rs
  - id: openwiki-source-aac647f79370d45b5574f183
    resource: repo://src/supervisor/gateway_host.rs
generated: { by: "claude-code", at: "2026-10-29T10:32:43.265Z" }
verified:
  - by: openwiki/0.6.1
    at: 2026-12-06T17:06:24.581Z
---

# Gateway model switch and slot ledger

Two mechanisms sit between a routed request and the model: the **routed switch**
(`switching.rs`, `switch_limit.rs`, the fence in `hibernation/fence.rs`, the host
call in `supervisor/gateway_host.rs`) changes which model the endpoint serves, and
the **slot ledger** (`slots.rs`, `pinning.rs`) decides how many requests of a
multi-slot launch may be at the model together. Neither is a lifecycle authority of
its own: both are built on the hibernation gate's counters (see
[hibernation and caches](../caches/hibernation-and-caches.md)). The control-socket
`/switch` is a different path with a different guard (see
[switch and state machines](../lifecycle/switch-and-state-machines.md)).

## The routed switch

The routing table ([routing](routing-and-models.md)) sends a request whose name is
routable but is not the **pair** (model, mode) the port answers for to
`switching::switch_to`. A switch is a lifecycle mutation of the endpoint, never a
per-request event, and it is **fence, then drain, then one host call**.

### One attempt per target

- **The peek.** If the gate already runs or is bringing up the named pair, no
  fence is taken, the host is asked nothing, and any backoff for that target is
  cleared.
- **The backoff.** A target whose switch failed less than 30 s ago is refused 503
  `switch_backoff` with the seconds left. It is keyed by endpoint and model, so a
  failed switch of one mode refuses that model's other modes and its plain key too.
- **One attempt per (endpoint, model, mode).** A registry leaf holds at most one
  in-flight attempt per target. The first request opens it and becomes the
  **leader**; concurrent requests naming the same target **join** it through a
  watch channel and ask the host and the rate limit nothing. A settled attempt
  removes its own entry by the identity of the `Arc`, not by the key.
- **The rate limit** (`switch_limit.rs`). The leader of a fresh attempt takes **one
  place** in the gateway's 60-second window by a single operation, `reserve`, that
  checks and records under one lock and runs before the fence, so two leaders at two
  endpoints cannot both read the same count and pass. `[settings].gateway_switch_max_per_minute`
  (default 6, `0` is no limit) caps attempts that start. A leader beyond the cap
  gets 503 `switch_rate_limited` with a `Retry-After` of the whole seconds until the
  oldest place leaves the window, rounded up, at least 1, and starts and fences
  nothing. The place is a guard that belongs to the **attempt**, not to a round: the
  attempt keeps it when the host moved the endpoint (a switch that landed, a launch
  that failed after the stop) and gives it back when the answer started nothing
  (`Served`, a gate state such as a lease or stop, a preflight refusal, a row the
  host cannot start, a mode it applies not, a credential the keyring would not
  give, or a leader that left before its host call). A place the attempt holds
  while draining counts against the cap like a kept one. Dwell answers, backoff
  answers and refusals cost no quota.

### Fence, then drain

`Hibernation::reserve_switch` (in `src/hibernation/fence.rs`) checks the endpoint
and closes admission under the gate's one `State` lock, so no inference starts
between the check and the fence. The fence is taken **first**, over any streams that
run, and it advances no epoch: a ticket queued, a request prepared and a stream
running under it keep the authority they had. The **drain** is the gateway's: it
polls `switch_fenced_for` (a leaf read of the gate, no host call, no blocked
thread) every 20 ms for up to 60 s (`limits.switch_wait`), reading the endpoint as
`Ready`, `Draining` or `Lost`. The switch starts only from `Ready`, and a switch
never cuts a stream. A port that will not drain in 60 s answers 503
`model_switching` with `Retry-After: 30`; the streams it was draining finish in
peace and the fence is handed back. While the fence stands, every request the
endpoint turns away answers `model_switching`.

The fence is a token: a `SwitchReservation` with an owner id, whose `Drop` hands
the endpoint back. Every writer of the gate's state is fence-aware, and a fact a
non-owner records (an activity fact, a policy retarget, an `uncertain` mark) is kept
for the hand-back of that fence only. See the fence section in
[hibernation and caches](../caches/hibernation-and-caches.md).

### One host call per round, a deadline, and detach rules

The host is called at most **once per round**, on a blocking thread, only when the
endpoint is quiet under its fence (`GatewayHost::switch_to`, implemented in
`supervisor/gateway_host.rs`). The host orders its checks by cost: the state reads
(what the port answers for, a moving transition, the fence) come first under a short
lock, and a call that finds no fence standing reads no credential, resolves no plan
and measures no machine. The keyring and the machine are read **before** the
lifecycle lock is taken again (the `credentials_before_lock` shape), and the lock
is taken within the `lock_budget` the gateway hands over. It answers
`SwitchAnswer::Switched`, `Served` or `Waiting`, or a refusal. A `Waiting` round
(not quiet, a lifecycle step mid-flight, the fence lost, or the lock outliving its
budget) is retried after `limits.switch_retry` (250 ms), clamped to what the 60 s
bound has left, so an endpoint is not fenced and reopened at the poll's pace.

- **The deadline.** The host call has its own bound,
  `[settings].gateway_switch_deadline_secs` (default 600; `0` is refused at load),
  armed **beside the call**, never inside the request that started it. Past it,
  the attempt's waiters (the leader if it is still there, and every joiner) get 503
  `model_switching` with `Retry-After: 30`, and one `gateway_switch_failed` event
  names the deadline, at Error and past the throttle. **Nothing is handed back**:
  the call keeps the fence, the registry entry, the window place and the
  settlement until the host returns, so a later request for that target joins the
  answered attempt and is refused at once.
- **The fence is released only when the host call has finished** (success, refusal
  or error), carried into that task by an `InFlight` guard. A leader whose client
  walks away **during** the call detaches: the attempt runs to its end and its
  joiners get its real outcome.
- **An attempt is never kept without an owner.** The handoff between the leader's
  loop and the task that carries the attempt is one atomic state (`ATTACHED`,
  `DETACHED`, `KEPT`, moved only by compare-exchange), so exactly one side settles
  the attempt in every interleaving. A ghost attempt that every later request joins
  until a restart is the bug this closes. A leader that walks away *before* the host
  call settles its attempt and hands the fence back with its future.
- **The ticket comes after the switch.** The request that triggered the switch is
  admitted under the new epoch, keeps its permit over the whole stream, and has its
  answer verified against the routed id. A ticket queued when the fence landed waits
  for the switch's outcome: the launch that lands ends that wait with 503
  `stale_authority`, a code a client re-routes on, and a fence handed back with
  nothing moved lets it run on the model it was routed to.
- **Anti-thrash.** The **dwell** (`[settings].gateway_switch_dwell_secs`, default
  30, `0` is none) refuses a switch away from a model that became ready less than
  that long ago and is not idle (503 `switch_dwell` with the seconds left); it reads
  the pair, so a mode change of the model that just came ready is held like a switch
  to another model, and a request asking no mode is held only while the endpoint
  runs another model. The **backoff** is above. A state a switch never starts from
  (a GPU lease, a stop, a shutdown, an unavailable model) is answered with that
  state's own words and arms no backoff; a lease is refused before the body is read.
- **Generic words to the client.** A host refusal reaches the wire as the status,
  code and sentence of a `SwitchRefusal` (e.g. 503 `model_unavailable`, 409
  `conflict`), never the host's paths, programs or sentences; the cause goes to the
  event log (`gateway_switch_failed`). The memory preflight's 409 is the one
  sentence told verbatim, since it names no path. The `x-inference-brain-override`
  header is ignored on the public port; `ib switch --override` on the control
  socket is the only door. A switch that failed to start the named model and left
  the fallback serving is 503 `model_unavailable` naming both.

A switch is expensive (a stop and a load, tens of seconds), so the dwell, the
backoff and the rate limit exist to bound the alternation of two clients naming two
models. Events: `gateway_switched` (info) when a switch lands,
`gateway_switch_failed` (warn, throttled, or error for the deadline).

## The slot ledger

A launch that runs several slots runs several requests at once. The ledger
(`slots.rs`) is the gateway's own count, layered **above** the gate's per-endpoint
queue and downstream of it: the gate admits a request and gives it its turn, and the
ledger then decides how many started requests may be at the model together. It
advances no epoch, holds no fence, and its counters are the gate's, so a manual
unload, a routed switch and the `uncertain` accounting see every request the ledger
holds. It can only reduce concurrency, so over-admission is impossible: a request it
turns away reaches the engine's own queue, which is latency, not loss.

The shape of the admission is derived from the facts the routing row already
publishes (`RoutingModel::slot_admission`), and the row states it as
`slot_admission`:

| Shape | The launch | What the port does |
| --- | --- | --- |
| `pinned` | The backend declares `pin: true` (llama.cpp) **and** the launch states two slots or more | The ledger hands out slot numbers. A request whose `id_slot` is an integer in `0..count` takes that slot (and queues for it if a live stream holds it). A request that writes `-1`, `null` or nothing takes the lowest free slot and the number is written into its body. Any other value (out of range, a negative that is not `-1`, a string, a float) is **foreign**: the port writes nothing and the engine answers as it answers a name it does not serve. |
| `count` | The engine places its own requests: one stated slot, a count that is only the engine's default, or a backend with no `pin` | Admitted by number; the client's `id_slot` names the ledger nothing; no body is ever rewritten. |
| `emulated` | A worker pool (the catalog's pool token and a stated count of two or more) | The slots are not equal, so the gateway's quota of 4 (`EMULATED_QUOTA_SLOTS`, never above the stated count) stands in; no body is rewritten; one `gateway_slots_admitted` event per launch says so. |
| `unbounded` | The launch names no count | No ledger, every request is admitted, as before the ledger existed. |

Capacity is the count the running launch has (the stated count for `pinned`, the
effective slots otherwise), capped at the 256 connections the port may hold.

- **The line belongs to the request that took it.** A place is an RAII guard that
  leaves the line, and gives back the slot it took, the moment its owner is dropped
  (the client gone, the wait outlasted, the future dropped at any `.await`), so an
  abandoned request is never a ghost at the head. `SLOT_QUEUE` bounds the line at 64:
  a request that would exceed it is refused 503 `slots_full` with `Retry-After: 1`
  at once, while a request the ledger can serve immediately is never refused for the
  line's length. A wait outlasted is the same 504 `queue_timeout`.
- **The line is entered in the gate's order.** A request takes its place only after
  `RequestPermit::try_start` succeeded, so the ledger numbers no slot for a request
  the gate has not started and the gate's serial native-cache rule never waits on a
  place the ledger holds back. A request waiting for a slot counts as **running** in
  the gate. Inside the line a place stands at the permit's monotonic **ticket**, and
  a grant serves the head, so no request waits behind one the gate would have served
  first. The head of a pinned line that waits for a busy slot holds the line.
- **The ledger is epoch-ordered.** It counts one launch and is replaced only by a
  claim of a **newer** epoch. A claim of an epoch the ledger has moved past, or whose
  permit is no longer current, ends at once with the gate's cancellation (503
  `stale_authority`). A same-epoch demand that reads the row another way keeps the
  ledger, so held tickets and queued places survive.
- **A slot is released at the backend's upstream EOF**, not when the client stops
  reading: only the backend finishing proves the model stopped computing.

### Pinning (`pinning.rs`)

On a `pinned` launch the number the ledger chose is written into the one request
that asked for none. `pinning::write` edits the body in place with the one-key
writer `set_member`, builds no member table, charges the copy to the body budget
**before it exists** (on the async side, with the guard travelling into the blocking
step), and puts `Content-Length` in step. Every other body leaves as its client
wrote it. A body the helper cannot be given goes to the backend unchanged and the
event log names the loss **once per launch**. The conversation cache's request key
is built without `id_slot` (a sampling option), so a pinned request keeps the
identity of the same request with no pin. A launch that states several slots has no
conversation cache at all; a client's own `id_slot` above 0 on a launch admitted by
count is the archive's `SlotNotZero` refusal, which blocks warm hibernation (see
[hibernation and caches](../caches/hibernation-and-caches.md)).

## Related

- [Inference gateway](inference-gateway.md) for the request path and limits.
- [Routing and the model list](routing-and-models.md) for how a name becomes a
  switch and how `slot_admission` is published.
- [Backends](../backends/backends.md) for the `pin` and `parallel_slots`
  declarations.
