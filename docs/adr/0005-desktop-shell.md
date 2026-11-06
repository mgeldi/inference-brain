# 0005. The desktop shell: a workspace member beside the library

Status: Accepted

## Context

The egui window and the D-Bus tray are replaced by one Tauri 2 desktop app: a webview with a React
front end, and a Rust shell that owns the window, the tray and the daemon child. The shell needs
GTK and WebKitGTK (Linux), a Node toolchain for the front end, and a second set of dependencies
that a headless server must never pay for. The library, its tests and every command in
[development.md](../development.md) have to keep building what they build today.

## Decision

- **One Cargo workspace; the root stays the library package.** `[workspace] members = [".",
  "desktop/src-tauri"]` with `default-members = ["."]`, so `cargo test`, `cargo clippy` and every step
  of `scripts/check.sh` except the desktop step build the library alone and need no WebKitGTK. The
  desktop crate `inference-brain-desktop` is built by name (`-p inference-brain-desktop`). The
  library is not split: [decision 0001](0001-library-first-single-crate.md) stands, and the shell is
  a thin crate over it (style rule 13).
- **One lock file and one lint table.** `[workspace.lints]` holds the table, and both packages say
  `[lints] workspace = true`; thresholds stay in the root `clippy.toml`, which clippy finds from the
  member. One `Cargo.lock` means the bits the gate tests are the bits that ship.
- **No new Cargo feature.** The desktop code is plain code over existing modules. The desktop
  release profile is a custom profile, `desktop-release`, because a profile table in a member is
  ignored and `[profile.release]` would change `ib`. Panics keep unwinding, because the lock policy
  of [decision 0002](0002-poison-recovering-locks.md) recovers from them.
- **The front end lives in `desktop/ui`** (Vite, React, TypeScript, Tailwind) with pnpm. Every
  dependency is an exact pin, `packageManager` pins pnpm, and `pnpm-lock.yaml` is committed. After
  the first online install on a machine the gate installs with `--frozen-lockfile --offline`.
- **No network at build or run time.** Inter and Geist Mono are vendored as woff2 files with their
  licence texts and a record of origin and checksum. The webview's content security policy allows
  IPC with the shell and no other origin, and the capability file lists individual permissions,
  never `core:default`. A dist audit (`desktop/ui/tools/audit-dist.mjs`) fails the build on any
  `http(s)://` string outside a short allow-list of XML namespaces, on a missing font, on fixture
  code in the production bundle, and over a size budget.
- **One gate step.** `scripts/check-desktop.sh` runs from `scripts/check.sh` before the privacy
  gate. `CHECK_DESKTOP=auto|1|0` decides what a missing tool does: `auto` skips with a warning,
  `1` fails, `0` skips. `tests/test_desktop_config.py` pins the decisions above so they cannot drift
  silently.
- **The design system is a source in the tree.** `desktop/ui/src/styles/tokens.css` and
  `tailwind.tokens.ts` are the source of truth for colour, type, space and motion;
  [design-system.md](../development/design-system.md) holds the rules. The Tailwind mapping in
  `theme.css` is generated from the token file and a test fails when it is stale.

## Consequences

- A fresh clone builds and tests the library without Node or WebKitGTK; the desktop gate skips with
  a warning where they are missing.
- The Tauri tree adds about 180 crates to `Cargo.lock`, among them GTK3 bindings that are no longer
  maintained and a few MPL-2.0 and BSD-3-Clause crates. `deny.toml` names each one with a reason;
  nothing is allowed by a blanket rule.
- `cargo fmt --check` in the gate covers the root package only, so the desktop gate formats its own
  crate.
- The frontend needs its own checks (typecheck, lint, unit tests, a browser run against an in-browser
  fixture API); they are the desktop step, not part of the Rust steps.
- The shell binary is `inference-brain-desktop` while the egui binary `inference-brain` exists; the
  removal of the egui layer renames it.
