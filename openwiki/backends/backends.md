---
type: subsystem
title: "Backends: llama.cpp, vLLM, NInfer, FreeToken, Strata, PolyStrata, Edge0, Basalt"
description: How inference-brain models the eight supported inference servers as data (BackendKind, capabilities, EngineSpec), the adapter that builds each launch command, engine build feature detection, slot and cache differences, telemetry sources, and installer recipes.
tags: [backends, adapters, capabilities, engine-spec, llama-cpp, strata]
sources:
  - id: openwiki-source-c29bc6dfd886ca7eb984d7c8
    resource: repo://src/backend_kind/basalt.rs
  - id: openwiki-source-5c66c7317c0f1a35d79ee9b8
    resource: repo://src/backend_kind/capabilities.rs
  - id: openwiki-source-7686be0bf5bda968e88fd4af
    resource: repo://src/backend_kind/edge0.rs
  - id: openwiki-source-d58b4f03bcc04c5434a029b9
    resource: repo://src/backend_kind/engine.rs
  - id: openwiki-source-0da096e288e7ec6563bc342e
    resource: repo://src/backend_kind/features.rs
  - id: openwiki-source-8cdfbf8e2f96cb938788d40a
    resource: repo://src/backend_kind/mod.rs
  - id: openwiki-source-24eea5a77b1411d795f51398
    resource: repo://src/backend_kind/polystrata_knobs.rs
  - id: openwiki-source-7febf052cefe8e2330772f80
    resource: repo://src/backend_kind/strata_knobs.rs
  - id: openwiki-source-eb22a0176de72831585cf240
    resource: repo://src/backends/adapter.rs
  - id: openwiki-source-b5c7b3fb9271d2b3c95b216b
    resource: repo://src/backends/builds.rs
  - id: openwiki-source-b4aed7352e4af5a562899432
    resource: repo://src/backends/common.rs
  - id: openwiki-source-e135e44b3250fb12344456ab
    resource: repo://src/backends/mod.rs
  - id: openwiki-source-2dc8f0678bd672a52ea772cf
    resource: repo://src/backends/ninfer/mod.rs
  - id: openwiki-source-9aec371a92d55af8268025b9
    resource: repo://src/backends/ninfer/request_log.rs
  - id: openwiki-source-b94777ac9d16d3eec7c7f8d3
    resource: repo://src/backends/ninfer/telemetry.rs
  - id: openwiki-source-2dc5a9a75f75f23f69d6d3e5
    resource: repo://src/backends/polystrata.rs
  - id: openwiki-source-35bb2a40b9267cd25ff2cbb5
    resource: repo://src/backends/strata.rs
  - id: openwiki-source-4c86de5c06b4ff971837dbf8
    resource: repo://src/inference_gateway/slots.rs
  - id: openwiki-source-e1a8c1238460a824f08c9f08
    resource: repo://src/product/recipes.rs
generated: { by: "dsh", at: "2026-12-06T17:06:24.581Z" }
verified:
  - by: openwiki/0.6.1
    at: 2026-12-06T17:06:24.581Z
---

# Backends

Eight server kinds exist, as the variants of `BackendKind`
(`src/backend_kind/mod.rs`): `llama-cpp`, `vllm`, `ninfer`, `freetoken`,
`strata`, `polystrata`, `edge0` and `basalt`. The catalog's `backend_kind`
field uses these serde
names, which `as_str` and `FromStr` repeat; `BackendKind::ALL` lists them in
declaration order and a test keeps the list complete.

The design rule is **differences are data, not branches**. A call site that
needs to know what a backend can do asks `BackendKind::capabilities()` or
`BackendKind::spec()`; it never matches on the kind. Only the adapter registry,
the product install recipes and the legacy-key migration in `config` still
match on the kind.

## The record each backend declares

`src/backend_kind/capabilities.rs` holds one `BackendCapabilities` constant and
one `EngineSpec` static per kind (`src/backend_kind/engine.rs` defines
`EngineSpec`). The capabilities answer what the daemon may do with the server:

- `http_shutdown`: a native HTTP shutdown to call before the process group is
  terminated (Strata and PolyStrata: `/unload`, 25 s).
- `slots_path`, `prompt_cache`, `conversation_cache`, `prompt_cache_writeback`:
  whether slot state can be saved and restored (see
  [hibernation and caches](../caches/hibernation-and-caches.md)).
- `parallel_slots` and `slot_context`: the flags that set the concurrent request
  count, its single-slot value and limit, the engine's default when none is
  stated, what happens when every slot is busy (`Overload`), what turns off while
  several slots run (`disables`), and how context maps onto slots (`SlotContext`:
  split evenly, shared pool, replicated, or undivided).
- `artifact_policy` (required file, required directory, remote or file),
  `process_group`, `restart_modes`, `context_probe`, `weights_in_vram`,
  `gpu_layer_offload` and the `telemetry` strategy.
- `fit`, `profile`, `vision`, `kernel_jit`, `inspect` and `sample_thinking`: the
  placement rule the memory estimate follows, the engine's memory profile, how a
  picture reader is switched on, a JIT declaration, a completeness tool and how
  the short sample names its thinking level.
