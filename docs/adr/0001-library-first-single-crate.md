# 0001. Library-first, in a single crate

Status: Accepted

## Context

Inference Brain ships two executables from one code base: `ib`, which is the
daemon, the command line, the terminal UI and the tray app, and `inference-brain`,
the desktop GUI. They share the lifecycle code, the control API client, the
catalog and the product services. Logic that lives in a binary cannot be tested
or reused by the other one, and a split into several crates adds versions,
manifests and a dependency graph to a project that is released as one unit.

## Decision

The package is one crate with a library and two thin binaries:

- `[lib] inference_brain` holds all logic as a module tree under `src/`.
- `[[bin]] ib` (`src/main.rs`) calls `cli::main()`. `[[bin]] inference-brain`
  (`src/bin/inference-brain.rs`, feature `gui`) parses its flags and starts the
  egui front end from the library.
- The public API of the library is `backend_kind`, `cli`, `product` and, with the
  `gui` feature, `gui`. Every other module is `pub(crate)`.
- No workspace split. Module boundaries are enforced by the layer rule of
  [decision 0004](0004-layered-modules.md), not by crate boundaries.
- No `#[path]` or `include!` in the library for code that is not generated. The
  integration tests in `tests/` use `#[path]` to share the std-only parts of
  `testkit`; that is test code. Optional parts are cargo features (`gui`, `tray`,
  `host-performance`), not separate crates.

## Consequences

- One version, one lockfile, one release and one gate (`scripts/check.sh`).
- `pub(crate)` internals are not API, so a refactor of them is not a breaking
  change, and the compiler reports internal code that nothing uses.
- The library compiles as one unit. A change in a low-level module rebuilds
  everything above it. Features keep the heavy optional dependencies out of the
  headless build (`--no-default-features`).
- The compiler does not stop one module from using another. The architecture
  test does.
- The layers are acyclic, so a later split is possible where a second consumer or
  build time justifies it. It needs that reason, not a preference.

See [Overview](../architecture.md#overview) in the architecture document.
