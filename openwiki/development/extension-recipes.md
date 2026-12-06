---
type: guide
title: Extension recipes and docs obligations
description: Step lists for adding a backend, a control route, an environment variable or a catalog field to inference-brain, which documents must change with each behaviour, and the binding style rules that review and the style gate enforce.
tags: [contributing, recipes, backends, routes, style-rules, docs-drift]
sources:
  - id: openwiki-source-8037e2358a2c4f9b2c722a11
    resource: repo://AGENTS.md
  - id: openwiki-source-f9a97df6afb4dd8c285f0b2c
    resource: repo://docs/configuration.md
  - id: openwiki-source-7d0240bec24cca2745876e4e
    resource: repo://docs/development/style.md
  - id: openwiki-source-5c66c7317c0f1a35d79ee9b8
    resource: repo://src/backend_kind/capabilities.rs
  - id: openwiki-source-d58b4f03bcc04c5434a029b9
    resource: repo://src/backend_kind/engine.rs
  - id: openwiki-source-8cdfbf8e2f96cb938788d40a
    resource: repo://src/backend_kind/mod.rs
  - id: openwiki-source-eb22a0176de72831585cf240
    resource: repo://src/backends/adapter.rs
  - id: openwiki-source-ec936990c4b0348483afdd8c
    resource: repo://src/config/mod.rs
  - id: openwiki-source-4ca5fd72b05540b817935a11
    resource: repo://src/control_plane/mod.rs
  - id: openwiki-source-fcf4836f23cd5f86ff742598
    resource: repo://src/control_plane/snapshot.rs
  - id: openwiki-source-682afe217703be0869922597
    resource: repo://src/control_protocol/mod.rs
  - id: openwiki-source-9c399dd5be3b89912b504543
    resource: repo://src/inference_gateway/error.rs
  - id: openwiki-source-acdf39f071e65d9874416045
    resource: repo://src/inference_gateway/reply.rs
  - id: openwiki-source-e1a8c1238460a824f08c9f08
    resource: repo://src/product/recipes.rs
  - id: openwiki-source-bd395c49df9cb9a68e87526e
    resource: repo://src/protocol/gateway.rs
  - id: openwiki-source-a65d1613b18c54ac88d1c01d
    resource: repo://tests/test_docs_drift.py
generated: { by: "dsh", at: "2026-12-06T17:06:24.581Z" }
verified:
  - by: openwiki/0.6.1
    at: 2026-12-06T17:06:24.581Z
---

# Extension recipes and docs obligations

Use these lists when a change adds a surface. Each step names the file or
function to touch at HEAD; the compiler finds the exhaustive matches, and the
Python gate checks (see [testing and the gate](testing-and-gate.md)) fail on
missing documentation. The same lists, with more prose, are under "Checklists"
in `docs/architecture.md`.

## Docs change with behavior

From `AGENTS.md`: update the docs in the same change as the behavior.

| You change | Update |
| --- | --- |
| A control route | `docs/control-api.md` |
| An environment variable | the tables in `docs/configuration.md` |
| A catalog or overlay field | `docs/configuration.md` |
| A command or option | `HELP_TEXT` in `src/cli/help.rs`, the usage text in `start-inference-brain.sh`, and the command tables in `docs/operation.md` |
| A module or a process boundary | `docs/architecture.md` |
| The Windows build workflow, its Tauri overlay or the NSIS hook | `docs/development.md#hosted-windows-build` and the Windows install section of `README.md` |
| A screen, a flow, a label a person reads, or the installer and uninstaller | the matching page of the user manual in both `docs/user/en/` and `docs/user/de/`, with the labels quoted from the catalogs |
| What a client of the public port meets (a route, a field, an error `code`, a limit) | `docs/integrations/for-agents.md` beside `docs/control-api.md`, and `llms.txt` when a page is added or renamed |

`tests/test_docs_drift.py` enforces six text scans: every `INFERENCE_BRAIN_*`
name the code reads is named under `docs/` (names only tests read go into
`TEST_ONLY_ENV` with the test that reads them); every handled route is in
`docs/control-api.md` and its closed-word table matches the `wire_enum!` enums in
`src/protocol/`; every relative link and anchor in maintained Markdown resolves;
every `ib` subcommand in `HELP_TEXT` appears in a doc; `docs/architecture.md`
names every top-level module with the layer `LAYERS` gives it; and
`docs/configuration.md` has a row for every key the parsers accept, with the
Required column agreeing with the parser. It cannot tell whether what you wrote
is true.

## Add a backend

A backend touches four places today.