- `request_fields`: the fields of the **request** the engine reads for itself,
  each a `RequestField` (the JSON key and the start arguments that would fix it
  for every request). Only vLLM declares one, `thinking_token_budget`, with the
  spellings `--thinking-token-budget` and `--thinking_token_budget`. The
  adapter refuses such an argument in the catalog row, the preset or the launch
  request (`backends::common::reject_request_fields`, error
  `LaunchError::RequestFieldArgument`, which names the source), because a
  client's own number must not be decided once at start for every request. The
  public gateway injects no request field and strips none; the client's member
  travels to the engine untouched (see
  [routing](../gateway/routing-and-models.md)).

The `pin` flag of `parallel_slots` says whether a request may name its slot
with `id_slot`. Only llama.cpp declares it. Together with the slot count a launch
**states**, it decides how the gateway admits parallel streams (`pinned`,
`count`, `emulated` or `unbounded`); see
[switching and slots](../gateway/switching-and-slots.md).

The `EngineSpec` adds the rest of the record: the family and variant, the
readiness rule, the artifact arguments, the listen flags, the launch hooks (slot
cache flags, metrics flag, request-log flags), the `features` rules, the typed
`knobs`, `reserved` options, the constraint `rules`, `telemetry_schemas` and
`qualified_versions`, the label and project URL, the file rules, the KV types
and rules, and how the engine's parser reads long options
(`long_option_underscores`, `long_option_prefixes`).

