---
type: subsystem
title: Catalog, overlay, user catalog and schema versions
description: How the model catalog is layered (catalog, user catalog, machine overlay, environment), what schema 1 and schema 2 mean, strict key validation, path resolution, live reload, safe catalog edits, doctor validation and where state files live.
tags: [configuration, catalog, overlay, schema-v2, reload, doctor, config-edit]
sources:
  - id: openwiki-source-f9a97df6afb4dd8c285f0b2c
    resource: repo://docs/configuration.md
  - id: openwiki-source-26416e236ece522139acce5f
    resource: repo://src/config_edit.rs
  - id: openwiki-source-5059092b8b1f209fbe8184df
    resource: repo://src/config/error.rs
  - id: openwiki-source-1578ef61497b1a17c6539fa8
    resource: repo://src/config/host_settings.rs
  - id: openwiki-source-35345857aa7a90785738dce5
    resource: repo://src/config/migrate.rs
  - id: openwiki-source-ec936990c4b0348483afdd8c
    resource: repo://src/config/mod.rs
  - id: openwiki-source-894a14c9e129dad4b0d51c68
    resource: repo://src/config/roles.rs
  - id: openwiki-source-622548fb16bd940f5be14357
    resource: repo://src/config/schema_v2.rs
  - id: openwiki-source-22067051353281a3a443f258
    resource: repo://src/config/text.rs
  - id: openwiki-source-8583cf85501935bf0b72d3da
    resource: repo://src/config/user_catalog.rs
  - id: openwiki-source-4ca5fd72b05540b817935a11
    resource: repo://src/control_plane/mod.rs
  - id: openwiki-source-360db0087a898cf1c745fec5
    resource: repo://src/doctor.rs
  - id: openwiki-source-a822602615c40b358dc4f756
    resource: repo://src/host_config.rs
  - id: openwiki-source-025dbaa499755e515e2d521b
    resource: repo://src/platform/paths.rs
  - id: openwiki-source-ece84a26a1c13f4e5f7ba37c
    resource: repo://src/supervisor/mod.rs
generated: { by: "dsh", at: "2026-12-06T17:06:24.581Z" }
verified:
  - by: openwiki/0.6.1
    at: 2026-12-06T17:06:24.581Z
---

# Catalog, overlay, user catalog and schema versions

The configuration is a stack of TOML files plus the environment. The reference
for every key is `docs/configuration.md`, and `tests/test_docs_drift.py` fails
when a key the parsers accept has no row there, so this page covers the
mechanisms and invariants rather than repeating the tables.

## The stack and its precedence

`Config::load` (`src/host_config.rs`) builds the effective `Config`. Lowest
precedence first:

1. **Catalog**: `inference-brain.models.toml`, parsed by
   `config::parse_config`. Portable metadata and launch policy only; the
   committed starter catalog is one llama.cpp row and says machine paths belong
   in the overlay.
2. **User catalog**: `$XDG_CONFIG_HOME/inference-brain/catalog.toml` (Windows
   `%APPDATA%\inference-brain\catalog.toml`). Optional. It has the same tables
   and layers over the catalog **by whole value and key**: a model row, a
   preset, a `[backends.<id>]` table and a role replace the shared one with the
   same key; a `[settings]` table replaces the shared one as a whole (a key it
   omits becomes its default, not the shared value). Replacement, never field
   merging, is what keeps a one-knob edit from straddling two files
   (`src/config/user_catalog.rs`). An empty or relative `XDG_CONFIG_HOME` or `HOME` counts as unset, so the file is never looked for beside the current directory.
3. **Local overlay**: `inference-brain.local.toml` beside the catalog, or the
   file `INFERENCE_BRAIN_LOCAL_CONFIG` names (which must exist). It sets the
   model and cache directories, host settings (`gpu`, `threads`,
   `threads_batch`, `backend_memory_high_mib`) and the `program` and
   `runtime_dir` of runtimes the catalogs already declare, and nothing else. The
   directories are `model_dir`, `prompt_cache_dir` and `prompt_cache_stage_dir`;
   a `[backends.<id>]` table must set at least one of its two keys. Keep it
   private and ignored by Git.
4. **Environment**: `INFERENCE_BRAIN_MODEL_DIR`,
   `INFERENCE_BRAIN_PROMPT_CACHE_DIR`, `INFERENCE_BRAIN_PROMPT_CACHE_STAGE_DIR`,
   `INFERENCE_BRAIN_BACKEND_<ID>_PROGRAM` and `_RUNTIME_DIR`.

Finally `${model_dir}` and `${config_dir}` expand in model arguments and every
role is checked. The merged catalog is validated as one: a user row that takes
another row's alias, or a user `default_model` that is not a row, is refused
with the file named.

