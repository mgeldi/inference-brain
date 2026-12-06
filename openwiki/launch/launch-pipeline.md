---
type: workflow
title: "Launch pipeline: EngineSpec, adapters, LaunchPlan, knobs"
description: How a LaunchRequest becomes a backend process - catalog row resolution, the adapter's render, the LaunchPlan stages (built, decorated, physical, materialized), typed profile knobs and rules, identities, and the lift/migrate/profile-set tools that rewrite a catalog.
tags: [launch, launchplan, adapters, knobs, engine-spec, decorate, lift, migrate]
sources:
  - id: openwiki-source-0dbfa6d65a11f95f411e7e2a
    resource: repo://src/backend_kind/knobs.rs
  - id: openwiki-source-b4aed7352e4af5a562899432
    resource: repo://src/backends/common.rs
  - id: openwiki-source-eb9e5430ce96216e42a38c21
    resource: repo://src/cli/migrate.rs
  - id: openwiki-source-af661c146d9d09f7add0153d
    resource: repo://src/cli/profile.rs
  - id: openwiki-source-35345857aa7a90785738dce5
    resource: repo://src/config/migrate.rs
  - id: openwiki-source-9b1c84bfe225e69a8be33c2b
    resource: repo://src/launch/error.rs
  - id: openwiki-source-5382cd274af3ba893a93d73e
    resource: repo://src/launch/json_keys.rs
  - id: openwiki-source-f9d71b4fa1b87e15f07fb45c
    resource: repo://src/launch/knobs.rs
  - id: openwiki-source-b360394850866c8cd0c7dc28
    resource: repo://src/launch/lift.rs
  - id: openwiki-source-3eb793c803e2ac37cd18911f
    resource: repo://src/launch/mod.rs
  - id: openwiki-source-a59f5409491306f6de394af2
    resource: repo://src/launch/params.rs
  - id: openwiki-source-5b786e30212d099a9b0d654b
    resource: repo://src/launch/plan.rs
  - id: openwiki-source-a2a79e43cf6a6a2995025de1
    resource: repo://src/launch/resolve.rs
  - id: openwiki-source-c65200278dbca2fe145d541a
    resource: repo://src/launcher.rs
  - id: openwiki-source-08e41d30bccd9c59150cdf36
    resource: repo://src/launcher/decorate.rs
  - id: openwiki-source-f07da221f3278c5905dcedd1
    resource: repo://src/launcher/identity.rs
  - id: openwiki-source-e352737c30f21acb07438254
    resource: repo://src/launcher/materialize.rs
  - id: openwiki-source-79a1c7a913fbd321d60584ef
    resource: repo://src/launcher/plan.rs
  - id: openwiki-source-aac647f79370d45b5574f183
    resource: repo://src/supervisor/gateway_host.rs
  - id: openwiki-source-bc35cb44dafab7863fd0fd85
    resource: repo://src/supervisor/start.rs
generated: { by: "claude-code", at: "2026-10-29T10:32:43.265Z" }
verified:
  - by: openwiki/0.6.1
    at: 2026-12-06T17:06:24.581Z
---

# Launch pipeline: from request to process

A launch moves through a fixed pipeline. Every stage up to the spawn is **pure**:
it creates no directory, reads no credential and starts no process. The one
value that carries a launch along is the `LaunchPlan` (`src/launch/plan.rs`).

```text
LaunchRequest --resolve--> LaunchPlan[Built] --decorate--> [Decorated] --physical--> [Physical]
      |                     adapter.render        slot cache, metrics,    private gateway port
   (model, preset,          + PlanFacts           staging dir (S0..S5)         |
    port, extra_args)                                                  materialize (keyring)
                                                                              |
                                                       process_lifecycle::backend_process --> spawned
```

## Inputs and the data a backend declares

- `LaunchRequest { model, preset, port, extra_args }` and `LaunchCommand
  { program, args, env, model_key, port, backend, backend_label }`
  (`src/launch/types.rs`). `LaunchCommand` displays as the shell line `ib dry-run`
  prints; `@credential:` markers stay unresolved in it.
- The backend's data: `BackendKind::spec()` returns the `EngineSpec` (capabilities,
  readiness, artifact arguments, listen flags, launch hooks, feature rules, knob
  declarations, constraint rules). See [backends](../backends/backends.md).