| Kind | Readiness | Slots and context | Prompt and conversation cache | Native shutdown | Telemetry |
| --- | --- | --- | --- | --- | --- |
| llama.cpp | Log markers (`main: starting the main loop...`), 1,800 s allowed | `--parallel` or `-np`; auto is 4 slots with a unified KV cache; context split evenly | Yes (single-slot launch); no writeback | None | `/metrics` (the adapter adds `--metrics`) |
| vLLM | `GET /health`, 1,800 s (it compiles its graphs first) | No slot option read | No | None | Unsupported |
| NInfer | `GET /health`, 30 s | `--max-concurrency`, at most 8, one KV pool shared; overload answers 429 | No | None | Request log (JSONL file the launch names) |
| FreeToken | `GET /health` with `status: ok` and `maintenance: serving`, 1,800 s | No slot option read | No | None | Polled `/v1/stats` endpoint |
| Strata | `GET /health` with `loaded: true`, kept monitored after ready; restore waits for `/status` `busy: false`; 1,800 s | `--batch` or `--slots`, 0 to 8, context replicated per slot | Yes, with staged writeback | `/unload` | Strata metrics |
| PolyStrata | `GET /health` with `loaded: true`, monitored | Same flags as Strata, context replicated | No | `/unload` | Strata metrics |
| Edge0 | `GET /health` with `loaded: true`, monitored; 1,800 s | No slot option read | No | None (the proxy stops the engine by signal) | Strata metrics (the engine's `/metrics` passes through) |
| Basalt | `[server] ready` and `GET /health` with `loaded: true`, monitored; 600 s | `--parallel`, 1 to 64; context split or replicated (`--slot-full-context`) | No | None | Basalt metrics (the server's `/metrics`) |

Strata and PolyStrata share one `engine_family` (`strata`); PolyStrata is its
`poly` variant, declared by a `variant_rule` that detects which engine a runtime
holds so `ib doctor` can note a catalog kind that disagrees with the runtime.
Edge0 and Basalt keep their own wire ids and families: Edge0's `edge0-infer
serve` proxies its `edge0-strata` engine, Basalt's `basalt serve` starts a fork
of Strata on a port of its own.

## The adapter per backend

`src/backends/` has one module per server, each turning a catalog row, a preset
and a launch request into a `LaunchCommand` and holding only what is particular
to that server: `llama_cpp.rs`, `vllm.rs`, `ninfer/`, `freetoken.rs`,
`strata.rs`, `polystrata.rs`, `edge0.rs` and `basalt.rs`. Shared steps live in
`backends/common.rs` (preset resolution, defaults the model and request did not
set, refusal of options a backend owns, identity and port, assembling the
command). Beside them sit the helpers a launch shares: `managed.rs` (the options
a launch sets itself), `program.rs` (where an engine's server program is and how
it names its version), `python_environment.rs`, `vllm_tools.rs` (the tool-call
parser tokens of vLLM), `llama_retired.rs` (the `llama-server` options upstream
removed) and the Strata model forms (`strata_own.rs`, `strata_qwen4.rs`,
`strata_mtp.rs`, `strata_ple.rs`, `strata_inkling.rs`).

`backends::adapter` is the registry. Each adapter is a type implementing
`EngineAdapter`, pairing the kind's `EngineSpec` with `render(&RenderInput)`,
`program()`, `prepare_telemetry()` and `passed_on()`. `launcher::build_command`
reaches it through `adapter(kind)`. Building a command is pure: it reads the
catalog and the request, creates no directory and starts no process. See the
[launch pipeline](../launch/launch-pipeline.md).

What each adapter specifically does:

- **llama.cpp** builds `llama-server` arguments: model file, alias, optional
  multimodal projector and context. The typed knobs and the raw arguments go
  through the same rules; a context option is dropped so the chosen one wins.
  It adds `--slot-save-path` when the prompt cache is enabled so a switch can be
  recovered. Options upstream removed are refused or left out
  (`llama_retired.rs`).
- **vLLM** builds `vllm serve`, adds host, port, served model name and
  `--max-model-len`, and removes nothing. Of a preset only a context option in
  llama.cpp spellings is read; `passed_on` names what is not passed on. For a
  local model folder `vllm_tools.rs` decides which tool-call parser token
  checks apply.
- **NInfer** builds the `ninfer` server command and writes `--max-context` and
  `--kv-capacity` itself, removing them from every other source; the byte-based
  upstream CLI takes the budget through `--context-capacity`. Its
  `prepare_telemetry` hook creates the request-log JSONL through a directory
  descriptor, pins its identity and re-checks it just before spawn; a log that
  cannot be prepared leaves the launch running without telemetry.
- **FreeToken** runs the Python `freetoken` CLI via `python -c`, passes the
  context twice as the server names it, and fills in `--gpu` from the host
  overlay when no source carries one. Options the adapter owns are refused in all
  three sources, matched the way argparse does.
- **Strata** embeds `strata_adapter.py` (`include_str!`) and accepts only options
  the Strata knob rows declare, each judged by its row's rule. `--pack` is
  required and `--mtp` optional; a folder `--mtp` names that is not complete
  leaves the launch without it. With the prompt cache on it adds the slot save
  path and a per-model expert-profile save file.
- **PolyStrata** embeds `polystrata_adapter.py`, which writes a private run
  config and hands control to the installed server; it keeps a private copy of
  learned expert counts under the prompt-cache directory instead of editing the
  checkout.
- **Edge0** builds `edge0-infer serve`: the model folder (`--model`), the served
  model id (`--alias`), the loopback host and the port Inference Brain assigns,
  the row's context (`--context`, which `serve` passes on as the engine's
  `--max-context`) and `--device cuda:<index>` when the host names a card.
- **Basalt** builds `basalt serve MODEL.basalt` with the model positional. It
  always passes `--alias`, because a request that names another model is refused
  with 404 `model_not_found`.

Unsafe or contradictory input is a typed `LaunchError`, never silently dropped
(`--skip-weight` and `--tail-skip` are refused for PolyStrata because they change
answers).

## Engine builds and feature detection

What an installed engine can do is read, not assumed. `backends::builds`
(`EngineBuilds`) evaluates the `FeatureDecl` rules declared in each `EngineSpec`
(`backend_kind/features.rs`): `FileExists`, `FileContains`, `ProgramContains`,
`JsonField`, `VersionOutput` and `SourceHashes`. A rule that cannot be evaluated
leaves its feature `Unknown`, shown as unverified and never as missing.

- A catalog load asks the builds to refresh; one background prober thread reads
  the rules, one pass at a time, and a refresh asked for during a pass replaces
  the one waiting. A reload never waits for it.
- It never runs under the Supervisor lock, and it asks the supervisor with
  `try_lock` right before it would start a process, so no probe starts next to a
  serving model.
- Process probes go through an owned, deadline-bound `ProbeHost`; each probe has
  a deadline and starts only if enough of the pass budget remains.
- A launch plan asks `build_for`, which answers from memory with the static build
  (every declared feature `Unknown`) for a runtime nothing has been read from, so
  it is safe under any lock.
- A version outside the spec's `qualified_versions` is `Untested`, a warning.
  Strata's staged-capture prompt-cache qualification evaluates the same
  declarations from files only, so the decision is the one the rules make.
- `EngineBuilds::read_now` runs one pass on the caller's own thread for a caller
  with no catalog to refresh (the desktop shell's Engines facts), and `evaluate`
  reads the files of a single rule now, without a lock, for the staged-capture
  qualification and the doctor's variant note.

## Installing runtimes

`product::recipes` holds a pinned install recipe for every kind on Linux and
Windows x86_64: llama.cpp binary releases chosen from the PC's facts, FreeToken
and vLLM Python environments from hash locks, the Strata, PolyStrata, Edge0 and
Basalt archives, and a pinned source built on the PC (`linux_source`) for Edge0
and NInfer, whose makers publish no Linux binary. A recipe means setup can stage
and validate a runtime; it does not qualify a model, driver or throughput. A
person may also adopt a runtime that is already on the PC: the product looks for
the program by what the adapter's `ProgramSpec` says. See
`docs/backend-installers.md`. The recipe match on the kind is one of the places
a new backend touches.

## Examples

`examples/` has optional catalogs for vLLM, NInfer, FreeToken, Strata, Edge0 and
Basalt, and a schema 2 llama.cpp catalog; PolyStrata has none. They are templates without
weights, runtime installation or hardware tuning, and they do not promise that an
arbitrary artifact works. Everything here is verified by synthetic tests; native
backend qualification on real hardware is reported separately.

Next: [how to add a backend](../development/extension-recipes.md).