Paths resolve beside the file that holds them, environment paths beside the
catalog, `~/` is the current user's home (another user's `~name/` is rejected),
and an explicit program is a path, never searched on `PATH`.

**Strictness.** Every table of the catalog, the overlay, `app.toml` and the
profile tables uses `deny_unknown_fields`, so a misspelled key is an error that
names the file and line rather than a silent default. "Required" means no
default; leaving it out is a parse error.

## What parse_config does

`parse_config` (`src/config/mod.rs`) works in three stages: the raw rows as
written, the migration of legacy runtime settings (`llama_cpp_dir`, `vllm_bin`,
`ninfer_bin`) into `[backends]` entries, and the whole-catalog checks in
`validate_config` (runtimes, model identities, pre-start hooks, default,
fallback and approval models, preset names). `Config::resolve_model` takes a
stable key first, then an alias, a `model_ref` or a file name, and refuses an
ambiguous match. A **served model id several rows share** is a *family name*
(R-M3-59): the catalog still loads (`Config::shared_served_ids`, and `ib doctor`
prints one note per shared id), but `resolve_model` refuses the name
(`ConfigError::SharedServedModelId`, naming the id and the number of rows) unless
one row of the family also lists the id among its aliases. That row is the
family's **preferred member** (`Config::preferred_member`, R-M3-59b), at most one
row may be, and the name then resolves to it. A key is never a shared served id,
whichever row comes first. A name that is a key, an alias or a role name must
belong to one model: a collision is `ConfigError::IdentityCollision`, and a role
named like its own model's key, alias or served id is
`ConfigError::RoleNamesItsOwnModel`. `alias_names` is the one comma-split every
reader of aliases uses (the `/switch` resolve, the model list, the routing view
and the collision check), so a name is the same name in all of them.
`Config::prompt_cache_enabled` needs the setting, the model's consent and a
backend that can save slot state. Model rows also carry routing metadata
(`traits`, `capabilities`, `routing_status`, `preferred_roles`, ...) that is
published in `GET /models`; the public port routes on a row's names, roles and
slot facts (see [routing](../gateway/routing-and-models.md)), not on that
metadata, and only the `swarm` role changes what `ib doctor` checks (the
worker-pool rules).

`[settings].recovery_on_unexpected_exit` (`RecoveryPolicy`) defaults to
`stay_stopped`.

### Gateway settings

The public inference port is configured from `[settings]`. All of them are read
when the daemon starts (`daemon::configure_gateway`), so a change needs a restart:

| Key | Default | Meaning |
| --- | --- | --- |
| `gateway_max_body_mib` | `64` | Largest request body read; a larger one is a 413. Bounded above by the gateway's total (512 MiB) and per-address share (128 MiB). `0` is refused. |
| `gateway_auth` | `token` | `token` demands the bearer token from every peer, loopback included; `off` is honoured for a loopback bind only. Anything else is refused at load (`SettingsGatewayAuth`). |
| `gateway_routing` | `route` | What a request naming a model other than the one that runs does: `route` switches to it; `fixed` answers 409 `model_not_served` and starts and stops nothing; `loaded` serves the model that runs under any name. |
| `gateway_allowed_hosts` | `[]` | Names a `Host` or `Origin` may carry beside the bound host, loopback names and `host:port`. An empty or blank entry is refused. |
| `gateway_switch_dwell_secs` | `30` | A model ready for less than this and not idle is not switched away; `0` is no dwell. |
| `gateway_switch_max_per_minute` | `6` | Routed switch attempts that may start in a minute; `0` is no limit. |
| `gateway_switch_deadline_secs` | `600` | How long the switch's one host call may stand before waiters get 503 `model_switching`; `0` is refused. |

See [access control and body budget](../gateway/auth-and-body-budget.md) and
[switching and slots](../gateway/switching-and-slots.md) for what each does.

## Schema 1 versus schema 2

A file without a `schema` key is the original form and reads exactly as it
always did. `schema = 2` (the only accepted value; the version is read first and
on its own, so a newer file is refused by number) allows:

- a typed `[models.profile]` table in a row, with sub-tables `placement`,
  `speculative`, `reasoning`, `sampling`, `vision` and `rope`;
- a row that states `context_per_slot` instead of `context`.

A profile holds typed knobs only and every knob is optional: an unset knob is
the adapter's default and is never written into the launch command. A knob that
can be disabled has an explicit `off` value, distinct from omission. A closed
knob (for example `slot_policy`, `placement.mode`) refuses unknown words; a free
text knob keeps the text as written. Counts have one spelling (the number), and
a decimal is kept as text so `0.80` stays `0.80`. `ModelConfig.context` stays
the number a v1 row would carry, computed by `row_context` from the typed
fields, and a row keeps all its v1 keys (`args` remains the raw tail).