- `LaunchRole` says what a plan is for: `Preview` (dry-run, health, doctor,
  listings), `Primary` (the daemon's model), `Foreground` (`ib launch`),
  `Sidecar` (the approval model) and `Probe { context }`.

## Stage 1: resolve and render (`Built`)

`LaunchPlan::resolve(config, builds, request, role)` in `src/launcher/plan.rs`:

1. `config.resolve_model(&request.model)` finds the row (key, alias, `model_ref`
   or file name; an ambiguous name is refused).
2. `adapter(kind)` picks the `EngineAdapter` from the registry
   (`backends/adapter.rs`), and `build_of` takes the engine build of the row's
   runtime from `EngineBuilds::build_for` (a memory lookup; the static build when
   nothing has been probed).
3. `RenderInput::of` pairs the row's typed `Profile` with its raw `args`;
   `engine.render` produces the `LaunchCommand` exactly as the server expects
   it: the typed knobs first in the spec's order, then the raw tail, with preset
   and request sources folded in (the request beats the preset, which beats the
   row, unless the field accumulates).
4. `engine.passed_on` and `knobs_of` record which source stated each knob
   (`ResolvedKnobs`) and what an adapter dropped, and `facts_of` reads `PlanFacts`
   off the built command once: slots, slot shape and window, offload, `Listen`
   (public host and port), model artifact, slot-save path, single-slot flag, knob
   values, the **names** of credentials the environment references, and what the
   launch turns off.

Two things the public gateway adds to stage 1:

- **The mode rides the launch request.** A routed switch to a role that asks a
  runtime mode builds its `LaunchRequest` with the catalog's default preset, the
  public port the request came in on and, as `extra_args`, the arguments of that
  mode read off the row's own mode table (`Supervisor::gateway_switch`,
  `role_mode_args`). A mode the model cannot apply is refused before any lock,
  keyring or stop, and the model that serves keeps serving. The built command and
  the mode are remembered together as the hibernation target (`RememberedTarget`),
  so a wake of a model that slept in a mode comes back in it. See
  [routing](../gateway/routing-and-models.md).
