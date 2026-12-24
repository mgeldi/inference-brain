# Control API

The control interface is HTTP over a local AF_UNIX socket, separate from the
backend's inference HTTP endpoint. Linux uses a per-user socket,
`$XDG_RUNTIME_DIR/inference-brain/control.sock` (or, when that directory is not
usable, `/run/user/<uid>/inference-brain/control.sock`, or
`/tmp/inference-brain-<uid>/control.sock`; see
[operation](operation.md#runtime-data)), unless `INFERENCE_BRAIN_SOCKET` (or
`ib daemon --socket PATH`) names another path; On Windows it is `%ProgramData%\IB-<24 hex characters of a SHA-256 of the account SID>\control.sock` (under `%WINDIR%\Temp` when `ProgramData` is unusable). Filesystem
access to the socket is the local control boundary; the control API is not a
public network service. `ib print-env` prints the socket in use:

```bash
curl --unix-socket "$(ib print-env | sed -n 's/^SOCKET=//p')" http://localhost/status
```

The clients that ship with Inference Brain (`ib`, the dashboard, the tray app) read the user
id of the process that serves the socket from the connection before they send a byte, and
refuse a socket served by a user who is neither the caller nor root (`refusing to talk to
<path>: it is served by user N ...`). `curl` makes no such check: where another account could
have made the directory, name a socket of your own.

## Reads

| Route | Result |
| --- | --- |
| `GET /status` | Current model, startup, transition, configuration, recovery and lease state, the public `port` and the engine's `backend_port`, `draft_layers`, `request_telemetry` and `configuration`. Detail below |
| `GET /models` | Model inventory; every row carries the daemon's [fit verdict](#the-fit-verdict-in-the-model-rows) |
| `GET /runtime` | Launch facts of the running servers: `primary` and `approval` entries (`state`, `model`, `preset`, `mode`, `backend`, `pid`, `port`, `program`, `args`, and `launch_params`, the common launch options found in `args` by name), and the `slots` (with `slots_error`) of a backend that has them |
| `GET /dashboard` | Combined status, inventory, runtime, telemetry, GPU and host observations, events, and probe status; see [Dashboard polling](#dashboard-polling) |
| `GET /telemetry` | Current model lifetime telemetry |
| `GET /telemetry/requests` | The launch's finished requests past the last few, newest first, as `src/request_history.rs` keeps them. Detail below |
| `GET /telemetry/history` | The last hour of speed, busy time and power of the current launch: `interval_ms` (5000), `generation`, and `samples` with `t_ms`, `prompt_tps`, `decode_tps`, `prompt_s`, `decode_s`, `gpu_util`, `power_w`, `energy_mj`, `generated`; a value the backend does not report is `null` |
| `GET /gpu` | GPU observation: utilization, memory, temperature, power, clocks, and the memory held by the model and approval processes. Detail below |
| `GET /host` | Host CPU power: `cpu_power_w` (when readable) and `cpu_source`; and the machine's memory: `memory_total_mib` and `memory_used_mib` ([Where the model keeps its memory](#where-the-model-keeps-its-memory)). `{}` when the host has no readable source and the system says nothing of its memory |
| `GET /slots` | The backend's slot state, for backends that expose one (llama.cpp); `[]` for the others. 503 `model is not running` without a running model, and 502 `slots proxy: ...` when the last read failed |
| `GET /stats` | Persistent model performance history |
| `GET /events` | Lifecycle history: `events`, oldest first, each with `id`, `timestamp_ms`, `kind`, `severity` and `message`. Detail below |
| `GET /events/stream` | Event subscription: newline-delimited JSON, first a `snapshot` line holding the current status, then one line per event, until the client disconnects |
| `GET /logs` | Raw model and approval logs |
| `GET /requests` | Control endpoint call history |
| `GET /gateway` | The public inference port as it stands: `listening`, `address`, `port`, `auth` and `lan_exposed`. Detail below |
| `GET /gateway/usage` | What the port counted of the **current local day**: `requests`, the counts since the start and the routed switches. Detail below |
| `GET /hibernation` | Effective policy and hibernation status |
| `GET /energy/history` | What the CPU package and the GPU board used over a range, in buckets, with the cost at the price in force when each bucket began; the only route besides `/dashboard` that reads a query string (`from_ms`, `to_ms`, `step`); see [Energy history and tariff](#energy-history-and-tariff) |
| `GET /energy/tariff` | The electricity price timeline: the currency, the steps and the price in force now |
| `GET /context-probe` | State of the llama.cpp context probe: `active`, `last_estimate`, `last_result`, `output_root` |

Detail of the longer `Result` cells, one per row:

- `GET /status`:
  - `port` is the public port clients use.
  - `backend_port` is the loopback port the engine of this launch listens on, for the
    gateway's use and not a client's. It is the public port + 10000, wrapping above
    65535, when that binds, else the next free port after it that is not the engine
    port of another public port answering on this host.
  - It is settled at every launch because a stopped engine's connections keep its
    port unbindable for about a minute.
  - It can differ from one launch to the next, a restart of the same model included,
    so a client never caches or scrapes it and uses the public `port` only; `null`
    when nothing runs.
  - `draft_layers` is written only when true: the running launch's line loads draft
    layers of their own, Strata's `--mtp`.
  - `request_telemetry` says where the model's request figures come from and what
    the public inference port counted of its requests (see
    [Request telemetry](#request-telemetry)).
  - `configuration` names the catalog files the daemon runs on (see [The catalog the
    daemon runs on](#the-catalog-the-daemon-runs-on)).
- `GET /telemetry/requests`:
  - `generation` and `kept` (how many requests the daemon holds, so a range that
    reaches that number counts a floor).
  - `requests` with `ended_ms`, `prompt_tokens`, `cached_tokens`, `output_tokens`,
    `ttft_ms`, `prompt_ms` (the engine's own time of reading the prompt, absent when
    the engine reports none), `decode_tps` (that request's own generation speed),
    `duration_ms`, `approximate`; `request_id` where the engine names one.
  - Bounded by count (`CAP` = 240) and kept in memory for one launch only, so it is
    never in the dashboard a poll reads.
- `GET /gpu`:
  - Each with everything it started (a worker in a process group of its own counts:
    Strata's).
  - Beside the model's device memory, its **resident system memory** (`model_rss_mib`)
    and how much of the model's own files the backend has **mapped**
    (`model_mapped_mib`, `model_disk_only_mib`).
  - While a model runs, its **share** of the card and of system memory with the source
    of each (`model_share_mib`, `model_share_source`, `model_ram_share_mib`,
    `model_ram_share_source` — [Where the model keeps
    its memory](#where-the-model-keeps-its-memory)).
  - `available: false` with an `error` when the GPU cannot be read.
  - Without NVML the board is asked through `nvidia-smi`, fullest query
    first: a driver that refuses one field (621.14 knows no `total_energy_consumption`)
    answers the next query without it, kept for the process, so `energy_mj` is absent
    and the clocks and throttle reasons stay.
- `GET /events`:
  - Plus `model`, `pid` and `duration_ms` where the event is about a launch (each
    `null` when it is not).
  - A `preflight_warning` carries one more key, `preflight_facts`: the [same
    object](#memory-preflight) as the switch reply's, the figures its sentence was
    written from.
  - No other event has that key, and a `preflight_warning` of a daemon that predates
    it has none, so a reader that draws the figures falls back to the sentence.
- `GET /gateway`:
  - `address` is the bound host.
  - `port` is the port the running model is served on, else `[settings].default_port`
    when it listens, else the lowest that does: the address a client is shown.
  - `auth` is `token` or `off`, the mode of `[settings].gateway_auth`.
  - `lan_exposed` says whether the bind reaches beyond this machine.
  - **Never the token**: the read names the mode; the secret lives in the OS keyring
    and in the memory of the run that read it.
  - A daemon that has bound no public port answers this read with `listening: false`
    and `auth: token` — the mode its port is built in, not `off`, which a client read
    as an open port at rest.
- `GET /gateway/usage`:
  - The counted `requests` are by the name a client sent as `model`, and the same
    counts since the start are `requests_total`.
  - The routed switches are `today`, `since_start`, `last` (the moment, the pair it
    moved between and the name that asked for it) and `refused` (the switches a rule
    turned away) with `refused_since_start`; see [The day's figures of the public
    port](#the-days-figures-of-the-public-port).
  - Nothing of it is persisted, and no token is in it, in any shape.

Published snapshots remain readable during slow lifecycle work. Their
`generation` identifies a model launch, `revision` counts publications, and
`sampled_at_ms` dates the publication. Backend observations have their own
sampling intervals. Raw log replies may indicate truncation and omitted lines.

An unknown route, and any method other than `GET` and `POST`, gets a 404 error
(`"error":"not found"`).

### Where the model keeps its memory

The `gpu` body of `GET /gpu` and of `GET /dashboard` names the model's process (`model_pid`) and
what it holds on the card (`model_memory_mib`). Beside those it answers **`model_rss_mib`**: what
the same process and everything it started hold in **system** memory, in MiB.

Every backend runs in a systemd user scope of its own (`docs/operation.md`), so the figure is that
scope's resident memory — the `anon` and `shmem` keys of its `memory.stat` below the cgroup mount.
The `file` key is not in it: that is the page cache, where a memory-mapped engine's weights sit
while the kernel may drop them, and counting it would show a model as holding RAM it does not hold.
Where no scope is readable (no D-Bus build, cgroup v1, a move the manager refused) the figure is
`VmRSS` of `/proc/<pid>/status`, summed over the backend's process family.

On Windows the figure is the sum of the **working sets** of the processes in the Job the backend
was started in (every process it started is in it), read with `K32GetProcessMemoryInfo`. There the
pages of a model file the engine maps (llama.cpp) count while they are in RAM, as Task Manager
counts them for the process, so the figure is what the person sees there.

`model_rss_mib` is `null` when the host cannot say, and the figure is never a guess: no model on
the board, a kernel file that is not there, a process that is gone, a system that is neither Linux
nor Windows. Each read is bounded
(64 KiB a file, at most 4096 process ids) and no process is started for it. The reading is the
moment's: it is computed again for every answer, as the device-memory attribution is, while the
board behind it may be up to a second old.

While a model the daemon started is loaded the board also answers **`model_share_mib`** and
**`model_ram_share_mib`**: the model's share of the card and of system memory, the figures the
window draws in the model's colour, each with its source in `model_share_source` and
`model_ram_share_source`. `reported` is the per-process figure above (`model_memory_mib`,
`model_rss_mib`).

Where the host lists none — `nvidia-smi` under the Windows display driver model names the engine's
process with no memory, and a working set that cannot be read — the share is `load_rise`. It is
what this launch's load took: the card's free memory and the machine's memory in use, read by the
supervisor just before the spawn, against the reading now while the model loads. Once the model is
ready the card's share never falls below its first ready reading and follows the rise up, within
the check against the estimate below (llama.cpp and vLLM take more of the card after they report
ready); the system-memory share keeps its first ready reading, so a program started later is not
counted there. Without that baseline the source is `estimate`: the running row's own `fit.split`.

Other programs move the card's memory during a load too, so the card's rise is checked against
that estimate. Once the model is ready, a rise below it by more than half is the estimate (source
`estimate`; a game that exited during the load). A rise above it by more than half is capped there
(a program that started during the load or after it). vLLM's row is checked against no
estimate: the engine holds its share of the card (`--gpu-memory-utilization`) whatever its parts
are. A launch with no estimate (a Strata row, a vLLM row) keeps its rise, and a rise of nothing is
no `model_share_mib` at all rather than a share of 0.

The card baseline is read only where the host lists no per-process memory (Windows), and of the
**first card** only, as the board is: a model split over two cards is measured on card 0 alone.
Every share is clamped to what is in use, and the keys are absent while no model runs. The model
list's fit (`launcher::fit::board_holding`) and the window's preview count the share as what a
switch gives back.

Beside those the board answers **`model_mapped_mib`** and **`model_disk_only_mib`**, read of the
kernel's own map of the backend's processes. Every file-backed mapping in
`/proc/<pid>/smaps` — of the backend's process family, the same processes the resident figure
sums — whose file is one of the model's own counts: the artifact of its row, and what lies beside
it in the directory that holds it, which is where a sharded model's parts, its projector and its
draft stand.

The two figures are the sum of those mappings' `Size` and the sum of their `Rss`:
`model_mapped_mib` is the first, in MiB, and `model_disk_only_mib` is the mapped size less the
resident part — **what of the running model lies on the disk now and is read when the engine
touches it**. That is the answer to the owner's question, measured at the process and not computed
from a file's size: a 78 GiB pack that keeps 28 GiB on the card and 53 GiB in RAM has the rest of
its tables mapped and read on demand, and only `smaps` says so.

A region of one device, inode, offset and size is counted once, whoever maps it, so a worker that
forked from the server's address space does not count the model's 46 GiB twice.

Both keys are `null` when the host cannot say: no model on the board, a row that names no artifact
(a remote model), a `smaps` that cannot be read — no permission, a process that is gone — or one
past the bound of 8 MiB, a system that is not Linux. The reading is bounded, starts no process and
opens no file outside `procfs`. It is served at most five seconds old: the kernel's walk of a 78 GiB
mapping is the dearest read this document asks for, and a model's mapping does not move while the
model runs. The resident figure above is read for every answer.

The three places a launch's weights stand — the card, system memory, the disk — are the client's to
combine. Where the daemon read the mappings it publishes the measured figure,
`model_disk_only_mib`; where it answers `null`, the client falls back to arithmetic: the model row's
`artifact_bytes` (see [Offloading and the VRAM estimate](#offloading-and-the-vram-estimate-in-the-model-rows))
less `model_memory_mib` less `model_rss_mib`, shown only when all three figures are there and the
difference is positive.

The two are not the same quantity, and the measured one wins where both
exist: a file's size says what the launch started from, `model_disk_only_mib` says what the engine
has open and does not hold in RAM right now. The daemon does not publish the arithmetic. The
desktop app draws no disk row for an Edge0 row: its folder holds files a launch does not read, and
its PLE table is read from the disk with direct I/O, which neither figure sees.

The **whole machine's** memory stands in the `host` component of `GET /host` and of
`GET /dashboard`, read once a publish. `memory_total_mib` is the physical memory visible to the
operating system. `memory_used_mib` is the total less available physical memory. Linux reads
`MemTotal` and `MemAvailable` from a bounded kernel file. Windows reads `ullTotalPhys` and
`ullAvailPhys` from `GlobalMemoryStatusEx`. Neither reading starts a process. The model's own
share, where the platform can measure it, is `gpu.model_rss_mib`. An unknown figure is absent
from the document. Older Linux kernels may return the total alone.

### Dashboard polling

`GET /dashboard` returns the `status`, `models`, `models_revision`, `runtime`,
`events`, `telemetry`, `gpu`, `fit_machine`, `host`, `energy` and `context_probe` documents with
`generation`, `revision`, `sampled_at_ms`, `configuration` and `transition`. The
model list is most of the payload. A client that holds revision `N` of it asks
for `GET /dashboard?models_rev=N`; while `models_revision` still equals `N`, the
`models` field is `{"unchanged": true}` instead of the list.

The revision moves whenever the list a client would be sent differs from the one it holds, a row's
[fit verdict](#the-fit-verdict-in-the-model-rows) or its parts included; it does
not move with the card's figures, which change with every MiB of free memory.
Those stand in the `fit_machine` part beside `gpu`, outside the list: it is
served whole by every poll, whether the list is or not, so a client that holds
the list reads the card as it stands now. The free commit of a `commit_tight` row moves the
revision only by whole GiB ([the machine of the list](#the-machine-of-the-list)). Other query
keys are ignored, and no other route but `/energy/history` reads a query string.

### Request history header

`GET /requests` lists the calls the daemon answered. A request that carries
`X-Inference-Brain-Client: tui-poll` or `X-Inference-Brain-Client: gui-poll` is
answered but left out of that history: the terminal dashboard sets the first on
its background polls and the desktop shell sets the second on its one poller, so
a front end that asks every second does not crowd out the calls a person made.
The accepted set is one list (`protocol::POLL_TAGS`); a value that is not in it
is recorded like no header, and a new front end adds its tag to the list. The
desktop poll is one request per cycle — `GET /dashboard?models_rev=N` — not one
per component.

## Status and model documents

`GET /status` and `GET /models` are typed: the daemon builds `StatusDto` and
`ModelsDto` (`src/protocol/status.rs`, `src/protocol/models.rs`) and every
client of this crate reads the same types. Their bytes are pinned by the files in
`tests/fixtures/protocol/`, one per situation: idle, loading, ready, failed, a
GPU lease, a lease waiting for the card, an approval sidecar, and four
catalogs. And two pin the replies of a switch the memory preflight had
something to say about: the `409` that refuses it
(`switch-preflight-blocked.json`) and the success that went ahead with the
warning (`switch-preflight-warning.json`).

A change to a file is a change to the wire for external clients; `cargo test --locked regenerate_protocol_goldens --
--ignored` rewrites them from the code, and the diff is what to review. Two more
files pin the day figures of the public port, the body of `GET /gateway/usage`:
`gateway-usage-idle.json` (a port that routed nothing) and `gateway-usage-day.json`
(a day that counted two roles, a bare model name, one landed switch and one refusal
of a rule; its `switches.last.at_ms` is a volatile clock and stands as `0`).

The closed sets of words:

| Field | Words |
| --- | --- |
| `state` | `running`, `stopped`, `crashed` |
| `gateway_routing` | `route`, `fixed`, `loaded` (the active gateway policy, omitted without a gateway) |
| `model_loading_paused` | `true` while the operator's loading pause is active, otherwise omitted |
| `refused_load` | `{"number":1,"client":"agent/1.2"}`: the last request the pause turned away that is worth telling, otherwise omitted (see [`POST /model-loading`](#lifecycle-mutations)) |
| `startup.state` | `starting`, `main_loop`, `restoring_cache`, `ready`, `failed`, `unavailable`, `cancelled` (a launch that was stopped, crashed or lent; the status keeps it) |
| `transition.phase` | `idle`, `spawning`, `loading`, `restoring_cache`, `ready`, `failed`, `stopping`, `saving_cache`, `releasing_gpu` |
| `transition.state` | `idle`, `running` (running while a start or stop is in flight, that is while the transition phase is moving) |
| `approval.state` | `disabled`, `running`, `stopped` |
| `hibernation.state` | `stopped`, `waking`, `disabled`, `loaded`, `saving`, `sleeping`, `leased`, `unavailable`, `shutdown` |
| `recovery.cause` | `start_failure`, `unexpected_exit` |
| `recovery.action` | `stayed_stopped`, `fallback` |
| model row `availability` | `available`, `remote`, `missing`, `backend-missing`, `archived` |
| model row `runtime_mode_profile` | `qwen`, `qwen38`, `qwen40b`, `null`, or the name of a profile the catalog declares |
| model row `engine_family` | `llama-cpp`, `vllm`, `ninfer`, `freetoken`, `strata` |
| model row `slot_policy` | `split_evenly`, `shared_pool`, `replicated`, or `null` |
| model row `fit.verdict` | `gpu`, `system_memory`, `does_not_fit` |

`hibernation.state` is the admission phase of the inference port, described in
[architecture](architecture.md#hibernation-phase) with a table of what each phase
means. A first load and a wake from sleep both read `waking`, and a loaded model
reads `disabled` when the hibernation policy is off. `GET /hibernation` carries
the same state.

A reader should treat a word it does not know as such rather than fail; the
typed clients read it as `unknown`. A missing key reads as its default and a key
a client does not know is ignored.

### The catalog the daemon runs on

`GET /status` carries, in `configuration`, the files the running catalog was
layered from. A client that attaches to a daemon it did not start
edits **that** daemon's catalog, so the read has to name it; the app's own
data root is no answer to the question. The desktop window points its product
service at `catalog_path` — for a daemon it started as well as for one it attached
to — and follows it when the daemon is reloaded onto another file; a daemon that
names no catalog gets no catalog write from it, and a role is written to
`user_catalog_path` or not at all. A client uses a path from this object only when
it is absolute and has no `.` or `..` part.

| Key | Meaning |
| --- | --- |
| `catalog_path` | The catalog the daemon runs on, absolute as the daemon resolved it; `null` for a daemon that loaded no catalog file. A `--config` path that was relative is published beside the daemon's working directory, the same path the load of the catalog reads |
| `local_config_path` | The overlay path the daemon would load — `inference-brain.local.toml` beside the catalog, which **need not exist** (its absence is ordinary), or the file `INFERENCE_BRAIN_LOCAL_CONFIG` names, which must — absolute. A load that failed is what `last_error` tells; `null` when the daemon's catalog came from no file, which is when it has no overlay of its own |
| `user_catalog_path` | Where the daemon reads the [user catalog](configuration.md#user-catalog) it layers over the catalog, absolute; `null` when the host has no user configuration directory. The file need not exist: the path is where a write goes |

The three keys are **additive**: `generation`, `last_error` and `pending` keep
their place and their spelling, and a client reads a daemon that writes none of
them as `null`. `GET /dashboard` carries the same object at its top and inside its
`status`.

They are the local control socket's, and nothing of them is public: the
[gateway](#the-inference-endpoint) publishes no path of any kind. Its rows are
derived from the routing view and are the allowlist of `GET /v1/models`,
which has no field a path could be written into, and `catalog_path`,
`local_config_path` and `user_catalog_path` are named among the keys that may never
be keys of a public row.

A catalog write from the product service lands in `catalog_path` through the
service's binding, and the typed profile edit
(`ProductAction::ApplyProfileEdits`) is such a write. It lifts the row
through the same path the profile preview computes, keeps the file's comments and
framing outside the edited row, and has the candidate validated before it is
published. The action is `{"action": "apply_profile_edits", "key": <the row's
catalog key, never an alias>, "edits": [{"field", "value"}, ...],
"catalog_revision": <string, optional>}`.

`catalog_revision` is the
`catalog_revision` the profile preview answered with, the SHA-256 in lowercase hex
of the catalog text the preview was made from: when it is sent and the catalog is
another text by the time the job runs, the job fails with "changed since the
preview was made" and nothing is written. A caller that omits it (an older
caller) is held to no preview.

On a catalog without `schema` — the v1 form — the
action is refused naming `ib migrate` and the file stays byte-identical; the
service never migrates a file, and a fresh starter catalog is written `schema = 2`
so the path works out of the box. A row that the user catalog also defines (it
would win, so the edit would change nothing the daemon runs) and a candidate the
loader refuses, loaded as the daemon loads it, are refused the same way. Edits
that leave the catalog as it is write nothing and end the job with "Model profile
unchanged".

The images switch of a model row is a catalog write too (`ProductAction::SetVision`, written
into the text byte for byte like the typed edit). The action is `{"action": "set_vision", "key": <the
row's catalog key>, "on": <bool>, "file": <path, optional>}`; `file` is the picture reader the person
chose when "on" found none. Its result is `{"model": <key>, "vision": "on" | "off", "changed": <bool>}`.

A refusal fails the job with a code in `result` and writes nothing: `no_projector_found` (with the
`model`), `vision_encoder_missing` (a Strata with no `strata-vision` program), `vision_engine_too_old` (a
llama.cpp build that does not know the model's picture reader), `vision_no_switch` (an
engine that decides by the model). The refusals every catalog write has fail with words alone: a
validator that refuses, a moved binding. A file chosen with `file` is taken as given. "Off" always
works for llama.cpp: on a catalog without `schema = 2` the row gives up its `mmproj` key, and a
reader named by URL leaves the arguments.
What it does per engine, the order the reader is looked for in and the default of an added model are in
[the operation guide](operation.md#images-on-a-model-row).

A write of the same kind takes an engine the catalog configures out of the configuration (F13,
`ProductAction::RemoveRuntime { id, delete_files: false }`, `product::service::remove_configured`):
the `[backends.<id>]` block leaves `catalog_path`, and as for every catalog write the file's new
stamp is the daemon's reload trigger. Nothing of the daemon's own files is written by it: a
`[backends.<id>]` entry of `local_config_path` (whose program the loader would have nothing to
attach to once the catalog block is gone — `ConfigError::UnknownLocalRuntime`) and a block of
`user_catalog_path` are named by the refusal, with the entry to remove there first. A removal is
refused while a row of the effective catalog runs a model on the runtime, and the failed job's
`result` carries `error_code: "runtime_in_use"` with the `models` named and their `total`, beside
the job's words, so the window says them in its own language.

Moving the models of an engine (EN5, `ProductAction::MoveModels { from, to }`,
`product::service::move_models`) is a write of the same kind: `backend_kind` and `backend_runtime`
of every row that runs on the runtime `from` change in one edit of `catalog_path`, and the file's new
stamp is the daemon's reload trigger. A model that runs now keeps running on its engine until its
next start; nothing is stopped or restarted by the action. The finished job's `result` names
`moved`, `kept` (each `{model, code}` with `code` one of `cannot_read`, `shadowed`) and `running`;
a failed job carries `error_code` `models_kept` (no row could move, with the same `kept` list),
`no_models` or `same_runtime`, beside its words.

The engine model catalog can add a second card for an existing weights file using
`{"action": "register_backend_model", "draft": ...}`. Its draft has the same fields as
`register_model`. A catalog entry for a reviewed community build can supply the optional
`reviewed_shards` array alongside `draft`. It contains one SHA-256 per weights file,
in shard order. Registration reads the existing files and requires every digest to match
before preparing the card. The new card needs a free key. An active card of the same backend already
using the file is reported as `model_file_taken`. Each backend prepares the file in its usual
way. Removing or archiving one card preserves weights still used by another.

Installing an engine is a product job too (`ProductAction`): `{"action": "find_install_plan", "backend":
..., "variant": ...}` looks up the tested plan, `{"action": "install_runtime", "plan": ...}` runs the plan it
returned, and neither loads a model.

An optional `"runtime": "<id>"` of `install_runtime` names the
registration the install updates: it must be a managed registration of the plan's engine, and the
install then goes under that id whatever id the plan names, so that the models of that registration
keep running on it. Without it the plan's own id is installed (beside a block of the catalog's own).

The plan's `source.kind` is `archive`, `archives`, `python_environment` or `source_build`. The last is
a pinned source that is compiled on the PC with its own tools, for an engine whose makers publish no
binary for the system (Edge0 and NInfer on Linux). Its fields:

- `parts` (as for `archives`);
- `needs`
  (`cmake`, `cuda`, an optional `cuda_refused` span and the `pkg-config` `libraries`);
- `steps` (each a run of `cmake`: `label`, `args`, `seconds`; `{work}` and `{nvcc}` are the only
  placeholders);
- `outputs` (`from` and `to`);
- `executable`, `required_files` and `checks`
  ([how it runs](backend-installers.md#engines-built-from-source-on-linux)).

A job's `stage` is one of
`queued`, `preflight`, `downloading`, `verifying`, `extracting`, `installing`, `building`,
`validating`, `publishing`, `preparing` and `complete`; `building` is the compile of a `source_build`
plan and carries no bytes, no rate and no time left (`downloaded_bytes` 0, `total_bytes` and
`progress` `null`). A `source_build` plan is run only when its `source` is the plan that
`find_install_plan` makes for the same engine on this PC now; any other is refused before anything is
fetched (`plan_not_current` below). A failed install carries `error_code` in its `result`, beside the
job's English `error`, and a client words it itself; six codes are the refusals and the failure of a
build, and the others are listed with them under [the job log and the error
words](backend-installers.md#the-job-log-and-the-error-words):

| `error_code` | `result` also carries | When |
| --- | --- | --- |
| `build_tools_missing` | `wanted`: the missing programs, joined by `, ` (`nvcc, ninja`) | A program the build needs is not on the PC; judged before a byte is downloaded |
| `build_tool_old` | `found`: the tool and its version (`CMake 3.22.1`), `wanted`: the oldest version | CMake or the CUDA Toolkit is older than the plan's minimum; before the download |
| `build_compiler_refused` | `found`: the build of `nvcc` (the `V` of `nvcc --version`, `13.2.51`), `wanted`: the first build that is sound (`13.2.86`); builds of the compiler, not versions of the toolkit | The CUDA compiler is one that makes faulty code for the PC's card; before the download |
| `build_libraries_missing` | `wanted`: the missing `pkg-config` modules, joined by `, ` (`hwloc >= 2.5`) | A development library the build links is missing; before the download |
| `build_failed` | nothing | A build step ended without success; the compiler's output is in the job's log. A step past its time limit is `install_timeout` instead |
| `plan_not_current` | nothing | A `source_build` plan whose `source` is not the one the recipe makes for this PC now (a changed step, part or output, or the cards changed); before anything is fetched |

## Request telemetry

`GET /status` carries `request_telemetry`, which says where the loaded model's request
figures come from, why the engine gives none when it does not, and what the public inference port
counted of the requests it proxied to the model. No model can have a silent gap: every backend kind
declares either a source or a reason (`src/backend_kind/telemetry.rs`), and the counts are there
whatever the engine reports.

```json
"request_telemetry": {
  "model": "example-model",
  "source": "llama-cpp-metrics",
  "gap": null,
  "gateway": {
    "started": 3, "finished": 2, "failed": 0, "in_flight": 1,
    "usage_answers": 2, "prompt_tokens": 16384, "completion_tokens": 130,
    "started_1m": 1, "started_10m": 3, "started_1h": 3
  }
}
```

| Key | Meaning |
| --- | --- |
| `model` | The catalog key the figures are about; `null` while no model is loaded (then `source` and `gap` are `null` and every count is `0`) |
| `source` | The word of the source the engine's figures come from: `llama-cpp-metrics`, `ninfer-request-log`, `freetoken-stats`, `strata-metrics` or `basalt-metrics` (the `source` of `GET /telemetry`); `null` when the engine gives none |
| `gap` | `null`, or `{"code": ..., "reason": ...}` when the engine's figures are not read: `code` is a stable `snake_case` word and `reason` one sentence for a person. The words: `not_read` (the engine serves figures that Inference Brain does not read yet; vLLM). A client treats a code it does not know as such and shows `reason` |
| `gateway.started` | Requests the public port **admitted** for the model since the daemon started. A request the port refused *before* admitting it is not counted: the 401 and 403 of the head check, the 413 of a body over `gateway_max_body_mib`, a route the port does not speak, a model it has no row for, the gate's 503 (blocked, GPU lease, no model on the endpoint) |
| `gateway.finished` | Of those, requests whose answer from the backend reached its end, whatever its status: a backend's 4xx answer is a finished answer, and an answer of 500 or above is a failed one |
| `gateway.failed` | Of the admitted requests, those that never got an answer to its end — refused **after** admission (its turn, its slot, the preparation of its conversation), a connect that failed, a transport error, a client that closed its connection before the end, a task that ended — or whose answer was a server error (status 500 or above). A backend's 4xx answer is a finished answer |
| `gateway.in_flight` | `started - finished - failed`: the requests the port holds for the model now, queued or running |
| `gateway.usage_answers`, `prompt_tokens`, `completion_tokens` | How many finished answers carried an OpenAI `usage` object, and the sum of its `prompt_tokens` and `completion_tokens`. Detail below |
| `gateway.started_1m`, `started_10m`, `started_1h` | Requests started in the last minute, ten minutes and hour: the windows of the dashboard's SPEED chart. Detail below |

Detail of the longer cells, one per row:

- `gateway.usage_answers`, `prompt_tokens`, `completion_tokens`: for this the gateway holds
  **at most 8 KiB of the end of one answer in flight** (4 KiB of it read, twice that between two
  trims) and nothing else, whatever the length of the answer. A non-stream answer's `usage`
  member and a stream's last chunk are found. A compressed answer, or one with `usage` earlier
  than its last 4 KiB, counts no tokens (and is still `finished`).
- `gateway.started_1m`, `started_10m`, `started_1h`: the gateway keeps a bucket per minute —
  the current one and the 60 before it — on a clock of its own that counts from the daemon's
  start, so these counts never cap and a step of the system clock (NTP) moves none of them. A
  window of N minutes is the current minute and the N whole minutes before it, so it never
  misses a start younger than N minutes and reaches back N to N+1 minutes, by how far into its
  minute the read falls. After an idle gap of an hour or more the first new start is in every
  window at once.

The counts are per model key and the document shows the loaded model's. They are the counts of
the requests the port **admitted** for that model: an inference request that passed the gate, not
`GET /v1/models`, a health read, or a request the port turned away in front of the gate. The rule
in one line: refused before admission is not counted, refused after admission is failed, a
backend 4xx is finished. `GET /dashboard` carries the key inside its `status`; `GET /telemetry` is
unchanged. A status without the key is an older daemon's, and a client reads it as the idle
document.

## The day's figures of the public port

`GET /gateway/usage` is what the public inference port counted of the **current local
day**: the requests of every name a client sent as `model`, and the routed switches of that day —
how many landed, the last one, and how many one of the port's own rules turned away. The Roles
screen reads it for its "Today" column and its switch card; the desktop core answers it with the
shell's own `role_usage` command, and the webview never sees the socket.

```json
{
  "requests": { "orchestrator": 412, "vision-test": 7, "worker": 1284 },
  "requests_total": { "orchestrator": 900, "vision-test": 7, "worker": 5000 },
  "switches": {
    "today": 7,
    "since_start": 41,
    "last": {
      "at_ms": 1764500000000,
      "from": "aster-7b",
      "from_mode": null,
      "to": "borealis-35b",
      "to_mode": "thinking",
      "role": "orchestrator"
    },
    "refused": 2,
    "refused_since_start": 9
  }
}
```

| Key | Meaning |
| --- | --- |
| `requests` | Requests of the current local day, by the name the request carried as `model`. Detail below |
| `requests_total` | The same counts since the port was built. The day rolls; these do not, which is what tells a quiet day from a fresh daemon |
| `switches.today` | Routed switches that **landed** today: the ones the host answered by moving an endpoint (the `gateway_switched` events). A switch that was not needed (`Served`), a round the host answered `Waiting` to, and a switch refused by a rule are not in this count |
| `switches.since_start` | The landed switches of the run |
| `switches.last` | `null` while the day has seen no landed switch; otherwise the newest one. Detail below |
| `switches.refused` | Routed switches a rule of the port turned away today: the **dwell** (the minimum run time of the model that runs, `gateway_switch_dwell_secs`), the **per-minute cap** (`gateway_switch_max_per_minute`) and the **backoff** after a switch that failed. Detail below |
| `switches.refused_since_start` | The same refusals since the port was built |

Detail of the longer cells, one per row:

- `requests`:
  - the name is a role name when a role asked, a key, an alias or a served id when the
    client sent one of those. A request that named no model is counted under the key of
    the model the gate admitted it for.
  - On a port with `gateway_routing = "loaded"` the name is whatever the client sent, a
    name the catalog does not have included (cut to 128 characters, and counted under
    `…` past the 256 names of this row). The count of a name that is none of the model
    that serves is how the owner sees what a client calls it.
  - A name the day saw no request of is **absent**, never a zero, and the map is in name
    order. A map holds at most 256 names; a name past that is counted under the single
    key `…` (U+2026), so the sum of a day is still the sum of its requests.
- `switches.last`: the newest one holds
  - `at_ms` (milliseconds since the epoch, the wall clock of the moment).
  - `from` and `to` (the catalog **keys** of the pair the endpoint moved between, never role
    names; `from` is `null` when the endpoint ran no launch of its own, as on a cold start).
  - `from_mode` and `to_mode` (`null` for a launch that runs no mode, and for a name that
    asked none).
  - `role` — the name of the request that asked for it, a role name when a role caused the
    switch.
- `switches.refused`: one per attempt that asked the rule: the requests that joined a refused
  attempt are answered by its refusal and add none. A GPU lease, a stop, a shutdown, a
  preflight refusal, and a switch that did not start inside the port's bound are states and
  bounds, not rules of the anti-thrash set, and are in no count.

The counting rule is the port's own, and one line: a request the port refused **before** admitting
it is in no count — the 401 and 403 of the head check, the 413 of a body over the limit, a route it
does not speak, a name its catalog has no row for, the gate's 503. And a request it admitted is,
whatever the request then met (its turn, its slot, a refusal on the way, an answer of any status).
The keys are names the catalog has, so the map is bounded by the catalog and holds no free text of
a client; a name is cut at 128 characters, the bound the port puts on every name it repeats.

The day is the **local** day, and it rolls at the first event, and at every read, that lands in a
**different** day: a daemon that served nothing over a midnight answers an empty day, not yesterday.
Its index is this machine's calendar day (`(the Unix seconds + the local offset at that instant) /
86400`), so a DST change day is 23 or 25 hours long and rolls at the next local midnight and nowhere
else. A step of the system clock moves the index, which is the one place the port's figures read
the wall clock: a step forward over days starts the later day afresh, and so does a step back over
a midnight (a wrong clock corrected by NTP), so the day's figures never mix two days; the totals
stand. The per-minute windows of [Request telemetry](#request-telemetry) stay on the port's own
monotonic clock.

**Nothing is persisted.** The port keeps no state across a restart — not the counters, not the slot
ledger, not the switch window — so the day's figures and the totals begin again with the daemon.
Restarting the **daemon** at 23:50 loses the day from 00:00 to 23:50 and every day before it (the
ten minutes after the restart are counted afresh). An app that attaches to a daemon that keeps
running loses nothing. A day that must survive its daemon is a later task's, and it will need a
file of its own.

The read is served from the published snapshot: the supervisor reads the port's leaf at every
publish (one statement, under the lifecycle lock, the order `src/inference_gateway.rs` states), so
the figures are as fresh as the daemon's last publish and the read costs no request path anything.

A daemon of a build without the route answers `404` `"not found"`; every key of the document is
additive and optional, and a client reads a key it does not find as its own default. The desktop
window shows the "Today" column only when the shell answers the read: over an older daemon the
column shows a dash whose title says the daemon does not count, and the switch card shows no
switch figures.

The bytes of the document are pinned by
`tests/fixtures/protocol/gateway-usage-idle.json` (a port that routed nothing) and
`gateway-usage-day.json` (a day with two roles, a bare model name, one landed switch and one
refusal), and the webview's schema reads both.

## The archived card in the model rows

A row of `[models.archive]` in the catalog (the [model card archive](configuration.md#modelsarchive))
is an archived card: its model data was deleted and its knobs stayed. `GET /models` lists it, and
the row says so with three keys beside the `availability` word:

| Key | Meaning |
| --- | --- |
| `availability` | `archived`, and `available` is `false`. The word is the state: the daemon has no launch for the row. |
| `archived_at` | The catalog's timestamp, as written: UTC RFC 3339 to the whole second (`2026-11-04T09:12:31Z`). |
| `freed_bytes` | What the archive deleted, in bytes: `0` when the artifact was already gone, when it was shared with a row that is not archived, and when a path the row named lay outside `model_dir`. |
| `source` | The row's `[models.source]` as the catalog states it: `repo`, `revision` (`null` when none was recorded), `files` and `sha256` (empty when the origin records no digests). A row of no origin states no `source` key at all. This is where a client reads what to ask a re-download for; the desktop app's `UnarchiveModel` needs the artifact present again and keeps the origin on the card. |

The three keys are **additive** and written only with the state:

- a row that is not archived carries none of them, and every other key of the document, the
  `roles` table and the order of the rows stay where they were;
- `artifact_available` keeps its own rule and answers on its own — the weights of a card are
  not there, and the card of a model whose file came back says `true`, which is exactly what
  `UnarchiveModel` asks of the row.

An archived row is in no part of the public inference port: the routing view the port publishes
carries no row of it, so `GET /v1/models` names none of it and every name of it — the key, an alias,
the served id, a role that named it — is a name this catalog does not have. Under
`gateway_routing = "loaded"` the model that runs serves such a request, as it serves any name; under
`"route"` and `"fixed"` it is the 404 `model_not_found` beside the list. See
[the model a request names](#the-model-a-request-names).

The desktop app changes the state through the product service, never by writing the file:
`ArchiveModel`, `ArchiveModels` and `UnarchiveModel`, each a job on the same binding, validator and
atomic write as every catalog change ([operation.md](operation.md#archiving-a-model-card)).

## The roles table of the model document

`GET /models` carries `roles` beside `default_model`, `history_persistence` and
`models`: one entry per `[roles]` name of the catalog the daemon runs on, in name
order. Each entry is the whole pair the role states — `model`, the key of the
model the name dispatches to, and `mode`, the runtime mode it asks of that model
(`null` when the role names its model alone).

The table is the **merged** catalog's: a role of the user catalog replaced the
shared role of the same name as a whole, so the document states what the daemon
runs on and not what one file wrote. It is **additive**: a document written by a
build without the key reads as an empty table, and the rows and every other key
of the document stay where they were.

The public inference port routes these names — a role name written in a request's
`model` is the model of the pair, in the mode of the pair (see
[the model a request names](#the-model-a-request-names)) — and the gateway's public
rows name the same words under their own `roles` key. A role carries the catalog's
name, key and mode word, and no path, program, hint or history.

A role name is a name of a **job**, not a second name of a model: a role named like
any name of its own model — its key, one of its aliases, the served model id of its
entry — is refused when the catalog is read. The port resolves
a name in tiers, and the model's own names win over the role tier, so such a role
would route to its model and drop its mode without a word.

## Runtime modes in the model rows

Each row of `GET /models` carries `runtime_mode_profile`: the **name** of the profile of runtime
modes that `POST /mode` builds a launch from for this model, or `null` when the model has no
runtime modes. A model has none when the catalog names no profile or when its backend does not
apply a mode by restarting.

The name is the catalog's own word: one of the built-in names (`qwen`, `qwen38`,
`qwen40b`), or the name of a profile the catalog declares as data
([Configuration](configuration.md#runtime_mode_profilesname)), which the daemon writes as the
catalog wrote it. A client that previews what a mode sets reads a built-in table from this field.
It has no table of its own for a name the catalog declared: it reads such a name as `unknown`,
shows no preview of what the modes set (the cockpit's Tune panel shows no mode columns for it, and
never the values of another table), and lets the daemon build the launch.

The row publishes no
list of the profile's modes: `POST /mode` refuses a mode the profile has no row for and the refusal
lists the modes it has. A client reads a daemon that does not write the field as `null`.

## Engine family in the model rows

Each row of `GET /models` carries `engine_family`: the engine the row's backend runs, as a word that
does not change when the catalog's kind is a variant of it.

- `backend_kind` is the catalog's own id
  (`llama-cpp`, `vllm`, `ninfer`, `freetoken`, `strata`, `polystrata`) and stays what it was.
- `polystrata` is the `poly` variant of the Strata family, so its `engine_family` is `strata`.

A client
that groups models by what runs them, or that asks what an engine can do, reads the family. The
field is new; a client reads a daemon without it as the empty string.

Each row also carries `prompt_cache_enabled`, a boolean: whether a stop of a model of this row
saves the model's conversation state. It is true when the catalog's `[settings].prompt_cache`, the
row's own `prompt_cache` and the backend's capability all say yes (llama.cpp and Strata; the table
is in [hibernation](hibernation.md#what-can-be-saved)), and it is the one place that is decided. A
launch that states more than one slot is a worker pool and is never snapshotted, whatever the flag
says; `parallel_slots` of the same row tells that. The desktop's "Stopping" window reads the flag to
say that a model's memory is saved first, and says it only for a model that is ready and not in a
switch. The field is new; a client reads a daemon without it as `false`.

## Total parameters in the model rows

Each row of `GET /models` may carry `total_parameters_b`: the model's **total** parameters in
billions (a number, `27.0`, `176.94`), read from the header of the row's GGUF file. It is what the
Models screen ranks "Recommended" and "Sorted by fit" by, because what a model can do is its total:
the catalog's `active_parameters_b` is the share of a mixture of experts that one token reads (6 of
177 billion for one real model), and ranks a large mixture below a dense 27B model. The daemon takes the
total from the first witness the file has:

1. `general.parameter_count`, when a converter states the total as a number.
2. `general.size_label`, the size class: `27B`, `1.7B`, `135M`, `80B-A3B` (the total is the part
   before `-A`), `8x7B` (the experts times the size of one, 56).
3. The tensor-info table: the elements of every tensor of every shard, added up.

A stated total that the tensor table contradicts, by more than a factor of two, is not believed and
the tensor table's count stands. The class of a mixture of experts is `<experts>x<one expert>`, and
real converters write wrong ones (a class of `512x56B` on a file that stores about 177 billion
parameters, where the class would say 28,672).

The field is **absent**, not `null` and not `0`, when the
artifact is no GGUF (a safetensors or FreeToken directory, a remote model), is not on this PC, or
states no size and holds no tensor table; a client then falls back to `active_parameters_b`.

The
header is read with the rest of the row's artifact figures, once per version of the file (its path,
size and modified time; every shard of a split GGUF), so the dashboard's polling never opens the
file again. The field is new; a client reads a daemon without it as unknown.

## Images in the model rows

Each row of `GET /models` carries `vision`: whether the launch of the model reads images. For the
model that runs it is the launch that was started, whatever the preset, the runtime mode or the
request's arguments put into its command, so a catalog edit that has not been restarted into is not
yet its word; for every other model it is the launch the row gets with the default preset. The
daemon reads it off the plan of that launch (what `ib dry-run` prints), by what the row's engine
declares it can be told to do, so a row's own `capabilities` words and its arguments are not read
for it.

| `vision` | Meaning |
| --- | --- |
| `true` | The launch loads a picture reader. Detail below |
| `false` | The engine can be told to read images and the launch does not (no projector, the typed `vision.projector` off, no `--vision`, and for Edge0 no `--strata-arg --vision`), or the engine reads no images (PolyStrata). |
| `null` | The engine decides by the model whether it reads images and the launch has no word in it (vLLM, FreeToken), or the row's launch does not resolve. |

Detail of the longer cells, one per row:

- `true`: the picture reader is one of
  - a projector file the command names (`--mmproj` on llama.cpp, or Strata's `--vision`
    with its projector),
  - the flag of an engine whose reader is in its weights (NInfer's `--vision`), or
  - the engine word `--vision` behind `--strata-arg` of an Edge0 launch
    (`--strata-arg --vision` or `--strata-arg=--vision`), whose reader program the
    launcher names in the engine's launch template before the start.

  A projector kept in system memory (`--no-mmproj-offload`) still reads images.

The key is always there, `null` included. The public model list states the same word
([the gateway's own model list](#the-gateways-own-model-list)). The field is new; a client reads a
daemon without it as `null`.

## Offloading and the VRAM estimate in the model rows

Two fields of a `GET /models` row describe the launch the entry gets with the default preset.
The daemon reads both off the plan of that launch (what `ib dry-run` prints), so a preset that
offloads layers or moves experts to system RAM counts, one that changes the KV cache precision
changes the cache term, and the vision projector a launch loads onto the card is part of the
figure. An entry whose launch cannot be built (the backend refuses its arguments) keeps the values
read off its own arguments.

| Field | Meaning |
| --- | --- |
| `offloads_weights` | The arguments of the launch keep part of the weights in system RAM. Detail below |
| `artifact_bytes` | What the row's artifact takes on disk: every shard of a split GGUF, or the regular files of a directory artifact (two levels down). Detail below |
| `vram_estimate_mib` | What a model that has never run is expected to need, in MiB. Detail below |

Detail of the longer cells, one per row:

- `offloads_weights`: the arguments that do it are `--cpu-moe`, `--n-cpu-moe`, `-ot`, a layer
  count below the catalog's 99 for "all", so the size of the file says nothing of what the card
  holds. The preset's arguments follow the entry's, and the last `-ngl` or `-fit` wins, as it does
  in the server. A llama.cpp launch that states **no** layer count and leaves `-fit` on is **not**
  one:
  - the pinned build (its defaults qualified on b11574 and again on b11960) defaults to `-ngl auto`
    and `--fit on`, which puts every layer on the card when the weights, the cache and the compute
    buffers fit the free device memory less its fit target, and lowers the layer count until they
    do;
  - the row of a model the wizard registers (`args = []`) is such a launch, and the estimate and
    the verdict below read it so (`llama-fit-params` on that build: a 4B Q5_K_M model at
    `-c 32768` on a 32 GB card gives `-ngl -1`, all layers).
- `artifact_bytes`: published for **every engine whose artifact is local** — llama.cpp, NInfer,
  Strata, PolyStrata, FreeToken and a vLLM model of the catalog's `model_dir` — read once per
  version of the artifact (its path, size and modification time) by the memo that also reads the
  cache dimensions and the dense/expert split. So the walk of a directory costs one pass per
  version and not one per availability window. `null` for a remote `model_ref` the backend fetches
  itself, for an artifact that is not there, and for a part of it that cannot be read. What the
  size **means** is the engine's fit rule, not the field: for a launch whose weights the daemon
  does not place on the card it is a fact of the disk, and `vram_estimate_mib` stays `null` beside
  it.
- `vram_estimate_mib`: the device-resident weights, a fixed 2048 MiB for the CUDA context and
  compute buffers, the KV cache of the context **at the types the launch caches it at, over the
  model file's dimensions**, and the size of the vision projector the launch loads onto the card.
  `null` when:
  - the size of the weights is not known (a remote model, a file that is not there);
  - the arguments of the launch keep part of them in system RAM (`offloads_weights`; a launch that
    leaves the layer count to llama.cpp's own fit has the estimate of all of it on the card);
  - the engine's fit rule places them outside the resident estimate (Strata and PolyStrata, whose
    routed experts go to the engine's cache and to system memory, vLLM, which lives inside a share
    of the card it takes for itself, and a FreeToken row that states a knob that moves weights). A
    FreeToken row that states no such knob is a resident launch on the card its `--gpu` names (the
    first card where it names none). Its cache is sized from the dimensions its folder's
    `config.json` states (the calibration's cache where it states too little, as every engine's is
    where the model file says nothing);
  - the launch loads a projector whose file is not there;
  - the cache cannot be sized: an unknown part is never a zero, so the whole figure is unknown.

The KV term is the one the [memory preflight](#memory-preflight) estimates with, read off the plan
of the default launch:

- the context the launch serves (a context divided among slots counts once), a shared KV pool at
  the size the launch states for it, and one cache per slot for an engine that replicates its
  context;
- the cache types of that plan (`-ctk` / `-ctv`, the profile's `kv.k` / `kv.v`, NInfer's
  `--kv-dtype`, Strata's `--kv`, where the engine's table names `int8` as 64 codes and a
  half-float scale in 66 bytes and `fp16` at 2). Each type is counted by its block as the engine
  lays it out — q8_0 is 34 bytes of 32 values, q4_0 18 of 32, the `turbo*` types of a TurboQuant
  build 34, 50 and 66 of 128, against f16's 2 of 1.

The words are matched exactly as the engine matches them (`Q8_0` is not `q8_0`: llama-server
refuses it). **A cache type the engine's table does not name, or any stated type on an engine that
declares no table, makes the cache unknown**: `kv_mib` is `null`, so the whole figure is unknown,
never a guess of f16. The cache is sized from the model file's own dimensions where the daemon has
read them (see below), and by a calibration constant where it has not. An entry whose launch cannot
be built uses its `context`. The field is new; a client reads a daemon without it as `null`.

The estimate is rough. **The cache is sized from the model's own dimensions** when the model file
states them. The GGUF metadata gives:

- the layers;
- the key/value heads of each layer (a hybrid model's recurrent layers hold none);
- the size of a key head and of a value head;
- where the file states both the window and which layers use it, the sliding window of those
  layers (they hold the window and a batch, padded, and not the whole context; `--swa-full` keeps
  the whole).

Those layers may hold other heads than the global ones. Where the file also states the key/value
heads of each layer, and `attention.key_length_swa` / `attention.value_length_swa` for the size of
their head, the two kinds of layer are sized apart. A model of 48 layers, 40 of them sliding with 8
heads of 256 and 8 global with one head of 512, is 527 MiB at 32768 tokens and `q8_0`, not the
11,152 MiB of one block of 328 heads of 512 at the full context.

A **hybrid-attention** model (qwen35, qwen3next and their kin) states
`<arch>.full_attention_interval = n`, and holds a KV cache in the layers where `(i + 1) % n == 0`
alone — llama.cpp's own rule, which marks the rest recurrent. So of its 64 layers only 16 cache: 4
key/value heads of 256 values are 64 KiB a token where counting every layer gave 256 KiB, a
quarter of the four times too large figure.

The layers between them hold a state of `(conv_kernel - 1) x (inner_size + 2 x group_count x
state_size) + state_size x inner_size` f32 **per sequence** — the file's `ssm.conv_kernel`,
`ssm.state_size`, `ssm.group_count` and `ssm.inner_size`, which are llama.cpp's `r` and `s` cache
rows of a recurrent layer — and that enters the cache term once per slot and never per token
(about 150 MiB for one slot of that model). A file that states no interval, or leaves out a
dimension of the state, is sized as it was.

The daemon reads the file's key/value table once per version of the file (its path, size and
modification time) when it builds the rows, and the switch's check, `ib doctor` and the desktop
preview read it for their own launch, so the three state one figure for one launch. **A model whose
file states too little** (not a GGUF, no layer count, no key/value heads, no head size) is sized by
a calibration constant instead: 16 KiB a token at f16, the cache of the one NInfer model measured
at 262144 tokens of context (6 GiB above its weights, which is what the allowance and that
constant give).

That constant is one model's: a dense grouped-query model such as Llama-3.1-8B holds 128 KiB a
token, eight times as much, so a figure sized by the calibration can be far off, up or down, for
any other model, and a client shows the figure as an approximation and prefers a recorded VRAM
peak when there is one.

What the estimate does **not** model:

- a model with multi-head latent attention (MLA: DeepSeek, Kimi, GLM-4.7) caches a latent vector
  with no value side, and is counted at the calibration for its key side alone, so a value type
  saves nothing for it;
- the fixed state of a recurrent layer of a hybrid model is in the cache term only where the file
  states the interval **and** every dimension of the state. A pure state-space model (Mamba, RWKV),
  which states no interval that says which of its layers are recurrent, is sized by the calibration
  with its state nowhere in the estimate;
- a model whose file leaves its sliding-window pattern to the engine's code is counted at the full
  context for every layer, which over-estimates it;
- so is a model whose layers hold unequal heads and whose per-layer heads and flags the file
  states for more than 1024 layers or not at all.

A shared-KV layer (`attention.shared_kv_layers`) is counted as a layer with a cache of its own.

**TurboQuant caches** follow the engine's own rules where its source states them
(`llama-kv-cache.cpp` of the TurboQuant build):

- a turbo head is padded to a multiple of 128, so a model with a head of 64 or 192 holds twice or
  a third more values than its file states;
- when K and V state the same turbo type and the model's grouped-query ratio (query heads over
  key/value heads) is 6 or more, the key side is allocated as q8_0;
- a `turbo2` value cache holds its first and last two layers at q8_0.

These need the model's ratio, layers and head size, so a TurboQuant cache over a file the daemon
could not read is unknown (`kv_mib` `null`), and so is one whose launch environment names
`TURBO_AUTO_ASYMMETRIC` or `TURBO_LAYER_ADAPTIVE`, which change the rules. That environment is the
one the engine runs in: the catalog row's `env` over the environment of the process that works the
estimate out (the daemon, for its own figures), which the engine inherits; a variable set in either
counts, and a catalog entry wins as it does at launch.

The `turbo4` block is 66 bytes in the default build and 68 in the legacy `TURBO4_USE_4BIT=0`
layout. A launch that states no cache type is the f16 cache, and one that caches both sides at
q8_0 keeps 0.53125 of it; a vision row grows by the size of its `mmproj`. A choice of cache
precision therefore moves the published figure, and with it the verdict below.

The desktop shell's profile preview answers the **same** arithmetic over the row's edited launch —
one function, `launcher::preflight::LaunchFacts`, fills it for the row, the preflight and the
preview, and its parity test holds the two to one another.

The preview's `estimate` object gained `projector_mib` beside `weights_mib`, `kv_mib` and
`engine_mib` (`kv_mib` is `null` when the cache cannot be sized, as above, and then `total_mib` is
too). Its answer gained `max_context`: the tokens the row's model can serve, from the metadata of
the file the launch names (`<arch>.context_length`, the length it was trained at), multiplied by
the rope scaling the launch states (`--rope-scaling` with `--rope-scale`) when that reaches past
the trained length.

What the scale multiplies is the context the model was trained at before the scaling, as the
engine reads it: for `yarn`, the launch's `--yarn-orig-ctx`, else the file's own
`<arch>.rope.scaling.original_context_length`, else what the engine falls back to (llama.cpp: the
trained length; Strata: the 262,144 it compiles in, whatever length the file states). For
`linear`, the trained length (`--yarn-orig-ctx` is ignored).

`max_context` is `null` for a model whose file states no length, which is an unknown and never a
small ceiling. The preview reads the model file once for this, for the file rules' warnings and
for the cache's dimensions.

These keys are the shell's own bridge (the `profile_preview` command of the shell's core, described
in [architecture.md](architecture.md)), not the control socket's: a window that reads neither
figure keeps the ladder and the rail it showed before.

The preview's `ram` is `{ "total_mib", "free_mib", "reserve_mib" }`: the host's memory in all, what it reports as available, and the reserve every judgement of system memory keeps free of any model
(4 GiB, or 5 % of the total where that is more; `null` with the total). The window compares what the
programs running now leave a launch with it and holds no number of its own.

The answer also carries `context_reach`, how far the row's memory may be stretched **by evidence**
([the context table](configuration.md#the-context-table)), left out when the file states no length.
All token figures are for one slot, like `max_context`. The keys of `context_reach`:

- `trained_tokens` is the file's `<arch>.context_length` before any scaling (a stop above it is in
  the extended zone);
- `row` is one of:
  - `none` (the launch states none of the three rope fields);
  - `managed` (it states exactly what the slider writes at one of its stops, and every word is the
    row's own: rope words a preset states read as `custom`, since going back never takes them
    out);
  - `custom` (anything else; a word a client does not know reads as `custom`).
- `family` is the matched family of the table, `{ "id", "label", "extends" }`, or `null`
  (`extends`: the table documents a longer reach for the family on some engine, so a null
  `extension` is this engine's limit and not the model's). A file whose header states its own rope
  scaling from another original length matches no extension-bearing family.
- `extension` is what the slider may write past the trained length for this model on this engine,
  or `null` (no family, no `yarn` record that lists the engine, an engine without the three typed
  rope fields, a rope knob the page cannot edit, or a `custom` row):
  - `method` (`"yarn"`, the value of `rope.scaling`);
  - `original_context` (`rope.original_context`);
  - `max_tokens` (the last stop);
  - `stops` (`{ "tokens", "scale" }`, ascending, each above `trained_tokens`; `scale` is the text
    for `rope.scale`, the smallest power of two that covers the stop);
  - `basis` (`maker`, `engine` or `measured`: who vouches; the record that reaches furthest, of
    equals the makers', speaks);
  - `scale_stated` (`false` where the source states no factor and the library worked it out);
  - `source` (the record's address);
  - `companions` (`{ "field", "value" }` typed edits to send with an extended size, only those the
    row does not state: `kv_resident = 32768` on an engine whose fit rule names a window of the KV
    cache).

The request's `edits` is the list of `{ "field", "value" }` it always was, or an object
`{ "set": [...], "unset": [...] }`: the profile fields in `unset` leave the row before `set` is
applied (the typed key goes, a table left empty with it, and every raw occurrence of the field's
options leaves `args`, named in `lift_required.lifted`). The memory and a field the engine does not
declare are refused as an unknown field. A sample of each answer is
`desktop/ui/src/api/wire/reach.json` (`desktop::reach_wire_tests`).

## The price of every option in the model page

The model page asks what a launch would cost **before** a person chooses, for every option its
controls show: each preset card, each placement choice, each cache precision, each look-ahead
method and depth. The arithmetic is the preview's and nothing else — `desktop::preview::estimate`
over the plan the option resolves to (`launcher::plan` at `LaunchRole::Preview`), the placement rule
of `model_profile::weight_placement`, the fit judgement of `launcher::fit`, and the tensor table of
the model file (`launcher::plan::file_facts`, `Want::TensorWeights`). So a figure on an option and
the memory card beside the page are two readings of one number, never two estimates.

It is the shell's bridge again: the `profile_costs` command of the shell's core
(`DesktopCore::profile_costs`, `desktop::preview_costs`), not a route of the control socket, and it
starts nothing, saves nothing and asks the daemon for nothing beyond the one `GET /status` read the
preview asks for.

One call answers a **list** of candidate launches, so pricing twenty options costs one read of the
catalog and one read of the model file, not twenty of each:

- The request is `model_key` and `candidates`, each `{ "id": <the word the window names the answer
  by>, "edits": [ { "field", "value" } ] }` — the same knob edits `profile_preview` takes, so a
  candidate is "this row, with that option chosen". The list is capped at 24
  (`preview_costs::MAX_COST_CANDIDATES`) and a longer one is refused with `TooManyCandidates`
  before anything is read.
- The answer is in the order it was asked: `model`, `engine`, `gpu`, `ram` and `max_context`, the
  preview's words, and `options`, one per candidate — its fields:
  - `estimate` and `verdict` (the preview's, with the same thresholds the rail draws on);
  - `gpu_mib` (what the launch holds on the card: the weights there, the part of the cache there,
    the projector, the engine's allowance);
  - `weights_gpu_mib` and `weights_ram_mib` (where the weights stand);
  - `draft_mib` (the bytes of the look-ahead head's blocks the launch loads:
    `min(depth, block_count)` of the file's `blk.<n>.nextn.*` tensors);
  - `spills` (a launch that leaves weights in system memory, which has no whole-card figure to
    judge);
  - `gap`.
- `gap` names why an option is priced as `null`, and is never a guess:
  - `refused` with the words of the engine rule that refuses the option (rule R-03, a stated
    layer count beside a fit flag, among them);
  - `cache_unpriced` (the cache of the stated type cannot be sized);
  - `weights_unpriced` (the file's weights are not known);
  - `offload_rules` (a tensor rule the daemon does not price moves the cache layer by layer);
  - `unweighed` (the file's tensor table cannot be read, so no part of the weights can be
    placed).
- A candidate the engine refuses is answered apart, with its own `gap`, and does not disturb the
  rest of the list; `profile_costs` of a model the catalog does not know is a refusal; a card the
  host cannot read prices the launch and gives no verdict, as the preview does.

Two tests hold the window and the library to one another: the cost of one option **is** the preview
of the same launch, and the whole list is answered from one read of the model file. The front end's
fixture build answers the same shape (`desktop/ui/src/api/fixtureCosts.ts`) and prices every
candidate over the page's own preview of that launch. The differences between cache precisions
there come from the ggml block ratio of the type (`fixturePreview::cacheBytes`, the table
`launch::kv_precision` reads), and a word that table does not name is a `gap`, as it is in the
daemon.

## The fit verdict in the model rows

Each row of `GET /models` carries a `fit` object: the daemon's own answer to the question a card of
the model list asks, whether this model's launch stands on this machine. The list carries beside its
rows one `fit_machine` object, the card those verdicts were judged against.

`launcher::fit` judges the rows with the rules of the [memory preflight](#memory-preflight) and the
arithmetic of `launch::estimate`. The control plane writes them from the board sample of the same
publish, so the model list and `GET /gpu` answer from one reading and the listing costs no GPU run
of its own.

The webview's model list is the client this object is for: it shows the verdict and the parts the
daemon served and judges nothing of its own, and a row of a daemon that serves none reads as
`unknown`. The public inference port's rows do not carry it, and the terminal dashboard's cards go
on judging the figure they always read.

The parts of the judgement that belong to the launch (the weights on the card, the KV cache of the
default launch's plan, the engine's allowance) are worked out once, when the row is built; the
verdict only compares them with the card. **The rule that places the parts is the engine's**
: `BackendKind::capabilities().fit` declares, per engine, which flag of the resolved plan
states which placement, and `launcher::fit` judges the launch by that data — no call site branches
on the backend. Four rules, in the words the rows use:

- **Resident** — llama.cpp and NInfer, and a FreeToken row that stands on its card (below).
  Every weight stands on the card, and the launch is judged exactly as the preflight judges the
  same launch against the same machine: `gpu` is the preflight's "fits", `does_not_fit` is its
  warning or its block, `unknown` is its "not judged". The places the verdict has a rule of its
  own for these engines are a launch that offloads part of its weights (below) and a llama.cpp
  launch that states no layer count (next).
- **Resident, left to llama.cpp's fit** — a llama.cpp launch with no `-ngl` (or `-ngl auto`) and
  `-fit` not turned off, which is the row the wizard writes (`args = []`). The pinned build
  defaults to `-ngl auto` with `--fit on`, so the engine itself puts every layer on the card when
  the parts fit the device memory and, when they do not, lowers the layer count until they do.
  **The cache of each layer it moves goes with it**, because a layer's cache is allocated where the
  layer is (`llama-fit-params` on that build: a 4B Q5_K_M model at `-c 32768`, whose f16 cache is
  about 4.5 GiB, gets `-ngl 7` with a fit target that leaves about 1.5 GiB free, and runs).
  The parts are the resident ones, `vram_estimate_mib` is the estimate of all of it on the card,
  and the verdict is:
  - `gpu` when that estimate stands within the budget;
  - `system_memory` when it does not but the allowance and the projector, which stay on the card,
    still do and the weights and the cache together are within the card and the host. The card's
    share of the weights is then no figure the daemon has: `weights_gpu_mib` is `null`,
    `weights_ram_mib` the size of the weights, and `kv_mib` stays the size of the whole cache.
  - `does_not_fit` only where nothing the engine moves helps: the weights and the cache past the
    card and the host together, or the allowance and the projector past what the card will have.
  - The preflight judges such a launch as it judges a resident one, so its `Fits` is `gpu` and its
    block is `does_not_fit`. Where the row says `system_memory` the check says nothing (the row's
    word is the one message, and a "may not fit" would contradict a launch that loads), and where
    the row says `does_not_fit` the check warns.
- **Pack** — Strata and PolyStrata, read from the engines' own help (`strata --help`, engine
  0.1.55; `strata-poly --help`; Strata's `docs/DETAILS.md`, "Memory modes").
  - The card holds the **dense** part of the model (the attention, the embeddings, the norms, the
    router and the shared expert, weighed from the tensor-info of the model's GGUF, every shard of
    it). It holds the window of the KV cache the engine keeps there (`--kv-resident`; `0`, the
    engine's default, and a window that covers the context keep the whole cache on the card), the
    device memory it leaves free (`--vram-reserve-mib`) and the projector its card holds. It holds
    the **MTP draft head** (the files `dense.bin` and `experts.bin` of the `--mtp` directory, which
    the engine puts on the card before it sizes the expert cache: "the draft layer's ~0.7-1 GiB of
    VRAM") and the allowance.
  - The **routed experts** go to a GPU expert cache the engine sizes (`--expert-cache auto`;
    PolyStrata caches by itself) and to system memory for the rest.
  - How the rest stands there is the engine's default or one of two opt-outs. **the resident arena
    is the default** (every expert is loaded into RAM before the card's cache is sized and stays
    there beside the cache's copies, and the engine refuses to start when the RAM is short).
    **`--mmap-experts` opts out of it** (the OS file cache holds what the card does not, no
    RAM gate) and **`--resident-experts`** is the low-RAM mode built on it ("plain mmap if it does
    not fit", "the same answers as `--mmap-experts`"). PolyStrata reads the experts its cache
    misses through the file cache as well.
  - The model's **per-layer token-embedding table** (`per_layer_token_embd.weight`) stands on the
    card in no case: `--ple-io direct` (the engine's default) reads it from the SSD, `mmap` pages
    it through the file cache, and `ram` locks the whole table in RAM at start.
  - `--kv-resident` streams the cache: the **whole** K/V of the launch, every slot's, is pinned
    in RAM.
  - The RAM the engine locks (the pinned KV, the table under `--ple-io ram`, and under the arena
    every expert) is judged against the host's **total** memory less the reserve every judgement of
    system memory keeps. The reserve is 4 GiB, the engine's own headroom, or 5 % of the memory
    where that is more: `launcher::fit::ram_margin`, which the recommendation and the Hugging Face
    fit keep too. The engine itself judges against the memory *available*, so a busy host can
    still refuse a launch this rule calls `system_memory`, and the model page, which knows what
    the programs running now hold, says "Not enough free now" when they leave the launch less than
    the reserve.
  - On Windows with a fixed commit limit (a page file of one size, or none: `platform::pagefile`)
    the daemon also reads the commit still free (`ullAvailPageFile`). It charges the launch against
    it: the dense part, the KV window, the projector, the draft head, the allowance, the pinned KV
    and a locked table, a fixed 2400 MiB for the engine's host process (measured on Strata 0.1.57
    with three models: the engine's private commit stood 2.42 to 2.44 GiB above the sum without
    it).
  - Plus under the arena every expert and the experts the card's cache holds besides, or under
    `--mmap-experts` only the experts the card holds (WDDM charges card allocations to the commit
    as well). A launch past the free commit keeps the verdict RAM and VRAM give it and carries
    `commit_tight` (below). A page file Windows manages grows by itself, so it, a setting that
    cannot be read and a host that reports none (Linux) leave the rule as it is.
  - The projector of these rows is read by the flag the engine's artifact table declares it under
    (`--mmproj`, which the Strata adapter writes for a `--vision` launch from the row's `mmproj`).
    Strata names no knob field for it, and an engine whose artifact table names no projector —
    PolyStrata among them — has none.
  - **A Strata launch that decodes one request at a time holds none of it on the card**: the
    engine starts its reader with the first picture, stops it after 120 s without one and runs it
    on the processor when the card has no room. Measured on 0.1.59 with the card full: a picture
    read, the card's memory the same before and after, the text speed within the run-to-run
    spread. So such a row's `projector_mib` is `0` and its verdict does not count the file. With
    `--batch` (`--slots`) of two or more the reader stays on the card and counts as above
    (`launch::projector::stands_on_card`). llama.cpp's projector stands on the card.
- **Share** — vLLM. The engine takes a share of the whole card, `--gpu-memory-utilization` of it
  (0.9 when the row states none; the dashed and the underscore spelling are the same option), and
  its weights, cache, allowance and projector have to live inside that share.
  - `--cpu-offload-gb` is the part of the weights the launch keeps in system memory, which vLLM
    does not use by default.
  - The weights are the files of the **one** weight format the directory holds (safetensors,
    `.bin`, `.pt`, `.pth`): a directory with two formats has no weights figure.
  - The cache is sized from the model's own dimensions, which a directory artifact states in its
    `config.json` (`num_hidden_layers`, the attention and key/value heads, `head_dim`, read as a
    GGUF header would be; a sliding window is not read, so every layer caches the whole context).
  - A folder whose `config.json` states too little has no cache (`kv_mib: null`), and the rule says
    only what the weights, the allowance and the projector prove (a floor past the share is
    `does_not_fit`).
- **Stream** — FreeToken. `--gpu` is a device **index**, not a statement about memory (the
  adapter adds it from the host's `gpu` setting; a row without it runs on the first card).
  - A row that states none of the knobs that move weights off the card or size a cache on it
    (`--moe-strategy`, `--moe-cache-size`, `--memory-ratio`, `--ple-backend`) stands on its card
    and is judged by the **Resident** rule.
  - A row that states any of those knobs and a row that carries `--device` (in no knob table,
    adapter or document of this repository) are `unknown`: no source says by how much the offload
    moves the weights.
  - For Qwen4-35B-A3B and compatible GGUF derivatives, a complete PLE tensor table can be priced
    when the other placement knobs are unset. The default `disk` reads table rows from storage.
    With `pinned` the split counts the table in host RAM.
  - The cache of a FreeToken row is sized from the dimensions its folder's `config.json` states,
    as a vLLM row's is, and by the estimate's calibration where it states too little, as the
    estimate of every engine is where the file says nothing.

A row the daemon judges is not a row the OOM preflight judges; the two are held apart on purpose,
and the paragraph after the table says where they differ and why.

| Field | Meaning |
| --- | --- |
| `verdict` | The verdict the row's rule answers for the launch, per rule: `gpu`, `system_memory`, `does_not_fit` or `unknown`. Detail below. |
| `commit_tight` | Optional: `needs_mib` and `free_mib` of a placed Pack row that is short of Windows commit alone (above); the verdict is not changed by it. |
| `reserve_short` | Optional: `stated_mib` and `floor_mib` of a placed Pack row (`gpu` or `system_memory`) whose `--vram-reserve-mib` is below the floor the setup writes for the card, the larger of 1024 MiB and a sixteenth of it; the verdict is not changed by it. Absent where the row states no reserve, the card's size is unread, or the row does not fit. |
| `split` | The parts of the launch, in MiB, where its rule places them — `weights_gpu_mib`, `weights_ram_mib`, `kv_mib`, `projector_mib`, `overhead_mib` — or `null` for a row the daemon has nothing to place. Detail below. |

Detail of the `verdict` and `split` cells, one bullet per row:

- **`verdict`**:
  - **Resident** (llama.cpp, NInfer, a FreeToken row that stands on its card): `gpu` — the launch
    keeps its weights on the card, and its estimate stands within the device memory a restart of the
    row will have.
  - **Resident**: `system_memory` — the launch keeps part of its weights in system memory
    (`offloads_weights`, or the engine's own fit has to move layers there, above), and they are
    within the card and the host memory together, with the cache and the engine's allowance within
    the card's budget.
  - **Resident**: `does_not_fit` — the estimate is past the card's budget, or the weights are past
    the card and the host memory together.
  - **Pack** (Strata, PolyStrata): `gpu` — the card holds the whole launch, the dense part, the
    resident KV window, the reserve, the projector, the draft head and the allowance **and** every
    routed expert (and the RAM the engine locks is within the host).
  - **Pack**: `system_memory` — the parts the card must hold fit it, and the experts the card's
    cache cannot hold stand in system memory that holds them (under the resident arena, the default,
    every expert plus the locked RAM within the host's memory less 4 GiB, which a `gpu` row under
    the arena needs as well. Under `--mmap-experts`, `--resident-experts` and on PolyStrata, no gate
    beyond the locked RAM).
  - **Pack**: `does_not_fit` — the card's part is past the card, the locked RAM is past the host, or
    the arena does not fit.
  - **Share** (vLLM): `gpu` — the weights, the cache, the allowance and the projector live inside
    the share of the card the row asked for, and that share is within the memory the launch will
    have.
  - **Share**: `system_memory` — the same, once `--cpu-offload-gb` of the weights stands in system
    memory which holds it.
  - **Share**: `does_not_fit` — the launch is past its share, the share is larger than the memory
    the launch will have by more than the allowance (a smaller shortfall, the desktop's own few
    hundred MiB, is judged inside the share), the row states no offload, or the host cannot hold the
    one it states.
  - **Stream** (FreeToken): a row that stands on its card is judged as a **Resident** launch,
    `does_not_fit` by the block rule on its weights (its cache is unstated) and `unknown` otherwise.
  - **`unknown`** — not enough is known to say, which is what a daemon answers before it has read
    the card.
  - For a model with no artifact on disk, for a file under 1 MiB, for a placement flag the plan does
    not state (Strata's `--expert-cache`, the reserve of Strata (PolyStrata's unstated reserve is
    judged as the most the engine leaves by default, 1024 MiB); an unstated `--kv-resident` is the
    engine's default `0` and streams nothing).
  - For a FreeToken row that moves weights (`--moe-strategy`, `--moe-cache-size`, `--memory-ratio`,
    `--ple-backend`) or carries `--device`.
  - For an `--expert-cache` that states a **count** of experts (the daemon has no figure for the
    bytes of N experts of this model).
  - For a cache the estimate cannot size (a cache type the engine's table does not name — vLLM's
    `--kv-cache-dtype` — and a directory artifact whose `config.json` does not state the layers and
    heads).
  - For a model file the daemon could not weigh whole (a quantisation type the GGUF table leaves
    out, a shard that does not parse, `<arch>.expert_count` experts the file does not hold, a row
    that names a ready-made pack's tables `--ple-file` / `--embd-file` or PolyStrata's
    `--draft-model`, a per-layer table on an engine without `--ple-io`).
  - For a vLLM directory with two weight formats, a model spread over several cards
    (`--tensor-parallel-size` or `--pipeline-parallel-size` above one) or an offload that is no
    whole GiB.
  - For a draft head whose files are not there (or whose `--mtp` is a relative path), for a launch
    that loads a projector whose file is not there, and for a host memory figure the rule needs.
  - A model that runs whose holding the host did not report (the board names its process and lists
    no memory for it, as `nvidia-smi` under WDDM does on every Windows PC) is counted as holding at
    most the card's use less the screen reserve (a sixteenth of the card, at least 1 GiB).
  - That is the share the desktop and the other programs are counted with: the rows are judged
    against the card less that share, so no row, the running one least, is `unknown` because a model
    runs. It is an upper bound: a program that holds more than the share while a model runs is not
    seen.
  - The verdict refuses nothing: `POST /switch` asks the preflight of its own, measuring the machine
    again for the launch it is about to make.
- **`split`**:
  - **Resident**: the GPU weights, KV, projector and overhead add up to `vram_estimate_mib`.
  - For Qwen4, llama.cpp maps the GGUF input lookup table on the CPU. NInfer can place the
    recognised PLE outside VRAM when its launch selects auto, host or disk placement. Its size then
    appears in `weights_ram_mib` as a host-side estimate and still counts toward the combined memory
    check. The card's share of a launch that offloads (or that the engine's own fit completes in
    system memory) is no figure the daemon has, so its `weights_gpu_mib` is `null` and its
    `weights_ram_mib` is the size of the weights on disk.
  - **Pack**: `weights_gpu_mib` is the dense part of the model file **plus the share of the routed
    experts the card's cache holds** (all of them on a `gpu` row), placed on the card **emptied less
    its screen reserve** (1 GiB or a sixteenth of the card) and not on what is free now.
  - So the parts are one figure whichever model runs and whatever other programs hold — the figure
    the recommendation offers the row with; the verdict is judged on the card as it is.
  - `weights_ram_mib` the experts the cache does not hold (and the per-layer table under `--ple-io
    ram`, and **the KV cache the engine pins in system memory while it streams a `--kv-resident`
    window: the whole cache of the context, 12 GiB at a million tokens of a Strata model at
    `int8`**).
  - **plus the engine's own host part** (Strata 2400 MiB, Edge0 4800 MiB: the figure the
    recommendation offers the model with). One meaning for the two columns on every rule, what the
    card holds and what system memory holds. The per-layer table under `--ple-io direct` and `mmap`
    is in neither.
  - `kv_mib` is the **resident window** of the cache and not the whole context (on PolyStrata, which
    names no window, the whole cache; the pinned copy of a streamed cache is in `weights_ram_mib`),
    `projector_mib` the projector of the launch, and `overhead_mib` the engine's allowance **plus**
    `--vram-reserve-mib` **plus** the draft head.
  - `vram_estimate_mib` stays `null` for these rows, because the card's share of the experts is no
    figure the daemon has.
  - **Share**: `weights_gpu_mib` is the weights beside the offload, `weights_ram_mib` the
    `--cpu-offload-gb` of them in system memory (0 when the row states none).
  - `kv_mib` the cache of the launch's footprint over the dimensions the folder's `config.json`
    states (`null` where it states too little), `projector_mib` the projector, `overhead_mib` the
    allowance.
  - `vram_estimate_mib` stays `null`, the estimate counting the resident weights of an engine that
    does not place them that way.
  - **Stream**: a row on its card has the **Resident** parts, its `kv_mib` the cache over the
    dimensions of the folder's `config.json`, else the calibration's.
  - `kv_mib` is the cache sized from the model file at the types the launch states (above), `null`
    when it cannot be sized.
  - `projector_mib` is `0` for a launch that names no projector, `null` when the launch loads one
    whose file is not there — a part the row cannot weigh, which leaves the verdict `unknown`.

**The fit judges rows the OOM preflight does not judge, and that is the rule.** The preflight
judges one shape: a launch of an engine whose whole weight file stands on the card
(`weights_in_vram`), which keeps them there. For a Strata, PolyStrata, vLLM or FreeToken launch it
answers "not judged" on **every** machine, and `POST /switch` goes ahead without a word; the same
is true of a launch that offloads part of its weights.

The row's verdict is not "not judged": `launcher::fit` asks the engine's rule, which reads the
placement the plan states — the dense part and the experts of a Strata launch, the share of the
card a vLLM row asked for, the `--gpu` and the knobs of a FreeToken row.

The two are kept apart because they answer different questions to different callers: the verdict
is **information for a card** (the Models page draws it, and it refuses nothing), the preflight is
a **gate on a launch** (it measures the machine again for the launch it is about to make, and only
it can block a switch). A row the fit judges and the preflight does not is therefore not a
contradiction, and no rule here moves the preflight's gates: its `Unknown` answer is what keeps a
100 GiB Strata launch, which runs on a 92 GiB host, from being refused by the size of its file.

`launcher::fit_tests::the_preflight_judges_no_new_engine_launch_and_the_fit_judges_it_on_every_machine`
pins the divergence on every machine of the parity matrix, and
`launcher::fit_tests::a_resident_row_is_judged_as_the_preflight_judges_its_launch` pins the
agreement for the engines the preflight judges.

### The machine of the list

`fit_machine` is the card the list's verdicts were judged against. It stands once per list: the
figures move with every MiB of free memory, and a row that repeated them would change on every
publish. `GET /models` carries it as `models.fit_machine`. `GET /dashboard` carries it a second
time, as the top-level `fit_machine` beside `gpu`. That copy is the one to read: the list inside
`models` is held back from a client that names its revision (`models_rev`, answered
`{"unchanged": true}`), and the `models.fit_machine` of a list a client holds describes the
publish that last changed the list, which can be many minutes old.

The top-level object is the card of the publish that answered, judged by the same board sample as
the `gpu` part beside it, so a client that draws the bar of a row against the budget reads that
budget and states no free-memory arithmetic of its own. The dashboard's copy is additive: a client
that reads the card inside `models` keeps working, and an older daemon has no `fit_machine` part,
which a client reads as "the daemon did not judge" and answers `unknown` for every row.

The host's free commit is a figure of the same judging, and it stands in no object. A placed Pack
row (`gpu` or `system_memory`) whose launch charges more commit than the host has free carries
`fit.commit_tight`, `{"needs_mib": N, "free_mib": M}`, beside its unchanged verdict: the page file
has a fixed size and Windows cannot enlarge it. The field is absent on every other row, on a host
whose page file Windows manages or whose setting cannot be read, on a host that reports no commit
(Linux), where the commit suffices and where RAM or VRAM already make the row `does_not_fit`.

A client words it as the pair caution `commit_tight` is worded, in whole GB, the need rounded up
and the free part rounded down. The revision counts the free part in the same whole GiB, rounded
down: the host's free commit moves with every allocation, and a revision that followed it to the
MiB would send the whole list at every poll of a Windows host with a tight row. A client that
holds the list therefore reads a `free_mib` that is up to 1 GiB older than the host's, and never
one that words differently.

A placed Pack row that states a `--vram-reserve-mib` below the floor the setup writes for the card (the
larger of 1024 MiB and a sixteenth of it) carries `fit.reserve_short`, `{"stated_mib": N, "floor_mib": M}`,
beside its unchanged verdict. Nothing is refused or raised: the engine uses the stated value, and a card
with no screen on it needs none. Absent where the row states no reserve or the card's size is unread.

| Field | Meaning |
| --- | --- |
| `gpu_budget_mib` | The device memory a launch will have: what is free on the card, plus what the model that runs now holds on it, capped at the card. Detail below. |
| `gpu_total_mib` | The whole card, `null` when the board was not read. |
| `gpu_held_by_model_mib` | The device memory the model that runs now holds, which the budget counts as free. It is `null` for a card with no model on it and for a model whose holding the host did not report (the bound the budget counts for it is not the model's own figure): the two are not told apart here, and `GET /status` names the model that runs. |

Detail of the `gpu_budget_mib` cell:

- **`gpu_budget_mib`**:
  - A restart of the row gives that memory back, which is the reading the desktop's profile preview
    judges its rail with.
  - `null` when the board was not read.
  - When a model runs whose holding the host did not report (the board names its process and lists
    no memory for it, as on Windows), its holding is at most the card's use less the screen
    reserve, and the budget is then the card less that reserve. On Windows while a model runs, an
    upper bound, in which other programs count with the reserve's share only.
  - The window's preview reads the same board off the dashboard and judges by the same rule.

The host's system memory is what the offload's rule judges beside the card, and is not published: a
client that words how far past the memory a launch is reads the machine's capacity where it already
reads it. The objects are new: a row of a daemon that does not write `fit`, and a row or a list of
the supervisor's own cached listing, read as `null`. A client does not judge such a row itself: the
verdict is the daemon's, so it says that the fit is not known and keeps the size of the weights it
was served.

## Model rows and parallel slots

Each row of `GET /models` states how the entry's launch uses parallel slots, so
a client that fans work out over one server does not have to guess from
`context`. llama.cpp, for example, divides `-c` evenly across its slots, which
leaves each worker far less than the total.

| Field | Meaning |
| --- | --- |
| `parallel_slots` | Requests the server runs at once, as the launch arguments state them. `null` when the launch states no positive count; the server then picks its own default. |
| `slot_context` | Tokens one slot can count on. `null` when it cannot be derived. |
| `effective_slots` | Requests the server will run at once: the explicit count, else the engine's own default when declared (llama.cpp: 4, NInfer: 1, FreeToken: 4). vLLM's `--max-num-seqs` and FreeToken's `--max-running-requests` are read here. Both engines have `parallel_slots: null`. vLLM, Strata and PolyStrata publish `effective_slots: null` when no count is stated. A client reads a daemon without this field as `null`. |
| `slot_policy` | How the context is shared between those slots: `split_evenly`, `shared_pool` or `replicated`, else `null` for an engine that does not divide its context. Detail below |

Detail of the `slot_policy` cell:

- `split_evenly`: each slot gets its share and no more.
- `shared_pool`: one pool serves every slot.
- `replicated`: every slot gets the whole context, so the memory grows with the
  count: Strata and PolyStrata, for a launch that states a count.
- llama.cpp is `shared_pool` with `--kv-unified`, and always when the launch
  states no positive count (an absent `-np`, or `-1`, is auto, which sets a
  unified KV cache whatever `--no-kv-unified` says); with a count stated and no
  unified switch it is `split_evenly`.
- NInfer is always `shared_pool`.
- The field is new; a client reads a daemon without it as `null`.

Strata Inkling launches serve text and publish `vision: false`.

How each backend states and divides them:

- **llama.cpp**: `--parallel`/`-np` sets `parallel_slots`. `slot_context` is
  `context / parallel_slots`. One slot gets the whole `context`, pooled KV or
  not. `slot_context` is `null` for several slots with `--kv-unified` (the last
  of `--kv-unified`/`--no-kv-unified` wins), because the slots then share the
  total, and when the division leaves no token.
- **NInfer**: `--max-concurrency` sets `parallel_slots`. The lanes share one KV
  pool. The current Linux build specifies its pool with `--context-capacity` in bytes or
  `auto`. Its token capacity depends on the model and deployment, so `slot_context` is
  `null`. Older builds specify `--kv-capacity` tokens (without it, a pool as large as the per-request
  limit). `slot_context` is the pool divided by the lanes, capped at the
  per-request limit, `--max-context` else `context`. That holds for one lane as
  well: it gets `min(pool, limit)`, which is below `context` when the pool is
  smaller. `slot_context` is `null` when `--kv-capacity` or `--max-context` is
  stated but is not a positive number (`--kv-capacity auto` sizes the pool from
  free VRAM at start), and when the share is zero tokens.
- **Strata and PolyStrata**: `--batch`/`--slots` set `parallel_slots`, from 0 to 8 (`--batch 0`
  and `--batch 1` are one slot). Every slot gets the whole `context`, so `slot_context` is the
  row's `context` for any stated count and `slot_policy` is `replicated`; the memory grows with the
  count. `effective_slots` is the stated count. A launch that states no count publishes `null` for
  all four: the engine's own default is not declared.
- **Basalt**: `--max-running` (current) or `--parallel` (older releases) sets the slot count,
  which defaults to one. From 0.6 onward, `--max-context` is the ceiling of one request,
  including with several simultaneous requests. With `--no-kv-pool`, or `--kv-pool full`
  on 0.8 and later, slots are `replicated`. With `--kv-pool` (or `--kv-pool on` and a token
  floor on 0.8 and later) the pack decides whether the KV pool is shared, so the plan leaves
  the policy and the guaranteed share of multiple slots unknown. On an older server, two slots
  divide the aggregate evenly unless `--slot-full-context` is set.
- **vLLM, FreeToken**: the count is published as `effective_slots`. `parallel_slots` and
  `slot_context` are `null`.

`slot_context` is `null` whenever `parallel_slots` is. `effective_slots` and `slot_policy` do not
follow it: a llama.cpp launch without `-np` has `parallel_slots` `null` and `effective_slots` 4.
Only the stated count decides what the prompt-cache and worker-pool rules see; they are unchanged.

Both fields describe the catalog entry launched with the default preset. They
read the argument list only: an environment variable the backend also honours
(llama.cpp's `LLAMA_ARG_*`) is not consulted, so a setting made there reads as
not explicit. A catalog entry whose `preferred_roles` contains `swarm` is a
worker pool; `doctor` holds it to the rules in
[configuration](configuration.md#worker-pools). The public inference port states
the same ability as a derived key, `worker_pool`, and it is **both** facts, never
one: the entry tagged `swarm`, **and** a stated count of at least two slots. The
rows the port marks are therefore the rows `doctor` holds to the pool rules.
`swarm` keeps its spelling in the catalog: it is no key, no value and no word of
the port's answer (see [the gateway's own model list](#the-gateways-own-model-list)).

## Lifecycle mutations

```bash
curl --unix-socket "$(ib print-env | sed -n 's/^SOCKET=//p')" \
  -H 'Content-Type: application/json' \
  -d '{"model":"example-gguf","preset":"balanced","port":8081}' \
  http://localhost/switch
```

`POST /switch` reads only `model`, optional `preset`, optional `port`, and
optional `override` (see [Memory preflight](#memory-preflight)). Extra fields
are ignored; they cannot supply server arguments. Put launch flags in the
catalog. A successful response includes `requested_model`, `active_model`, and
`fallback_cause`. It also carries a `preflight` line when the memory preflight had something
to say, beside the typed `preflight_facts` object of the same finding. `POST /switch` and `POST /start` also
remember the loaded model for the next daemon start. A remembered-model file that
cannot be written does not fail the request, it is recorded as a
`last_model_write_failed` event.

| Route | Effect |
| --- | --- |
| `POST /start` | Start last/default selection if needed |
| `POST /unload` | Stop owned model resources without fallback and park a cold start for the next inference request. A mark beside the last-model file suppresses eager resume at idle daemon startup. |
| `POST /model-loading` | Set the loading pause. Send `{"paused":true}` to pause or `{"paused":false}` to allow loads again. With `"unload":true` beside `"paused":true` the model that runs is unloaded as `POST /unload` does it; the window and the tray send that. Returns `200 {"ok":true}`. |
| `POST /stop` / `POST /fallback` | Select configured fallback |
| `POST /restart` | Restart current selection |
| `POST /restart-if-current` | After saving a model, restart its current process with the saved settings, retaining its preset and port. Send its exact catalog key as `{"model":"example"}`. A stopped or sleeping model, a different active model, or a launch replaced during the check yields `200 {"ok":true,"restarted":false}`. A restart returns the normal switch outcome. Optional `"override":true` applies only to the memory preflight and still requires the same active model. |
| `POST /shutdown` | Shut down supervisor and backends |
| `POST /energy/tariff` | Set or clear the electricity price; answered without the lifecycle worker, see [Energy history and tariff](#energy-history-and-tariff) |
| `POST /gateway/token` | No body. The public inference port takes up the bearer token the OS keyring holds now. Detail below |

The loading pause applies to new starts, wakes and switches for the lifetime of the background
service. It leaves loaded models available to serve and allows unloads. A request that needs a
load receives `503 model_loading_paused` on the public port with no `Retry-After`. The first such
request, and then at most one in five minutes, is recorded as a `gateway_loading_paused` event and
stated in `GET /status` as `refused_load`: a `number` that moves with each one, and the `client`,
the program's own `User-Agent` cut short (`null` when it sends none). The window and the tray notify
the owner when the number moves. The key is absent while nothing was turned away, and ends with the
pause.
A context probe in progress causes a pause request to return 409.

Detail of the `POST /gateway/token` cell:

- The window's "Generate new" stores one first; from the next request on the new
  value is the only one accepted and the old one is refused.
- Answered without the lifecycle worker; the reply is `{"ok":true,"auth":"token"}`
  and never carries the value.
- 409 for a port in `gateway_auth = "off"` mode, 503 when no public port is bound
  or the keyring could not be read — then the port keeps the token it holds

Success after spawn is not inference readiness. Poll `/status` until
`startup.state` is `ready`. A request timeout also does not cancel an accepted
lifecycle command; inspect status before retrying it.

Errors use JSON of the form `{"ok":false,"error":"..."}`: 400 for invalid
requests, 404 for an unknown route or lease, 409 for lifecycle/port/configuration
conflicts, 502 for launch failures, 503 for shutdown or overload, and 500 for
I/O/internal failures. Invalid requests keep the running model. A failure after teardown can
start fallback; inspect the outcome instead of assuming the requested model is
active.

`POST /switch`, `/mode`, `/restart` and `/fallback` read the `@credential:` values of the
replacement's `env` before the running model stops. A credential that is missing, empty or
unreadable, or a keyring that does not answer within 10 seconds, answers `502` with an error that
names the credential. The running model keeps serving: no fallback starts. `POST /stop` stops
the model on purpose and then starts the fallback, which reads its credentials when it spawns; a
fallback whose credential cannot be read leaves nothing running and answers with that error.

A request that is refused for another reason reads no credential for it: a reserved lifecycle (a
context probe or a GPU lease holds the model, or the daemon is shutting down) answers `409` or `503`
before the keyring is asked. A request that does not resolve to a launch that can start (an
unknown model or preset, a missing program or file) answers `400`. A busy port or an unconfirmed
staged release (`409`) needs the lifecycle lock, which the keyring read happens before, so an
unreadable credential is reported first when both apply; either way the running model keeps serving.

A name that resolves to a row of `[models.archive]` is one of those `400`s, and it carries
`"error_code": "model_archived"` beside the words (`POST /switch`, `/start`, `/restart` and
`/fallback` — the same door every start goes through, and the same answer by the row's key, by an
alias of it, or by the file named in a body). The words name the row and say what to do
(`model KEY is archived: its card is kept and its data was deleted, so it starts nothing; unarchive
it once its file is there again`); the code is what a client branches on.

Nothing is stopped, started or unloaded for the refusal, and the model that serves keeps serving. The code is
**additive** like the others: a client that reads no `error_code` sees the reply it always saw, and
every other refusal of the same route stays as it was, with no code key at all.

A start that the loading pause refuses answers `409` with `"error_code": "model_loading_paused"`.

A start whose model folder lacks a file its engine needs (a PolyStrata `--tokenizer` folder without
`vocab.json`) carries `"error_code": "member_missing"` beside the same words, which name the file
and the engine's tool for the log; the window words the refusal in its own language from the code.

A start whose public port another program holds carries `"error_code": "port_in_use"` and the
`port` beside words that name the port and the remedy (`port 8083 is already used by another
program on this PC: choose another port in the settings (Expert, Gateway), or close the program
that uses it`) instead of the operating system's own line, which is in the system's language; the
window words it in its own language from the code and the port.

### Memory preflight

Before `POST /switch` stops the running model it checks the launch against the
memory of the machine, so that a model which cannot work is refused while the
old one still serves. The check applies to engines whose weights sit in VRAM
(llama.cpp and NInfer), for a launch whose:

- arguments do not keep part of the weights in system memory (for llama.cpp: no
  `--cpu-moe`, `-ncmoe` or `-ot`, and `-ngl 99` or `all`, or no layer count at
  all, which leaves the layers to the engine's own fit that fills the card
  first; the same rule as `offloads_weights` of `/models`);
- local weights file is at least 1 MiB.

Any other launch (Strata, PolyStrata, vLLM, FreeToken, a launch that offloads, a remote artifact) is not judged, and
the GPU is not even read for it, nor for a request the lifecycle refuses.

The estimate is `vram_estimate_mib` of `/models`: the weights, 2048 MiB, the KV cache of the
launch **at the types its plan caches at, over the dimensions of the model file** (a context
divided among slots counts once, a shared pool counts at its size), and the vision projector its
card holds.

The check is judged over the files at once (`LaunchPlan::judgeable_artifacts`: the
weights the file reports, the `mmproj` the command names and the key/value table of the model
file, read outside the lock), so a launch that loads a projector onto the card is warned of with
the larger figure. A launch whose projector file is not there, or whose cache the estimate
cannot size, is **not judged**: an unknown part stops the estimate, and the switch goes ahead
without a word, as it does for a card the host cannot read. A missing projector file is also what
the launch check refuses first, before any memory is read.

A relative `--mmproj` path of a raw
argument is unknown too: the engine resolves it against its own working directory, which the
daemon does not know. A launch that caches its keys and values at q8_0 is warned of with 0.53125
of the cache an f16 launch of the same model and context needs.

It is held
against the VRAM the new model will have: what is free plus what the model that
is about to stop holds, so a switch between two large models does not warn
because the old one still occupies the card, and a switch to the running model
never warns more than a cold start would. If that held amount cannot be read
while a model runs, the free VRAM is unknown and there is no warning. The card
read is the first one (`nvidia-smi` row 0), as everywhere in the daemon. A
`[[settings.pre_start_hooks]]` tenant that still holds the card when the check
runs is not counted as free. Three answers:

| Finding | Effect |
| --- | --- |
| The estimate exceeds the VRAM the model will have, and the weights alone fit the VRAM and RAM together (a launch that leaves the layer count to llama.cpp's fit, which completes in system memory, is not warned: the row's `system_memory` is its word) | The switch goes ahead. The reply carries `"preflight": "model KEY may not fit: ..."` and the same finding as the typed `"preflight_facts"` object, and a `preflight_warning` event (`warn`) is recorded, with the sentence as its `message` and the same object as its `preflight_facts`. |
| The weights alone exceed the whole VRAM and the whole RAM of the machine together (totals, not what is free: a busy host never blocks) | `409` with `"error_code": "preflight_blocked"` and the `"preflight_facts"` object of the check, nothing stops: `model KEY cannot fit: ...; send "override": true (ib switch --override) to start it anyway`. |
| It fits, the engine or launch is not judged, or the host did not report a figure (no `nvidia-smi`, no RAM reading) | No `preflight` key, no `preflight_facts` key, no event. Unknown memory never refuses a switch. |

The figures of the finding ride beside its words, on both replies and on the warning's own event,
under one key:

```json
{"model":"example-gguf","estimate_mib":45000,"available_mib":32000,
 "weights_mib":40000,"vram_total_mib":32768,"ram_total_mib":65536,
 "engine_holds_mib":24000}
```

| Key | What it is |
| --- | --- |
| `model` | the catalog key of the launch the finding is about: the one the sentence names |
| `estimate_mib` | what the launch is estimated to need of the card (a warning states one; a block rests on the totals and computes no estimate) |
| `available_mib` | the device memory the new model will have once the running one let go |
| `weights_mib` | the size on disk of the weights the launch loads |
| `vram_total_mib` | the whole card the launch is judged against |
| `ram_total_mib` | the whole system memory of the host; a block's machine is the sum of the two totals |
| `engine_holds_mib` | the device memory the model that is about to stop holds, counted as free for the new one. Detail below |

Detail of the `engine_holds_mib` cell:

- Absent in two situations the object does **not** tell apart: a cold start, where
  nothing runs and there is nothing to free, and a process whose holding the host
  could not read, where the free VRAM is unknown too. A client that needs to know
  which of the two it is asks `GET /status`: its `model` and `pid` say whether a
  model runs

Every figure is the host's reading, and one it did not report is absent from the
object, never a zero. The object names no path, no command line and no advice:
those stay in the sentence, which is byte for byte what it was before the object
was added.

Each check answers with the object of its own measuring: the `409`
that refuses a launch carries the figures of the check that refused it, and the
`200` of the request that overrode it carries the **same keys** measured again. The override is a second request, and a second request reads the machine again,
so `available_mib`, `vram_total_mib` and `engine_holds_mib` can differ between
the two replies. What the two have in common is the finding itself: `model`, and
the `weights_mib` of the file on disk. A client that shows the state of the
machine shows the figures of the reply in hand, not a cached pair of them.
`preflight_facts` is the control socket's own, like the code: the
public inference port answers the same words beside `conflict` and no object.

The public inference port is judged the same way when a routed request makes it
switch. A client cannot override that judgment on the public port:
`x-inference-brain-override: preflight` on the request to the port is **ignored
until the token gains scopes**; the door is `"override": true` on
`POST /switch` (`ib switch --override`) on the control socket. The header is
stripped before the request reaches the backend, and no control key is read from,
added to, or left in the body: control never rides the body. A switch the check
refuses reaches the client of the port as the `409` above, in the same words
(it is the client's own decision coming back as guidance, and it names no local
path), beside the code `conflict`: the model that was serving keeps serving, and
the fence of that switch is handed back with the refusal.

`{"model":"example-gguf","override":true}` (`ib switch --override MODEL`) starts
a model the check refused. The reply then carries the line (ending `the request
overrode it`) and the event is recorded. `override` must be a boolean: anything
else, `null` included, answers `400` (`switch override must be a boolean`). Only
`POST /switch` is checked; `/start`, `/restart`, `/fallback` and `/stop` start
what the operator already chose.

The memory is read before the daemon's lock is
taken, but on the one lifecycle worker, so a slow `nvidia-smi` also delays the
mutations queued behind this request. The `409` carries the text above and
`"error_code": "preflight_blocked"`: a client branches on the code, and the words
are for people. The code is additive, and so is the `preflight_facts` object
beside it: a daemon that predates them answers the same words without them, and a
client reads that as an ordinary `409`. The code and the object are the control
socket's own: the public port keeps `conflict` beside the same words. A client
that retries every `409` as "busy" will retry this one.

The desktop window reaches this route through the product service
(`ControlAction::StartModel`, a product job), not as a raw request. A start the
preflight refuses ends as a **failed** job whose `error` and `message` are the
sentence above, unchanged, and whose `result` is the `409` body as the daemon
wrote it (`ok`, `error`, `error_code`, `preflight_facts`), which the window draws
as figures.

The product reads the body once with the daemon's own reader of refusals and keeps it only when it names `preflight_blocked` **and** carries a
readable `preflight_facts` object; a `409` of another code, one without figures
(a daemon that predates them), and every other refusal stay words alone, with no
`result`, exactly as before. A start that went ahead is a succeeded job whose
`result` is the `200` body, `preflight` and `preflight_facts` included.

The window's "Start anyway" is `override: true` on the same action
(`{"action":"start_model","model":"KEY","preset":"balanced","port":null,"override":true}`;
absent is `false`); the product writes it into the `/switch` body as
`"override": true` and writes no `override` key otherwise, so it lifts the memory
preflight and nothing else: a GPU lease, a busy port, an unknown model or a
missing program still refuse the request. The daemon records the start that
overrode a block as the `preflight_warning` event (`warn`) whose message ends
`the request overrode it`, and whose `preflight_facts` are the figures of that
same check, which the Activity screen lists.

The reply keys are additive: a client that ignores `preflight`,
`preflight_facts` or `error_code` sees the reply it always saw, and no key that
was there changed its type. The `preflight_facts` key of the `preflight_warning`
**event** is additive the same way: no other kind of event writes it, so the
events document of a log with no warning is byte for byte what it was, and an
older daemon's warning carries its sentence alone. A reader that draws figures
answers that with the words, as it does for a reply without them.

A client that wants the situation as numbers reads the
object when the reply carries one, and the two figures the sentence states when it
does not; the terminal dashboard does exactly that, and keeps its reading of the
words for one release, until no daemon answers without the object. As before,
`/switch` returns once the replacement is spawned, not once it serves.

### Conditional unload

`POST /unload-if-current` unloads the model only while it is still the one the
caller expects, so a client that took over the GPU for its own work cannot stop
a model another client loaded in the meantime. Read the expected values from
`GET /status` (`model`, `pid`, `pid_start_time`, `process_generation`).

```json
{"expected_model":"example-gguf","expected_pid":4242,"expected_pid_start_time":1893499200,"expected_generation":3}
```

The body is strict: unknown fields are rejected, and `expected_pid` must be
present, as an integer or `null`.

- `expected_model` is a non-empty model key of at most 512 bytes.
- A running process needs a positive `expected_pid` and a positive
  `expected_pid_start_time`. `expected_generation` is optional and positive.
- `expected_pid: null` expects no running process: the model is already
  unloaded or asleep and `expected_model` names the selection remembered for
  resume. It cannot carry a start time or a generation.

Success is `{"ok":true,"unloaded_model":...,"freed_mib":...}`. When nothing is
loaded and nothing is remembered for resume, the call changes nothing and
`unloaded_model` is `null`. An unload that happens holds the model stopped until an
explicit start, including after an idle daemon restart. This lets a caller use the
released GPU without inference waking the model in between.

A refusal carries an `error_code` next to `error`:
`invalid_request` (400); `lifecycle_conflict`, `identity_mismatch`,
`approval_active`, `resume_pending`, `transition_busy`, `inference_busy` or
`activity_unknown` (409); `unload_failed` (the status of the failure itself).

`transition_busy` is a lifecycle step in flight: a `Loading`, `Saving`, `Waking`,
`Leased` or `Shutdown` phase, and the standing fence of a routed switch on the
public inference port — a teardown that captured that fence would
write it back over an endpoint with no leader. The fence reaches this answer only
once the endpoint is quiet: while a routed switch drains it, requests run or wait,
and the unload is refused `inference_busy` first, or `activity_unknown` when the
gate cannot name what ran.
`invalid_request` and the 409 codes refuse before anything changes.

After
`unload_failed` the unload had begun: it may have cancelled a GPU-lease reload
that was pending, and the backend may be stopped or half stopped. Read
`GET /status` before acting. If the same process is still running, the daemon
reopens inference admission and the hibernation state returns to what it was.

## GPU leases

| Route | JSON body | Meaning |
| --- | --- | --- |
| `POST /lease` | `{"holder":"local-job","pid":1234,"reason":"temporary GPU work"}` | Acquire a lease after unload/release |
| `POST /lease/release` | `{"lease_id":"returned-id"}` | Release one lease; unknown IDs return 404 |
| `POST /lease/revoke` | None | Owner override: end every lease and initiate resume |

Use the actual holder PID. The grant includes `lease_id` and `freed_mib`, the device memory the model held (the model and everything it started, as `GET /gpu` counts it) when it was stopped.
Multiple holders can coexist; the model resumes after the last lease ends and
the GPU is available. See [operation](operation.md) for resume behavior. While leases run,
`status.lease.restores` names that model — the one the first lease unloaded — and is absent when
the leases began with no model loaded, in which case nothing loads again by itself;
`status.lease.resume` is the reload that waits for the card after the last lease ended.

The holder PID is the borrower's **coordinator**, and it must outlive everything the borrower
runs: what holds the card's memory is usually its children (an engine behind a launcher, a speech
process), not the coordinator, which may hold none. So the `processes` list of the `gpu` body of
`GET /gpu` and `GET /dashboard` (an NVML board only, and not on Windows, whose driver names no memory per process) marks each process with **`lease_holder`**,
the `holder` name of the lease, when the process is that lease's PID or one of its descendants.

The daemon follows the parent each process names, at most 32 hops, to the nearest PID a current
lease was taken under, and stops at PID 1. A process whose chain cannot be read, that ends at
`init` (a child whose parent died), that loops or that is longer than the bound belongs to no
holder, and nothing is attributed by a likeness of names.

The key is absent for every other process and for the model's own processes (`is_model: true`),
and the whole list is without it while no lease is held; a client that sums `used_mib` over one
`lease_holder` has that borrower's loan. A holder whose process is gone, or is no longer the
process that took the lease (its PID was reused), owns nothing. The attribution is made again for
every answer, like the model's own.

## Hibernation policy

`POST /hibernation` accepts a policy object:

```json
{
  "enabled": true,
  "idle_minutes": 10,
  "max_contexts": 4,
  "max_cache_bytes": 68719476736,
  "unsupported_backend": "unload"
}
```

The desktop window sends this route through a typed control action that
carries the fields it changes and keeps the rest as `GET /hibernation`
reports them ([operation](operation.md#hibernation-policy-from-the-window)); a raw
`POST /hibernation` is not part of what the window may send.

`unsupported_backend` can be `"unload"` or `"keep_loaded"`. Read
[hibernation](hibernation.md) before enabling it: the native archive requires
private persistent storage and a compatible exporter. Preferences are
machine-local and do not change the shared model catalog.

## Energy history and tariff

The daemon keeps an energy ledger: the energy of the CPU package and of the GPU board, sampled once
a second **while the daemon runs**, whether a model is loaded, asleep or the card is lent. It also
owns the electricity price, as a timeline, so that a cost is the energy times the price that was in
force when it was used. The terminal and the window read the same figures from the routes below and
compute none. Nothing here reads a client's files.

**What is measured.** The CPU package: the RAPL counter, or the hwmon driver's power integrated each
second (`sources.cpu` is `rapl` or `hwmon`). The GPU board: the NVML energy counter (`counter`), or
its power read once a second and multiplied by the time (`power`, "worked out from power readings").
Every program counts: it is the whole package and the whole board.

**Not measured:** memory, disks, fans, the power supply and the screen (the total is the package
plus the board, not the PC), any time the daemon did not run, and any moment a sensor could not be
read. Such time is a gap (`null` figures), never zero and never filled in. A part this PC has no
sensor for is `null` throughout.

**Estimated:** every cost (energy times the person's price; no base fee, no time-of-day rates) and
the per-model split (who had the machine, not whose process used the energy). Energy is not an
estimate. Two accounts on one PC each run a daemon and each records the same hardware.

**Who had the machine.** Each second belongs to one owner: `model` (the catalog key of the primary
model while its process runs; the approval sidecar counts with it), `lent` (a GPU lease is held) or
`none` (no model process runs, or the model is asleep).

**Retention.** The last two hours are kept at ten seconds in memory only. Minute rows are written to
one file per UTC day, `<log dir>/telemetry/energy/<year>/<YYYY-MM-DD>.json`, and kept for 35 days; a
day older than that is rewritten once at one hour per row (the sums do not change) and kept for ten
years. Today's file is written every minute when it changed, at the day roll and when the daemon
stops, so a crash loses at most a minute; a write that failed is retried every minute. A tick in
which no sensor measured anything (a PC with no RAPL, hwmon or NVML) makes no file to write.
`tariff.json` and the writer lock `energy.lock` stand beside the year directories.

**A clock set ahead deletes nothing.** The roll-up and the ten-year limit follow the date the clock
reads, so three rules keep a wrong clock from taking history with it:

- **A trusted clock.** The ledger drives them only when the clock reads at most 48 hours after the
  newest data it has: the end of the newest tick. For the first pass of a daemon that has recorded
  nothing yet, it is the end of the newest file found at start with 14 days of allowance for a PC
  that was off (with no data at all there is nothing to lose).
  - Otherwise the pass is skipped, no file is touched, and one `energy_clock_ahead` event says
    how far ahead the clock reads.
  - The newest data is **never learned from a clock that jumped**: at every sample the sampler
    compares the wall time that passed with the time since boot that passed, and more than ten
    minutes apart is a jump.
  - On Linux the time since boot is `CLOCK_BOOTTIME` and on Windows it is `GetTickCount64`; both
    count a suspend as the wall clock does, so on those a suspend is no jump.
  - On the remaining systems the daemon has no such clock, the monotonic clock stops in a
    suspend, and a suspend of more than ten minutes looks like a jump: it costs, at most, a
    skipped pass of retention and one `energy_clock_ahead` event.
  - Ticks recorded while the clock is jumped are kept, but they do not move the newest data.
  - The clock is trusted again when it comes back to the old timeline, or when it has stayed
    where it is for more than 48 hours of boot-clock time (the ledger then takes it as right
    from there).
- **A cap from real time.** Whatever the clock says, one run of the daemon rolls up and deletes
  no more files, of each kind, than whole days of the boot clock have passed since its first
  pass, plus one; its first pass may take 14 of each. Nothing is persisted for this. A wrong clock
  can therefore cost a day of history per day that really passed, not ten years in a second.
- **Files from the future.** A day file dated more than a day after the clock at start is kept
  where it is, is not counted as the newest data, is never rolled up or deleted, and is told once
  as an `energy_file_ahead` event (what a jump leaves behind); when real time reaches it, it is an
  ordinary file.

Only the files the rules name are touched: minute files more than 35 days old, hour files more than
ten years old, oldest first; each removal is told on the standard error.

A past day's file that cannot be used, or that has rows which failed their checks, is told once as
an `energy_history_damaged` event (at start — for a run that took the writer lock over, right
after the takeover — or when a query meets it); that time shows as not measured.

A second daemon on the same directory waits up to 2 seconds for the writer lock while the first is
still shutting down (a quick restart). If it is still held, it runs memory-only and says `locked`,
but it keeps the directory. At a later write, once the lock is free, it takes the directory over as
the writer:

- reading the open days back and merging only the rows strictly after the other daemon's newest
  on-disk row (so the time both measured is not counted twice);
- adopting the on-disk price (a price change is refused while locked);
- making the start audit and roll-up it skipped while locked.

From then on it says `writable`. A daemon without a log directory is memory-only too and keeps
today's rows and the last two hours.

### `GET /energy/history`

```text
GET /energy/history?from_ms=<u64>&to_ms=<u64>&step=<10s|1m|5m|1h|1d|1mo>
```

`[from_ms, to_ms)` are Unix milliseconds. Unknown keys are ignored; a missing key, a value that is
not a number of milliseconds (or past the year 9999), an unknown step or an empty range is a `400`
that says which. More than 2,000 buckets is a `400`.

`from_ms` is aligned **down** and `to_ms` **up** to the step, and both are returned aligned.

`10s`, `1m` and `5m` align to the epoch; `1h`, `1d` and `1mo` follow the daemon's **local** wall
clock, so a day with a clock change has 23 or 25 hours and 23 or 25 hourly buckets, and a month is
a calendar month.

The daemon serves the finest step its data has over the whole range, and the answer's `step` is the
step it served: `10s` with a `from_ms` older than two hours is served as `1m`, and `1m` or `5m` with a
`from_ms` before the minute files (35 days before today, UTC) as `1h`. Buckets start before now and
before `to_ms`: the one that holds now is the last, and a range in the future has none.

```json
{
  "from_ms": 1761951600000, "to_ms": 1762038000000, "step": "1h", "now_ms": 1762010000000,
  "sources": {"cpu": "hwmon", "gpu": "counter"},
  "currency": "EUR",
  "prices": [{"from_ms": 0, "per_kwh": 0.32}],
  "totals": {"cpu_wh": 812.4, "gpu_wh": 2140.9, "total_wh": 2953.3,
             "cpu_cost": 0.26, "gpu_cost": 0.685, "total_cost": 0.945,
             "cpu_mean_w": 47.8, "gpu_mean_w": 126.0, "total_mean_w": 173.8,
             "cpu_peak_w": 96.1, "gpu_peak_w": 402.0, "total_peak_w": 471.3,
             "recorded_s": 58400, "cpu_s": 58390, "gpu_s": 58400, "span_s": 58400},
  "buckets": [{"start_ms": 1761951600000, "end_ms": 1761955200000, "cpu_wh": 31.0, "...": "the keys of totals, without span_s"}],
  "owners": [
    {"kind": "model", "model": "example-27b", "name": "Example 27B", "cpu_wh": 500.1, "gpu_wh": 1700.2,
     "total_wh": 2200.3, "total_cost": 0.704, "recorded_s": 30000},
    {"kind": "none", "model": null, "name": null, "...": "..."},
    {"kind": "lent", "model": null, "name": null, "...": "..."}
  ]
}
```

- **Nulls, not zeros.** `sources.cpu` is `rapl`, `hwmon` or `null`; `sources.gpu` is `counter`,
  `power` or `null`. A part that was not measured in the range (`cpu_s` is 0) has `null` for its Wh,
  cost, mean and peak. A bucket with `recorded_s` 0 has `null` for every energy, cost and watt key.
- **Total** is the sum of the parts that are not `null` (`null` when both are).
  - `total_mean_w` is the sum of the parts' means (each is its Wh times 3600 over the seconds
    that part was measured).
  - `total_peak_w` is the highest sum of both parts at one second where both were measured, else
    the highest of the one part.
  - `recorded_s` is the time the sampler ran; `cpu_s` and `gpu_s` the time each part was measured.
  - `span_s` the range from the aligned `from_ms` to the aligned end or to now, whichever is
    first, so `recorded_s` never exceeds it.
- **Prices.** Without a tariff `currency` is `null`, `prices` is `[]` and every `*_cost` is `null`.
  With one, `prices` holds the steps that overlap the range, and each stored row (ten seconds, a
  minute or an hour) is priced at the price in force when it began, then summed: the error at a
  change is at most one minute, and older than 35 days one hour.
- **Owners** are sorted by `total_wh`, largest first, and left out when they recorded nothing in the
  range. `name` is the catalog's display name, the key when the catalog no longer has the model, and
  `null` for `none` and `lent`.
- Rounding: Wh to four decimals, cost to six, watts to one.

### `GET /energy/tariff` and `POST /energy/tariff`

```json
{"currency":"EUR","steps":[{"from_ms":0,"per_kwh":0.32}],"current":{"per_kwh":0.32,"since_ms":0},"revision":3}
```

Without a price: `{"currency":null,"steps":[],"current":null,"revision":N}`. `revision` grows on
every change of the timeline. The price lives in the daemon's `tariff.json`; the catalog has no price
key.

`POST /energy/tariff` takes one of two bodies, and refuses a key it does not know:

```json
{"per_kwh":0.32,"currency":"EUR","applies":"from_now","if_absent":false}
{"clear":true}
```

`currency` defaults to `EUR`, `applies` to `from_now` and `if_absent` to `false`. `per_kwh` is a number
from 0 to 10 and `currency` three letters. The rules:

- **The first price ever** covers the whole history, whatever `applies` says.
- `from_now` adds a step at this moment, so what was used before keeps its price; the same price as
  the one in force changes nothing. At most 256 steps.
- `whole_history` replaces the timeline with this one price.
- **One currency** per timeline: a different one needs `whole_history`.
- `if_absent` applies only when there is no tariff (the clients' one-time hand-over of an old
  preference); otherwise the answer is a `200` with `applied: false`.
- `clear` removes the whole timeline: no costs anywhere, the energy stays.

A `200` answers with the `GET /energy/tariff` document and `"applied": true|false`. A `400` is a body
that cannot be read or a value that is not a price or a currency, in the validator's words.

A `409` is `currency_needs_whole_history` or `tariff_full`. A `503` is `energy_locked` when the
ledger is not the writer (it settled for `locked`, so a price applied now would be lost at the
takeover; the change is refused until it is `writable`). And a `500` `tariff_not_saved` when the
file could not be written (the tariff in memory is then as it was: the file is written first and
the timeline swapped after).

The error body carries `"ok": false`, `"error"` (the words) and the stable word as `"error_code"`
and as `"code"`. The route is answered **without the lifecycle worker**, like `/shutdown` and
`/context-probe/cancel`, and a change shows in the dashboard and in every rate at once. An
unreadable or invalid `tariff.json` means no tariff, a published `energy.persistence.error` with
the code `tariff_unreadable`, and a line in the log; the next successful `POST` rewrites it.

### The dashboard's `energy` and the priced figures

```json
"energy": {
  "tariff": {"per_kwh":0.32,"currency":"EUR","since_ms":1762000000000},
  "sources": {"cpu":"hwmon","gpu":"counter"},
  "persistence": {"status":"writable","error":null},
  "recorded_since_ms": 1761900000000
}
```

`tariff` is the price in force now, `null` without one. `persistence.status` is `writable`,
`memory_only`, `locked` or `failed`, and `error` is `{code, message}` or `null` (`energy_not_saved`
after a failed write, which stays dirty and is retried every minute; `tariff_unreadable`).
`recorded_since_ms` is the start of the oldest row the ledger holds, `null` before the first.

The daemon also writes the already-priced figures, at the price in force now, so that no client
computes a cost:

- **Every model row**, `performance_history.electricity_rate`, from the row's `electricity` evidence
  (when it has any):

  ```json
  {"basis":"cpu_and_gpu","wh_per_million_output":2412.5,"cost_per_million_output":0.772,"currency":"EUR",
   "measured_pct":62,"approximate":false,"requests":41,"output_tokens":182340,"few":false}
  ```

  - `basis` is `cpu_and_gpu`, or `gpu` when no request had a package reading.
  - `cost_per_million_output` and `currency` are absent without a tariff.
  - `measured_pct` is the smaller of the shares of the reported output and of the observed requests
    the readings cover, rounded down and never 100, and absent at full coverage.
  - `approximate` says some requests' times are inferred, and `few` that fewer than 5 requests or
    5,000 output tokens stand behind it.
  - A change of price moves the model list's revision (`models_revision`).
- **`telemetry.electricity_rate`**: the same, for the running profile (its history, else the launch's
  ledger).
- **`telemetry.energy_cost_since_load`**, with a tariff and `energy_since_load_j`: `{"total":0.12,
  "gpu":0.09,"cpu":0.03,"currency":"EUR","basis":"cpu_and_gpu"}`. `cpu` is absent and `basis` is `gpu`
  when `cpu_energy_since_load_j` is.

These keys are absent, not `null`, when there is nothing to say. Three files in
`tests/fixtures/protocol/` pin the routes: `energy-history-day.json` (six hours with a price change, a
gap, and a model, a lease and an idle owner), `energy-history-empty.json` and `energy-tariff.json`.

## The inference endpoint

The public inference port is not part of the control API, but it is the other
port a client reaches, and it answers whoever can reach its host. The gateway
behind it therefore gives every wait on a client an end, bounds what a client can
make it hold, and gives every refusal of its own one shape. The values are fixed
in the build, but the size of one body, which `[settings].gateway_max_body_mib`
sets. The shape of a client of this port — one chat client and one agent harness —
is in [client integrations](integrations/README.md).

**The state gate is HTTP/1.1-only.** The port serves hyper's HTTP/1.1 connection
and nothing else: no TLS and so no ALPN, no HTTP/2 (neither a negotiated one nor
prior knowledge of the `PRI` preface), and no upgrade of the socket — the
connection is built without `with_upgrades`. Every rule of this section is stated
against that: the `Host` header is the whole of what a client claims to be
addressed as. One request is one body read whole in one framing. A client that
reaches the port through a proxy running on this machine is an ordinary HTTP/1.1
peer **of the loopback address** (the caps and the token consequences of that are
the rows of [`[settings]`](configuration.md#settings)).

| Limit | Value | When it is passed |
| --- | --- | --- |
| Time to send a request head, also the idle time between two requests on one connection | 30 s | The connection is closed; nothing is sent. |
| Size of a head | 100 headers, 417,792 bytes, a target of 65,534 bytes (hyper's limits) | 431 for the first two, 414 for the target. |
| Time without a byte of the body | 30 s | 408 |
| Time for the whole body | 300 s | 408 |
| Size of one body | 64 MiB, `[settings].gateway_max_body_mib` (at most the share of one address below) | 413 |
| Request bodies held at once, over all connections | 512 MiB | 503 with `Retry-After: 1`; the body is not read. A routed request whose splice the budget cannot pay for is the same 503 after the read, and no copy of its body is made. |
| Request bodies held at once by one remote address | 128 MiB, a quarter of the above; none for the clients on this machine — `::1`, `127.0.0.1` and an IPv4-mapped `::ffff:127.0.0.1` are this machine. A **non-loopback** IPv6 client counts as its **/64**: the temporary addresses of one prefix share one allowance, and so does a whole LAN segment — one host of the /64 can hold the share for the others | The same 503, saying that the address holds all it may. |
| What the parse of one body is charged to hold | **Counted** from the body's own shape. Detail below | 503 with the body-budget code (`body_buffer_full`, or `body_share_full` for a remote address) and `Retry-After: 1`, **for a request the host will prepare a conversation for**. Detail below |
| Open client connections | 256, over all listeners | 503 with `Retry-After: 1`; the connection is closed without reading its request. |
| Open connections of one remote address | 32; none for the clients on this machine beyond the 256. Which cap applies is read off the peer's **own** canonical address, before any keying, and only a non-loopback IPv6 peer counts as its **/64** | The same 503. |
| Time a routed switch waits for the port to drain under its fence | 60 s, polled every 20 ms | 503 `model_switching` with `Retry-After: 30`; the streams that hold the port finish in peace, and the switch never cuts one. The fence is released only when the host's attempt has finished: a client that walks away mid-call leaves the attempt running, and nothing is admitted under a step that stops the model the port serves. |
| Pause between the rounds of one routed switch | 250 ms | The host answered `Waiting` (the endpoint is not its quiet fenced self), so the attempt hands its fence back, waits this long, and asks for the fence again inside the 60 s. A round costs the endpoint one fence and one host check, not one every 20 ms. |
| Dwell over a freshly ready model | 30 s, `[settings].gateway_switch_dwell_secs` (`0` is no dwell) | 503 `switch_dwell` with a `Retry-After` of the seconds left: a model that became ready less than the dwell ago and is not idle is not switched away, and the dwell reads the pair — a mode change of the model that runs is a switch away from it. |
| Backoff after a switch that failed | 30 s, per endpoint and model | 503 `switch_backoff` with a `Retry-After` of the seconds left: the same target is not asked for again inside the window. Detail below |
| Routed switches one gateway may start in a minute | 6, `[settings].gateway_switch_max_per_minute` (`0` is no limit) | 503 `switch_rate_limited` with a `Retry-After` of the whole seconds until the oldest place leaves the 60-second window, **rounded up** and at least 1: the refused request starts nothing and fences nothing. Detail below |
| Time a request waits for its turn and for readiness | 1800 s | 504 `queue_timeout`, no `Retry-After`. |
| Streams at once on one endpoint | the count the launch runs: the slots it **states** for a `pinned` launch, its `effective_slots` for a `count` launch (the engine's own default when nothing is stated). The gateway's quota of 4 for a worker pool (its slots are not equal, so the number is the gateway's, and the row says `emulated`), and no limit where the launch names no count. The number is capped at the 256 connections the port may hold. | The request takes a place in the ledger's line **after the gate has given it its turn** and waits for a slot, counted as running by the gate while it waits. Detail below |
| Time a client may not read what it is sent | 120 s, from the moment the socket takes no more until the client has read 4 KiB | The connection is closed. The model is released when the backend has finished. |

Detail of the longer cells, one per row:

- What the parse of one body is charged to hold:
  - a node per value of the tree a parse builds, a key and a map entry per member, the bytes of
    every key and string, the canonical text of every number, the canonically sorted text the
    identity digests are hashed from, and the digest chain and prompt text the identity keeps.
  - An object key the body repeats is charged for **every** occurrence, and a number for the
    canonical text it will be written as, never for its span.
  - The room is asked for only where the host **will** build a tree: after its launch and caching
    decision — hibernation on and a backend whose context is prepared — and a request the archive
    does not serve (the policy off, which is the default) is charged as the body it is and refused
    for no tree.
  - The constants are the sizes of the types the real parse allocates, plus the slack their
    containers' growth rules allow — a fixed multiple of the body's length is no bound for a body
    of many tiny nodes.
  - It is charged to the reservation of the body it is parsed from, **on top of** that body's
    bytes, against the same cap and the same share of its address: one request, one holder.
  - Each part is held as long as the thing it pays for — the tree's part with the tree, one part
    with the request's completion (until the response has drained) and one with the archive's live
    context (until that context is replaced, retired, or discarded).
  - The host's step owns a copy of the body's bytes, and pays for them beside the request's own
    reservation, so a client that resets its connection mid-preparation leaves no uncharged buffer
    standing.
- What the parse of one body is charged to hold, when it is passed:
  - the tree is not built at all, the request is **not forwarded** to the backend, the archive
    prepares nothing for it, and the endpoint's activity is **not** declared unknown — a capacity
    the budget ran out of is a refusal that asks to be tried again, not a lifecycle fact.
  - The refusal takes nothing of the room it asked for, and the budget's own
    `gateway_body_budget_full` event is recorded.
  - A request that builds no tree is never answered this way for a tree: it is served, with its
    body charged as a body.
- Backoff after a switch that failed: A row the host refused as not startable — the catalog row or
  the mode: a 409, which asking again does not change — answers that same 409, with no
  `Retry-After`, for the window instead. The memory preflight's refusal (409 `conflict`) is not a
  failed start and arms no window: the next request is asked again and hears the same refusal.
- Routed switches one gateway may start in a minute:
  - The window counts a **switch attempt that starts, once each**: the leader of a fresh attempt
    takes its place by one operation that checks and records under a single lock — the cap holds
    under concurrent leaders at two endpoints (I-2) — and takes it before the fence.
  - The attempt's rounds take no place: many `Waiting` rounds are one place (I-1), and a round the
    host answered `Waiting` to hands the place back to the attempt, so the give-back is the
    **attempt's**, not its first round's (N-m1).
  - The place is given back when the host refuses before it stopped anything — on the first round
    or on any later one. The cases are the preflight's 409, a state of the gate (the lease, a
    stop), a row the host cannot start, a mode it applies not, a credential the keyring would not
    give (N-m2), `Served`, the dwell, a leader that walked away. It is kept when the endpoint
    moved, a launch that failed after the stop included.
  - A place the attempt **holds** while its rounds run counts against the cap exactly like a kept
    one, and the `Retry-After` of a refusal is computed from the oldest entry of either kind
    (N-m3).
  - A refusal, the dwell and the backoff cost no quota.
- Streams at once on one endpoint: The place is the request's own: a client that goes away, a
  request that times out, and a request the launch moved past all give it back, and the line
  moves. A line of 64 waiting requests is 503 `slots_full` with `Retry-After: 1`; the one request
  the bound never refuses is the one the ledger serves at once — a place standing free with nobody
  ahead of it in the line. A wait past the 1800 s is the 504 above.

The gateway reads the whole body before it admits a request, so a client that
sends it slowly, or stops, holds a connection and nothing the model waits on:
admission, the idle timer and a manual unload see a request only once it is
complete. A request that admission is certain to turn away (the model was stopped
or is leased) is refused from its head, and its body is not read. A declared
`Content-Length` over the size limit is refused at once, before a byte of the body
is read; for a chunked body the limit is checked on the bytes as they arrive.

The port closes every connection lingering: after its last answer it shuts its
sending side and reads, and throws away, what the client still sends — the body
of a request refused from its head — until the client closes, for at most 2 s and
16 MiB. A socket closed over bytes it never read is reset, and on Windows the
reset destroys the answer the client had not read yet; the linger is what lets an
early 401 or 503 reach a client that sends its whole body before it reads. A
body that is broken (a bad chunk) while its client is still there is a 400.

A client that closes its connection before the body is complete gets no reply
(nobody is left to read it): the event log records `gateway_client_disconnected`,
the connection caps record `gateway_connection_refused` and the budget records
`gateway_body_budget_full`. The head refusals record `gateway_auth_rejected`,
`gateway_host_forbidden` and, for a port that holds no token to check against,
`gateway_token_unavailable`, each at most once a minute. Their `message` is a sentence
for a person ("An app was turned away: it sent no valid key. (from 127.0.0.1 to inference port
8081)"); it names no catalog key and no rule number, and the window words the kinds itself.

What the bodies can hold in memory is the budget, not the size limit times the
connections. A body reserves its declared length from the budget before the first
byte is read (a chunked body, as it grows), and keeps it while it waits in the
queue and until it has been sent to the backend, or the request is answered or
abandoned. At most 512 MiB are held, whoever sends them, and at most 128 MiB of
them by one remote address, so that a single host cannot fill the budget with
bodies it never sends and turn the other clients away; the clients on this machine
are bound by the 512 MiB alone.

A request that does not fit is told to try again
and is not queued. A client that declares a length and sends nothing holds that
reservation for at most the 30 s without a byte.

A spliced body is one copy of
the body it was made from, and it pays for the body it copies and the value
written into it **before a byte of it is allocated**: a request whose two bodies
the budget cannot hold is refused, and the second body never exists. Nothing of a
body is built member by member on the way to that copy: a body of a million tiny
members costs its own bytes, and no string per member — the routed `model` is
written by the walk that reads one value's place (`launch::json_keys::value_at`).
The slot the ledger names is written by the same shape of walk for a single
member (`launch::json_keys::set_member`), which compares each key as it goes and
builds no table of members.

The body is not the whole of what a request costs. The conversation identity a
prepared request is keyed by is parsed out of its bytes into a tree — a node per
value, a key and a map entry per member. The preparation writes the
canonically sorted text those digests are hashed from, and keeps the digest chain
(one per item of the prompt sequence) and the text of a string prompt.

That peak is **counted**, not estimated. Before a byte of it is built, the body is read
once by a pass that builds no tree and counts values, array elements, object
members, numbers, key and string bytes and nesting. The count is turned into
bytes by constants that are the size of each real type plus the slack its
container's allocation rule allows (`inference_gateway::parse_cost`). The pass is
not literally allocation-free — the reader decodes a string that carries an
escape into its own scratch, bounded by the body it reads, whose bytes are
reserved already.

A fixed multiple of the body's length is no bound for
this: `{"messages":[0,0,…]}` puts a whole node's slot behind two bytes of text,
and an object of one-member objects costs a map, an index table and a key per
member. The count is never **below** what the parse builds: every occurrence of a
repeated key is charged (the map keeps one of them, and which one no ordering of
the body can be relied on to say). A number is charged by the upper bound of
its canonical text — the fixed width of any `f64`, `i64` or `u64` — because
`1e15` is written as `1000000000000000.0`.

The counted peak is charged to the **same**
budget the body already holds, on top of the body's bytes. It rides the
reservation of the body and not a second one: the cap of the gateway, and the
share of the address that sent the body, bound the body and its parse as one
number, so a client cannot buy a second allowance with the first.

The charge is taken **before** the parse, and spent in three parts, each given
back at the end of the thing it pays for:

- the tree's part, with the canonical text and the copies that live and die with
  the tree, is handed back by the preparation the moment the parse returns —
  before the archive is asked for anything;
- one part rides the request's `Completion`, and leaves when the response has
  drained;
- one part rides the **live context** of the archive, and leaves when that
  context is replaced by the next request's, retired with it, or discarded.

On every way a preparation ends — the conversation prepared, a parse that failed, a
body that is no request, a lifecycle that moved past the request, and a client
that walked away while the host stood at its door — the parts that were taken are
given back once, by their own guards.

A request the host's step is parsing has its
body's bytes charged twice, by the request's reservation and by a guard the step
owns: a client that resets its connection at that moment gives its reservation
back, and the bytes the step is holding stay charged until the step has finished
with them.

The room for that peak is taken where the host has decided it **will** parse: the
launch and caching facts come first (`supervisor::gateway_host` and
`Supervisor::prepare_inference_context`). A request the archive does not
serve — the hibernation policy off, which is the default, a backend that
prepares no context, an export not prepared, the quota not in force — is charged
as its body and nothing more, and is served.

The live context and the
request's completion hold **one** identity, shared and not copied: a clone of the
archive's live context copies a pointer, never the digest chain or a kept prompt
text. The token that pays for it lives exactly as long as that context —
current until the next request replaces it, retired with it into `suspended`
through a whole sleep, and parked with a legacy write until that SAVE is
imported.

A request whose counted peak does not fit, and whose tree the host **is** about
to build, is **refused, not skipped**: 503 with
the body-budget code and `Retry-After: 1`, exactly as a body that cannot be read
is refused. The request is not forwarded to the backend, the archive prepares
nothing for it, and the endpoint's activity is **not** declared unknown. The
block on automatic warm hibernation is left to the requests that have no
restart-safe native prompt identity, and a capacity that is soon free does not
flip the lifecycle. The refusal takes nothing, and the budget's own event is what
the operator sees.

What a body may be is therefore bounded by the cap and the
share, counted: a body of one long string costs about its own bytes twice (the
tree's copy of it and the canonical text written from it) plus its length.
A body of many tiny nodes costs by its **nodes** — the numbers the shape of the
request decides, and the reason a remote address with a 128 MiB share prepares
only bodies whose counted peak fits inside it.

When a token is required to use the port, it must be checked before the body is read, or
the budget is open to anyone again.

### The token, the Host and the Origin

The port answers whoever can reach its host, and so **every peer presents the
bearer token** — the clients on this machine included (R-8).

`[settings].gateway_auth` is `token` (the default) or `off`:

- `off` is honoured for a loopback bind, and a non-loopback bind of an open
  port is **not published**: the daemon refuses the bind by naming the key
  (LAN exposure is explicit).
- `off` drops the token and nothing else: the `Host` and
  `Origin` rules below hold in both modes, because a loopback port without a
  token is exactly what a DNS-rebinding page aims at.

The token is read from
the OS keyring (the credential `gateway-token`) at every daemon start. Only the
keyring's own **"no such item"** answer — on Linux `secret-tool lookup` exiting
1 with nothing on stdout *and* nothing on stderr, on Windows `CredReadW` failing
with `ERROR_NOT_FOUND` — is a first start, and the
daemon then generates 32 OS random bytes, stores them, and uses them. **A read
error is not a first start**: a locked, unreachable, empty or failing
keyring makes no token, keeps none in memory, and overwrites nothing, and a
store that fails after a genuine miss is the same case. On Windows every failure
that is not `ERROR_NOT_FOUND` is that same read error, in the store's own words
and never as "there is none":

- access denied;
- no logon session for a service account;
- a credential that carries no value;
- bytes that are no text.

(N-1 — the version that answered all of those with a miss rotated the token its
clients were given, and an empty value was a port that 401s everyone in
silence.)

The port is then bound
and unusable: `auth` stays `token` in `GET /gateway`, and **every request of the
port is answered 503 `gateway_token_unavailable`** — the fixed words naming the
keyring and the remedy, no `Retry-After` and no token text. Beside it: one
`Error` event of the kind `gateway_token_keyring`, and a `Warn` event of the kind
`gateway_token_unavailable` for the requests the port turns away.

The operator's way out is
to make the keyring readable and restart, to set `[settings].gateway_auth =
"off"` for a loopback bind, or to write the credential **through the product**,
the one writer of the bytes the daemon reads ([the token's
life](operation.md#guarding-the-public-port-the-token-the-host-and-an-explicit-lan)).
On Windows an entry typed into the Credential Manager, or written by `cmdkey`,
holds the value as UTF-16 and the daemon reads it as UTF-8, so the port runs and
every request that presents the printed token is a 401.
The value is printed to the operator's terminal by
`ib gateway token`, which says so in words when the keyring holds none, and is
in no event, no log, no answer, no plan, no identity, no `Debug`, no `Display`,
and no `GET /gateway` document.

The check runs **after the request head and before the body is read**:
a peer the port will not serve never charges the body budget, takes a place in
the queue, or dials the backend.

| Ask | The answer |
| --- | --- |
| No `Authorization: Bearer <token>`, or a value that is not this port's (compared in constant time over the whole value, the length difference included) | 401 `not_authorised` with `WWW-Authenticate: Bearer` |
| A `Host` naming no address of the port — not the bound host, not a loopback name (`localhost`, `127.0.0.1`, `::1`), not the `host:port` form, not an entry of `[settings].gateway_allowed_hosts`. For a port bound beyond the loopback (`0.0.0.0`, `::` or a LAN address), not an address of one of this machine's interfaces, its host name or `<host name>.local` | 403 `host_forbidden` |
| An `Origin` that is present and names a host the `Host` rule refuses. A request with no `Origin` is not refused for that; `null` names no host. The port answers no CORS preflight: `OPTIONS` rides the existing method path and no `Access-Control-*` header is ever sent | The same 403 `host_forbidden` |
| More than one `Host` value, or more than one `Origin`: the rules above read one value, and a second is forwarded to the backend unchecked. After a bracketed IPv6 only `:port` may follow: `[::1]@evil.example` names no address of the port, and an empty name matches nothing | The same 403 `host_forbidden` |
| The port is in token mode and its daemon **has no token**, because the keyring could not be read or refused the store. The request's headers are irrelevant: there is nothing to compare against, and nothing is generated on the way | 503 `gateway_token_unavailable`, no `Retry-After` |

The `Host` rule is the DNS-rebinding protection, stated against the
HTTP/1.1-only gate: the header is the whole of what the client claims to be
addressed as. The refusals reach the event log as `gateway_auth_rejected`,
`gateway_host_forbidden` and, when the port has no token to compare against,
`gateway_token_unavailable`, each at most once a minute — client-caused, bounded.
The refusal's words are the gateway's own: neither the presented value nor the
refused name is echoed. An early 401, 403 or 503-of-no-token carries
`Connection: close`: the port refused without reading the body, so what
follows on that socket — a pipelined request behind a body it never read, in
either framing — is not its parse, and hyper's drain-or-close behaviour is not
the only thing that ends it.

Two sentences the rules owe the operator. With
`gateway_auth = off`, the `Origin` rule admits any page served from
`http://localhost:<any port>` or `http://127.0.0.1:<any port>`, because the port
of the header is never compared: another web app on this machine can send simple
POSTs to an open port.

It cannot read the answer (no `Access-Control-*` header is
ever sent: the ones an engine puts on its own answer — llama.cpp echoes the
request's `Origin` with `allow-credentials` — are removed before the answer leaves
the port, the answer to a forwarded `OPTIONS` included). A model switch it triggers is rate limited — the mode
is the loopback-only one, which is what `off` is for.

And in token mode the token
is asked **first**: a CORS preflight, which carries no credentials, is answered
401, and an HTTP/1.0 request without a `Host` is 403 even with a valid token.

The gateway **strips its own token** from `Authorization` before forwarding:
the backend is not this port's client. Every other value the client sent
reaches the backend unchanged (pinned beside the 50k upload). The
`x-inference-brain-override` header is ignored on the public port **with the
token as without it** (the token has no scopes yet):
the preflight's only door is `"override": true` on the control socket —
`ib switch --override`, and the dashboard's "Start anyway?" answer to a block —
and the gateway strips the header before forwarding.

A request that names a routable model this port does not answer for is the
switch, and the switch is **fence then drain**:

- the endpoint is fenced (nothing
  new is admitted on the model that runs);
- the port drains what is already running;
- on that quiet fenced endpoint the named model is started in place of the one
  that ran — the host is asked once per round of that attempt (a round it answers
  `Waiting` to is asked again, and the joiners of the attempt ask nothing),
  concurrent requests naming the same target joining that one attempt;
- and the request is admitted after the switch and served by it.

The switch is a lifecycle mutation of the
endpoint, never a per-request event, and it never cuts a stream. It cancels
nothing either: the fence advances no epoch, so a request that was queued when
the fence landed keeps its place in the queue and waits for the switch's
outcome. The launch that lands ends that wait with the 503 `stale_authority`
a client re-routes on, and a fence handed back with nothing moved runs it on
the model it was routed to. Its bounds, its
answers and its two events are in
[the model a request names](#the-model-a-request-names). Know the cost: two
clients naming two models alternate a stop and a load on one port, and each
routed switch costs the port the load of tens of seconds — that alternation is
the throughput limit of this milestone, and the dwell and the backoff above keep
its worst off the card.

Every answer that the gateway gives itself, and not the backend, is JSON of the
form `{"error":{"message":"...","type":"inference_gateway","code":"..."}}`. The
`code` is the machine-readable word a client acts on, added beside the `message`
it reads and the `type` that says whose answer it is; a refusal the gateway makes
before the service sees the request carries one too. The 503 for a
request that cannot wait for a model keeps the `status` (`unavailable`) and
`ready` (`false`) it always had, and carries the `hibernation` document beside
`error`. While a GPU lease is active these 503s carry `Retry-After: 30`; a 503
after a stop, or for a model that failed, does not, because asking again does not
help. A backend that closes or resets the connection before it answers is a 502
`the backend closed the connection`.

| `code` | Status | When the port answers with it |
| --- | --- | --- |
| `model_not_found` | 404 | The `model` the request names is not a key, an alias, a served id or a role name of this port's catalog; the answer carries the list. The same 404 answers the document of a name the port has no row for — `GET /v1/models/{id}` — and any request of a path below the list, whatever its method. |
| `mode_not_applied` | 409 | The `model` the request names is a **role**, and the model it names cannot be launched in the mode the role asks for: the name routes and the mode does not (R-7). The sentence names the catalog's model and the catalog's mode word, never the text the client sent. No `Retry-After`: the pair is the catalog's own, and asking again changes nothing. The port fences, drains, stops and starts nothing for it, and the model that serves keeps serving. |
| `vision_unavailable` | 400 | The request carries an image and the model it is routed to states `vision: false` in [its row](#images-in-the-model-rows). Detail below |
| `model_not_served` | 409 | The name is a routable model of the catalog, and this port answers for another model — the one that runs or the sleeping one it would wake. Detail below |
| `duplicate_model_key` | 400 | The body names a model more than once at its top level. The port does not choose which of them the client meant. |
| `malformed_json` | 400 | The top level of a body the port reads names out of could not be read: it is not a JSON object, or it breaks part-way through. Detail below |
| `invalid_request` | 400 | A JSON body to `POST /v1/chat/completions` whose `messages` is an empty list, is not a list, or holds a message that is not an object with a `role` of `system`, `developer`, `user`, `assistant`, `tool` or `function`. An engine answers such a body with invented text; the port refuses it before routing and nothing is forwarded. A body with no `messages` member, and a valid one, go on unchanged. |
| `identity_mismatch` | 502 | The answer of a routed request named a model other than the one the gateway routed it to. |
| `stopped_by_user` | 503 | An unload is in progress or a conditional unload is holding the model stopped. No `Retry-After`. |
| `model_loading_paused` | 503 | This request needs a new model load and the operator has paused loading. No `Retry-After`. |
| `gpu_lease_active` | 503 | A GPU lease owns the card. `Retry-After: 30`. |
| `model_switching` | 503 | The port is switching to the model a routed request named, or the switch did not start in its bound. `Retry-After: 30`. Detail below |
| `switch_dwell` | 503 | The loaded model became ready less than `gateway_switch_dwell_secs` ago and is not idle: the port will not switch it away, into another model or into another mode of it. `Retry-After` of the seconds left. |
| `switch_backoff` | 503 | A routed switch to this model, or a wake of it, failed less than 30 s ago (a request that would wake it is refused too): the same target is refused for the window, with `Retry-After` of the seconds left. A row that cannot start as asked (409 `conflict`, `mode_not_applied`) is not this: it answers its own 409 again for the window. |
| `shutting_down` | 503 | The daemon is going down. |
| `model_unavailable` | 503 | The model failed to start, or its backend is gone. The answer of a routed switch or a wake whose start failed carries a `Retry-After` of the seconds left of the `switch_backoff` window that failure armed, the same wait the `switch_backoff` refusals after it name; the answer of a switch that fell back to the fallback names none. |
| `model_not_loaded` | 503 | No model is loaded, and no state above says why. |
| `queue_timeout` | 504 | The request gave up waiting for its turn. No `Retry-After`. |
| `daemon_stopped`, `stale_authority`, `conflict`, `unavailable`, `internal` | 503, 503, 409, 503, 500 | The lifecycle host's own refusal, and the words of what happened to the request: a request whose authority ended says so, and does not borrow the state the daemon is in when the answer is written. The slot ledger ends a request whose launch moved past it while it waited, with this same word. A route read before a launch that already serves is `stale_authority` too; one read before a launch that is still loading is `model_switching` (above). |
| `lifecycle_owned` | 409 | A `POST` to a load or unload route, which belong to the control socket. |
| `slot_mutation_needs_loaded` | 503 | A native slot mutation with no loaded backend. `Retry-After: 30` while a lease is active. |
| `not_authorised` | 401 | No bearer token, or a value that is not this port's (R-8). Checked after the head and **before the body is read**; the answer carries `WWW-Authenticate: Bearer`, and the words echo neither the presented value nor the port's own. |
| `host_forbidden` | 403 | The `Host` names no address of this port, or the `Origin` of a browser does: the DNS-rebinding rule, stated against the HTTP/1.1-only gate. The bound host, a loopback name, the `host:port` form, and the entries of `gateway_allowed_hosts` pass; on a port bound beyond the loopback so do this machine's interface addresses, its host name and `<host name>.local`. |
| `switch_rate_limited` | 503 | The routed switches of this gateway have used up `gateway_switch_max_per_minute`: the window counts attempts that **start**, one place each, taken atomically when a leader opens an attempt. `Retry-After` of the whole seconds until the oldest place leaves the window, rounded up and at least 1. The request started nothing and fenced nothing. |
| `gateway_token_unavailable` | 503 | The port is in token mode and its daemon holds no token: the OS keyring could not be read, or refused the store of a first start. Nothing was generated and nothing is kept in memory, so **every** request of the port answers this way. No `Retry-After`: asking again cures nothing, the operator does. The words name the keyring and `[settings].gateway_auth = "off"` on a loopback bind, and no answer carries a value. |
| `body_too_large` | 413 | The body is over `gateway_max_body_mib`. |
| `body_buffer_full`, `body_share_full` | 503 | The bodies held, by the gateway or by that address, are all it may. `Retry-After: 1`. Detail below |
| `connections_full`, `peer_connections_full` | 503 | The open connections, of the gateway or of that address, are all it may. `Retry-After: 1`, and the connection is closed. |
| `slots_full` | 503 | Every place the ledger numbers is running, and its line of 64 waiting places has no room for this request. Detail below |
| `upload_timed_out`, `body_unreadable` | 408, 400 | The upload stalled, or the body is not a body (a broken chunk). |
| `client_disconnected` | 499 (in the log; no answer reaches anyone) | The client closed its connection during the upload. The word is for the event log and for a caller that maps the failure; it is never an answer on the wire. |
| `invalid_request`, `target_too_long`, `headers_too_large` | 400, 414, 431 | The request head, which hyper cannot parse and the gateway answers in its place. |
| `invalid_conversation_header`, `invalid_target` | 400 | A conversation ID header that is not text, a target that cannot be forwarded. |
| `backend_connect`, `backend_handshake`, `backend_closed`, `backend_request`, `upstream_stopped`, `cancelled_before_dispatch` | 502 | The backend behind the gateway: nothing listens, the connection is not usable as HTTP, it ended before the answer, the forward ended. |

Detail of the longer `When the port answers with it` cells, one per row:

- `vision_unavailable`:
  - An image is a content part of `messages` or `input` whose `type` is
    `image_url`, `image` or `input_image`.
  - The model runs with its picture reader off, or its engine reads none.
  - The sentence names the catalog's key, never the client's text, and is one of
    two:
  - For a model whose engine can read images: `<key> runs with images off, so it
    cannot read the image in this request. Switch on "Understand images
    (Vision)" on the model's page in Inference Brain, or send the request
    without the image.`
  - For an engine that reads none: `<key> does not read images. Send the request
    without the image, or use a model whose entry in GET /v1/models says
    "vision": true.`
  - No `Retry-After`: asking again with the image changes nothing.
  - The port forwards nothing and starts no switch for it, and a row whose
    `vision` is `true` or `null` is never refused for an image.
- `model_not_served`:
  - A port with no model loaded and none to wake answers the state it is in
    instead (503 `stopped_by_user` after a conditional unload, `model_unavailable` after a
    failed start), for every name, before the name is read.
  - Only a port with `[settings].gateway_routing = "fixed"` answers with it: it
    serves the model that runs and switches to nothing (a port with `loaded`
    serves the name instead and never answers it), and the sentence names the
    catalog's key the name resolved to and the key the port answers for, never
    the text the client sent.
  - By default (`route`) that name is the switch (see `model_switching`), which
    replaced this interim refusal.
  - No `Retry-After`: asking again changes nothing until the daemon runs another
    model.
- `malformed_json`:
  - The port has no name to route, and does not fall back to the model it has.
  - A body the port does not read a name out of — a body of a content type that
    is not JSON, an empty body, or a JSON value with non-blank text behind it —
    is never one of these: it names no model.
- `model_switching`:
  - The same word answers any request the fenced endpoint turns away while the
    switch runs, and the 503 that carries `status`/`ready`/`hibernation` uses it
    too: the code and the `Retry-After` are read from the reason the refusal
    carries, and the phase is only the fallback.
  - A request routed on the view of the launch a switch has just stopped (one
    that names no model among them) is answered with this word and its
    `Retry-After` while the new launch is still coming up, not with
    `stale_authority`: the switch is not over yet.
  - So is a request that was already waiting for its turn on a launch a switch
    then started another launch over.
  - A request held through a switch and then refused by a rule
    (`switch_dwell`, `switch_backoff`, `switch_rate_limited`) carries that
    rule's `Retry-After` like one refused at once.
- `body_buffer_full`, `body_share_full`:
  - A request turned away before its body is read says so in the log.
  - A splice the budget cannot pay for, and a request whose **counted** parse
    peak has no room beside its body **when the host is about to build that
    tree**, are the same 503 after the read — the copy is never made, the tree
    is never built, and the request is not forwarded.
  - A request the archive does not serve is never refused for a tree it will
    not stand up.
- `slots_full`:
  - What the ledger numbers: the slots the launch states, its count, or the
    gateway's quota of 4 for a pooled launch whose slots are not equal.
  - The bound is hard: with a full line, a place that comes free belongs to the
    head of the line, not to the newcomer behind it (m1).
  - `Retry-After: 1`: a place is freed by the stream that holds it finishing,
    and by a queued request whose client went away.
  - The capacity is the port's own row of the event log, and the shape of it is
    the model row's `slot_admission`.
  - A request the ledger **can** serve at once — a place standing free with
    nobody ahead of it in the line — is never refused for the length of the
    line.

### The model a request names

The gateway reads the whole body, then routes, then admits: a request the port
answers itself asks for no place in the queue. Between the body and the
admission it visits the top level of the body once and keeps only the scalars
the gateway owns — `model`, `stream`, `id_slot` — reading every other member's
value past with its bytes, so no tree of the request is built. The visit, the
table below and the splice of the id all run on a blocking thread.

The visit is for a body that is JSON:

- a `Content-Type` of `application/json`;
- any structured type of the `application` tree whose subtype ends in `+json`
  with a name in front of the `+` (`application/vnd.api+json`,
  `application/geo+json`, `application/problem+json`, `application/ld+json`) —
  the parameters cut at the first `;` and the type read without regard to case,
  which is how every server writes it;
- no `Content-Type` at all and an object after the blank space.

A `+json` with nothing in front of the `+`, and a
structured suffix of another tree (`text/csv+json`), is not one of these types.
The same rule decides whether an answer is JSON, and so
is one the gateway reads whole and verifies. An empty body, and a body of any
other content type — a multipart upload to an audio or an image route, a form,
plain text, an octet-stream upload, the slot mutations that carry no body —
names no model: the port reads nothing out of it, rewrites nothing, and answers
it as a request that names none. Only a body that is JSON and cannot be read is
a refusal, not a fall back. The table:

| The request's `model` | What the port does |
| --- | --- |
| A catalog key, loaded | Forward to it, splicing the id the backend serves into the body the client sent. Detail below |
| An alias, or the served id, loaded | The same: the name resolves to its key. A name is read in tiers — the key of a row, then its aliases, then the id its server reports, then a role name of that row — and a key, an alias and a role name belong to one model: a name of those kinds that two rows claim is refused when the catalog is read. A **served id shared by several rows** is a family name: the next row. |
| A **served id shared by several rows** (a **family name**) | Forwarded when the model this port answers for shares the id; otherwise the family's preferred member or the default resolves it. Detail below |
| Any name, routable, not the **pair** this port answers for | Fence the endpoint, drain what runs, switch to the named model, then admit the request and verify its answer. Detail below |
| **Any** name, on a port with `[settings].gateway_routing = "loaded"` | The answering model serves the request whatever the name; no row about the name is read and no switch or refusal follows it. Detail below |
| Any name this catalog does not have (the name of an [archived card](configuration.md#modelsarchive) is one: the port's view carries no row of it; so is the name of a row that [cannot start as it is set up](#the-gateways-own-model-list)) | 404 `model_not_found`, whose `data` is the public list of the models a client can name; the port's own models subtree answers it too. Detail below |
| Absent, `null`, or not text | The model this port answers for, answered by the rows above; the body goes through byte for byte. Detail below |
| Not there to read: an empty body, or a body of a content type that is not JSON | The model this port answers for, exactly as above, and the body the backend gets is the body the client sent, byte for byte. The port reads no name out of a body that is not JSON, and never answers `malformed_json` for one: `POST /slots/{n}?action=erase` has no body in its contract, and an upload to an audio route has one no JSON reader agrees with. |
| A JSON value with non-blank text behind it | Nameless, exactly as a body that is not JSON: the read takes the one value and the blank space behind it. Detail below |
| Two members named `model` at the top level | 400 `duplicate_model_key`. The port and the backend's reader of the body would land on different ones, so the port refuses the body and splices nothing. |
| A JSON body that is not an object, or breaks part-way through | 400 `malformed_json`, and nothing is forwarded. Nesting is not one of these: a value the gateway has no field for is read past as far as it goes, without a tree and without a depth the request has to stay under. |
| A **role** name, and its model is the one this port answers for, in the mode the role asks | Forward to it, as a key does: the name is the last tier, and the pair the role states is the model **and** the mode. A mode the running launch already is in is no switch, and the request is served by the launch that runs. |
| A **role** name, and the mode it asks is not the one the launch runs | The switch of the usual rules, and the mode **rides the switch**: the answer is the mode's launch. Detail below |
| A **role** name whose mode the model cannot apply | 409 `mode_not_applied`, written by the routing table itself: the name routes, the model's table has no name for the mode. Detail below |

Detail of the longer `What the port does` cells, one per row:

- A catalog key, loaded:
  - The `model` of the body the backend gets is the id that backend serves
    (`served_model_id`, else the first alias, else the key), spliced into the bytes the client
    sent: the key order, the blank space and every other value stay as they were, and the
    `Content-Length` is put in step with the body.
  - The splice is one copy — the body up to the place the visit recorded for the `model` value,
    the id, and the body behind it. It pays for the body it copies and the id written into it in
    the body budget **before a byte of it is allocated**, as a charge the request itself owns: a
    client that resets its connection while the route is in flight gives those bytes back, the
    share of its address with them.
  - A request whose two bodies the budget cannot hold is the 503 `body_buffer_full`, and the copy
    is never made.
  - A plain key asks for **no mode**: the request is served by the mode the launch that runs is
    in. Nothing restarts for a name that asks nothing, and the mode a role gave that launch
    earlier is the mode this request is served in.
- A **served id shared by several rows** (a **family name**):
  - The model this port answers for — the one that runs, or the sleeping one it would wake — when
    that model is one of the rows sharing the id: forwarded, **no switch and no mode change**.
  - Every row of the family reports under the shared id, so the name the client sent is the id
    the running launch answers under, and the verification of the answer is unchanged.
  - While a stranger runs, the name resolves to the family's **preferred member** — the row of
    the family that aliases the id, when there is one — in place of the catalog's default.
  - It resolves to the default when it shares the id and no member aliases it — the switch of
    the row below, carrying no mode — and is the 404 beside the list when it does not.
  - `ib switch` and every other resolve that has to name one model answer a family name with its
    preferred member when there is one, and refuse it, with the id and the number of rows named,
    when there is not.
  - `ib doctor` prints one `note:` line per shared served id with its count, naming the preferred
    member when there is one.
  - The list of [`GET /v1/models`](#the-gateways-own-model-list) shows the shared id once, as the
    entry of the member this rule picks.
- Any name, routable, not the **pair** this port answers for:
  - The switch, fence then drain: the endpoint is fenced (nothing new is admitted). The port
    waits for what is **running** to end (a request queued when the fence landed is not
    cancelled: it waits for the switch's outcome, and the launch that lands answers it 503
    `stale_authority`).
  - The model the request named is stopped out of the way and started, and the request is then
    admitted, served, and its answer verified against the routed id. Its place on the model is
    taken after the switch and kept over the whole stream.
  - The switch is a lifecycle mutation of the endpoint, not of the request: the host is asked
    once per round, only on the quiet fenced endpoint, and concurrent requests naming the same
    target join that one attempt and ask nothing.
  - An attempt is never kept without an owner: a client that walks away mid-call leaves the
    attempt to the task that carries it, and that task settles it — the fence handed back, its
    own registry entry removed — so the next request for that target opens a fresh attempt and
    no target keeps an unanswered one.
  - Which of the two guards settles is one atomic decision: the handoff of a round is
    `ATTACHED`, `DETACHED` or `KEPT`, moved only by compare-exchange, and the side that finds it
    already moved settles the attempt, so a client that disconnects between the task's check and
    the leader's next poll leaves no ghost behind.
  - A writer of the endpoint's state that is not the fence's owner records its fact for the
    hand-back: the activity of the card and the target a policy update remembered, stamped with
    the id of the fence that recorded them.
  - The hand-back of that fence applies them and no other does. A `commit()` drops them, and a
    state a lease, a stop, a launch or a wake took over drops them with the fence, because that
    state's own words are what a client of it acts on and the launch that follows reads the
    activity of the model it started.
  - Every request the fenced endpoint turns away, whatever it names, answers 503
    `model_switching` with `Retry-After: 30`.
  - The dwell answers 503 `switch_dwell` with the seconds left, and a target whose switch just
    failed answers 503 `switch_backoff` for its window.
  - What the endpoint answers for is the **pair** a request resolves to — the model key and,
    when the name is a role, the mode it asks — and the peek that needs no switch, the fence,
    the drain and the dwell all read that pair.
  - The same model named in another mode is a switch, held by the dwell of the model that runs
    exactly as a switch to another model is.
  - The **backoff** is keyed by endpoint and model, not by the pair: a failed switch of one mode
    refuses that model for its window, in its other modes and by its plain key.
  - With `[settings].gateway_routing = "fixed"` this row is not taken: the same name, a family
    name while a stranger runs, and a role that asks another mode of the model that runs are
    answered 409 `model_not_served` before anything is fenced, and nothing is stopped or started
    for them. Every other row of this table is the same under both words.
- **Any** name, on a port with `[settings].gateway_routing = "loaded"`:
  - The model this port answers for — the one that runs, or the sleeping one the launch gate
    would wake — serves the request, and every row above that is about the name is not read.
  - A key, an alias, a served id, a role, a family name, a name of another model of the catalog
    and a name the catalog does not have are the same ask, and none is a switch, a fence, a 409
    `model_not_served`, a 409 `mode_not_applied` or a 404 `model_not_found`.
  - The `model` of the body the backend gets is the id that model serves, spliced as above, and
    the answer is verified against it. A body that names no model goes through unchanged.
  - A role's mode is not applied: nothing restarts for a name.
  - With nothing running and nothing to wake the body goes to the gate as it came, and the gate
    answers its own 503 (`stopped_by_user`, `model_not_loaded`, `gpu_lease_active`, ...) as it
    does on every port.
  - The rows that read no name stay: `duplicate_model_key` and `malformed_json` (400).
  - The day's figures count the request under the name it sent, and the event log says each
    distinct name once (`gateway_request_routed`, never once per request).
- Any name this catalog does not have (the name of an [archived card](configuration.md#modelsarchive)
  is one: the port's view carries no row of it; so is the name of a row that [cannot start as it
  is set up](#the-gateways-own-model-list)):
  - 404 `model_not_found`, and the answer's `data` is the public list of the models a client can
    name.
  - It is the rows of [`GET /v1/models`](#the-gateways-own-model-list) (one for each served id
    and each role name), and nothing that names a file, a path, a program, a hint, a history or
    a remote reference.
  - Each row carries `id`, `object`, `created`, `owned_by`, `engine`, `loaded`, `model_key`,
    `context_window`, `context_length`, `meta`, `aliases`, `roles`, `parallel_slots`,
    `slot_context`, `effective_slots`, `slot_policy`, `worker_pool`, `slot_admission`.
  - The 404 is the answer in every state of the launch whose view has rows, loaded, sleeping,
    stopped.
  - It is also the answer of the port's own models subtree: the document of a name the port has
    no row for, and any request whose path is below `/v1/models/`, are this 404 and never a
    proxy.
- Absent, `null`, or not text:
  - The model this port answers for: the one that is loaded; while none is, the one the launch
    gate would wake; and while it would wake none, the catalog's default, answered by the rows
    above (a default the port does not answer for is the switch).
  - The body the backend gets is the body the client sent, byte for byte (the port rewrites a
    `model` that is named, and invents none), and the answer is verified against the id that
    model is served under.
- A JSON value with non-blank text behind it:
  - Nameless, exactly as a body that is not JSON: no name is read, the port answers for the
    model it answers for, and the body the backend gets is the body the client sent, byte for
    byte.
  - The read is the one value and the blank space behind it — the end-of-input rule the count of
    the same body applies — so text behind the value is neither a second document nor a break
    part-way through: no name, no splice, no `malformed_json`.
- A **role** name, and the mode it asks is not the one the launch runs:
  - The switch of the same rules as any other name this port does not answer for, and the mode
    **rides the switch**: the host starts the model the role names with that mode's arguments,
    and the launch that answers is the mode's.
  - The mode is part of the ask from its first step, so the install, the routing view the launch
    publishes, the hibernation target the sleep remembers and the wake of a model that slept in
    that mode all carry the pair.
  - The port knows the launch by the mode the role named, the next request of the same role is
    served by it and relaunches nothing, and a sleep and a wake change nothing (R-7).
- A **role** name whose mode the model cannot apply:
  - 409 `mode_not_applied`, written by the routing table itself: the name is in the catalog and
    routes, the mode is not in the model's table.
  - Nothing of the lifecycle is asked for it — no fence, no drain, no stop, no start — and the
    model that serves keeps serving (R-7).
  - The catalog checked the same pair when it was read (`[roles]`), so this is the door the port
    answers on when a mode the row's table has no name for reaches it.


The body behind the name is the client's. The port writes two members and no
others: the routed `model` id, over the one span the visit recorded for it, and,
on a launch whose row says `pinned`, the `id_slot` its ledger chose. Every other
member travels to the backend as the client wrote it — its key, its value, its
blank space — and the port reads nothing out of it (but a picture, below), adds
nothing to it, strips nothing from it and refuses nothing for it (but that
picture).

That is R-13 in the half the port owns: vLLM reads the thinking budget
on the **request**, under `thinking_token_budget`, so the budget of one client is
that client's and never a number fixed at the start of a server. The launch
refuses a start argument that would fix it (see [Adapter
differences](configuration.md#adapter-differences)), and the field a request
carries reaches the engine untouched.

`reasoning_effort` is a member of the same
request and follows a different rule: it is also a parameter of a manual runtime
mode (`POST /mode`, R-7), and the port treats it as the client's field only. A
model whose engine declares no such field is answered the same way, because the
port has no request-field table to consult and the routing view names no backend.
What an engine does with a member it has no reading for is the engine's own
answer, never a refusal from the port.

A picture is the one thing read beyond the scalars the port owns. The visit looks, in
a body's `messages` and in its `input`, for a content part whose `type` is `image_url`
(chat completions), `image` (Anthropic-style messages) or `input_image`
(responses), and reads past the rest of the part, the picture's bytes included:
nothing is built, and a text that merely says `image_url` is a `text` and no part.

When the model the table routes the request to has a row whose `vision` is `false`
([the model rows](#images-in-the-model-rows)), the port answers 400
`vision_unavailable` itself, as the last step of the table: before the request is
forwarded, before a switch is fenced or started, and without a `Retry-After`. A
request the table refuses on its own account keeps its answer (the 404, the 409s),
and on a `loaded` port the model that serves is the one asked.

A row whose `vision`
is `true` or `null` is forwarded as the client sent it, byte for byte, and so is a
request with no picture for any row. The refusal reaches the event log as
`gateway_image_refused`, a warning that carries the model's key, at most once a
minute.

A switch is bounded: 60 s for the port to drain under its fence, polled every
20 ms, and every round a host answers `Waiting` to is separated from the next by
250 ms. A port that will not drain inside that bound answers 503
`model_switching` with `Retry-After: 30`, the streams it was draining are left
to finish in peace, the requests queued under the fence keep their places, and
the fence is handed back with the refusal: the endpoint admits again.

The fence of a switch that reached its host call is released only when that call
has finished — success, refusal or error — so a client that walks away mid-call
detaches the attempt: it runs to its end, answers the requests that joined it,
and hands the endpoint back after the lifecycle step that stops the running
model.

**The host call has a deadline of its own**, `[settings].gateway_switch_deadline_secs`
(600 s). It bounds the one lifecycle step — the credentials read, the preflight, the
stop and the start — and not the drain, whose bound is the 60 s above. The deadline
stands **beside the call**, not inside the request that started it: a leader
whose client walked away leaves the call running, and its expiry reaches the log and
the attempt's remaining waiters all the same.

Past it the requests that wait on the
attempt — the one that started it, if it is still there, and every joiner of it — get
the same 503 `model_switching` with `Retry-After: 30`, the deadline is written to the
event log, and **nothing is handed back**. The call is still running, and it owns
the fence, the attempt's entry, the switch window's place and the settlement. The
endpoint therefore stays closed under it, a later request for that target joins the
answered attempt and is refused at once, and no second host call starts at a model
the first one is stopping.

The call's own return settles the fence exactly as it
always did: committed for a switch that landed, handed back for one that did not,
after the host returned.

A state a switch never starts from — a GPU lease, a stop, a daemon going down, an
unavailable model, an endpoint this gateway does not serve — is answered with that
state's own words. The lease keeps its early 503 with the 30 s, refused before the
body is read, and the stop keeps its 503 with no `Retry-After`. The launch refused
by the memory preflight answers with the control API's 409 and its sentence
naming `ib switch --override`, and nothing stops: the model that was serving keeps
serving, the fence is handed back, and admission is open again. A switch whose
named model failed to start and left the fallback serving is 503 `model_unavailable`
naming both the model and the fallback, because the port does not answer for the
model the request named.

A routed switch's refusal names the model the request asked for and the state of
the port, never the failure's paths, programs or sentences. The host refusal reaches
the client as "this port could not start MODEL; the daemon's log says why" (503
`model_unavailable`), or the catalog-row words (409 `conflict`) when the row
cannot start what was asked. The host's own sentence goes to the event log
(`gateway_switch_failed`). The memory preflight's 409 is the one sentence told to
the client verbatim — it is the client's own decision coming back as guidance,
and it names no local path.

The client's decision about the memory preflight rides a header and nothing else:
`x-inference-brain-override: preflight` (the value trimmed, compared without regard
to case; any other value is no override). **On the public port that header is
ignored** until the token gains scopes: the door to the override is
`"override": true` on `POST /switch` (`ib switch --override`) on the control
socket. The header is stripped before the request reaches the backend in any
case, and no control key is read from, added to, or left in the body: control
never rides the body.

The ledger of an endpoint states itself once per launch, in a
`gateway_slots_admitted` row (info): the number of streams the port admits at
once, and whether that number is the slots the launch **states**, the gateway's
quota for a pool (emulated), or the count an engine that places its own requests
runs. It is one row per launch, not one per request, and it names no path,
program or model file. A launch that names no count opens no ledger, so it
writes no such row.

The host answers a switch once the new engine is spawned, not once it serves. A
launch that ends before it becomes ready — a truncated weights file, an engine
that refuses the model — is a switch that failed. The request that asked for it
hears "this port could not start MODEL; the daemon's log says why" (503
`model_unavailable`, with a `Retry-After` of the window's seconds left), or the
fallback's words above, with no `Retry-After`, when the fallback came up in its
place.

The target is on its `switch_backoff` window, so a client naming the broken row
again does not stop the port again, and the port is not left dead. Under the
default `recovery_on_unexpected_exit = "stay_stopped"` it parks the fallback
model (the hibernation document reads `sleeping`, nothing is loaded), so the next
request that names it, or names no model, loads it as a wake does, and a request
naming another model switches as usual. A fallback that is the failed model
itself is parked as well: a request naming another model still switches, and the
next request that names the failed model, or none, tries it once more.

A wake is held to the same window: the request that woke the parked model, and
every request that waited on that wake, hears 503 `model_unavailable` (not
`stale_authority`) when the launch ends again with nothing in its place, and the
window is armed and named in its `Retry-After`. Inside the window a request that
would wake that model is answered 503 `switch_backoff` with the seconds left and
starts nothing, so the broken engine is not launched once per request.

Only a launch that failed counts: the park after a failed load (also a fallback
parked asleep on itself, which is never read as a switch that landed) and a model
left unavailable. A GPU lease, a Stop or a shutdown that takes the port while a
wake or a switch loads is a state, not a failed start: the waiting request keeps
that state's own answer, no `gateway_switch_failed` is written and no window is
armed.

The switch records `gateway_switched` (info) when its launch is ready — never for
a launch that ended first — and `gateway_switch_failed` (warn, at most once a
minute per kind) when the host refuses it or its launch ends before it is ready.
The same kind is recorded for a host call that runs past
`[settings].gateway_switch_deadline_secs`, naming its deadline's seconds, **at error
and past the throttle**: one wedged lifecycle step is a fault of the deployment,
and no client can flood it. A gate's own refusal — a
lease, a stop — is a state and is logged as
neither. A port that already answers for the model the request named — another
request made this switch — records neither, and proceeds to its ticket.

A name of the client's own that a refusal repeats — the 404's name, and the id a
502 says the answer named — is cut to at most 128 characters with
an ellipsis. The answer says what the port refused, and does not echo the whole
of what the client sent.

A gateway whose view has no rows routes nothing, and it is the state of a
gateway the daemon has published to never: it forwards the body as it came, to
the port of its launch, and refuses nothing of its own. Every routed request is
one `gateway_request_routed` event, at most one a minute.

The answer of a routed request is checked against the route. A request that did
not ask for a stream, answered by a JSON body of a declared length, is read
whole — into one buffer, to the length the answer declared, and the gateway
holds an answer of at most four MiB to check it — and its `model` is the routed
id, and the client gets the backend's bytes.

An answer that names another model
is a 502 `identity_mismatch`, with a `gateway_request_routed` warning in the
event log naming both ids, and the backend's bytes reach nobody. An answer that
ends in the middle of the body it declared is a transport error, and the
request's place on the model is made uncertain by it, as on the streaming path.
An answer that names no model is not contradicted.

A request that asked for a
stream, and an answer whose length is not declared, are relayed frame by frame
and are never verified and never rewritten: what a backend streams is what the
client reads, and a client learns what it is talking to from `GET /v1/models`.

The model's lifecycle belongs to the control socket. A request of any method to
`/load`, `/unload`, `/models/load` or `/models/unload`, or to anything under them
(`/models/unload/x`), is refused with a 409 `model lifecycle is owned by the
Inference Brain control socket`, before it is read or admitted. The path is
compared as the backend resolves it, whatever its case: `//unload`,
`/./unload`, `/%75nload`, `/Models/Unload` and `/models\unload` are refused as
well; `/unloaded` and `/models/reload` are other routes and go to the backend.
The prefixes are taken from the root of the path: a backend started with an API
prefix of its own (llama.cpp's `--api-prefix`) is not covered.

### Parallel streams: the slot ledger

A launch that runs several slots runs several requests at once, and the port
admits them **one slot at a time** (R-9). The ledger is the
gateway's own count, layered above the per-endpoint queue of the hibernation
gate: the gate admits a request and gives it its turn, and the ledger then
decides how many of the requests the gate has **started** may be at the model
together. It is not a lifecycle authority. It
advances no epoch, holds no fence, and takes no lock the gate's counters feed, so
a manual unload, a routed switch and the `uncertain` accounting see every request
the ledger is holding; and because it can only narrow concurrency, what it lets
through is never more than the launch states. Over-admission is what the engine's
own queue is for (`overload: Queue`), and that is latency, not loss.

The shape of the admission is derived from the facts the row already publishes,
and the row states it as `slot_admission`:

| `slot_admission` | The launch | What the port does with a request |
| --- | --- | --- |
| `pinned` | **states** a count of two slots or more, and its backend declares `pin: true` (llama.cpp) | The ledger hands out slot numbers, and a request is queued **on the slot its body names**. Detail below |
| `count` | the engine places its own requests: a launch that states one slot, a launch whose count is the engine's own default (a llama.cpp row with no `-np` runs four slots it never stated), and any backend that declares no `pin` | Admitted by number, the count the launch runs. A client's `id_slot` names the ledger nothing, and no body is **ever** rewritten: the engine places its requests, and on a pin-capable launch that is the only way a slot gets chosen. It is also why the port writes no `id_slot` into a launch that states no count: such a launch has a live conversation cache, and a slot number written into one of its requests is the archive's own refusal ([Hibernation](hibernation.md#parallel-streams-and-the-slot-ledger)). |
| `emulated` | a worker pool: the catalog's pool token **and** a stated count of two slots or more (R-10) | The pool shares its context, so one request may hold what another leaves and the slots are not equal. The gateway's quota — **4** streams at once, and never more than the count the launch states — stands in for them. The row says `emulated`, and the port writes one `gateway_slots_admitted` row per launch naming the capacity and saying whose number it is. A client's `id_slot` names the quota nothing, and no body is rewritten. |
| `unbounded` | names no slot count at all | The port names no capacity, opens no ledger and admits every stream, which is what it did before the ledger: a limit the launch does not state is not the gateway's to invent. No `gateway_slots_admitted` row is written for such a launch, because there is no number to state. |

Detail of the longer cells, one per row:

- `pinned`:
  - A request whose `id_slot` is an integer in `0..count` takes that slot; when a live
    stream holds it, the request queues in the ledger's line, in order, and is served on
    the slot it asked for.
  - The line is served from its head: a request pinned to a busy slot holds the line,
    and nothing runs past it while other slots stand idle — the price of taking a
    client's pin at face value, and one reason a launch that states no count is never
    pinned.
  - A request that writes `-1`, `null` or no `id_slot` at all takes the lowest free
    slot, and the number is written into its body with the same in-place edit the routed
    `model` is written with — charged to the body budget before a byte of the copy
    exists, and the `Content-Length` put in step.
  - The lowest free place is the **gateway's** choice, and a launch that would have
    picked its own slot by prefix similarity (llama.cpp reusing a KV prefix across the
    turns of one conversation) is told which slot to take, so multi-turn clients of a
    pinned launch lose that choice.
  - Any other value — a number the launch has no slot for, a **negative that is not
    `-1`**, a string, a truth, a float — is **not** the client's word for "you choose".
    The port writes nothing, the body reaches the backend as its client wrote it, and
    the engine answers the request as it answers a name it does not serve.
  - Such a request is counted all the same, against a free place.

A slot is released at the backend's **upstream EOF**, the lifetime of the
request's place on the model. A client that closes its connection cancels its
request: 0.1 s later the port closes the connection to the backend, which is how an
engine learns to stop, and the slot is free. An engine that ignores a closed
connection goes on computing, and the next request waits inside the engine. A
request that finds every place running takes a place in the line and waits.

**The place in the line is the waiting request's own**: it is given back when the
request is dropped — the client that went away before its request was forwarded, a
request that gave up, and a future hyper cuts short at any of its `.await` points.
And the next place is granted, so no abandoned request stands at the front of an
endpoint's line.

A line that is full answers 503 `slots_full` with `Retry-After: 1`, and a wait
outlasted is the 504 `queue_timeout` of the gate — the **same** bound, run from the
place in the line, which is taken after the turn. A request can wait the 1800 s at
the gate and the 1800 s in the ledger's line, and both ends answer 504
`queue_timeout`.

The bound of the line is a **hard** bound: a
place that comes free behind a full line belongs to the head of that line, and
the one request the bound never refuses is the one the ledger serves **at once**
— a place standing free with no other place ahead of it.

The line is entered in the **gate's order**: a request takes its place
only after the gate has given it its turn — `try_start` succeeded — so the ledger
numbers no slot for a request the gate has not started, and the gate's serial
native-cache rule never waits on a place the ledger is holding back. A request
that waits for a slot is counted as **running** by the gate, so the unload fence
and the `uncertain` accounting never under-count it.

Inside the line a place stands at the hibernation queue's **ticket** of its
request, which is monotonic, and a grant serves its head: the line is kept in the
gate's order, and no request waits behind one the gate would have served first.

And the ledger is **epoch-ordered**: a ledger is replaced only by a claim of a
newer launch, so the tickets it holds and the places it queued survive a demand of
the same epoch that reads the row another way.

And a claim of an epoch the ledger has
moved past, or a request whose permit is no longer the lifecycle's own, ends at
once with the gate's cancellation. That is 503 `stale_authority`, the same answer
`try_start` gives a ticket whose launch is gone, instead of waiting out the
1800 s bound of the queue with a place in the line.

The launch's losses stay its own. A launch that states several slots gets no
slot-save path, no snapshot when it is switched away, no switch cache and no
prompt cache ([Configuration](configuration.md#worker-pools),
[Hibernation](hibernation.md#what-can-be-saved)), and the ledger restores none of
that: it admits requests to the slots, it saves nothing in them.

What the ledger numbers rides the body the host is asked to prepare a conversation
from, and the archive's own rules then apply: the port writes a slot number only
into a request of a **pinned** launch, which is a launch that states two slots or
more and therefore has no conversation cache at all. A client's own `id_slot`, on
a launch of one slot, reaches the archive in the body and is the archive's refusal
(`SlotNotZero`). That is [Hibernation and context
cache](hibernation.md#parallel-streams-and-the-slot-ledger).

### The gateway's own model list

`GET /v1/models` is answered by the gateway, in every phase of the launch, from
the routing view the daemon publishes to it. The backend's own list is not
proxied: in the `Loaded` phase the port answers with its rows too, so the answer
of **this** route never names a file, a program, a model directory or a machine
path.

The read asks for no place in the queue, wakes nothing, dials no backend,
and never waits on a lifecycle lock: the port answers from the newest
view it has been given, and a view of a launch that is gone is answered from
while the refresh it asks for runs behind the answer.

Only a gateway nobody has
**ever** published to has no rows at all to answer with, and that read waits for
the first publish at most two seconds and then answers with what it has. A
`POST` to that path is an inference request like any other, routed and admitted
by the table above.

The subtree below the list is the port's own as well: `GET /v1/models/{id}` is
answered with **that row** — the same object one entry of the `data` above
carries, from the same derivation, and not wrapped in a list. It is for a name
the view resolves the way the routing resolves a request's `model`: the key, an
alias, the id its server reports, a role name, in that order and case-sensitively.

One difference: the document of a **family name**
(a served id several rows share) is the **entry the list shows for that id**,
below; ask for a key to read one model of the family. A name the port has no row for is the 404 of
that table, `model_not_found`, and its `data` is this list: the same pointer, so
a client that asked for a document reads the rows the port has.

**Nothing below
`/v1/models/` is proxied**, whatever the method and in whatever phase:
`POST /v1/models/{id}`, and a longer path under the list —
`/v1/models/beta/chat/completions`, `/v1/models/unload` — are that 404; the port
dials no backend, wakes nothing and asks for no queue place for them. The path
is read as a backend resolves it, so no spelling of the document route steps
around the rule.

`/props`, `/slots` and every other path are not answered here:
while a model runs they reach the backend, which reports its own facts there,
and in a phase where nothing runs the gateway's 503 names the state of the
launch, as above. R-2 puts this list, and the row it answers for one model,
under the gateway's allowlist; the sibling routes are a separate decision.

The list has **one entry for each served id**, in the catalog's order of the first
row that reports the id, and then **one entry for each role name**, in the catalog's
order of the rows that carry the roles (below). **The model the port answers for comes
first**, under its served id, whatever `gateway_routing` says (`route`, `fixed` or
`loaded`): the model that runs, and while none does, the sleeping one the launch gate
would wake.

The entry is the one the rule below picks for its id, so for a model of a
family it is the family's entry; every other entry keeps the catalog's order, and a port
that has nothing to answer for lists the catalog as it is. A client that names the first
model of the list names the model that serves.

Under `fixed` and `loaded` the rest of the
list is still the catalog: the port lists what it knows, and says which one serves by the
order and by `loaded`. The row of a sleeping model states `loaded: false`, as it does
elsewhere.

An entry is a row **derived** from a
model's facts and never written by hand. A key that is not a field of the row type
cannot be put into an answer of this port, which is why `local_path`, `file`, `backend_program`, `hint`,
`performance_history` and `model_ref` never reach it, in the list or in the 404
beside a refused name.

**A row that cannot start as it is set up is not listed.** A row whose model and
engine are on the PC but whose launch a start would refuse is no model a client can
be served by. The start would refuse it when the adapter refuses its arguments (a
Strata row of an older build without its pack), or a file its arguments name is
missing (an Edge0 folder without one of its members).

The port's view carries no row of it, as of an archived card, so it is absent from
the list, its names and role names are names of no model (the 404 above), and the
desktop's card says why and offers the way out.

The judgment is the
default launch's plan and the start's artifact check (stat-level, read with the model list); the
engine's own completeness check runs at the start. The model that runs is always listed. A row
whose model file or engine is not on the PC is listed as before.

**A served id that several rows report is listed once.** A catalog may carry many
entries that serve under one name (a model in several contexts or builds behind one
id, a family name); a client that reads the list sees that name once
instead of once for each entry. The entry is the row that **stands for** the id, with
that row's own `context_length`, `loaded` and `engine`, chosen by the rule that routes
a request for the id, so the list never shows one row for an id
and sends the id to another:

1. the model the port answers for, when it is one of the rows that report the id: the
   model that runs, and while none does, the model the launch gate would wake;
2. else the row that aliases the id, the family's preferred member;
3. else the catalog's default model, when it reports the id;
4. else the first of those rows in the catalog's order (a request for the id is the
   404 in that state, and the document of the id has always been that row).

The rows an entry stands in for are **not listed**, and nothing about them changes:
each stays reachable under its own key, its aliases and its role names, in a request's
`model`, in `GET /v1/models/{key}` (that row, listed or not) and in `POST /switch`.
For a shared id, `GET /v1/models/{id}` is the entry the list shows for it, the very
object of the list. The list beside a refused name (`data` of the 404) is the same
list. An id that one row reports is that row, as before.

**A role is an entry of its own.** A role is a name a client sends in `model`, so every
role is listed: the role's name as the `id`, with the `context_length`, `loaded`, `engine`
and every other fact of the row the role routes to.

That is the row that carries the role,
because a request for the name goes to it (R-7), and not the row that stands for the served
id of its family. A role of a member of a collapsed family is therefore listed whether or
not that member stands for the family's id, and so is a role of the member that does, and a
role of a row that is alone under its id.

The entry names that row by its `model_key`, its
`aliases` and its `roles`, as any other entry of the row does. The entries of the roles come
after those of the served ids, in the catalog's order of the rows and, within a row, the
order of its role names. Nothing is listed twice: an id is one entry, and a name that is
already an id of the list, or that an earlier row resolves first, is not listed again as a
role.

The routing is unchanged: a request for a role name is answered as the table above
says. `GET /v1/models/{role}` is, as it always was, the row the role routes to, under that
row's own served id.

| Key | Meaning |
| --- | --- |
| `id` | The id a client sends for the model and its server reports it under: the catalog's `served_model_id`, else the first alias, else the key; or, in the entry of a role, the role's name. |
| `object` | Always `model`, the OpenAI spelling of a list entry. |
| `created` | Whole seconds since the Unix epoch of the moment the daemon **loaded the catalog** these rows come from: the same value in every row of one answer, the same value across requests, and moved only by a catalog reload. It is the OpenAI model object's `created`, and it names no file, no directory, no program and no machine. |
| `owned_by` | Always `inference-brain`, for every row and every engine: the port answers for the model, not for an artifact, and the word does not change with a catalog edit or an engine change, so a client may key on it. The engine is the row's `engine`. |
| `engine` | The engine kind that runs the model: the catalog's `backend_kind`, one of `llama-cpp`, `vllm`, `ninfer`, `freetoken`, `strata` or `polystrata` (a PolyStrata row keeps its own word, while `GET /models` also states the family it belongs to as `engine_family`). |
| `loaded` | Whether this is the model the daemon runs: its launch is up. Detail below |
| `model_key` | The catalog key, so a client can name the model it means without the file. |
| `context_window` | For Basalt, the context available to one request. For other engines, the context stated in the catalog. |
| `context_length` | The same number as `context_window`, under the name OpenAI-compatible clients read the context of a model by. For engines other than Basalt this is the context the launch is **asked for**: the catalog's `context`, for every row, loaded or not. A `-c` or `--ctx-size` that a preset, a mode or a request adds to the launch is not reflected. |
| `meta` | An object with one key, `n_ctx`: the same number again, where llama.cpp-style clients read it. It states no vocabulary size, parameter count or file size: those would be facts of an artifact. |
| `aliases` | Every alias, in the catalog's order: names this port routes a request by. |
| `roles` | The role names that resolve to this model, and are routed by it: a request whose `model` is one of these names is answered by this row's model (R-7). The names are the keys of the catalog's `[roles]` table, the same words the control socket's `GET /models` states with each model and mode. A role's mode is no key of this row: it is a fact of the catalog's mode table, read by the routing and never published. |
| `parallel_slots` | Requests the launch runs at once, as its arguments state them; `null` when it states no positive count. The words are the same as the row of `GET /models` of the same name. |
| `slot_context` | Tokens one slot can count on; `null` when it cannot be derived, which is whenever `parallel_slots` is. |
| `effective_slots` | Requests the server will run at once: the stated count, else the engine's own default; `null` for an engine with no count to name. |
| `slot_policy` | `split_evenly`, `shared_pool` or `replicated`; `null` for an engine that does not divide its context. |
| `worker_pool` | Whether this launch is a worker pool. Detail below |
| `slot_admission` | How this port admits parallel streams to the launch's slots, **derived** from the facts above (`pinned`, `count`, `emulated`, `unbounded`; R-9). Detail below |
| `vision` | Whether the model's launch reads images. Detail below |

Detail of the longer `Meaning` cells, one per row:

- `loaded`:
  - At most one model is loaded, and none while nothing runs (stopped, asleep, or
    unloaded): the entries that are `loaded` all state that one model, under its
    served id and under its role names.
  - A model whose process is up but still loading is loaded; its first request
    waits until it answers.
  - The marker is as new as the publish the list is read from: a read in the
    instant of a switch can still show the model that ran a moment ago, and the
    next read shows the newer publish.
- `worker_pool`:
  - **derived** from two facts that must both hold: the catalog's `swarm` token on
    the entry, and a stated count of 2 or more slots (`effective_slots`).
  - The token keeps its spelling in the catalog and is never a key, a value, or a
    word of this port's answer.
  - A row tagged `swarm` whose launch runs one slot claims nothing; an untagged row
    claims nothing, and that includes the llama.cpp row that names no `-np` and
    runs the engine's default of four slots, which is an ordinary model of one
    server.
  - The rows marked here are the rows `doctor` holds to the worker-pool rules.
- `slot_admission`:
  - `pinned` is the backend's `pin` declaration **and** a stated `parallel_slots`
    of two or more: the port numbers the slots and writes `id_slot` into a request
    that named none, `-1` or `null`.
  - `count` is every other launch with a count to admit by — a stated one slot, a
    count that is the engine's own default, or a backend with no `pin` declaration —
    admitted by number with its bodies left alone.
  - `emulated` is a pool whose unequal slots the gateway's quota of 4 stands in
    for.
  - `unbounded` is a launch that names no count, where the port names no capacity.
  - The number behind the word is `parallel_slots` for a pinned launch and
    `effective_slots` for the rest, capped by the quota for a pool and by the
    port's 256 connections.
- `vision`:
  - `true` when it loads a picture reader, `false` when it does not (an engine
    that can be told to read images and a launch that does not, or an engine that
    reads none), `null` when the engine decides by the model whether it does and
    the port does not know.
  - The same word as the `vision` of the row of `GET /models`, and a role's entry
    states the word of the row it routes to.

An entry looks like this (a model that runs, one that does not, and the role of the first):

```json
{"object": "list", "data": [
  {"id": "served-big", "object": "model", "created": 1700000000, "owned_by": "inference-brain",
   "engine": "strata", "loaded": true, "model_key": "big",
   "context_window": 262144, "context_length": 262144, "meta": {"n_ctx": 262144},
   "aliases": ["big-alias"], "roles": ["big-role"],
   "parallel_slots": null, "slot_context": null, "effective_slots": null, "slot_policy": null,
   "worker_pool": false, "slot_admission": "unbounded", "vision": true},
  {"id": "served-mid", "object": "model", "created": 1700000000, "owned_by": "inference-brain",
   "engine": "llama-cpp", "loaded": false, "model_key": "mid",
   "context_window": 32768, "context_length": 32768, "meta": {"n_ctx": 32768},
   "aliases": ["mid-alias"], "roles": ["mid-role"],
   "parallel_slots": null, "slot_context": null, "effective_slots": null, "slot_policy": null,
   "worker_pool": false, "slot_admission": "unbounded", "vision": false},
  {"id": "big-role", "object": "model", "created": 1700000000, "owned_by": "inference-brain",
   "engine": "strata", "loaded": true, "model_key": "big",
   "context_window": 262144, "context_length": 262144, "meta": {"n_ctx": 262144},
   "aliases": ["big-alias"], "roles": ["big-role"],
   "parallel_slots": null, "slot_context": null, "effective_slots": null, "slot_policy": null,
   "worker_pool": false, "slot_admission": "unbounded", "vision": true}
]}
```

For the model that serves, `effective_slots` and `slot_policy` are the facts of
the launch that runs; for every other model they are the default preset's.
`parallel_slots` and `slot_context` are the catalog row's own numbers — what the
entry launched with the default preset states — for every model, the loaded one
included, as in `GET /models`. Which entry is loaded is the `loaded` key: after a
switch the list is the newer publish, and the model that serves is named by it.
What **answered** a request is pinned by the identity check of that request's
answer (`identity_mismatch` above), not by the list. A gateway the daemon has
never published to has no rows, and answers an empty `data` in every phase.

## Optional controls

`POST /mode` selects a configured model's supported runtime mode. Runtime modes
are model-specific; they are not universal inference-backend controls. A preset mode
that the model's profile has no row for is refused with `400`, and the refusal lists
the modes the profile has: the rows a catalog declares as data, not the names of the
built-in tables.

`POST /context-probe/estimate`, `POST /context-probe/start`,
`POST /context-probe/cancel`, and `POST /context-probe/apply` support a
llama.cpp context probe; `GET /context-probe` reports it. Starting a probe runs
inference; applying a recommendation edits configuration. Use them explicitly
after reviewing the CLI/probe options, rather than during setup validation.

The desktop window does not send the three that start, estimate and cancel as raw
requests (its door refuses every raw `ControlAction::Request`). The product service
writes them from the typed action `ControlAction::ContextProbe` (a `ProbeCommand`:
`Estimate`, `Start` and `Cancel`, each with a model, the preset it is loaded with
and, for a start, a depth of `quick` or `deep`). It writes them under the operations
lock and the lifecycle permission, so the body is exactly `model`, `preset` and
`profile` ([architecture](architecture.md)).

`POST /context-probe/apply` has no window door: the window
adopts a recommendation by moving its own slider.

`POST /context-probe/apply` writes the last recommendation, a total in tokens, into the
catalog and answers `applied_context`. A row with a `context` key gets the total there. A schema 2
row that states `context_per_slot` instead gets that key set to the total divided by `slots`,
rounded down, where its slot policy splits the context; `applied_context` is the context the row
loads with afterwards, which is then below the recommendation by less than `slots`. The row is never
converted from one form to the other, and only that number changes in the file. A total above
4294967295 or below the slot count, a `context` that is not a whole number, a profile in a
catalog without `schema`, and a row that the user catalog also defines (it would win, so the edit
would change nothing) are refused; [Configuration](configuration.md#modelsprofile) has the rules.

The bodies are typed in `src/protocol/requests.rs` (`ModeRequest`, `ProbeRequest`), which the
daemon and the clients of this crate share:

| Route | Body |
| --- | --- |
| `POST /mode`, a preset | `{"mode": "fast" \| "coding" \| "thinking" \| "deep" \| "instruct", "preserve_thinking": bool?}` |
| `POST /mode`, parameters | `{"mode": "manual", "params": {..}}`. `params` takes `temperature`, `top_p`, `top_k`, `min_p`, `repeat_penalty`, `presence_penalty`, `frequency_penalty`, `dry_multiplier`, `mirostat`, `reasoning_budget`, `reasoning_budget_message`, `reasoning` (`"on"` or `"off"`), `reasoning_effort` and `preserve_thinking`; any other key is refused. A preset takes no `params`, and manual takes no top-level `preserve_thinking` |
| `POST /context-probe/estimate` | `{"model": str, "preset": str?, "profile": "quick" \| "deep"?}`; `preset` is `balanced` when absent; a `profile` is checked and otherwise unused |
| `POST /context-probe/start` | `{"model": str, "preset": str?, "profile": "quick" \| "deep"?}`; `profile` is `quick` when absent |

A body that cannot be read answers `400` on `/mode` and `/context-probe/estimate` and `409` on
`/context-probe/start` (the status is the route's, not the message's), with the reason as the
`error`.