1. **`backend_kind`** (`src/backend_kind/mod.rs`): add the `BackendKind` variant,
   its serde name, its `as_str` arm and its entry in `BackendKind::ALL` (the
   catalog's `FromStr` and the product's backend list read `ALL`). Add artifact
   arguments in `artifacts.rs` if the backend validates any.
2. **Capabilities and `EngineSpec`** (`src/backend_kind/capabilities.rs`,
   `engine.rs`, or a module of its own as `edge0.rs` and `basalt.rs` are): add a
   `<KIND>_CAPABILITIES` constant (shutdown, slots, prompt cache, parallel slots
   with their flags, limits, default and `disables`, slot context policy, artifact
   policy, telemetry strategy, process group, weights in VRAM, layer offload, the
   placement rule `fit`, the memory `profile`, `vision`, `kernel_jit`, `inspect`
   and `sample_thinking`) and a `<KIND>_SPEC` static (family and variant, label,
   project URL, `ReadinessSpec`, artifact arguments, listen flags, launch hooks,
   optional `features`, `knobs`, `reserved`, `rules`, `telemetry_schemas`,
   `qualified_versions`, file rules, KV types and how the parser reads long
   options). Give `BackendKind::spec()` its arm; `capabilities()` reads
   `spec().caps`. A difference between backends is a field here, never an `if` at
   a call site (style rule 12).
3. **Adapter** (`src/backends/<name>.rs`, `backends/mod.rs`, `backends/adapter.rs`):
   write `build_command` using the shared steps in `backends/common.rs`, keep
   arguments in the order the real server expects, implement `EngineAdapter` with
   `render(&RenderInput)`, `program()` (where the server program is and how it
   names its version) and the kind's arm in `adapter(kind)`. An adapter
   reads typed knobs through `RenderInput::typed_knobs`, which refuses by name a
   typed knob the engine has no option for, and puts them before the row's raw
   arguments. If it leaves part of a source out and says so, implement
   `EngineAdapter::passed_on`; if telemetry needs something of the launch (NInfer's
   request log), implement `prepare_telemetry`. Pin arguments and refusals in
   `src/backends/tests.rs`.
4. **Product recipes** (`src/product/recipes.rs`): add the kind to the
   `find_on` match for Linux and Windows x86_64 (a pinned archive, a Python
   environment from its hash lock, or a pinned source built on the PC), to
   `tested_version`, and to the plain-English sentence `notes` gives the support
   matrix; `support_matrix` lists `BackendKind::ALL`, so the desktop product
   lists it.

Then add a starter or `examples/` catalog row with `backend_kind`, the support
statement in `docs/backend-installers.md`, and, if the backend reports its own
numbers, a `TelemetryStrategy`, its source name and a parser in `performance`
(a polled endpoint is `PreparedPerformanceSession::polled(strategy)` plus an arm
in `observe_polled`; a followed file gets a collector of its own).

## Add a control route

1. **Types** in `src/protocol/` (`requests.rs` for a body; `status.rs`,
   `models.rs` or a new file for a reply), parsed once at the edge; add the call to
   `ControlClient`.
2. **Handler.** A read the snapshot can answer goes into `ControlPlane::read`
   (`src/control_plane/mod.rs`) with its data added to `PublishedSnapshot`. A
   mutation goes into `control_protocol::mutation`, so it runs on the lifecycle
   worker; add the path to `needs_installed_config` if it acts on the installed
   catalog. Keep the logic in a module beside `control_protocol/mod.rs`, as
   `conditional_unload.rs` does.
3. **Errors** as a typed error of the module, wrapped by the `ControlError`
   category the route answers with (`request_validation`, `lifecycle_conflict`,
   `launch`, `io`), so the status follows from the type.
4. **Docs**: `docs/control-api.md`. If the route is handled in a function that
   `ROUTE_FUNCTIONS` in `tests/test_docs_drift.py` does not name, add that
   function.
5. **Tests**: a wire test beside `src/protocol/wire_tests.rs`, and the golden
   documents in `tests/fixtures/protocol/` when a body changes (regenerate with
   `cargo test --locked regenerate_protocol_goldens -- --ignored` and review the
   diff).

## Add a gateway refusal code

The public inference port answers every refusal of its own in one JSON shape with
a machine-readable `code` (see the [inference gateway](../gateway/inference-gateway.md)).
A client matches on the code, so a word is added and never renamed.

1. Add a variant to `GatewayCode` in `src/protocol/gateway.rs` (L1, one variant per
   word and no string field), its word in `as_str`, the entry in the test-only `ALL`
   list and the `FromStr` arm. The test that round-trips every word keeps the list
   complete and the words unique.
