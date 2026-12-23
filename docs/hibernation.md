# Hibernation and context cache

Inference Brain can unload an unused model while keeping its inference endpoint
reachable. Hibernation is opt-in. Initial preferences are disabled, with a
ten-minute idle timeout, four saved conversations, and a 64 GiB archive limit.

The native Qwen4 Strata component reuses a prompt prefix in memory during a session. Its server protocol has no disk session save or restore command, and neither has the one of the Muse 1.5 Glimmer engine. These models follow the configured policy for an engine without conversation snapshots.

## Enable deliberately

The tray's **Sleep and memory** menu (the window's section of the same name) controls idle unload, timeout, retained
conversation count, archive size, and the policy for backends without native
export. The CLI provides `hibernation` and `hibernation settings`.

Preferences live in `$XDG_CONFIG_HOME/inference-brain/hibernation.json`
(default `~/.config/inference-brain/hibernation.json`; on Windows
`%LOCALAPPDATA%\inference-brain\hibernation.json`).
`INFERENCE_BRAIN_HIBERNATION_FILE` selects another private preferences file.
Earlier builds put the default file in `$XDG_CONFIG_HOME/inference-brain` or
`$HOME/.config/inference-brain`, and a Windows session without `HOME` below the
daemon's working directory (`.config\inference-brain\hibernation.json`). When
the default file does not exist yet, the daemon reads that old file once at its
start, writes it to the default place atomically and removes the old one; the
`hibernation_policy_moved` event says so (or why the old file was left alone).
A file at the default place always wins, and a file named by
`INFERENCE_BRAIN_HIBERNATION_FILE` is never replaced by an old default.
The control API provides GET/POST `/hibernation`.

Enabling the policy does not restart an already running model, and no policy
change stops or replaces it: the gate is put back on the launch that runs and
is ready. A wake asked for while a ready model runs stops nothing, and a start
whose stop of the old model failed leaves the gate on the model that still
serves, so a model a refused request named is never the one a later request
wakes.

A launch whose exporter was not prepared at its start (the policy came on
later) cannot keep its conversation until the next explicit start or switch.
Until then it sleeps as a backend without an exporter, as the policy's
`unsupported_backend` says:

- `unload`, the default: unloaded after the idle time and loaded cold on the
  next request;
- `keep_loaded`: it stays loaded, and the status says why.

A sleeping model is unloaded, not ready. The hibernation status (`/status`,
`/hibernation`) carries `conversation_kept: true` while the model sleeps after
a capture that kept its conversation. The field is left out otherwise: a cold
reload, an engine that refused the save, a launch that had nothing to keep. The
window then says the model reloads on the next request instead of "memory
saved".

Wake loads the exact selection and waits for available state restoration
before forwarding inference.

## Activity and wake

The timer follows actual inference admission, pending work, and response/SSE
lifetimes. Health, discovery, tray, and telemetry reads do not wake a model or
reset its timer. GPU utilization alone does not establish inference activity.

When enabled, an owned gateway keeps the configured public endpoint alive and
forwards to a separate private loopback backend port, which every launch settles
again (a wake included): the port derived from the public one when it is free, else
the next free one, because a stopped engine's connections can keep its port unbindable
for about a minute. The backend port can therefore differ between launches, and a client
uses the public port only. Requests arriving during
sleep share one wake operation. GPU leases, manual stop, failed startup, and
shutdown retain authority; a request does not override them.

Model weights still need loading after sleep. A native context restore can
avoid repeated prefix processing; it does not make loading instantaneous.

## What can be saved

| Adapter | Context across unload |
| --- | --- |
| llama.cpp | Matching native slot state, with a launch that states one slot (`-np 1`) |
| Strata | Matching native KV/recurrent state with compatible engine/export support and a safe slot configuration |
| vLLM, NInfer, FreeToken, PolyStrata | No native exporter in these adapters; reload and prefill, or keep loaded according to policy |

llama.cpp hybrid/recurrent prefix reuse can require the supplied checkpoint
patch. An API reporting a successful slot restore does not itself prove that
the next request avoids full prefix processing. See
[the external patch notes](../patches/README.md).

Warm reuse requires matching effective launch arguments, model identity, and
validated prompt-prefix identity. Parallel/batch configurations without a safe
mapping remain loaded rather than claiming preserved conversations. A launch
that states more than one slot (a worker pool: llama.cpp `-np` or `--parallel`
above 1, Strata `--batch` or `--slots` above 1) is never given a slot save path
and is not snapshotted when it is switched away: a snapshot covers one slot, and
saving a wide pool was slow and large for state nothing can restore. Its switch
cache is off as well: it neither saves nor restores slot state and is not
staged, and no event says so at every switch. A launch that states no count,
one slot, or llama.cpp's auto spelling (`-np -1`) keeps all of it, so a llama.cpp
row without `-np` saves slot 0 of its four automatic slots on a switch.

