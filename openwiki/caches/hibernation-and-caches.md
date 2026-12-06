---
type: subsystem
title: Hibernation, prompt cache and conversation cache
description: How opt-in idle hibernation parks and wakes a model, how the switch prompt cache saves and restores a slot across model switches (identity, staging, writeback), how the conversation archive is bounded, which backends can save context, and what stays private.
tags: [hibernation, prompt-cache, conversation-cache, admission, staging, privacy]
sources:
  - id: openwiki-source-f7fe7ac463820b3dced2538e
    resource: repo://docs/hibernation.md
  - id: openwiki-source-56285368d96d572c61477ed6
    resource: repo://src/conversation_cache.rs
  - id: openwiki-source-828116f43e4671e6a3f9e563
    resource: repo://src/hibernation_policy.rs
  - id: openwiki-source-e36b4d3aee6ab6ff12fc5b68
    resource: repo://src/hibernation.rs
  - id: openwiki-source-d454449ed9eea93dd24be851
    resource: repo://src/hibernation/fence.rs
  - id: openwiki-source-326493b6fa3cda8d98141854
    resource: repo://src/hibernation/words.rs
  - id: openwiki-source-08e41d30bccd9c59150cdf36
    resource: repo://src/launcher/decorate.rs
  - id: openwiki-source-f07da221f3278c5905dcedd1
    resource: repo://src/launcher/identity.rs
  - id: openwiki-source-edd9731348d0376d41f270c5
    resource: repo://src/prompt_cache/error.rs
  - id: openwiki-source-89d6c8393f5f403d6489214e
    resource: repo://src/prompt_cache/mod.rs
  - id: openwiki-source-7d718ddcd0a0da28d3a8dad0
    resource: repo://src/prompt_cache/staging.rs
  - id: openwiki-source-0252274ce609d55442b76584
    resource: repo://src/supervisor/hibernation.rs
  - id: openwiki-source-87493e0005976fe38501bed1
    resource: repo://src/supervisor/snapshot_refusal.rs
generated: { by: "dsh", at: "2026-12-06T17:06:24.581Z" }
verified:
  - by: openwiki/0.6.1
    at: 2026-12-06T17:06:24.581Z
---

# Hibernation, prompt cache and conversation cache

Three related mechanisms keep or free a model's GPU footprint. Do not confuse
them:

| Mechanism | Purpose | Owner module | Enabled by |
| --- | --- | --- | --- |
| **Admission and hibernation** | Gate inference traffic; unload an idle model and wake it on the next request. | `hibernation` (state), `supervisor/hibernation.rs` (lifecycle) | A machine-local preference file; off by default. |
| **Prompt cache** | Save one slot's KV state when a model is switched away and restore it before the replacement is announced ready. | `prompt_cache`, `cache_writeback` | `[settings].prompt_cache` and the row's `prompt_cache`. |
| **Conversation archive** | Keep several named single-slot snapshots so hibernation can restore the right conversation. | `conversation_cache` | The hibernation policy plus a qualified native exporter. |

All of them are failure-tolerant by design: a cache failure is recorded as an
event and serving continues cold; it never fails a switch.

## Admission and the hibernation phase

`hibernation::Hibernation` is the authoritative gate for inference requests,
independent of telemetry. It has one lock (the `State` mutex): taken inside the
Supervisor mutex by lifecycle code and by the gateway without it, it takes no
other lock, and a section that writes several fields computes first and assigns
after so a panic leaves a consistent state.

The `Phase` enum has nine values: `Stopped`, `Loading`, `Loaded`, `Saving`,
`Sleeping`, `Waking`, `Leased`, `Unavailable` and `Shutdown`.

- `admit` refuses (`AdmissionError`) while the phase is `Stopped`, `Leased`,
  `Unavailable` or `Shutdown`, or when the request's public port is not the
  remembered target's. The refusal text is the recorded `BlockReason`
  (manually unloaded, manual unload reserved, GPU lease active, shutting down, or
  free text). In `Loading`, `Saving`, `Sleeping` and `Waking` a request is queued
  with a ticket and waits.