Rewriting a v1 file is a tool job: `ib migrate` puts `schema = 2` in front and
changes no row, and `ib profile set` lifts a knob out of `args` into the profile
(see [launch pipeline](../launch/launch-pipeline.md)). Both work on the file's
text so every other byte, comment and argument stays.

## Roles

`[roles]` maps a name to a model key and optionally a runtime mode
(`coder = { model = "key", mode = "thinking" }`). A role of the user catalog
wins as a whole value. The build reads and validates roles after layering (the
mode must exist in the model's runtime-mode table, and the role must name one
model: `RoleNameCollision`, `RoleNamesItsOwnModel`) and **dispatches on them**:
a role name in the `model` of a request to the public port resolves to its model,
and the role's mode rides the switch that loads that model
(`src/config/roles.rs`, `Config::roles_of`, `inference_gateway::routing`). The
whole table is the `roles` key of `GET /models`. See
[routing](../gateway/routing-and-models.md).

## Reload while the daemon runs

`ControlPlane::reload_config` (`src/control_plane/mod.rs`) rechecks the catalog
before lifecycle work:

- A **stamp** of the file identities of the catalog, the overlay and the user
  catalog decides whether to parse again, so there is one parse per observed
  stamp and a stale parse is dropped rather than installed.
- A valid parse is staged and installed under both the Supervisor lock and the
  configuration lock (`Supervisor::replace_config`), and asks the engine-build
  prober to refresh in the order catalogs were accepted.
- An unparsable file leaves the running configuration authoritative and is
  reported only as `configuration.last_error` in `/status`. A valid edit that
  cannot be installed blocks affected lifecycle mutations with a conflict instead
  of silently using stale policy.
- Installing a new catalog forgets every kept secret, because the values were
  read for a catalog that is gone, and publishes a new routing view, so the
  public port's knowledge of the models, their names and their roles moves with
  the catalog and not with the next launch.

## Editing the catalog safely

Tools that write the catalog (context-probe apply, `ib migrate` and `ib profile set
--write`) go through `config_edit` (`src/config_edit.rs`):

- `PreparedConfigEdit::read` records the file's version and text; the edit is
  produced by `config_edit::document`, which replaces one value by position and
  leaves every other byte as it was.
- The candidate is loaded and validated as a catalog before anything is
  written, from the text, so a dry run works in a read-only directory.
- `commit` publishes with `write_atomic_guarded`, and the comparison with the
  original (version and full text) is the last step before the rename, so an
  edit made by someone else meanwhile is refused (`ChangedDuringEdit`) rather
  than overwritten. The published file keeps the original's permissions.
- `config::text::survives_a_render` refuses files that cannot be re-rendered
  byte for byte (mixed line endings), which is the condition for inserting keys.
- A model the user catalog also defines would win, so an edit of the shared row
  is refused with the model named.

## Validate before launch

`ib doctor` (`src/doctor.rs`) builds the launch of each model it gates (the
fallback, plus the default or the named model; `--strict` gates every row) and
checks composed arguments, local artifacts, projectors, split GGUF shards and
runtime files. It starts no inference. Notes (preset arguments a backend ignores,
a runtime directory holding the other Strata variant, the memory preflight's
"may not fit" finding, a GGUF fact rule, a Strata row whose `--mtp` folder is
not complete) go to stderr as `note:` lines and never fail the run.
`--inventory` reports availability without failing for uninstalled optional
models and validates no launch; `--strict` and `--inventory` are mutually
exclusive. `ib print-env` prints the resolved paths. Worker-pool rows are held
to explicit slot-count, no-single-slot-option and `prompt_cache = false` rules.

## State and runtime files

Defaults, all moved by the variables in `docs/configuration.md`: the control
socket is per user, `$XDG_RUNTIME_DIR/inference-brain/control.sock`, else the
same under /run/user/<uid>, else /tmp/inference-brain-<uid>/control.sock`
(the older shared /tmp/inference-brain/control.sock` counts as unset); logs
under `$XDG_STATE_HOME/inference-brain/logs`; the last-model file is `last-model`
in `$XDG_CACHE_HOME/inference-brain/`; `hibernation.json`, `app.toml` and
`tui.toml` under `$XDG_CONFIG_HOME/inference-brain/`; the prompt cache under
/tmp/inference-brain-<uid>/slot-cache` and its staging under
/tmp/inference-brain-<uid>/cache-staging`. The desktop GUI keeps its own
working catalog in its data directory, separate from the checkout's catalog.
Machine paths, weights, credentials and logs stay out of Git; the repository
boundary tests enforce it.

Related: [extension recipes](../development/extension-recipes.md) (adding a
catalog field), [backends](../backends/backends.md), and
[front ends](../frontends/cli-tui-app-gui.md).
