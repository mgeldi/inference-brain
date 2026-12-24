# Inference Brain contributor guide

The working brief for people and coding agents. A topic with a home document is
linked here, not repeated.

## Commands

```bash
git config core.hooksPath .githooks                 # once per clone: the pre-commit hook runs fmt and the privacy gate
scripts/check.sh                                    # the gate: fmt, clippy on three targets, tests, Python checks, desktop gate, privacy gate
scripts/check-desktop.sh                            # the desktop app alone: front end (pnpm) and the Tauri shell crate
cargo test --locked <name>                          # one test, or every test whose path contains <name>
cargo test --locked --no-default-features           # the headless build: no GUI, tray or D-Bus guard
cargo run --locked --bin ib -- doctor --inventory   # the CLI from source; reads ./inference-brain.models.toml
python3 -B -m unittest tests.test_docs_drift        # one Python check
```

The gate is local and the only gate. One hosted workflow, `.github/workflows/packages.yml`,
builds the Windows and the Linux packages and checks nothing; `publish.yml` beside it publishes a draft release. Run `scripts/check.sh` once before
handing work over, not after every edit. `--release` adds the release builds. The
steps, the Python 3.11 requirement and the hook are described in
[docs/development.md](docs/development.md).

## Where things are

- Module map, process model and lifecycle:
  [docs/architecture.md](docs/architecture.md). `src/lib.rs` lists the modules.
- Backend differences live in `BackendKind::capabilities()` and one adapter
  module per backend under `src/backends/`, not in `if` chains at call sites.
- Configuration: `inference-brain.models.toml` holds portable model metadata and
  launch policy. Machine paths belong in the ignored `inference-brain.local.toml`;
  weights, credentials, logs and native snapshots stay outside Git. Path
  resolution and backend setup: [docs/configuration.md](docs/configuration.md).
- Lifecycle, readiness, GPU leases and cache behavior: read
  [docs/operation.md](docs/operation.md), the
  [control API](docs/control-api.md) and the [cache contract](docs/hibernation.md)
  before changing them. Preserve the current running or stopped state during
  maintenance; a configuration check or build is enough for an ordinary backend
  update unless runtime qualification was requested.

## Conventions

[docs/development/style.md](docs/development/style.md) holds the 17 binding
rules, the lint ramp (finished: every lint is denied crate-wide) and the
exceptions register. A rule applies to every new and changed line. The ones
changes break most often:

- No `unwrap`, `expect` or `panic!` outside tests (rule 1). Locks go through
  `LockExt` / `RwLockExt` (rule 2).
- Errors are `thiserror` enums; no `Result<_, String>` across modules (rule 3).
- Every spawn is owned and signals go through `platform::process` (rules 5, 6).
  State files are written atomically (rule 7).
- Parse once at the edge into `crate::protocol` types (rule 9). Functions stay
  within 60 lines, 5 parameters and 3 nesting levels (rule 10).
- Logic lives in the library; `src/main.rs` and `src/bin/` stay thin (rule 13).
- Tests use `testkit` (rule 15). Every module starts with a `//!` header (rule 17).

## Docs change with behavior

Update the docs in the same change as the behavior:

| You change | Update |
| --- | --- |
| A control route | [docs/control-api.md](docs/control-api.md) |
| An environment variable | the tables in [docs/configuration.md](docs/configuration.md) |
| A catalog or overlay field | [docs/configuration.md](docs/configuration.md) |
| A command or option | `HELP_TEXT` in `src/cli/help.rs`, the usage text in `start-inference-brain.sh`, and the command tables in [docs/operation.md](docs/operation.md) |
| A module or a process boundary | [docs/architecture.md](docs/architecture.md) |
| The hosted package workflow, its Tauri overlay or the NSIS hook | [docs/development.md](docs/development.md#hosted-packages) and the Windows install section of [README.md](README.md) |
| A screen, a flow, a label a person reads, or the installer and uninstaller | the matching page of the user manual in both [docs/user/en/](docs/user/en/README.md) and [docs/user/de/](docs/user/de/README.md), with the labels quoted from the catalogs |
| What a client of the public port meets (a route, a field, an error `code`, a limit) | [docs/integrations/for-agents.md](docs/integrations/for-agents.md) beside [docs/control-api.md](docs/control-api.md), and `llms.txt` when a page is added or renamed |

`tests/test_docs_drift.py` (part of the gate) fails on an undocumented
environment variable, route or command, on a catalog, overlay, `app.toml` or
`tui.toml` key that has no row in `docs/configuration.md` (or a row that gets
"required" wrong), and on a broken relative link. It cannot tell whether what
you wrote is true.

## Tests

- Use synthetic fixtures. Live model launches, GPU tests, daemon restarts and
  installer actions need explicit authorization.
- Unit tests of platform-neutral logic are plain `#[cfg(test)]` and build on every
  target. Gate a module `#[cfg(all(test, unix))]` only when its subject is a process,
  a Unix socket, a signal or file permissions, or it runs bash fake backends; one such
  test inside a portable module gets its own `#[cfg(unix)]`. See
  [Unix gating](docs/development.md#unix-gating).
- Ignored tests (GPU, timing, golden regeneration) are outside the gate; see
  [Ignored tests](docs/development.md#ignored-tests).
- Report synthetic verification separately from native backend qualification.

## File size

Several files are already far past a reviewable size: `src/performance/mod.rs`
has over 5,000 lines, `src/context_probe.rs` over 3,000, and `src/control_plane/mod.rs`,
`src/conversation_cache.rs`, `src/model_history/mod.rs`, `src/launcher.rs`,
`src/prompt_cache/mod.rs` and `src/inference_gateway.rs` each have over 2,000
(tests included). Do not grow them. Put new logic
in a new module; `src/control_protocol/conditional_unload.rs`, one route's logic
beside `control_protocol/mod.rs`, is the pattern.

## Working rules

- Preserve other contributors' edits and keep the change scoped to its task.
- Commit, push, merge or publish only when authorized.

## Public repository boundary

Keep product code, portable examples, synthetic tests and reusable documentation
here. Keep workstation experiments, captured conversations, benchmark artifacts
and private operational notes elsewhere. Record published measurements with their
hardware, backend revision, configuration and method. Release preparation,
including the licence, is documented in
[docs/development.md](docs/development.md).

<!-- OPENWIKI:START -->

## OpenWiki

This repository has a generated `openwiki/` evidence index. It is optional just-in-time context, not required startup reading.

- Do not enumerate, preload, or search wikis at task start. Use retrieval when the user asks for it, when unfamiliar architecture or dependency behavior materially affects the task, or when source inspection leaves an important uncertainty. Stop once the question is grounded.
- When those conditions apply and OpenWiki retrieval tools are available, use `openwiki_search` for just-in-time context and `openwiki_read` for the relevant complete sections. If search returns `workspace_required`, ask which listed workspace to use and retry with its ID.
- Use `openwiki_list_workspaces` or `openwiki_list_wikis` when workspace membership itself needs to be discovered.
- If the retrieval tools are unavailable, read `openwiki/quickstart.md` and follow its links to the relevant pages.
- Treat source code and tests as authoritative. A brief's unknowns and review items are verification gaps, not automatic requirements.
- Prefer the narrowest quiet validation that proves the changed behavior. Preserve complete failure output.

The wiki is refreshed locally through the OpenWiki update lifecycle when a milestone merges (the gate is local). Do not hand-edit generated OpenWiki pages unless explicitly asked; prefer updating source code/docs and letting OpenWiki regenerate.

<!-- OPENWIKI:END -->
