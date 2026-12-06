---
type: guide
title: Testing and the local gate
description: How inference-brain is verified - the local scripts/check.sh gate and its steps, the Python gate checks (layers, style, docs drift, error display, privacy), test gating by platform, testkit helpers and seams, golden protocol fixtures, ignored tests, and how to run narrow tests.
tags: [testing, check-sh, gate, testkit, privacy-gate, fixtures]
sources:
  - id: openwiki-source-bf5be0c9253ed1d07b502e10
    resource: repo://.githooks/pre-commit
  - id: openwiki-source-8037e2358a2c4f9b2c722a11
    resource: repo://AGENTS.md
  - id: openwiki-source-70991026f1538e8215a8789e
    resource: repo://docs/development.md
  - id: openwiki-source-f9fafda300b014057921ac73
    resource: repo://scripts/check.sh
  - id: openwiki-source-f8013b61c37a90e7cc55a780
    resource: repo://scripts/privacy-gate.sh
  - id: openwiki-source-2f0c367dac82a8d824e43a23
    resource: repo://src/test_ports.rs
  - id: openwiki-source-a0a19bda4ca9909e28c64f0e
    resource: repo://src/testkit/alloc.rs
  - id: openwiki-source-e96f551f80d03249a85932a4
    resource: repo://src/testkit/gates.rs
  - id: openwiki-source-49acabc8779f2f8022b59f51
    resource: repo://src/testkit/mod.rs
  - id: openwiki-source-f84c72498a1dc633d755f2da
    resource: repo://tests/test_architecture.py
  - id: openwiki-source-5885688e4b9766ee44e5dab5
    resource: repo://tests/test_repository_boundary.py
generated: { by: "dsh", at: "2026-12-06T17:06:24.581Z" }
verified:
  - by: openwiki/0.6.1
    at: 2026-12-06T17:06:24.581Z
---

# Testing and the local gate

There is **no hosted CI**. The gate is one local script, `scripts/check.sh`, plus
a pre-commit hook. Run the whole gate once before handing work over; while
iterating, run only the tests you touched. The gate uses fake backends and local
fixtures: it downloads no weights and launches no native inference engine.
Automated checks establish code and fixture behaviour; native model
compatibility, GPU throughput, memory capacity and desktop rendering need real
hardware and are reported separately. Live model launches, GPU tests, daemon
restarts and installer actions need explicit authorization (`AGENTS.md`).

## Narrow commands

```bash
git config core.hooksPath .githooks            # once per clone
cargo test --locked <name>                      # tests whose path contains <name>
cargo test --locked --test control_cli          # one integration file from tests/
cargo test --locked --no-default-features       # the headless build
python3 -B -m unittest tests.test_docs_drift    # one Python check
scripts/check.sh                                # the full gate
```

## What scripts/check.sh runs

It prints `[check] <step>` before each step, stops at the first failure and ends
with `[check] ok`. In order (`docs/development.md` is the full description):

1. `cargo fmt --check`.
2. `cargo clippy --locked --all-targets -- -D warnings`, then `cargo test --locked`.
3. The same two with `--no-default-features` (the headless build).
4. A feature matrix: `cargo check` of `tray`, `host-performance` and
   `systemd-scope` each on its own with defaults off (a new Cargo feature needs a
   line in the script; `tests/test_check_script.py` fails without one).
5. Windows cross-check for target `x86_64-pc-windows-gnu`: clippy, and
   `cargo test --no-run` which compiles and links the tests without running them.
   These are skipped with a warning when the target or the mingw linker is
   missing. With `CHECK_WINE=1` and wine installed, the library tests also run
   under wine in a throwaway prefix; wine rejects `AF_UNIX` sockets, so a wine
   failure is a lead, not a verdict.
6. `cargo deny check` (licences, advisories, registries per `deny.toml`) when
   cargo-deny is installed; it needs network for the advisory database.
7. Python checks (Python 3.11 or newer, stdlib only):
   `scripts/generate-tui-fixtures.py --check`, `scripts/generate-python-locks.py
   --check` (the hash locks of the Python engines, offline), `unittest discover`
   over `tests/` and over `src/backends/` (the Strata and PolyStrata adapter
   tests, run against a synthetic runtime tree).