Hibernation's conversation export is narrower: it needs a launch that **runs**
exactly one slot, because a sleep capture first proves through the engine's
`/slots` that one idle slot exists. A llama.cpp launch without `-np`, or with
its auto spelling, runs four, so it gets no slot-save path for the archive and
sleeps as a backend without an exporter (`unsupported_backend`: by default an
unload and a cold reload on the next request); its requests are never refused
for the proof. Inference Brain does not add `-np 1` by itself: that would cut a
default launch to one request at a time merely because sleeping was switched
on. A row that wants its conversation kept across a sleep states `-np 1`. Unknown
conversation formats, failed exports, and oversize state are reported as limits.

An engine that answers a save in words that say it **cannot snapshot** has
refused the snapshot of that launch: `501` (a llama-server without a slot
directory: not supported), `404`, or a `500` whose body is the snapshot
builder's error. A Strata build answered every save of a launch with `500`
"conversation snapshot: invalid K/V extent".

Any other answer is one save that failed — `503` (the slot is busy), `400`, a
`500` of a write that failed such as a full disk — and is asked again at the
next sleep, as is a save that got no answer. The refusal does not keep the model awake: the sleep goes on as the sleep of a
backend without an exporter (`unsupported_backend`; by default the model is
unloaded and loaded cold on the next request, `restore_mode` turns
`cold_reload`), and a `conversation_capture_unrecorded` event says so. The
launch is not asked for a snapshot again, at a sleep or a switch away, and
neither is a later launch of the same command until the daemon restarts. The
switch cache of such a launch is skipped without an event.

A save that got no answer (a deadline, a refused connection) says nothing
about the engine and keeps blocking the sleep as before. A save the engine
answered but that Inference Brain cannot keep (the export cannot be read,
flushed or published, or it is empty) is no refusal of the engine. That one
sleep goes on cold the same way and the event names the cause, but nothing is
remembered and the next launch is asked again.

A request whose change of conversation needs such a save, or a restore that
fails, is served without the archive (cold), and a
`conversation_capture_unrecorded` event says so. The request is never refused
for it.

Native validation may still require processing a new suffix. Exporting KV
state does not persist process-local HTTP response/session IDs.

## Parallel streams and the slot ledger

