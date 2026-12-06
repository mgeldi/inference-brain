---
type: subsystem
title: Telemetry, events and performance history
description: How the daemon records lifecycle events and request history, normalises each backend's throughput into a PerformanceSnapshot, keeps an hour ring and a persistent per-launch-profile speed history, accounts energy only for active request windows, and publishes it all through the control plane.
tags: [telemetry, events, performance, model-history, energy, observer]
sources:
  - id: openwiki-source-f871f2f33635a0926a79d42c
    resource: repo://src/active_energy/mod.rs
  - id: openwiki-source-c29bc6dfd886ca7eb984d7c8
    resource: repo://src/backend_kind/basalt.rs
  - id: openwiki-source-5c66c7317c0f1a35d79ee9b8
    resource: repo://src/backend_kind/capabilities.rs
  - id: openwiki-source-bb9e653235141527d9411077
    resource: repo://src/backend_kind/telemetry.rs
  - id: openwiki-source-de84113ef6ebd87b4908a141
    resource: repo://src/daemon/mod.rs
  - id: openwiki-source-0fe471805ae166847f12c839
    resource: repo://src/daemon/sampler.rs
  - id: openwiki-source-fd1b4ce5b4d6ae3d6b1401a6
    resource: repo://src/electricity.rs
  - id: openwiki-source-66015fb9e89a4f2660f21e02
    resource: repo://src/gpu.rs
  - id: openwiki-source-5c8d41e154cc349d239fc33f
    resource: repo://src/host_power.rs
  - id: openwiki-source-b8c1901563903c2cfb97368a
    resource: repo://src/inference_gateway/notices.rs
  - id: openwiki-source-4f5b0b18bedb6d3a8ab55fb9
    resource: repo://src/model_history/mod.rs
  - id: openwiki-source-ef994ff4863d76af61d59838
    resource: repo://src/model_profile.rs
  - id: openwiki-source-9a68ef510925b3b58b5754a7
    resource: repo://src/performance/mod.rs
  - id: openwiki-source-ece84a26a1c13f4e5f7ba37c
    resource: repo://src/supervisor/mod.rs
  - id: openwiki-source-0f79c91a15a0c199158424ec
    resource: repo://src/telemetry_history.rs
  - id: openwiki-source-9ea71732609d3446c422d5af
    resource: repo://src/telemetry.rs
  - id: openwiki-source-bc155b88d1847ccb203f29ab
    resource: repo://src/telemetry/events.rs
generated: { by: "dsh", at: "2026-12-06T17:06:24.581Z" }
verified:
  - by: openwiki/0.6.1
    at: 2026-12-06T17:06:24.581Z
---

# Telemetry, events and performance history

Observability in Inference Brain is built from small, mostly pure modules that the
control plane's observer and the supervisor feed. Nearly everything is optional
data: a figure a backend does not report stays unknown (`None` / `null` on the wire)
instead of becoming a zero.

## Events and request history

`src/telemetry.rs` (L0 leaf: depends on `clock` and `units` only) holds two
bounded in-memory logs:

- **`EventLog`** records `EventRecord`s with an id and timestamp, evicts the
  oldest beyond its maximum (500 for the supervisor's log), and feeds subscribers
  over bounded channels (`GET /events/stream`; a subscriber that is gone or full is
  dropped). The log is memory only: it does not survive the daemon.
- **`RequestHistory`** records the control endpoint's own calls (method, path,
  status, duration), the last 200, served at `GET /requests`.

The vocabulary is closed: `telemetry::events` defines `EventSeverity` (`info`,
`warn`, `error`; `warning` is accepted on read) and the `EventKind` enum through a
macro, so a producer names a variant and a typo is a compile error, while a reader
that sees an unknown word keeps it as a word instead of failing. Failures go to the
event log or are returned (style rule 8); a cache failure, a GPU release timeout or
a pre-start hook failure is an event and never fatal. Bodies of `/events` and
`/requests` live in `telemetry::wire`.

### Gateway events

The public inference port writes its own events into the daemon's event log
(`notices.rs`, `record_gateway_event`). Because whoever can reach the port causes
many of them, a client-caused kind is let through at most once per interval (the
first of an interval is the one that says it started) through a `ReportThrottle`;
a fault of the deployment is recorded past the throttle. The kinds
(`telemetry::events`):

| Kind | When |
| --- | --- |
| `gateway_listener_respawned`, `gateway_accept_error` | The accept loop: an ended listener bound again, an accept that failed (reported per failure kind, with backoff). |
| `gateway_connection_refused` | A connection over the 256 total or 32 per-address cap. |
| `gateway_client_disconnected` | A client closed its connection during an upload. |
| `gateway_body_budget_full` | A body or a counted parse peak the budget would not take. |
| `gateway_request_routed` | A routed request (at most one a minute), and the warning for an `identity_mismatch` answer naming both ids. |
| `gateway_slots_admitted` | The slot ledger's capacity and shape, once per launch (info; no row for a launch that names no count). |
| `gateway_switched`, `gateway_switch_failed` | A routed switch landed; the host refused it or the port did not drain (warn, throttled), or the host call ran past its deadline (error, not throttled). |
| `gateway_auth_rejected`, `gateway_host_forbidden` | A request with a missing or wrong token, or a `Host`/`Origin` that names no address of the port. |
| `gateway_image_refused`, `gateway_token_unavailable` | A request carried a picture to a model that runs without a picture reader (400 `vision_unavailable`); or the keyring could not be read when the daemon started, so the port holds no token and turns every request away. Both are throttled like the token refusals. |
| `gateway_token_keyring` | The token was stored on a first start (info), or the keyring could not be read or refused the store (error). It names the keyring and the credential, never the value. |