- **Request fields are refused as start arguments.** An adapter whose engine reads
  a field on the request (today vLLM's `thinking_token_budget`) refuses, in the row,
  the preset and the request, any option that would fix it for every request
  (`backends::common::reject_request_fields`, `LaunchError::RequestFieldArgument`,
  which names the source). Such a field has no row in the launch parameters the
  status views report (`launch::params`), because no launch states it. See
  [backends](../backends/backends.md).

`launch::json_keys` is a leaf with no dependencies beyond `serde_json`. Besides the
general `set_keys` edit used for JSON-valued arguments, it has two walkers that
the public gateway uses on a client's body: `value_at` names the byte range of one
top-level key's value, and `set_member` replaces or adds one member, both without
decoding keys into strings, building values or a member table, so a body of a
million tiny members costs its own bytes and no more. The gateway's `model`
splice and its `id_slot` pin are those callers (the module is `pub(crate)` for
that reason).

`launcher::build_command` is this with a `Preview` role on the static build,
returning just the built command. `LaunchPlan::from_built` re-enters the pipeline
with a command built earlier (a lease that ends, a probe that restores, a wake)
without rendering again, so a catalog edited meanwhile changes the facts but not
the arguments. `LaunchPlan::check` runs `validate_launch`: the program is an
executable file and the artifacts the arguments name exist; the listener is left
to the spawn.

## Stage 2: decorate

`LaunchPlan::decorate(&DecorateCtx)` (`src/launcher/decorate.rs`) applies what a
start adds or strips, **always from `built`**, never from a previous decoration,
so a restart decorates exactly like the first start. Only `Primary` and
`Foreground` plans are decorated. In order: S0 drops the staging transport
(`--slot-save-stage-path`); S1 tells an engine that keeps conversations where to
save slots; S2 turns on the metrics flag of an engine that serves metrics only on
request (`Primary` only); S4 strips the slot-cache options when the cache
directory is unusable; S5 adds the staged-writeback directory. S3 (NInfer's
request log) is not a decoration: the adapter's `prepare_telemetry` prepares a
file and edits the decorated plan just before spawn. Each change is kept as an
`AppliedEdit`. The supervisor decorates twice from the same built command: once
to prepare the prompt cache, then again with what that decided
(`Supervisor::prepare_launch`).

## Stage 3: physical

`LaunchPlan::physical(backend_port)` rewrites the engine's host and port options,
in either spelling and wherever they stand, to `127.0.0.1` and the private port
the gateway gave it, appended at the end of the arguments, and sets
`command.port`. `PlanFacts::listen` keeps naming the public side. It is
idempotent and never followed by another decoration. `ib dry-run --effective`
prints this form. See the [gateway](../gateway/inference-gateway.md).

## Stage 4: materialize and spawn

`LaunchPlan::materialize(source)` (`launcher/materialize.rs`) is the **only**
place a resolved secret comes into being. A plan that names no credential reads
nothing; otherwise the keyring is read into a `SecretEnv`, bounded at 10 s for the
whole start. `process_lifecycle::backend_process` then puts the secrets into the
child's environment. See
[credentials and process safety](../security/credentials-and-process-safety.md)
for when the read happens relative to the Supervisor lock. The spawn itself,
the readiness watchers and the install are in the
[switch sequence](../lifecycle/switch-and-state-machines.md).

## Identities

Two digests come from a plan (`launcher/identity.rs`):

- the **speed-history profile id**, hashed from the *built* command, so
  telemetry flags, the conversation slot path and staging never reach it and a
  restart lands on the same profile;
- the **prompt-cache identity**, hashed from the *decorated* command (backend,
  runtime file identity, weights, normalised arguments, environment), so the slot
  path matters while the metrics flag and staging transport do not.

`identity_diff` compares two plans; `ib profile set` prints it so an edit says
whether it starts a new speed history or invalidates saved prompt state.

## Typed profiles, knobs and rules

A knob is a *group* of flags (`backend_kind/knobs.rs`): `KnobDecl` lists every
spelling (including the inline `--flag=value` form and repeats), which occurrence
counts (`Precedence`), the value rule (`ValueRule`), the words of the typed profile
that the engine spells differently (`words`) and whether the server applies the
field in argument order (`ordered`). Per-engine rows are in
`llama_cpp_knobs.rs`, `ninfer_knobs.rs`, `strata_knobs.rs`, `polystrata_knobs.rs`
and the vLLM and FreeToken tables in `capabilities.rs`.

- `launch::knobs` reads a `Reading` per declared field and occurrence, with the
  source that stated it. Reading never refuses and never rewrites an argument; a
  flag no declaration lists has no reading and stays in the raw tail.
- `launch::resolve` renders the typed profile into the engine's arguments
  through a table of cells, refuses by name a typed knob the engine has no field
  for, and judges the engine's `Rule`s (R-01 to R-18: requirements, exclusions,
  bounds, multiples, watches on raw options): a finding (warning) when raw
  arguments break a rule, a refusal when a typed knob does. `check_profile` asks
  the same of a row when the catalog loads.
- Adapters that refuse what they do not list (Strata kinds) read their option
  table from the same rows and take launcher-owned options from `reserved`.

## Rewriting a catalog: lift, migrate, profile set

- `launch::lift::lift(spec, row_args, profile, edit, keys)` is the other direction
  of `resolve`: it moves a field's whole closure (`kv.v` takes `kv.k`; slots take
  count, policy and context) out of `args` into the profile. Every occurrence of a
  lifted flag leaves, every other token keeps value and place. It changes only the
  spelling of a row, never what the engine does, and refuses when it cannot show
  that (an `ordered` field the typed render cannot reproduce, or a raw argument of
  another name that sets the same thing). It writes nothing.
- `ib migrate` (`cli/migrate.rs`, `config::migrate`) puts `schema = 2` in front of
  a v1 catalog and applies explicit `--rename runtime_mode_profile:OLD=NEW`
  replacements by text position, changing no row; `--in-place` writes a
  `.v1.bak` backup first. Written beside the input it builds the same commands by
  construction; in another directory it prints notes about relative paths.
- `ib profile set KEY FIELD=VALUE [--write]` (`cli/profile.rs`) lifts one knob,
  prints the launch command before and after, the lift's account and the two
  identities, and writes the catalog through `config_edit` only with `--write`.
  The lift works on the file's own text so `${model_dir}` and `${config_dir}` and
  machine paths are never expanded into the file.

## Where to extend

Adding a backend means a new spec, adapter and registry arm
([extension recipes](../development/extension-recipes.md)). A new behaviour a
start adds to every launch of an engine is a new decoration keyed off the
`EngineSpec`'s launch hooks, not a branch on the backend kind.