2. Add the failure as a variant of the gateway's error enum
   (`src/inference_gateway/error.rs`) and map it in `GatewayError::code()` and
   `status()`. A refusal that is a state of the launch is named from the reason the
   refusal carries (`reply.rs`), not from a second look at the gate.
3. Decide the `Retry-After` in `reply.rs`: 30 s for a state that ends by itself (a
   lease, a switch), 1 s for a capacity that is soon free, the computed seconds for
   a dwell, backoff or rate limit, none for a stop.
4. Document the word and its status in the "inference endpoint" section of
   `docs/control-api.md`.
5. Test it in the gateway test module of the area (for example `routing_tests.rs`,
   `switch_tests.rs`, `slot_tests.rs`, `auth_tests.rs`), never by growing
   `inference_gateway.rs`.

## Add an environment variable

1. Read it once, at the edge, in the module that owns the setting, and pass the
   value down. Precedence is environment, then the local overlay, then the user
   catalog, then the catalog.
2. Decide what an empty value means and write it under "Empty values" in
   `docs/configuration.md`.
3. Document it in the tables of `docs/configuration.md`; the drift test fails on a
   variable the code reads and no document names.
4. If the launcher script reads it, add it to the script's usage text.

## Add a catalog field

1. Add the field to the raw row in `src/config/mod.rs` (`RawModel` or
   `RawSettings`; both reject unknown keys), then to `ModelConfig` or `Settings`
   and to `parse_config`, with its default and validation.
2. If a machine overlay may set it, add it to `host_config`.
3. If it changes the launch, read it in the adapter or in `launcher`; if it is
   backend-specific, make it a capability instead.
4. If the desktop edits or shows it, update `product/catalog.rs` and
   `product/types.rs`. If `GET /models` carries it, update the model rows built in
   `supervisor::views` and typed in `protocol::models`, and the golden documents.
5. Document it in the catalog-reference table of `docs/configuration.md` with
   type, required, default and meaning, and in the starter catalog or `examples/`
   if it belongs there. Machine paths never go into the committed catalog.

## Binding conventions

`docs/development/style.md` holds 17 rules, checked by clippy (every lint denied
crate-wide), by `tests/test_style_gate.py` where the rule is a source pattern, and
by review. A rule applies to every new and changed line. The ones changes break
most often:

- **No `unwrap`, `expect` or `panic!` outside tests** (rule 1); an unavoidable one
  is `#[allow(clippy::expect_used)] // INVARIANT: <why>`.
- **Locks go through `LockExt` / `RwLockExt` `*_recover()`**; never hold a lock
  across file I/O, DNS, network or `.await`; the Supervisor mutex is the
  documented exception (rule 2).
- **Errors are `thiserror` enums**; no `Result<_, String>` across modules; never
  branch on error text (rule 3).
- **`unsafe` only under `src/platform/`**, each with `// SAFETY:` (rule 4);
  **signals only to processes we spawned** through `platform::process` (rule 5);
  **every spawn owned** (rule 6); **state files written atomically** with
  `write_atomic` and `Mode::Private` for anything holding paths, tokens or prompts
  (rule 7).
- **No silent failures**: `let _ =` and `.ok();` carry `// best effort: <reason>`
  (rule 8).
- **Parse once at the edge** into `crate::protocol` types; no `serde_json::Value`
  parameters outside protocol and the snapshot assembly (rule 9).
- **Functions stay within 60 lines, 5 parameters, 3 nesting levels and 1 `bool`
  parameter** (rule 10); one home per helper (rule 11); backends differ through
  data (rule 12); library-first, binaries thin, internals `pub(crate)` (rule 13);
  newtypes `Pid`, `Port`, `Generation`, `Mib` and checked arithmetic (rule 14);
  tests use `testkit` (rule 15); every module starts with a `//!` header
  (rule 17); the gate is local (rule 16).

**File size.** Several files are already past a reviewable size
(`src/performance/mod.rs` over 5,000 lines; `src/context_probe.rs` over 3,000;
`control_plane/mod.rs`, `conversation_cache.rs`, `model_history/mod.rs`,
`launcher.rs`, `prompt_cache/mod.rs` and `inference_gateway.rs` over 2,000, tests
included). Do not grow them; put new logic in a new module, as
`control_protocol/conditional_unload.rs` does.

**Scope and boundaries.** Preserve other contributors' edits, keep the change to
its task, commit or publish only when authorized, and keep workstation
experiments, captured conversations and private notes out of this repository.