8. `scripts/check-desktop.sh`, the desktop app's own gate; `CHECK_DESKTOP=auto|1|0`
   (default `auto`) decides what a missing node, pnpm or WebKitGTK does.
9. `scripts/privacy-gate.sh`.
10. With `--release`: both release builds.

Each `cargo test` step of the local gate and each Python step (steps 2, 3 and 7
above) runs with `TMPDIR` pointing at a fresh empty directory and fails if the
tests leave anything in it; the optional Windows run under wine is not guarded
that way. After each guarded step the script reports how many tests it did not
run (ignored) and which skipped themselves because the host lacks something
(`testkit::skip` writes to the file `CHECK_SKIP_LOG` names).

## The Python gate checks

| Check | What it enforces |
| --- | --- |
| `tests/test_architecture.py` | Module layers L0 to L9, no cycles, empty baseline. See [module layering](../architecture/module-layering.md). |
| `tests/test_style_gate.py` | Nine source-pattern checks of the style rules: lock-guard unwraps, discarded results without `// best effort`, `include!`/`#[path]`/blanket `allow(dead_code)`, `unsafe` outside `src/platform/`, the `//!` module header, `Result<_, String>` in a signature, a missing `// SAFETY:`, a bare `Command` process call, and `/proc`, `/sys` or `/dev` path literals. Ratchets (`BARE_PROCESS_CALLS`, `OS_PATH_LITERALS`) hold the allowed exceptions. |
| `tests/test_style_gate_timing.py` | Timing-budget ratchets: no new fixed upper bound on a duration, no new sleep on a guessed budget instead of `PATIENCE`, no hand-built temp directory. |
| `tests/test_docs_drift.py` | Undocumented env variable, route, closed-set word, command, module or catalog key; broken relative links. See [extension recipes](extension-recipes.md). |
| `tests/test_error_display.py` | Every `thiserror` variant that wraps a cause is `#[error(transparent)]` or interpolates the cause. |
| `tests/test_repository_boundary.py`, `test_path_portability.py` | Keep machine state and non-portable paths out of the tree. |
| `tests/test_check_script*.py`, `test_launcher_entrypoints.py`, `test_launch_harness.py`, `test_test_inventory.py` | The gate script itself, the launcher entry points, the synthetic launch harness and the test-inventory tool. |

## The privacy gate

`scripts/privacy-gate.sh` scans every file git would version (tracked plus
untracked and not ignored, and every path name) for e-mail addresses (with a
short allow-list for no-reply addresses and example domains), Unix and Windows home-directory
paths, and secret tokens. Files with NUL bytes are scanned
raw and again with NULs removed, so UTF-16 text is read; symlink targets are
scanned, never followed; printed paths replace matched text with `***`. Optional
private patterns come from a file named by `INFERENCE_BRAIN_PRIVACY_PATTERNS` or
`git config inference-brain.privacyPatterns`, kept outside the repository and
never printed. Exit 0 is clean, 1 findings, 2 the gate could not run. The
pre-commit hook (`.githooks/pre-commit`) runs `cargo fmt --check` and
`scripts/privacy-gate.sh --staged`, which scans the staged blobs rather than the
working copy; it does not replace the full gate. Any generated document, wiki
page included, must pass it.

## Test organization

- **Gating by platform.** A test of platform-neutral logic is plain
  `#[cfg(test)]` and builds on every target (the gate compiles the Windows tests
  and runs none). A module is `#[cfg(all(test, unix))]` only when its subject is a
  process, a Unix socket, a signal, `/proc` or file permissions, or it runs bash
  fake backends; a lone Unix-only test in a portable module carries its own
  `#[cfg(unix)]`. A test that compiles on Windows but cannot pass there is marked
  `#[cfg_attr(windows, ignore = "Windows: <reason>")]`, awaiting a native Windows
  run.