- Every admitted request holds a `RequestPermit` carrying the **epoch** it was
  admitted under (and a monotonic ticket, which the gateway's slot ledger uses to
  keep its line in the gate's order). The epoch advances on `loading`, `block`
  and the manual-unload reservation, so a permit from before a lifecycle change
  is cancelled (`try_start` answers `CancelledByAuthority`) rather than reaching
  the new model. The **routed switch's fence advances no epoch** (see below).
- `reserve_manual_unload` closes admission and checks that nothing runs or waits
  under the same lock, so no inference can start between the busy check and the
  teardown. It refuses with `InferenceBusy` (a request runs or waits),
  `ActivityUnknown` (unsafe activity recorded) or `LifecycleBusy` (the phase is
  `Loading`, `Saving`, `Waking`, `Leased` or `Shutdown`, **or a routed switch's
  fence stands**); a failed unload is rolled back by
  `ManualUnloadReservation::restore`.
- `RememberedTarget` holds the built launch command, preset,
  mode, public port, `RestoreMode` and model metadata, which is how a sleeping
  model is started again exactly as it was.

`RestoreMode` says how a remembered model comes back: `NativeCache` (conversation
exported before unload, restored on wake), `ColdReload` (loads from scratch),
`None` (nothing is remembered to restore: the target stands for a launch that is
still loading). The enum has these three variants; only `None` cannot sleep.
`RestoreMode` and `BlockReason` (the reasons admission is blocked) live in
`src/hibernation/words.rs`; their `Display` and `as_str` words are the exact
texts that `/status` carries and that the gateway answers a refused request with.

### The routed switch's fence (`src/hibernation/fence.rs`)

The gateway's model switch (see [switching and slots](../gateway/switching-and-slots.md))
uses the gate's `State` as its **fence**, and the fence has its own module, moved
out of `hibernation.rs`. The rule is **fence, then drain, then switch**:

- `Hibernation::reserve_switch` checks the endpoint and closes admission under
  the one `State` lock, so no inference starts between the check and the fence.
  It answers a `SwitchFence`: `Fenced` with a `SwitchReservation`, `Waiting` (a
  `Loading`, `Saving` or `Waking` step is mid-flight), `Blocked(phase)` (a state a
  switch never starts from), `ActivityUnknown`, or `Dwell`, which keeps a model
  that became ready less than the dwell ago and is at work from being switched
  away, counted from the model **and mode** the endpoint runs.
- Draining is the caller's: `switch_fenced_for` reads the endpoint as `Ready`,
  `Draining` or `Lost` (`SwitchFenced`), and the switch starts only from `Ready`.
  A switch never cuts a running stream.
- A fence **advances no epoch**: a ticket queued, a request prepared and a stream
  running under it keep the authority they had. A launch that lands moves the
  epoch and ends them; a fence handed back with nothing moved lets the ticket run.
- The fence has an **owner**. `fence_owner` holds the id of the one
  `SwitchReservation` that took it, and its `Drop` (the hand-back) recognises that
  id, not the `Switching` text of the block reason. A writer that takes the
  endpoint over (a launch, a lease, a stop or shutdown, a wake, a return to sleep,
  a manual unload's own fence) clears the token, so the reservation hands back
  nothing.
- **Every writer is fence-aware.** A writer that does not own the fence leaves it
  standing and records its fact in `fenced_fact`: `confirm_known_activity`,
  `unknown_activity`, `RequestPermit::uncertain` and `retarget` record
  activity and target facts that the hand-back applies, `set_policy` keeps the
  reason it cannot take over, and `set_blocked_reason` writes no note across a
  fence. A fact is stamped with the id of the fence it was recorded under and is
  applied only at the hand-back of **that** fence; a take-over drops it.
  `commit()` hands the endpoint to the launch that follows and drops the fact.

## Policy and when a model sleeps

`HibernationPolicy` (`src/hibernation_policy.rs`) is a small JSON file of
machine-local preferences with no catalog or model paths: `enabled` (default
`false`), `idle_minutes` (10), `max_contexts` (4), `max_cache_bytes` (64 GiB) and
`unsupported_backend` (`unload` or `keep_loaded`). Unknown fields are rejected and
the file is written atomically. The default location is
`$XDG_CONFIG_HOME/inference-brain/hibernation.json`, overridden by
`INFERENCE_BRAIN_HIBERNATION_FILE`; `GET`/`POST /hibernation` read and set it.

`Hibernation::reserve_sleep` returns a sleep target only when the policy is
enabled, the last activity was not unsafe, the phase is `Loaded`, nothing runs or
queues, the idle time has reached `idle_minutes`, and the remembered mode can
sleep. A `ColdReload` target with `keep_loaded` policy stays loaded and records
why. The timer follows real inference admission, pending work and response
lifetimes; health, discovery, tray and telemetry reads neither wake a model nor
reset it, and GPU utilization alone is not activity.

`Supervisor::maintain_hibernation` (`src/supervisor/hibernation.rs`) runs the
sleep step. It does nothing without a gateway, settles a lease that ended while
the model was not running, and marks a wake failed when the owned backend exited.
It refuses to sleep while an approval sidecar runs, a lifecycle is reserved or a
GPU lease is held (it records that as the block reason). Otherwise it reserves
the sleep, runs `capture_for_sleep` (finish a prompt-cache write; for a
`NativeCache` target, `capture_native_conversation`, which first proves the
native slot idle), then `sleep_after_capture` finishes the capture (the phase
becomes `Sleeping` only when nothing runs or queues), stops the primary through
the restart-intent stop and parks the stopped launch's kept secrets in
`SleepState` for the wake. A failed capture returns the phase to `Loaded` with
the error as the block reason (`capture_failed`) and records a
`HibernationBlocked` event.

A capture the engine **refused**, or a save the archive could not keep, no longer
keeps the model awake (`src/supervisor/snapshot_refusal.rs`). The refusal is
remembered for the daemon's life, so neither this launch nor a later launch of
the same command is asked again; the target becomes a `ColdReload` and the
policy's `unsupported_backend` decides: `unload` parks the model without its
conversation, `keep_loaded` keeps it loaded and the status says why. Only a
failure that says the engine may be busy (its slot is processing, or its
idleness cannot be proven) goes back to `Loaded`.

A wake (`Supervisor::wake_hibernated`) is triggered by the first request that
finds the phase `Sleeping` (`RequestPermit::claim_wake`, which moves the phase to
`Waking`); requests arriving during sleep share one wake. It takes the parked
secrets and starts the remembered launch with `EventKind::HibernationWake`; a
failed wake (`wake_failed`) marks the model `Unavailable`. Any other start, an
unload, a failed wake or a catalog reload drops the parked secrets, and the next
start reads the keyring again. GPU leases, manual stop, a failed start and shutdown keep
authority over a request.

## Preparing a request's conversation

Each admitted generation request passes the gateway's `GatewayHost::prepare_context`,
implemented by `Supervisor::prepare_inference_context`. For a launch whose cache
is qualified it proves the native slot idle, opens the conversation archive and
builds a `RequestContext` from the request: an explicit
`X-Inference-Brain-Conversation-ID` header if the client sends one, otherwise
digests of the request prefix. A request with no restart-safe identity (a
non-generation path, a stateful request, a body whose identity cannot be built or
a body the gateway's count refuses) still goes to the backend, but marks
activity unknown, which **blocks automatic warm hibernation** until a validated
request or an explicit launch. A client's own `id_slot` above 0 on a launch
admitted by count has the same effect (`SlotNotZero`). The archive's metadata
stores digests, never caller ids or message text.

A save or restore the archive cannot do never refuses the request: the live
conversation is let go and the request is served without the archive, cold
(`serve_without_archive`).

The memory of that preparation is bounded by the gateway's body budget. The host
counts the body in one pass that builds no tree and, **only where it will build a
tree at all** (hibernation on, a prepared export, the archive open), takes room
for the counted peak against the body's reservation. A request the archive does
not serve (the default, since the policy is off) is charged as its body alone.
When there is no room for a tree that is to be built, the request is answered a
503 with `Retry-After: 1`, is not forwarded, and the endpoint's activity is **not**
declared unknown, because a full buffer is a capacity that frees soon and not a
fact about the request. The identity that outlives the tree is one shared
`RequestContext` behind an `Arc` held by the request's completion and by the
archive's live context, and its charge stands as long as the archive keeps it. See
[access control and body budget](../gateway/auth-and-body-budget.md).

A launch that states several slots has no slot-save path, no snapshot when
switched away and no prompt cache; the gateway's slot ledger admits requests to
its slots and restores none of that. The ledger takes a request's place only
after the gate has given it its turn, so the gate's serial native-cache rule never
waits on a place the ledger holds back.

## The switch prompt cache

`prompt_cache` preserves a llama.cpp or Strata slot across model switches. The
supervisor is the only component that can save between "still alive" and "torn
down" and restore before announcing readiness.

- **Identity.** `LaunchPlan::cache_identity` (`src/launcher/identity.rs`) digests
  the backend, the runtime program's file identity, the weight files, the
  normalised launch arguments and the environment of the *decorated* plan. A
  saved state is keyed by model key and validated by that fingerprint; a state
  written under another context size or KV type is deleted rather than restored.
  The speed-history profile id is hashed from the *built* command instead, so the
  two identities can differ.
- **Save and restore.** `save_launch` posts the backend's slot `save` action with
  a per-model file name, then publishes a `.state.json` sidecar holding the owner
  marker, model key, fingerprint, time and bytes. `restore_launch` posts the slot
  restore. A save that cannot write its sidecar is dropped, since an
  unverifiable state is not kept. A launch whose engine has already refused a
  snapshot is skipped without asking again, and a state the budget no longer
  holds is reported as `saved state exceeds cache budget`.
- **Ownership of files.** In the default directory every cache file is Inference
  Brain's to manage. In an operator's own `--slot-save-path` only entries whose
  sidecar carries the owner marker are touched; other state is never chmodded,
  counted, overwritten or removed.
- **Budget.** `prompt_cache_max_entries` (default 4) and `prompt_cache_max_bytes`
  (default 16 GiB) prune the oldest entries. `prompt_cache_timeout_ms` (default
  30 s) bounds each slot request, and a stop waits about that long.
- **Several slots.** A launch that states more than one slot on an engine whose
  capability `disables` the slot-save cache (`DISABLES_PROMPT_CACHE`) neither
  saves nor restores, and says `several slots: no slot cache`. A launch with no
  stated count, one slot, or llama.cpp's auto spelling keeps the cache.
- **Decoration.** `launcher::decorate` adds the slot save path for engines that
  keep conversations (stage S1) and strips the slot-cache options if the cache
  directory turns out to be unusable (stage S4).

### Staged writeback (Strata only)

With `prompt_cache_writeback` on, a Strata parent is captured into RAM-backed
staging before teardown and only the durable copy to `prompt_cache_dir` overlaps
the replacement's GPU start (`prompt_cache/staging.rs`, `cache_writeback.rs`). The
launch must qualify (`qualify_staging`): `--kv int8` and `--spec 4`, a context that
is a multiple of 256 up to 1,048,576, `prompt_cache_max_entries = 1`, a runtime
directory whose serializer sources match the pinned set, a known engine version,
and enough free RAM in the staging area. A launch that does not qualify, or has
no pre-capture GPU baseline, falls back to a synchronous save and the cache event
says `staging unavailable` with the reason. Durable metadata is published only
after the native state has been written safely, and the copy is bounded and
cancellable.

## The conversation archive

`ConversationCache` (`src/conversation_cache.rs`) keeps bounded persistent
snapshots for the native single slot, in a `conversation-v1` format. It tracks an
`active` conversation and a `suspended` one; `prepare_context` returns the live
state when the active conversation matches, captures the old one when a different
conversation arrives, and restores the best matching snapshot (matching model
key, fingerprint and context, preferring the longest prefix) before returning
`restored` or `cold`. The request key is built without the sampling options,
`id_slot` among them, so a request the gateway pinned to slot 0 keeps the identity
of the same request with no pin. A single-slot backend can hold only one conversation in the
slot, so capture on conversation switch is what keeps earlier context; saving
only at the idle timeout would lose it.

Limits (`CacheLimits`: `max_contexts`, `max_bytes`) apply together and count
companion files and pending captures. Eviction removes least recently used
groups first and skips entries that are pending or protected (the suspended
sleeping context is protected during sleep), and a limit change that cannot keep
protected state is rejected. The archive directory must be private (0700) and, on
Linux, not on a RAM-backed filesystem; the default prompt-cache directory under
`/tmp` is therefore unsuitable for durable hibernation, and a persistent
directory should be set through the machine-local overlay.

## Which backends can save context

| Backend | Context across unload |
| --- | --- |
| llama.cpp | Native slot state with a compatible single-slot launch |
| Strata | Native KV and recurrent state with a compatible engine and a safe slot configuration |
| vLLM, NInfer, FreeToken, PolyStrata | No native exporter in these adapters: reload and prefill, or keep loaded according to policy |
| vLLM, NInfer, FreeToken, PolyStrata, Edge0, Basalt | No native exporter in these adapters: reload and prefill, or keep loaded according to policy |

The capability flags `prompt_cache` and `conversation_cache` in
[backends](../backends/backends.md) are the source of this table. Strata keeps a
readiness barrier until native idle state is confirmed after a restore, so a
reachable HTTP server alone does not make it ready.

## Privacy

Native snapshots contain private inference state; treat them like the original
conversation. Keep cache directories, raw logs and request history private and
outside the repository. Related: [inference gateway](../gateway/inference-gateway.md),
[switch sequence](../lifecycle/switch-and-state-machines.md).