## Per-backend performance

`src/performance/mod.rs` (L0, very large) normalises what each backend reports into
one `PerformanceSnapshot`: live rates, totals, averages, finished requests and the
records the energy accounting uses. The source is chosen by the backend's
`TelemetryStrategy` ([backends](../backends/backends.md)):

| Strategy | Source word | How it is read |
| --- | --- | --- |
| `LlamaCppMetrics` | `llama-cpp-metrics` | Polled `GET /metrics` (the launch carries `--metrics`) |
| `FreeTokenStats` | `freetoken-stats` | Polled `GET /v1/stats` |
| `StrataMetrics` | `strata-metrics` | Polled `GET /metrics` (Strata and PolyStrata) |
| `BasaltMetrics` | `basalt-metrics` | Polled `GET /metrics` (Basalt) |
| `NinferRequestLog` | `ninfer-request-log` | A JSONL request log the launch names, followed by `NinferLogCollector` |
| `Unsupported` | `unsupported` | Nothing (vLLM) |

A `PerformanceSession` belongs to one model process. The supervisor builds a
`PerformanceObservationRequest` under its lock, `observe` does the slow fetch **after
the lock is released**, and `apply_observation` takes the result back by ticket: a
result for another process is dropped and a slow success never replaces a newer
reading. NInfer's collector reads from a byte offset within a 1 MiB budget per poll,
verifies it is still the same file, refuses a log schema outside the spec's
`telemetry_schemas` (so a changed wire contract is not priced wrongly), and empties
the file once it has read 64 MiB. A request-timing session is checkpointed on stop
(five reads of 250 ms) and, for a readable-after-exit log, when an exited child is
reaped. The daemon's 2-second `sampler` keeps the history fed while no client is
connected.

## The hour ring

`TelemetryRing` (`src/telemetry_history.rs`) keeps the last hour of speed, busy
time and power as 720 samples, one every 5 seconds. The observer feeds it; nothing
there reads a clock or socket. It describes one launch: a new generation starts its
own hour. Prompt/decode seconds, generated tokens and energy are running totals of
the model process, so a span's share is the difference between two samples. It is
served at `GET /telemetry/history` and as `window_1h` in the telemetry document.

## Persistent model history

`ModelHistory` (`src/model_history/mod.rs`) keeps measured speed per (model,
**launch profile id**) across restarts: tokens and seconds, sessions, peak VRAM and
request electricity. Profiles are keyed by `model_profile::from_launch`, a 128-bit
FNV-1a hash of the backend, runtime, artifact, projector, auxiliary weights, the
launch arguments that affect performance and the environment, built from file
metadata only (never weights); files the backend rewrites at runtime are excluded.
It also yields the short label such as `llama-cpp · ctx 262144 · K q8_0`. Because the
profile is hashed from the *built* command, restarts and decorations do not change it
([launch pipeline](../launch/launch-pipeline.md)); `ib profile set` reports whether an
edit starts a new history.

`observe` adds only the **growth** of a snapshot's cumulative counters since the last
look, so a repeated poll, a stale session or a restarted counter cannot add work twice
or remove it, and it works on copies so a failed update leaves the history as it was.
The document is `telemetry/model-speeds.json` in the daemon's log directory, at most
4 MiB and 1,024 profiles, written only by the daemon that holds the writer lock (another
reports `ReadOnly`), debounced to a flush every 30 s and flushed at once after a
contributing session ends and at daemon shutdown. Locks: `writer` before `state`; the
write holds only `writer`. Failures are typed (`HistoryError`, with a stable `code()`)
and surface as the status's history error without stopping a start.

## Energy and electricity

`active_energy` accounts the energy the machine used **while the model worked on a
request, and no other**. Idle time never enters: only the window of each finished
request, from its start to its end as the backend or the slot sampler timed it,
counts, so the cost of a token does not grow while nobody asks for one. The observer
feeds it both running energy counters (GPU board and CPU package) every tick and the
finished requests. `electricity` holds raw evidence (an `EnergyLedger` of joules,
output tokens, requests and approximate requests) and the `ElectricityCheckpoint`
closure the control plane gives the supervisor; **prices are applied by the view, never
stored**. CPU package power comes from `host_power` (sysfs): RAPL where readable (it is
root-only on most systems), a hwmon input as fallback, nothing otherwise.

## GPU and host collectors

`GpuCollector` (`src/gpu.rs`) samples utilization, memory, temperature and power as a
`GpuDto` (with NVML adding clocks, throttle reasons and per-process memory), trying NVML
first and `nvidia-smi` second, serving a sample up to a second old, and returning an
"unavailable" DTO rather than an error when neither answers. See also
[GPU leases](../lifecycle/gpu-leases.md).

## How it reaches clients

The supervisor builds the telemetry document under its lock; the observer
(`control_plane/observation.rs`) merges slots, board, request tracking, the ring and
the energy ledger into the published snapshot unless the process they describe is
gone; reads serialize their part. See the [control plane](../control/control-plane.md).
`telemetry` is the one published part written by three parties, so it stays a document
(`protocol::telemetry` merges keys).