The gateway admits the streams of a multi-slot launch one slot at a time
([the inference endpoint](control-api.md#parallel-streams-the-slot-ledger)). That
is an admission count and nothing else: it advances no epoch, keeps no fence,
and leaves the gate's counters the lifecycle authority. So an idle unload, a
manual unload and a routed switch see every request the ledger is holding, and
the serial rule of a native-cache launch (`hibernation`) is untouched by it.

A request takes its place in the ledger's line only **after** the gate has
given it its turn: the ledger numbers no slot for a request the gate has not
started. The gate's serial rule therefore never waits on a place the ledger is
holding back, and a request that waits for a slot is one the gate counts as
running, which is what the fence and the `uncertain` accounting read.

**The losses of a launch that states several slots survive the ledger.** Such a
launch has no slot-save path, no snapshot when it is switched away, no switch
cache and no prompt cache; the ledger admits requests to its slots and restores
none of that. What the port asks the host to prepare for a request of such a
launch is prepared from the launch's own facts, which is why nothing is written
to the archive.

**The port writes a slot number where the archive is not living.** A launch the
port pins is one that **states** two slots or more, and a launch that states
several slots has no conversation cache at all: it is given no slot-save path,
is not snapshotted, and the archive is never asked for its requests.

- So the number the port splices — into a body of a pinned launch that named no
  slot, wrote `-1` or wrote `null` — rides a request the host prepares, and the
  preparation of such a launch answers `None` before the archive's own rules
  are read.
- The spliced number is not nothing: it stands in the body the request key is
  built from, and `id_slot` is one of the sampling options that key is built
  **without** (`conversation_cache.rs`, `SAMPLING_OPTIONS`), so a request
  pinned to slot 0 keeps the identity of the same request with no pin.

**No room in the body budget is a refusal, not a skipped preparation** — and only
a preparation that is going to happen can be refused. The conversation identity of
a request is parsed out of its body, and the peak of that parse is charged —
counted from the body's shape, not estimated from its length — to the gateway's
body budget, on top of the body's bytes. The host asks for that room
**after** its launch and caching decision: hibernation on, the export prepared, the
quota in force, a backend whose conversations are prepared, the slot proven idle
. A request the archive does not serve — and the default policy is
**off**, so that is the ordinary request — is charged as its body and nothing
more, and is forwarded: no tree, no tree room, no refusal.

**A body the count refuses is answered before any of that, as a body the
archive cannot parse** (C-N1): the count pass reads the same thing the parse
would read — the one JSON value, and the blank space behind it. A body that
fails that read is not counted, so there is no counted peak to ask room for.

The preparation asks no room and runs no parse, and the request is forwarded
as an unparseable body. Its identity cannot be built, so the endpoint's
activity is declared unknown, as for a body the archive cannot parse.

For a tree the host **is** about to build, a budget with no room for the
counted peak takes nothing and answers the client the 503 of a full buffer
with `Retry-After: 1` (`body_buffer_full`, or `body_share_full` for a remote
address). The request is not forwarded, the archive is never asked, no
conversation is prepared, and the endpoint's activity is **not** declared
unknown. Warm hibernation is left alone, because the condition is a capacity
that is soon free and not a fact about the request's identity. The budget's
own event is the record.

The launch admits nothing of a request that is never forwarded: the flag that
says an inference request reached the backend is set only after the room,
where the preparation knows the request will be (M-O2).

The causes that **do** record `unknown_activity` are the shape of the request
itself:

- no restart-safe native prompt identity: a path that generates nothing, a
  body that continues a stored response, a body whose identity cannot be
  built, and a body the count refuses;
- a client's own `id_slot` above 0 on a launch admitted by count
  (`SlotNotZero`), listed below.

**The archive's live context shares its identity, and is charged for as long
as it lives.** The request's completion and the archive's live context hold
**one** `RequestContext` behind an `Arc`. Every clone of the archive's live
entry — the capture of a predecessor, the retirement into `suspended`, the
park of a legacy write — copies that pointer, never the digest chain or a
kept prompt text.

The room the gateway's body budget holds for it is therefore the room of the
memory, and it is long-lived. The charge stands while the context is the live
one, while it is retired into `suspended` through a whole hibernation sleep
(`discard_live` clears only the live entry), and while a legacy SAVE waits in
`pending_legacy` for its import. A big prompt keeps its retained part of the
budget for that whole time, by design: it is resident for that whole time.

**What reaches the archive's refusal is a client's own `id_slot`.** A launch that
states one slot, and a pin-capable launch that states none, are admitted **by
count**: the port writes nothing into their bodies, and their conversation cache is
live. A client that writes an `id_slot` above 0 into a request of such a launch
gets it forwarded as it wrote it, the host prepares no conversation for it, and the
endpoint's activity is recorded as **unknown** (`SlotNotZero`), which blocks
automatic warm hibernation until a validated generation request or an explicit
launch. That is the agreement between the engine and its client, not the port's
invention: the port never writes a number into a launch of one slot, and a pool is
never pinned at all.

## Conversation identity and privacy

Clients can supply `X-Inference-Brain-Conversation-ID`; otherwise validated
request-prefix identity is used when possible. Metadata stores digests rather
than message text or caller IDs. Native snapshots still contain private
inference state; treat them like the original conversation.

For a native single-slot backend, switching conversation requires capturing the
displaced state before another conversation overwrites it. Saving only at idle
timeout cannot recover earlier overwritten context.

## Storage and bounds

`[settings].prompt_cache_dir` selects the native export/archive directory.
Hibernation needs private persistent storage, with directory mode 0700. The
ordinary prompt-cache default under `/tmp` is temporary and may be tmpfs;
choose a persistent directory before relying on durable hibernation snapshots.
Set the path through your private configuration or keep a relative directory
ignored by Git.

For example, the ignored local overlay can contain:

```toml
[settings]
prompt_cache_dir = "~/.local/state/inference-brain/context-cache"
```

Enable `prompt_cache` in the catalog for a compatible native-export launch;
the starter and optional example catalogs leave it disabled. A qualified launch
and successful exporter checks are still required before warm preservation is
available.

Conversation count and byte limits both apply. Accounting includes companion
files, pending captures/writes, and owned legacy entries. Least recently used
eligible snapshots are removed; active state and a protected sleeping context
cannot be discarded as ordinary old cache files. A smaller quota that cannot
retain protected state is rejected. Failed preference publication leaves the
effective policy intact; failed cleanup is reported as pending enforcement.

The separate switch cache is controlled by `prompt_cache`,
`prompt_cache_timeout_ms`, `prompt_cache_max_entries`, and
`prompt_cache_max_bytes`. A model can opt out with `prompt_cache = false`.
Native cache availability is backend-dependent. Errors are recorded and
normally fall back to cold serving instead of preventing a switch. Strata
restore uncertainty retains the readiness barrier until native idle state is
confirmed.

Strata writeback staging is a separate, opt-in pipeline. It requires compatible
serializer geometry and enough temporary RAM; durable metadata is published
only after native state has been written safely. Ordinary hibernation archives
must remain on persistent storage.