- **`testkit`** (`src/testkit/`, test builds only) replaces hand-rolled helpers:
  `TempDir` (random, removed on drop and on panic; `new_in` below a disk-backed
  directory for code that refuses tmpfs), `wait_until` / `wait_for` with
  `PATIENCE` (a 30 s ceiling, not a delay; negative assertions keep a marked short
  sleep), `serve_once` and `http_ok` for a canned loopback server,
  `backend::config_with_fake_server` and `ready_script` for fake backends and a
  catalog that points at them, `credentials::FakeSecretTool` and `StandInSource`
  for keyring-dependent code, and `poison` for lock tests. The std-only parts are
  shared with the integration tests in `tests/` through `tests/common`. Two
  helpers exist for the gateway's memory and ordering claims. `testkit::alloc` is a
  counting allocator installed in test builds: it adds each requested `Layout`
  size to a thread-local tally while a window is open on that thread and reports
  the high-water mark, so the tests of `inference_gateway::budget::parse_cost` can
  assert that the counted charge of a body is never below what the real parse
  allocates. `testkit::gates` stands a production step still (the host's archive
  step, `park_the_archive`) so a test can read the budget between the tree being
  dropped and the archive being asked, instead of racing it.
- **The port pool** (`src/test_ports.rs`, shared with the integration tests by
  `#[path]`). Tests that bind real listeners draw ports from a pool of file-lock
  claimed slices. Every port the pool hands out is marked, so two draws of one
  process never get the same number, and `reserve_gateway_port_claimed` draws a
  public port together with the backend port derived from it (the same
  permutation as `inference_gateway::private_port`) from the band where both are
  pool ports, so a test that closes and rebinds a gateway listener cannot lose
  either number to another test. The pool does not defend against a process that
  ignores it. Its self-tests live in `testkit/ports_tests.rs`.
- **Gateway tests.** The gateway's tests moved out of the host file into modules
  per area under `src/inference_gateway/`: `core_tests` (the gateway fixtures and the
  end-to-end paths), `accept_tests` (the accept loop), `failure_tests` and
  `hardening_tests` (misbehaving backends and clients, deadlines and caps),
  `limits_tests`, `identity_tests` (the verified answer of a routed request),
  `routing_tests`, `switch_tests` and `switch_limit_tests`, `slot_tests` and
  `auth_tests`. They run the real gateway over loopback against a `FakeHost` and
  fake backends on pool ports. `tests/test_style_gate_timing.py` carries the timing-budget
  ratchets that follow these tests to their files.
- **Seams.** The supervisor runs on a `Host` of `ProcessHost`, `GpuProbe` and
  `HostClock`, so tests answer GPU reads and process teardown without a driver;
  `GatewayHost` does the same for the gateway.
- **Fixtures.** Tests use synthetic catalogs and payloads from
  `tests/fixtures/`. The golden control-API documents in
  `tests/fixtures/protocol/` pin the wire bytes; after a deliberate change run
  `cargo test --locked regenerate_protocol_goldens -- --ignored` and review the
  diff. Terminal-dashboard fixtures come from `scripts/generate-tui-fixtures.py`.
- **Test inventory.** A change that moves code must neither lose nor add a test:
  `scripts/test-inventory.py save FILE` before, `compare FILE` after.
- **Integration tests** in `tests/*.rs` cover the CLI and catalog surfaces
  (for example `control_cli`, `cli_error_output`, `cli_dry_run_effective`,
  `migrate_cli`, `profile_set_cli`, `doctor`, `launch_credentials`).

## Ignored tests

Ignored tests are outside the gate and run on purpose with
`cargo test --locked <name> -- --ignored`: live GPU and NVML tests, a test that
reads the real `/sys`, a frame-budget timing test (run with `--release`),
`regenerate_protocol_goldens`, the `regenerate_*_wire` tests that rewrite the
desktop wire fixtures, the tests that install an engine from its pinned release,
the D-Bus tests that spawn a real service, and a subprocess fixture another test
starts. Native Strata inspection uses an explicit
`INFERENCE_BRAIN_STRATA_TEST_RUNTIME` and, like any native check or model load,
needs explicit authorization.

## Reporting

State synthetic verification separately from native backend qualification and
from desktop visual checks in change descriptions. Related: the
[quickstart](../quickstart.md) routing table and
[extension recipes](extension-recipes.md).
