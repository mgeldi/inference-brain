# Development and release preparation

## Repository structure

| Path | Purpose |
| --- | --- |
| `src/` | The library crate: supervisor, control API, backend adapters, tray, and TUI. `src/main.rs` builds `ib`; the desktop app is the Tauri shell's `inference-brain` binary (`desktop/src-tauri`) |
| `src/backends/*.py` | Python adapters for Strata and PolyStrata, compiled into the binary with `include_str!`. Their `test_*.py` files run in the gate |
| `tests/` | Rust integration tests and Python checks. Detail below |
| `pairs/` | The model + engine pairs the setup recommends. Detail below |
| `python-locks/` | The pinned Python engines (vLLM, FreeToken) and their hash locks, one directory per engine and platform: `spec.toml` is the one place a version is chosen, `scripts/generate-python-locks.py` writes the rest, and the gate checks it (`--check`); see [Pinned Python recipes](backend-installers.md#pinned-python-recipes) |
| `desktop/` | The desktop app: `desktop/src-tauri/` (crate `inference-brain-desktop`, the Tauri shell, a workspace member that is not a default member) and `desktop/ui/` (the React front end with its pnpm lock file, vendored fonts and browser specs); see [Desktop](#desktop) |
| `scripts/` | The local gate, the desktop gate and the helper scripts. Detail below |
| `packaging/` | What a release package is made of. Detail below |
| `.githooks/` | The pre-commit hook; see [Hooks](#hooks) |
| `deny.toml` | The licence, advisory and source policy that `cargo deny check` enforces (an optional step of the gate) |
| `examples/` | Portable backend/catalog templates |
| `docs/` | Maintained configuration and runtime contracts; [style guide](development/style.md) in `docs/development/` |
| `patches/` | Version-scoped compatibility patches for external runtimes |
| `assets/` | Application and tray resources |

Detail of the rows marked "Detail below", one per row:

- `tests/`: Rust integration tests (`*.rs`, with `common/` and `fixtures/`) and Python checks (`test_*.py`):
  - the architecture layers;
  - the style gate and its timing ratchets;
  - the docs drift;
  - the error display convention;
  - the repository boundary and path portability;
  - the launcher entry points;
  - the synthetic launch harness (`test_launch_harness.py` over `tests/fixtures/harness/`, driven by `scripts/launch-harness.py`);
  - the gate script itself (`test_check_script*.py`);
  - the desktop configuration (`test_desktop_config.py`);
  - the private bus that starts nothing (`test_dbus_probe_config.py`);
  - the privacy gate (`test_privacy_gate*.py`);
  - the test inventory tool;
  - the dashboard fake daemon and the desktop scenario generator (`test_generate_desktop_scenarios.py`);
  - the plan of the release package (`test_package_layout.py`): the layout, the two installer scripts with `bash -n` and `shellcheck`, the AUR recipe with `makepkg --printsrcinfo`.
- `pairs/`: The model + engine pairs the setup recommends:
  - `candidates.toml`, the curated public candidates (model file, size, SHA-256, licence and the GGUF header's own figures), embedded in the binary by `src/product/pairs/shipped.rs`;
  - `gpus.toml`, embedded by `src/product/pairs/gpus.rs`, is the memory bandwidth each maker publishes for its cards, which the pair speed estimate looks up by the card's name;
  - `pairs/measured/` holds the tuning recipes that measure them, all on one 32 GB card: five candidates on llama.cpp b11960 CUDA 13.4, four Strata ones, Edge0 145B on Linux and the two Basalt packs (Basalt 0.4.1, Linux);
  - The format is in [Model and engine pairs](configuration.md#model-and-engine-pairs); `scripts/check-pair-candidates.py` checks the figures against the hub.
- `scripts/`: The local gate, the desktop gate and the helper scripts:
  - the local gate `check.sh` and the desktop gate `check-desktop.sh`;
  - `privacy-gate.sh`;
  - `install-app.sh`;
  - `test-inventory.py`;
  - `generate-tui-fixtures.py`;
  - `generate-python-locks.py`;
  - `generate-desktop-scenarios.py`;
  - `generate-third-party-notices.py` (`THIRD-PARTY-NOTICES.txt`: [Third-party notices](#third-party-notices));
  - `check-pair-candidates.py`: the curator's check of `pairs/candidates.toml` against the Hugging Face hub and the GGUF headers. It needs the network and is **not** a step of the gate; its parser is tested offline by `tests/test_pair_candidates_script.py`;
  - `measure-candidates.py`: the measured figures of the candidates on the card a person has, written as `pairs/measured/` recipes: [Measuring the candidates on your hardware](#measuring-the-candidates-on-your-hardware). It needs a card and the network and is **not** a step of the gate; its parsing and its file are tested offline by `tests/test_measure_candidates.py`;
  - `desktop-smoke.sh`, `render-tray-icons.sh`;
  - `private-bus.sh` and `dbus-no-activation.conf`: the private bus the gate, the smoke harness and every probe use, see [Private D-Bus](#private-d-bus);
  - `install-app.sh`'s and `package-linux.sh`'s shared build functions in `scripts/lib/app-build.sh`;
  - `package-linux.sh`: the Linux release package: [Building a Linux release package](#building-a-linux-release-package);
  - `test-package-linux.sh`: that package installed, run and removed in two containers. It needs Docker and the network and is **not** a step of the gate;
  - the dashboard dev tools `tui_fake_daemon.py` and `tui_render.py`.
- `packaging/`: What a release package is made of:
  - `packaging/linux/install.sh` and `uninstall.sh`: the installer the tarball carries and its manifest-following removal;
  - `packaging/linux/README.md`: the package's own short README, with the runtime libraries per distro;
  - `packaging/aur/`: the `inference-brain-bin` `PKGBUILD` and its `.SRCINFO`;
  - `packaging/windows/`: the Tauri overlay `tauri-nsis.conf.json`, the NSIS hook `hooks.nsh`, and the installer bitmaps with `make-installer-art.py`, which draws them, of the hosted packages; the workflow itself is `.github/workflows/packages.yml`.

This repository contains reusable product code and documentation. Keep private
benchmark workspaces, research notes, captured logs/prompts, model artifacts,
local overlays, and runtime state separately. Tests use synthetic identities,
models, and telemetry rather than captured workstation data.

## Checks

Every quality gate runs locally through one script; no hosted workflow runs it
(the one workflow only builds the packages, see
[Hosted packages](#hosted-packages)). The
pre-commit hook runs formatting and the privacy gate. Run `scripts/check.sh`
once before handing work over, not after every edit; while iterating, run only
the tests you touched (see [Tests](#tests)).

```bash
scripts/check.sh            # the full gate
scripts/check.sh --release  # the gate plus both release builds
```

The pinned Rust toolchain includes rustfmt and Clippy. The Python steps need
Python 3.11 or newer (`tomllib`). The gate uses fake
backends and local fixtures, without downloading weights or launching a native
inference engine. It prints `[check] <step>` before each step, stops at the
first failure, and ends with `[check] ok`. The steps, in order:

1. `cargo fmt --check`
2. `cargo clippy --locked --all-targets -- -D warnings`
3. `cargo test --locked`
4. `cargo clippy --locked --all-targets --no-default-features -- -D warnings`
5. `cargo test --locked --no-default-features`
6. The feature matrix, one optional feature at a time with the defaults off:
   `cargo check --locked --no-default-features --features tray`,
   `cargo check --locked --no-default-features --features host-performance` and
   `cargo check --locked --no-default-features --features systemd-scope`
7. `cargo clippy --locked --target x86_64-pc-windows-gnu --all-targets -- -D warnings`
8. `cargo test --locked --target x86_64-pc-windows-gnu --no-run`
9. `env DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent/ib-test-bus cargo test --locked --target x86_64-pc-windows-gnu --lib -- --test-threads=4` (the dead bus, as every other test step), only with `CHECK_WINE=1` and wine installed
10. `cargo deny check`, when cargo-deny is installed
11. `python3 -B scripts/generate-tui-fixtures.py --check`
12. `python3 -B scripts/generate-python-locks.py --check`, the hash locks of the Python engines
    (offline; see [Pinned Python recipes](backend-installers.md#pinned-python-recipes))
13. `python3 -B -m unittest discover -v -s tests -p 'test_*.py'`
14. `python3 -B -m unittest discover -v -s src/backends -p 'test_*.py'`
15. `scripts/check-desktop.sh`, the desktop app; see [Desktop](#desktop)
16. `scripts/privacy-gate.sh`
17. With `--release`: `cargo build --locked --release` and
    `cargo build --locked --release --no-default-features`

Step 6 keeps every optional feature building on its own; a new feature in
`Cargo.toml` needs a line in the script (`tests/test_check_script.py` fails
without one). Steps 7 and 8 cross-check the Windows target: step 7 lints it,
step 8 compiles and links its unit and integration tests without running them.
Both are skipped with a warning when the target is missing (install it with
`rustup target add x86_64-pc-windows-gnu`); step 8 also needs the mingw linker
`x86_64-w64-mingw32-gcc` and is skipped with a warning without it. When `rustup`
itself fails (it is not installed, or its toolchain is broken) both steps are
skipped with a warning that quotes rustup's own message, so that a broken rustup
is not mistaken for a missing target. Process
ownership, file dialogs, Credential Manager and actual backend setup still
require a native Windows runner; a cross-check alone does not establish those
results.

Step 9 runs the Windows library tests under wine, so that the figure "N tests pass on the
Windows target" is repeatable and not a one-off. It is off by default: it costs a wine
start-up and the link of the Windows test binary, and wine is a lead, not a verdict (see
[Unix gating](#unix-gating)). `CHECK_WINE=1 scripts/check.sh` turns it on. Without the
variable the script prints one line saying so; with it but without wine the step is
skipped with a warning. The step uses a throwaway wine prefix that it removes afterwards,
no display, and `WINEDLLOVERRIDES` so that wine neither installs Mono and Gecko nor writes
menu entries, and it waits for the prefix's wineserver (`wineserver -w`) before removing the prefix; the 18 tests whose ignore reason starts with `Windows:` stay ignored. Wine rejects `AF_UNIX` sockets and
shows the Linux filesystem as `Z:`.

Step 10 checks the dependency tree against `deny.toml`: known RustSec advisories,
licences (MIT, Apache-2.0, Unicode-3.0, Zlib, ISC and BSL-1.0, which an `OR`
expression with one of them also satisfies, plus named per-crate
exceptions, each with its reason in the file) and registries (crates.io only, no git dependencies). It needs
[cargo-deny](https://github.com/EmbarkStudios/cargo-deny) (`cargo install
cargo-deny`) and network access for the advisory database (offline it fails
instead of skipping; after one online run, `cargo deny check --disable-fetch`
uses the cached copy), and is skipped with a warning when cargo-deny is not
installed. A dependency whose licence the file
does not list fails the step: add an exception with the reason, or replace the
dependency.

`toml_edit` is the one library that reads a catalog for a write (`src/config_edit/`):
it parses the text and reports where each value sits, and the writer replaces those bytes only, so
comments, order, spacing, line endings and a byte order mark of the rest of the file stay as they
were. It is MIT or Apache-2.0 like the rest of the tree.

It was already in the lock file through the tray stack (`proc-macro-crate`, by way of `zbus` and
`ksni`), so the lock gains one edge; the headless build did not compile it before.

`toml` stays the reader that builds `Config`. Rendering
a document back to text is not used for value changes, because a render drops a byte order mark
and normalises line endings outside multi-line strings. A write that has to insert keys renders
only after checking that the render reproduces the untouched file byte for byte (`config::text`),
and refuses the file otherwise; `ib migrate` makes that check, which is why the `display` feature
is on (the lock gains `toml_writer`, already in the tree through `toml`).

Step 15 gates the desktop app (the front end under `desktop/ui` and the Tauri shell crate): the
pnpm install, the [third-party notices](#third-party-notices) check, typecheck, lint, unit tests, the production build with its dist audit, the fixture
build with its Playwright run, and format, clippy and tests of `inference-brain-desktop`. It needs
node and pnpm, plus `pkg-config webkit2gtk-4.1` on Linux. Windows uses its native WebView2 shell
and runs the same front-end and Tauri checks without the Linux WebKitGTK prerequisite.
`CHECK_DESKTOP=auto|1|0` (default `auto`) decides what a
missing tool does: `auto` skips the step with a warning, `1` makes it a failure and `0` skips it.
The desktop crate is not a default workspace member, so no other step builds it.

Step 16 scans the tree for personal identifiers and secrets (`scripts/privacy-gate.sh`):
every file git would version, so untracked files that are not ignored too, and the
name of every path (a submodule's included).

A file with a NUL byte (a binary, or a text file with a stray one) is scanned as it is, never
skipped, and a second time with the NULs taken out, so that UTF-16 text (what PowerShell
redirection writes) is read as text.

Wherever a path is printed, in a finding of its name or of its content, the text any pattern
matched in it is replaced by `***`. Private patterns are read from the file named by
`INFERENCE_BRAIN_PRIVACY_PATTERNS` or by
`git config inference-brain.privacyPatterns`; without such a file only the built-in public
patterns run.

A symlink is not followed, but its target text is
scanned, and reported as line 1 of the link. A warning from `grep` about a
pattern is printed as `private:<line> warning` (the pattern file's line number,
never its text) and does not change the result.

`--binaries personal` is for a compiled executable: see
[Executables in the privacy gate](#executables-in-the-privacy-gate).

Each `cargo test` step and each Python step (steps 3, 5, 11, 12, 13 and 14) runs with
`TMPDIR` pointing at a fresh empty directory and fails, listing the entries, when the tests
leave anything in it. The Python unit tests use a `TemporaryDirectory` or an
`addCleanup`; a test that calls code that makes a temporary directory (such as the
PolyStrata adapter's fallback profile) removes it itself.

After each of those steps the gate says what the step did not run:

```
[check] not run by this step: 12 ignored, 1 skipped because the host lacks a capability
[check]   skipped: gpu::tests::system_gpu_probe_reports_an_error_without_a_driver: this host has a GPU driver, so the probe would answer
```

The ignored count is the sum of the `N ignored` of cargo's `test result:` lines (the tests
that wait for a GPU, a real `/sys`, a release build, and so on; see "Ignored tests"
below). A test that skips itself because the host lacks something it needs calls
`testkit::skip`, which writes the test name and the reason to the file named by
`CHECK_SKIP_LOG` (the gate sets it for each test step, because libtest hides the stderr of a
passing test); a unittest skip is read from the verbose output. A test that always skips on
the gate host is therefore listed by name on every run, such as the GPU probe test above on
a machine with an NVIDIA driver.

Automated checks establish code and fixture behavior. They do not establish
native model compatibility, GPU throughput, memory capacity, or desktop visual
qualification. Report those evidence boundaries in change descriptions.

## Tests

Run a subset while iterating, and the whole gate once before handing work over:

```bash
cargo test --locked <name>                    # tests whose path contains <name>
cargo test --locked --test control_cli        # one integration test file from tests/
cargo test --locked --no-default-features     # the headless build
python3 -B -m unittest tests.test_docs_drift  # one Python check
```

### Unix gating

A test of platform-neutral logic (parsing, formatting, state machines, the cockpit's
rendering) is plain `#[cfg(test)]` and builds on every target. A module whose subject
is a process, a Unix socket, a signal, `/proc` or file permissions, or that needs a
bash fake backend, stays `#[cfg(all(test, unix))]`. When an otherwise portable module
holds a few such tests, each of them (and the helper or import only it uses) carries
its own `#[cfg(unix)]`; do not re-gate the module.

A test that compiles on Windows but cannot pass there is marked
`#[cfg_attr(windows, ignore = "Windows: <reason>")]`, with the reason it differs (for
example, a Windows path joins with a backslash, or a file has no executable bit).
That prefix marks the tests that wait for a native Windows run, which decides
whether the test or the product changes and then removes the marker.

The gate compiles the Windows tests (step 8 above) and runs none unless `CHECK_WINE=1` is
set (step 9). The run is possible with `wine` (checked with wine 11 on 2026-10-25) and a
throwaway prefix, with no display so that wine cannot open a setup dialog; this is what
step 9 does:

```bash
env -u DISPLAY -u WAYLAND_DISPLAY WINEPREFIX=/tmp/ib-wine WINEDEBUG=-all \
  WINEDLLOVERRIDES='mscoree,mshtml=d;winemenubuilder.exe=d' \
  CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUNNER=wine \
  DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent/ib-test-bus \
  cargo test --locked --target x86_64-pc-windows-gnu --lib -- --test-threads=4
```

As every other test step of the gate, the run names a session bus that is not running
(`unix:path=/nonexistent/ib-test-bus`), so a test that reaches for the session bus is refused
instead of falling back to the person's own `$XDG_RUNTIME_DIR/bus`.

Wine 11 rejects `AF_UNIX` sockets (error 10047) and shows the Linux filesystem as `Z:`,
so a failure under wine is a lead, not a verdict: a socket test that fails only there
says nothing about Windows. A test can still ask a handle what it is: `GetHandleInformation` fails for a closed
handle (measured with wine 11.21 on 2026-11-01) and says whether the handle is inheritable, which
is how `platform::stdio::windows_release_tests` proves that the release of standard error leaves the old
handle open and does not hand it to a child. The native Windows run is a later milestone.

### Helpers and fixtures

`src/testkit` is compiled for tests only. Use it instead of local copies (style
rule 15):

- `TempDir`: a random directory that is removed on drop, also after a panic.
- `wait_until` and `PATIENCE`: poll for an event up to a ceiling instead of
  sleeping a fixed time.
- `serve_once`: a loopback HTTP server that answers canned responses.
- `testkit::backend`: a fake backend script and a catalog that points at it
  (Unix only).
- `Bound` (Unix only): a loopback port the **kernel** chose and bound at the ask, with the
  listener kept; `GatewayPorts::serve_on` (test builds only) is where a gateway test hands that
  listener over.
  A test that can bind before it names a port takes it here. `test_ports::reserve_port` and
  `reserve_gateway_port_claimed(true)` stay for the ports that must be known **before**
  anything binds them: one written into a child's command line, one the tests bind at the
  backend port a gateway derives from the public one, and one at which nothing may listen.
- `linger::linger_on(port, Reuse)` (Unix only): leaves a port the way a stopped engine does, with
  nothing listening and a connection of the closed server side lingering, for a test of the
  supervisor's backend-port settling.
- `claim_gateway_block(width)` (Unix only) claims a slice of the pool with a block of consecutive
  backend ports in it and the public ports they derive from, so a launch that moves past a
  lingering port walks over ports no other test draws, and the test holds its supervisor to the
  block (`Supervisor::take_backend_ports_from_for_test`).
- A test that claims no block gets `reserve_exact(port)`, which claims the port a launch chooses
  at run time from the pool, so a launch that moves past a lingering port never takes the one
  another test drew and has not bound yet.

The std-only helpers are shared with the integration tests through
`tests/common`. Tests use synthetic catalogs and payloads from
`tests/fixtures/`. The golden control-API documents live in
`tests/fixtures/protocol/`; after a deliberate wire change, rewrite them with
`cargo test --locked regenerate_protocol_goldens -- --ignored` and review the
diff. The terminal dashboard fixtures come from
`scripts/generate-tui-fixtures.py`, which the gate runs with `--check`.

### Ignored tests

Ignored tests are not part of the gate. Run one on purpose with
`cargo test --locked <name> -- --ignored`.

| Test | Why it is ignored |
| --- | --- |
| `gpu` and `platform::gpu::nvml` `live_*` tests | Need an NVIDIA GPU; run them on the target machine |
| `product::service::gpu_inventory_tests::live_inventory_of_this_machine_lists_no_processor_graphics` | Reads the real registry and starts `nvidia-smi`; run it on a Windows PC with a card and processor graphics |
| `host_power::live_host_power_on_this_machine` | Reads the real `/sys` of the machine |
| `platform::scope::probe_tests` | Makes a real transient scope in the running user session (a `sleep` child moved into `inference-brain-probe-<pid>.scope`, then removed); refuses to run without its guard variable, named in the file's header; run it by hand from the session to check |
| `view_tests::frame_budget` | Timing; run with `--release` |
| `regenerate_protocol_goldens` | Rewrites `tests/fixtures/protocol/` from the code |
| `regenerate_shell_wire` | Rewrites `desktop/ui/src/api/wire/shell.json` from the desktop core's types |
| `regenerate_setup_wire` | Rewrites `desktop/ui/src/api/wire/setup.json` from the types of the scan and of the tuning recipes |
| `regenerate_engines_wire` | Rewrites `desktop/ui/src/api/wire/engines.json` from the engine facts the product writes (`product::engine_facts`) |
| `regenerate_ranking_wire` | Rewrites `desktop/ui/src/api/wire/ranking.json` from the engine recommendation the product writes (`product::engine_recommendation`) |
| `regenerate_warnings_wire` | Rewrites `desktop/ui/src/api/wire/warnings.json` from the warnings of two real profile previews |
| `regenerate_expert_wire` | Rewrites `desktop/ui/src/api/wire/expert.json` from the facts of two real models and a real preview over raw arguments being typed |
| `regenerate_reach_wire` | Rewrites `desktop/ui/src/api/wire/reach.json` from the library's real `context_reach` answers. Detail below |
| `regenerate_engine_previews_wire` | Rewrites `desktop/ui/src/api/wire/engine-previews.json` from the real previews of one synthetic row of each of the seven engines (the knobs the model page reads, and the length the model's header states); `?engine=<kind>` of the fixture build and `everyEngine.test.tsx` read it |
| `regenerate_pairs_wire` | Rewrites `desktop/ui/src/api/wire/pairs.json` from the model + engine pair recommendation the product writes (`product::pairs`) |
| `regenerate_setup_progress_wire` | Rewrites `desktop/ui/src/api/wire/setup-progress.json` from the progress of the one-button setup (`SetupProgress` of the driver job) |
| `preflight_states_print_their_rows_for_review` | Prints the cockpit's "Start anyway?" question, its switch warning and an accepted override at two terminal sizes for a person to read; nothing to assert |
| `product::service::python_live_tests::the_python_engines_install_from_their_locks` | Installs vLLM and FreeToken from the real package index into a data root of your choice (`IB_LIVE_ROOT`), through the product service's install action: needs the network, several gigabytes and minutes; loads no model and uses no GPU. See the module's header for the variables |
| `product::service::strata_live_tests::strata_installs_from_the_pinned_release` | Installs Strata from the pinned Linux release on GitHub into a data root of your choice, through the product service's install action. Detail below |
| `terminal_signal_fixture` in `tests/performance_runner.rs` | A subprocess that another test starts |
| `app::tray::dbus_tests::tray_menu_dbus_the_menu_a_desktop_reads_follows_the_language` | Spawns the tray app's StatusNotifierItem on a session bus and reads its menu the way a desktop does (`com.canonical.dbusmenu` `GetLayout`), in German and then in English: run it under a private bus that starts nothing ([Private D-Bus](#private-d-bus)). It refuses any bus that is not named by `DBUS_SESSION_BUS_ADDRESS` or that is the person's own. `scripts/check-desktop.sh` does that when `dbus-run-session` is installed |
| `notify_tests::a_notification_reaches_the_service_with_the_name_the_hint_and_the_words` (desktop crate) | Takes the name of the notification service on a session bus: run it under a private one that starts nothing ([Private D-Bus](#private-d-bus)). `scripts/check-desktop.sh` does that when `dbus-run-session` is installed and skips it with a note when it is not |

Detail of the longer `Why it is ignored` cells, one per row:

- `regenerate_reach_wire`: Rewrites `desktop/ui/src/api/wire/reach.json` from the library's real
  `context_reach` answers over six synthetic rows and the object form of the preview's `edits`;
  `reachWire.test.ts` parses it. The six rows:
  - an offered extension;
  - an owner-shaped managed row;
  - a row of words nobody manages;
  - a model of no family;
  - a Qwen3 file on an engine the table does not list for it;
  - a model whose own length is a million tokens.
- `product::service::strata_live_tests::strata_installs_from_the_pinned_release`: Installs Strata
  from the pinned Linux release on GitHub (0.2.19: about 0.68 GB to download and 1.23 GB unpacked
  for CUDA 13) into a data root of your choice (`IB_LIVE_ROOT`, with `TMPDIR` beside it on the
  same disk), through the product service's install action. Then asks the registered interpreter
  for the import line and the Control program and the engine for `--version`. Loads no model and
  uses no GPU; needs the network and a card the recipe knows. Prints the time and the size.

The Python adapter tests in `src/backends` that need a Strata server (strict
context overflow, no saved-preset overlay, the staged slot save) run by default
against a synthetic runtime tree: `src/backends/fixtures/synthetic-strata/` is
copied into a temporary directory for each test, so no Strata checkout, engine
or GPU is involved. Optional native Strata inspection uses an explicit
`INFERENCE_BRAIN_STRATA_TEST_RUNTIME` path, which runs the same tests against
that runtime's own server. Leave it unset for ordinary fixture checks. Do not
enable native checks or load a model without explicit authorization.

#### Private D-Bus

A test or a probe that needs a session bus gets a private one from `dbus-run-session`. The stock
configuration of that bus is not safe: its service directories are the machine's, so a call to
`org.freedesktop.secrets` starts the person's keyring (`secret-tool` is how the daemon reaches the
credential store; the keyring finds the person's own through the inherited `XDG_RUNTIME_DIR`) and a
notification starts their notification daemon, which draws on their screen through
`WAYLAND_DISPLAY`.

`scripts/dbus-no-activation.conf` is a session bus with no `<servicedir>` and no
included file: it starts nothing, and a test that needs a name serves it itself. The gate runs
both bus tests like this (the function `private_bus_step` of `scripts/check-desktop.sh`): the bus on
that configuration, `XDG_RUNTIME_DIR` a fresh temporary directory that is removed again, and
`DISPLAY`, `WAYLAND_DISPLAY` and `WAYLAND_SOCKET` unset for the step. By hand:

```bash
env -u DISPLAY -u WAYLAND_DISPLAY XDG_RUNTIME_DIR="$(mktemp -d)" \
  dbus-run-session --config-file=scripts/dbus-no-activation.conf -- \
  cargo test --locked --lib tray_menu_dbus -- --ignored
```

Every script that starts a bus does it through `scripts/private-bus.sh`, the one file that names
`dbus-run-session` (`private_bus_prefix`; `on_private_bus` makes and removes the runtime directory).
`scripts/desktop-smoke.sh` runs the window on it too, so that its tray icon, its notifications and
its credential lookups never reach the person's bus, their notification daemon or their keyring.

The two bus tests refuse a bus that is not a socket in `/tmp`, and one that names the person's
runtime directory (`/run/user/<uid>/`, or `$XDG_RUNTIME_DIR/`), so a run that has a runtime
directory of its own but forgot `dbus-run-session` fails at once. A probe that hands `ib app` or the
daemon a bus does the same, under `env -i` with its own runtime directory.

`tests/test_dbus_probe_config.py` fails when:

- the configuration gains a service directory (read as XML), starts a synthetic service on a bus
  that lists the directories (the control) and none on the shipped one;
- a script names `dbus-run-session` outside `private_bus_prefix` (a bare line, a `step`, a
  condition, a path, a continued line) or runs a bus test outside `private_bus_step`;
- the gate stops using the library.

Every `cargo test` and Python step of `scripts/check.sh` — the plain and headless runs, the desktop
crate's run and the optional Windows run under wine — runs with `DBUS_SESSION_BUS_ADDRESS` set to
a bus that is not running (`unix:path=/nonexistent/ib-test-bus`; left unset, the variable would
fall back to the person's own `$XDG_RUNTIME_DIR/bus`). So a test that reaches for the session
fails at once, and every step runs with `INFERENCE_BRAIN_SYSTEMD_SCOPES=off`, so that a daemon or
an app that a test starts as a real program makes no systemd scope in the person's session.

### Test inventory

A change that moves code must neither lose nor add a test.
`scripts/test-inventory.py save FILE` records the leaf test names before the
change and `scripts/test-inventory.py compare FILE` checks them afterwards
(`--rename old=new` accepts a deliberate rename); `count` prints the number of
tests.

### Style, architecture, and docs gates

- The [style guide](development/style.md) binds every new and changed line.
  Clippy enforces what it can: lint levels live in `Cargo.toml` `[workspace.lints]`
  (every lint is `deny` workspace-wide, the few `allow`s carry their reason there),
  thresholds in `clippy.toml`. `tests/test_style_gate.py` enforces the rules that
  are a source pattern. It reads `src/` and `desktop/src-tauri/src/`. Review holds
  the rest. Its nine checks:
  - lock-guard unwraps;
  - a discarded result without `// best effort`;
  - `include!`, `#[path]` and blanket `allow(dead_code)`;
  - `unsafe` outside `src/platform/`;
  - the `//!` module header;
  - `Result<_, String>` in a signature;
  - a missing `// SAFETY:`;
  - a bare process call;
  - a `/proc`, `/sys` or `/dev` path literal.
- `tests/test_style_gate_timing.py` ratchets the timing budgets of tests: no new fixed
  upper bound on a duration (`elapsed < Duration::from_millis(100)`), no new wait or
  sleep on a guessed budget instead of `PATIENCE`, and no hand-built temporary directory
  (the existing sites are counted per file and may only fall).
- `tests/test_architecture.py` keeps the modules in layers without dependency
  cycles. The layers, with a purpose for each module, are in
  [architecture.md](architecture.md#module-map).
- `tests/test_error_display.py` holds one convention for how an error shows its cause:
  a variant that wraps a cause is `#[error(transparent)]` or interpolates the cause in
  its message ([style rule 3](development/style.md#3-errors-are-enums)).
- `tests/test_docs_drift.py` keeps the docs in step with the code. It fails
  when:
  - the code reads an `INFERENCE_BRAIN_*` variable that no file under `docs/`
    names;
  - the control plane handles a route that
    [control-api.md](control-api.md) does not list (the routes `published_field`
    serves included);
  - a key the catalog, overlay, `app.toml` or `tui.toml` parser accepts has no row
    in [configuration.md](configuration.md#catalog-reference) or a row whose
    Required column disagrees with the parser;
  - a relative Markdown link or anchor does not resolve;
  - `ib help` lists a command that no doc mentions.
  A variable that only tests read goes into
  `TEST_ONLY_ENV` in that file, with a reason.
- Docs change with behavior, in the same change: a route goes into
  `control-api.md`, an environment variable or catalog field into
  `configuration.md`, a command into `HELP_TEXT` in `src/cli/help.rs` (and the
  command table in `operation.md`).

## Desktop

The desktop app is a Tauri shell (`desktop/src-tauri`, the crate `inference-brain-desktop`) around a
React front end (`desktop/ui`: Vite, React, TypeScript, Tailwind 4). The decisions are in
[decision 0005](adr/0005-desktop-shell.md); the design rules are in the
[design system](development/design-system.md) and the wording rules in the
[copy guide](development/copy.md).

**What it needs.** Node 24 or newer, pnpm (the version in `package.json` `packageManager`),
`pkg-config` with `webkit2gtk-4.1` (the WebKitGTK and GTK 3 development packages) and, for the
browser specs, the Chromium that the pinned `@playwright/test` wants. The Playwright pin
(1.65.1) follows the Chromium revision installed in `~/.cache/ms-playwright`; a newer Playwright
needs a newer browser (`pnpm --dir desktop/ui exec playwright install chromium`), so bump both
together.

**The Windows manifest.** `tauri-build` embeds its manifest (Common Controls v6) for the bin
targets only, so the lib's unit-test executable would bind comctl32 v5 and exit with
`STATUS_ENTRYPOINT_NOT_FOUND` before the first test. `desktop/src-tauri/build.rs` therefore leaves
the manifest out of `tauri-build` on MSVC targets and passes
`desktop/src-tauri/windows-app-manifest.xml` to the linker for every target; other targets are
unchanged. The XML is a copy of the one in `tauri-build`: compare it again when `tauri-build` is
updated.

**Installing the front end.** Dependencies are exact pins with a committed `pnpm-lock.yaml`. The
first install on a machine needs the network, once, with the same store the gate uses:
`pnpm --dir desktop/ui install --frozen-lockfile --store-dir "${PNPM_STORE_DIR:-$HOME/.local/share/pnpm/store}"`
fills the pnpm store and the registry metadata cache. After that the gate installs with
`--frozen-lockfile --offline` and needs no network.

The store is always named explicitly, and never inside a checkout. `scripts/check-desktop.sh` reads
`PNPM_STORE_DIR` (default `~/.local/share/pnpm/store`, below `XDG_DATA_HOME` when that is set),
passes it to pnpm as `--store-dir`, and refuses a store inside the repository or its main checkout. On Git Bash it compares like with like:
the native (`C:\x`), mixed (`C:/x`) and POSIX (`/c/x`) spellings of a path are one directory, and
the case is ignored.
The reason: when pnpm's default store is on another file system than the checkout (a separate
mount, as for a worktree), pnpm falls back to a `.pnpm-store` inside the checkout, and the privacy
gate scans every package file in it (they hold e-mail addresses). `.pnpm-store/` is in `.gitignore`
only as a guard. With an explicit store pnpm copies the packages into `node_modules` where it
cannot hard-link them.

pnpm's supply-chain policy refuses a release younger than its minimum age; add a dependency with
`pnpm --dir desktop/ui add --save-exact --store-dir <store> <name>` and take an older release if it
says so.

**Commands** (all `pnpm --dir desktop/ui <script>`):

| Script | What it does |
| --- | --- |
| `dev` | The Vite dev server on `127.0.0.1:1420`, which the dev build of the shell loads |
| `typecheck` | `tsc --noEmit` over the app (`tsconfig.json`) and over configs, specs and tools (`tsconfig.node.json`) |
| `lint` | ESLint (flat config): typescript-eslint strict, react-hooks, jsx-a11y, no network API (`fetch`, `XMLHttpRequest`, `WebSocket`, `EventSource`) outside tests and the fixture build, no string literal as JSX text or as a readable prop, no `Intl` formatter or `toLocaleString` built outside `src/lib/intl.ts` (which keeps one per locale and options), no default export |
| `test` | Vitest: unit tests of the token mapping, of the shell, of the dist audit, of the API contract (`src/api/__tests__`: every scenario against the schemas, the daemon's golden files against the schemas, the fixture API) and of the comparison tool |
| `build` | The production build into `dist/`, then the dist audit |
| `build:fixture` | The fixture build (`--mode fixture`, `VITE_IB_API=fixture`) into `dist-fixture/`, which the browser specs serve |
| `e2e` | Playwright (Chromium) against `dist-fixture/`. Every scenario in both themes and three languages (`en`, `de` and the pseudo-locale `xx`) loads without a console warning or error, without a request outside the page's origin, without horizontal overflow at 1440 x 900 and 800 x 520 and without a serious or critical axe violation. The fixture API is exercised in the page. Screenshots go to `target/desktop-shots/` for review |
| `gen:theme` | Regenerates `src/styles/theme.css` from `src/styles/tailwind.tokens.ts` |
| `compare` | `pnpm compare <screen> <scenario> <theme>`: one image with the mockup shot on the left and the build shot on the right, in `target/desktop-shots/compare/`; see [Fixtures and the smoke](#fixtures-and-the-smoke) |

`IB_E2E_PORT` moves the preview server of the browser specs when its port (4317) is taken.

**No network at build or run time.** Inter and Geist Mono are vendored under `src/assets/fonts/`
with their licence texts and `SOURCES.txt` (origin, version, checksum); the page links no font host.

  - The dist audit (`tools/audit-dist.mjs`, budgets and allow-list in `tools/audit-config.json`)
    fails `pnpm build` on an `http(s)://` string that is not an XML namespace or another named
    entry, on a missing font, on the fixture sentinel, on initial JavaScript that passes
    420 KiB gzip, or on a build that passes 2.5 MiB.

  - The 420 KiB gzip budget was raised from 400 KiB on 2026-11-12: every catalog of words, both
    languages, is in the eagerly loaded chunk, and the words of the quit question, the setup's
    check and the memory rail's need and use took it 549 bytes past. It was raised again from
    410 KiB on 2026-11-14: the seventh engine's words in both languages left 4 bytes, and the
    memory card's Edge0 rule took it 35 bytes past.

  - The 2.5 MiB build budget was raised from 2 MiB on 2026-11-05: the charts, archive and cost
    views filled it; the lazy screens load from the app, not the network, and the
    initial-JavaScript budget is what keeps the start fast. The allow-list holds zod's own
    vocabulary strings, `http://json-schema.org/...` and the IPv6 template of its URL check: they
    are never fetched.

  - `tests/test_desktop_config.py` pins the content security policy, the capability file, the
    exact pins and the lint table.

**Design tokens.** `src/styles/tokens.css` and `tailwind.tokens.ts` are the source of truth for the
design system. `theme.css` is generated from the mapping; change the mapping, run `gen:theme` and
commit both.

**Running the window.** `pnpm --dir desktop/ui dev` in one terminal and
`cargo run -p inference-brain-desktop` in another shows the dev server in the window. A window
that embeds the built front end: `pnpm --dir desktop/ui build`, then
`cargo run -p inference-brain-desktop --features custom-protocol`. The binary meant to ship is built
with `--profile desktop-release` (small, link-time optimised; a custom profile because
`[profile.release]` is the one `ib` is built with). `scripts/install-app.sh` builds it that way
(front end first, then `--features custom-protocol`) and installs it beside `ib`; `--dry-run` prints
the plan, which `tests/test_install_app.py` reads.

**The shell and the daemon.** The window calls the shell, and the shell is a thin wrapper over the
library's `desktop` module, which owns the daemon: one poller pushes the dashboard, the product
snapshot, the connection state, the window state and the notices, and every command in
`desktop/src-tauri/src/commands/core.rs` answers a call of `desktop/ui/src/api/tauriApi.ts`.

The capability of the main window grants each command its own permission
(`desktop/src-tauri/permissions/app-commands.toml`); `tests/test_desktop_config.py` compares the
capability, the permission file and the registry, so a command that is registered but not granted,
or granted but not registered, fails.

The same test pins the plugin and core permissions of the
webview to one list (the event listen and unlisten, window hide, show and focus, and the dialog's
open) and fails on any clipboard, notification, file, shell or network permission, in a `.json`,
`.json5` or `.toml` capability file. It reads `capabilities/` at any depth, because that is
the tree tauri-build loads (`capabilities/**/*`), so a capability in a folder below it is seen too.
A capability written inline in `tauri.conf.json` (`app.security.capabilities`) is a grant the gate
cannot read, so the configuration is pinned to name none. The plugins are exact pins like the Tauri
crates.

The crate's test of the command layer runs the whole table against a fake core that holds a
planted token and shows that the value leaves by `token_reveal` alone (the production `Shell` goes
through the library's keyring door, whose canary test is `desktop::token_tests`), and that a
command that waits does not hold the IPC handler. Every command is `async` and a plain `fn`
command would run on the toolkit's main thread.

The shell's other decisions are tested against doors that record (`door_fixture_tests.rs`):

- the event channels (`doors_tests.rs`, `shell_tests.rs`);
- the exit that waits for a stop;
- the first-paint watchdog that starts with the first show;
- the tray's prints, which tray click is carried out on the thread that heard the click (the
  icon, "Open window" and "Quit") and which goes to the worker, that a worker held by a slow click
  delays neither the window nor the quit;
- the close of a window the shell does not own;
- the clipboard's thirty seconds and the words of a start that fails.

The window that comes and goes (`webview.rs`) has a pure gate, tested
without a toolkit (`webview_tests.rs`: a show that comes while the old window is closing waits for the
toolkit). The frame is tested on the mock runtime, which starts with no window because the entry of
`tauri.conf.json` says `create: false`. The toolkit's own request to exit after its last window is held
(`window_tests.rs`), and the first-paint watchdog is put back to every window that is built
(`shell_tests.rs`).

A release build needs `--features custom-protocol`; the crate
refuses to compile without it (`compile_error!` in `lib.rs`). The shell takes `--attach-only`,
`--autostart`, `--no-window` and `--app-config PATH` ([Operation](operation.md#desktop-app)). A shell
that finds `app.lock` held by the tray app and its daemon answering is that tray's window
([Operation](operation.md#the-window-beside-the-tray-app)); `window_only_tests.rs` here and
`desktop::window_only_tests` in the library pin it.
Open a window only where one may be shown, and close it after the check: the shell starts a daemon
unless it is run with `--attach-only`.

### Fixtures and the smoke

Every screen renders without a daemon. The window takes one `IbApi` (`desktop/ui/src/api/api.ts`),
and the build chooses its implementation: `tauriApi.ts` calls the shell's typed commands and listens
to its `ib://` events; `fixtureApi.ts` answers from a **scenario** inside the page. The fixture build
(`pnpm build:fixture`, which sets `VITE_IB_API=fixture`) is what the browser specs serve. The
production bundle contains no fixture code: `createApi` tests a constant the build replaces, and the
dist audit fails a production build that holds `ib-fixture-api-sentinel`.

A scenario is one file of `desktop/ui/src/api/scenarios/` named for the state of the window:

- `ready` (the default; eight models that cover a running one, one that fits, a missing engine, one
  that uses system memory, a tight one, one that does not suit its engine, a download and a sidecar
  on the CPU);
- `loading`;
- `restoring`;
- `sleeping`;
- `lease`;
- `borrower` (the card lent to a coordinator whose children hold the memory, with no model of the
  daemon's own loaded);
- `failed`;
- `notel` (vLLM, an engine that reports no request figures; its status has the shape of the daemon's
  golden `status-vllm-gap.json`, with the counts the public port made);
- `empty` (not set up);
- `daemon-gone`;
- `stopped-by-user`;
- `windows`: the setup's pair runs beside a GGUF registered from a file, on a board that, as
  `nvidia-smi` under WDDM does, names the engine and attributes no memory to it. Its preview reads
  that card as the library does, its use less the screen reserve held by the model. The product is
  the Windows one, with its places below `%LOCALAPPDATA%`, the control socket below `%ProgramData%`
  and no CPU power meter, and the page reads it as `&platform=windows&energy=nocpu` unless the
  address names others;
- `many-models` (150 rows).

It holds the `GET /dashboard` document, `GET /gateway`, `GET /telemetry/history`, the product
snapshot and the connection state, in the daemon's shapes. The files are generated by
`python3 scripts/generate-desktop-scenarios.py` from the synthetic dashboards of
`tests/fixtures/tui/`; the data is invented (models, repositories, paths and rates) and keeps the TUI
fixtures' fixed clock. `--check` fails when a file differs; `tests/test_generate_desktop_scenarios.py`
runs it in the gate.

The fixture API moves every epoch-millisecond field so that a document's `sampled_at_ms` is the
moment of the call, and plays a switch (`start_model`) as `loading` now and `ready` after two
seconds, with the job running in between. The page of the fixture build takes these query
parameters:

- `?scenario=&theme=&lang=&mode=&view=` (`lang` is `en`, `de` or the pseudo-locale `xx`); the page
  marks itself as sample data (`data-sample-data` and the title) and exposes the API to specs as
  `window.ibFixture`;
- `?switcher=1` adds a dev-only control that moves between scenarios;
- `&login=hyprland` (or `hyprland_lua`, `sway`, `niri`, `other`) is a session that runs no
  autostart entries, so Settings and the setup's last step show the line to add to that
  compositor's startup list;
- `&platform=windows` makes the product service report Windows (what can be installed there
  differs: vLLM has no installer and gets a guided route);
- `&facts=off` is a daemon that has none of the engine facts below.

The runtime actions play out as the product service plays them (`src/api/fixtureEngines.ts`): a
plan is found for the tested version of an engine, an install runs for a few seconds with progress
and can be cancelled, and adopting, rolling back and removing change the registered runtimes, with
the product service's own sentences when it refuses.

The engine facts (`src/api/engines.ts`: how far a build is tested, whether its program is there,
the pinned versions, the steps of a guided setup that can be seen, the offers of newer versions)
are the product's own reading of its runtimes (`product::engine_facts`). The real shell answers
them with the `engine_facts` command, keeps the offers switch with `engine_offers_set` and asks
for a check of the release feeds with `engine_release_check`, and the fixture answers them from
`fixtureEngines.ts`.

The update of the app itself (`src/api/appUpdate.ts`) is `fixtureAppUpdate.ts`: `&update=ready` has a
newer version the setup can install, `&update=manual` one this copy cannot replace itself with, and
`&update=bad` one whose checksum is wrong.

`&facts=off` is a shell without the command, which draws the Engines screen from the product
snapshot alone and says what it cannot tell.

`&facts=nofeed` has the facts and no source of newer versions, which is what a system has where
the recipes install no llama.cpp (another architecture, a platform with no recipe): the switch is
held back with its reason. The shipped product, on the platform its recipes build for, has a
source: the release feeds of llama.cpp and of the engines that publish archives
([operation](operation.md#newer-engine-versions-from-the-release-feed)).

Whether an engine reports request figures is not among them: every entry of the snapshot's
`support` states what its kind declares (`request_telemetry`: a `source`, or a `gap` with the
daemon's code and sentence). The Engines screen and the sidecar's row of the Activity screen say
why an engine reports no speed from the daemon's own declaration, running or not.

The Activity screen's reads that the daemon cannot answer yet (the leases that ended, the gateway's
counters beyond `request_telemetry.gateway`, the log, a persisted day of samples) are the optional
`IbApi.activity` slice (`src/api/activity.ts`, each member optional on its own); only the fixture
answers them (`src/api/fixtureActivity.ts`). Its options are read from the page's query string beside
the shared ones: `&activity=off` is a daemon with none of the reads, `&history=day` one that keeps a
day of samples (the 24 h range of the speed chart appears, with the gaps of the leases in it) and
`&logs=off` one with no log read.

The energy of the Activity card and of the Energy page is the daemon's ledger
(`GET /energy/history`, the optional `IbApi.energy` slice of `src/api/energy.ts`, which the shell
answers with `energy_history`). The electricity price is the daemon's tariff (the dashboard's
`energy` component, changed by the control actions `set_tariff` and `clear_tariff`).

The fixture keeps a synthetic ledger of 45 days and a tariff of its own
(`src/api/fixtureEnergy.ts`; the scenario files carry only what
`scripts/generate-desktop-scenarios.py` writes, and the fixture overrides `energy` and the models'
`electricity_rate` in every dashboard it serves). Its options:

- `&energy=off` is a daemon older than the ledger (no `energy` component, and a read is refused as
  the route's 404 is: the shell's API always has `energy`, so the screens decide from the
  dashboard);
- `&energy=failing` a daemon with a ledger whose reads fail;
- `&energy=nocpu` or `&energy=nogpu` a PC that does not report that part;
- `&energy=power` a GPU known from power readings;
- `&energy=none` a PC that reports neither;
- `&energy=gaps` a service that did not run from 02:00 to 05:00 on any day;
- `&energy=locked` a history another daemon holds;
- `&price=none` a tariff that is not set yet (otherwise 0.32 EUR since twelve days, and 0.30
  before).

`set_tariff` and `clear_tariff` change the served tariff the way the daemon applies them (the
first price covers the whole history, a later one holds from now on, a new currency needs the whole
history), so the costs on every screen move.

The role actions play out as the product service plays them on the user's catalog
(`src/api/fixtureRoles.ts`).

`set_role` and `clear_role` move the role table the fixture serves in
`models.roles`, answer with `RoleAssigned` and `RoleCleared` in the shape of `src/api/roles.ts`, and
refuse a model that is not in the catalog or a mode it has not in the loader's words. Every scenario
carries the same five roles (`ROLES` of the generator), so the cost column of the Roles screen reads
differently in each state of the daemon.

What the daemon counts of the day (requests per role name and the routed switches,
`src/api/roleUsage.ts`) has a document now:

- the port keeps the figures in `src/inference_gateway/role_usage.rs`;
- the daemon serves them on `GET /gateway/usage`
  ([control-api](control-api.md#the-days-figures-of-the-public-port));
- the desktop core reads that route (`src/desktop/usage.rs`) and the shell answers the command
  `role_usage`;
- `src/api/tauriApi.ts` reads the reply with the same schema the fixture answers.

The fixture keeps the figures of the mockup (`src/api/fixtureRoles.ts`), unchanged. A window over a
daemon of a build without the read is answered with the shell's words for a route the daemon does
not speak: the Today column shows a dash with the words in its title, and the switch card shows no
figures.

The figures are the port's memory of its run: nothing is persisted, so a restart of the daemon
starts the day again (that is the construction, and no test restarts one). What is registered here,
and the test that pins it:

| The rule a person sees | The test |
| --- | --- |
| A request counts under the name it sent, and a name the catalog has no row for counts nowhere | `inference_gateway::role_usage_tests::each_role_name_and_the_bare_model_name_are_counted_apart_in_the_day`, `a_request_the_port_refused_before_admission_is_in_no_count` |
| A routed switch of the day names the pair it moved between (model keys, from the fence that stood at the move) and the role that asked for it | `role_usage_tests::a_switch_caused_by_a_role_lands_in_the_day_and_names_the_role`, `the_last_switch_names_the_pair_the_endpoint_ran_when_its_fence_was_taken`, `role_usage_unit_tests::the_switch_of_the_day_names_the_pairs_it_moved_and_the_role_that_asked` |
| A switch a rule turned away (the dwell, the per-minute cap, the backoff) is told as a refusal, not as a switch | `role_usage_tests::a_switch_the_dwell_refuses_is_counted_as_refused_and_not_as_a_switch`, `a_switch_the_per_minute_cap_refuses_adds_to_the_refusals`, `a_switch_the_backoff_refuses_is_counted_as_refused_and_not_as_a_switch` |
| The day begins at the midnight of the machine's zone (not the UTC one), a DST change day rolls only at the next local midnight, and a clock stepped over a midnight starts that day afresh | `role_usage_unit_tests::the_day_rolls_at_the_midnight_of_the_zone_and_not_at_the_utc_midnight`, `a_dst_change_day_rolls_at_neither_end_of_the_shift_but_at_the_next_local_midnight`, `a_clock_stepped_back_over_midnight_or_forward_over_days_starts_that_day_afresh`; the host's own zone: `the_day_rolls_at_the_local_midnight_and_takes_the_switches_with_it`, `a_read_after_the_midnight_shows_an_empty_day_with_no_event` |
| The request path takes the clock and the zone before the leaf, and a map holds a bounded number of names | `role_usage_unit_tests::the_clock_and_the_zone_are_read_before_the_leaf_is_taken`, `a_map_holds_at_most_the_bounded_number_of_names_and_still_adds_up` |
| The window over a real daemon shows the "Today" figures, and a daemon without the read says so | `desktop::usage_tests::the_core_reads_the_day_of_the_port_from_its_own_route`, `a_daemon_without_the_route_is_refused_with_the_route_in_the_words`, `control_plane::gateway_read_tests::the_usage_read_answers_what_the_port_counted_of_the_day` |
| The bytes of the read are the window's shape | `control_plane::protocol_golden_tests::gateway_usage_matches_golden_day`, and `desktop/ui/src/api/__tests__/golden.test.ts` over the same two files |

The memory preflight (`src/api/preflight.ts`, `src/screens/preflight/`) is read from the end of a
start: a `start_model` or `restart` job. A job that succeeded carries the switch reply as its
`result`, and its `preflight` sentence is shown as a toast.

A job that failed on the preflight's `409` carries that refusal body (`error_code: "preflight_blocked"`
and the `preflight_facts` object, see [control-api](control-api.md#memory-preflight)) as its
`result` beside the sentence in `error` (`product::service::refusal` keeps it, `JobHandle::fail`
writes it); the window then opens the modal, and its "Start anyway" sends `override: true` on the
same `start_model` action. A refusal of any other kind has no such body and stays words.

The Rust tests (`product::service::refusal_tests`, `refusal_wire_tests`) pin the job's `result`
against the daemon's own golden `tests/fixtures/protocol/switch-preflight-blocked.json`, which
`src/api/__tests__/preflight.test.ts` reads with the window's schema, so the two ends meet on one
file.

The fixture plays the check with `&preflight=block` (a start that does not fit what the card has
for it, with another program holding 6 GB, is refused with figures; the same start with
`override: true` goes ahead) and `&preflight=warn` (it goes ahead with the warning), and
`&gpu=<GB>` makes the card smaller (`src/api/fixturePreflight.ts`).

The same files are checked from both sides. In `cargo test --locked desktop::fixture_contract`
(`src/desktop/fixture_contract_tests.rs`) the status, the model list and the transition of every
scenario are read into the daemon's own types and written back, and the bytes must be the same.
The gateway read, the history samples and the product snapshot are checked against what their types
write, and the connection word, the gateway and the dashboard are read through the desktop core's
own types.

The words the desktop core itself puts on the wire (the connection word, the window state, every
notice, the preferences, the gateway read and the event channels) are written once by the Rust
types into `desktop/ui/src/api/wire/shell.json`. The Rust test compares the file with what the
types write now, and `wire.test.ts` parses it with the schemas and requires that what was read is
what was written, so a renamed word fails one side or the other.

After a deliberate change to one of those types, `cargo test --locked regenerate_shell_wire -- --ignored`
rewrites the file; read the diff, then change the schemas until Vitest agrees.

The three setup reads (the scan and the tuning recipes with their fits) are written the same way
into `wire/setup.json` by `desktop::setup_wire_tests`, parsed by `setupWire.test.ts`, and
regenerated with `cargo test --locked regenerate_setup_wire -- --ignored`.

The warnings of the profile preview that read the model file (R-02, R-10) are written the same way
into `wire/warnings.json` from two real previews by `desktop::warning_wire_tests` and parsed by
`warningsWire.test.ts`, which also holds the fixture's invented warnings to the library's words
(`cargo test --locked regenerate_warnings_wire -- --ignored`). R-09 is not evaluated by the
library, so no document states it.

The Expert view's two reads are written into `wire/expert.json` by `desktop::expert_wire_tests`
from a real catalog of two engine builds, and a row on a build whose program is gone (its locks are
`unknown`):

- the facts behind the options of a model (`profile_facts`);
- the preview over raw arguments that are being typed (`profile_preview` with `args`).

`expertWire.test.ts` parses it, and holds the fixture's locks and its preview over the same
arguments to the library's words
(`cargo test --locked regenerate_expert_wire -- --ignored`).

The request telemetry is held from three sides:

- `product::telemetry_support_tests` pins the declaration each backend kind makes in the product
  snapshot (`support[].request_telemetry`) to the status document's;
- `doctor::telemetry_dto_tests` pins the line of `ib doctor` to the same words;
- `desktop::telemetry_fixture_tests` pins every scenario (the declaration of each kind in its
  snapshot, the declaration of the model that runs in its status, `notel` against the golden
  `status-vllm-gap.json`) to the library.

In Vitest every scenario parses with the zod schemas (`src/api/schemas.ts`), and so do the
daemon's golden files in `tests/fixtures/protocol/` and the dashboards of `tests/fixtures/tui/`: a
Rust change to a type that changes a golden fails the TypeScript suite, and a scenario that drifts
from the daemon's shape fails `cargo test`.

**Comparing with the mockups.** `IB_MOCKUP_SHOTS=<directory of the mockup PNGs> pnpm --dir desktop/ui compare home lease dark`
writes `target/desktop-shots/compare/home-lease-dark.png` from the mockup shot (`home-lease-dark.png`;
`home-dark.png` for the default scenario) and the build shot a spec wrote
(`target/desktop-shots/<run>/home-lease-dark-en.png`, the newest run that has it, or `--run`).
`--lang` and `--mockup <file stem>` cover the other cases. The mockups are read from outside the
repository and never copied in.

**The specimen.** The design-system specimen (`desktop/ui/src/screens/__specimen/`) renders every
component of `desktop/ui/src/components/` in every state, in both themes and in English, German and
the pseudo-locale.

  - It is reachable at `#/__specimen` (for example
    `/?scenario=ready&theme=dark&lang=de#/__specimen`) in the fixture build and in `vite dev`.
  - The production build does not contain it (the specimen carries the fixture sentinel, so the
    dist audit fails a build that leaks it).
  - `e2e/specimen.spec.ts` loads it clean at both window sizes, runs axe over it and drives the
    components (slider and radio-group keys, focus trap and its return, the token door, the pause
    contract, toasts, the chart table), and writes
    `target/desktop-shots/specimen/specimen-all-<theme>-<lang>.png`.
  - Compare it with the reference specimen shot: `IB_MOCKUP_SHOTS=<directory of the specimen shots> pnpm --dir desktop/ui compare specimen all dark --mockup specimen-dark --run specimen`.
  - The page prose (`docs.ts`) is English; what the components show is in `copy.ts` in English and
    German.

**The app shell.** `desktop/ui/src/app/` is the window around every screen:

  - `App.tsx` (the store over the `IbApi`, the preferences, the hash router);
  - `Shell.tsx` (the sidebar and the inset panel with the top bar, the banner for a daemon that
    does not answer and the screen);
  - `Sidebar.tsx`;
  - `WorkspaceMenu.tsx` (theme, contrast, language and detail level as submenus, and the window's
    commands);
  - `Palette.tsx` (Ctrl K over the pages and the catalog's models);
  - `store.ts` (events folded into one small state that keeps only the newest snapshot):

    - The shell sends a whole dashboard every second, four times a second while a request runs, and
      the store keeps every part of it that did not change as the object it already holds,
      `lib/share.ts`.
    - The dashboard event leaves out the model list while the page holds the list of its
      `models_revision` (`api/dashboardList.ts`: the event's schema has `models` optional, an event
      for a list the page does not hold is applied to nothing and the store reads the whole
      document by command, once at a time).
    - A leaf of the dashboard that a live daemon moves at every poll and no screen reads is not
      read by the schema, `api/schemas.ts` (`status.hibernation.idle_ms`, `revision`, the board's
      power, clocks, temperature, use and energy counter, whether its sample was cached, the host's
      CPU power). Because a leaf that is parsed makes its part a new object when it moves, and
      everything that reads the part renders.
    - The energy counter is kept as the fact that there is one, `gpu.has_energy_counter`.
    - A leaf that a screen does read and that moves at every poll, the host's memory in use and the
      clock, is in a part (`host`) and a number (`sampled_at_ms`) that only the screens that show
      them subscribe to.
    - `api/__tests__/liveTick.ts` lists the leaves a live daemon moves, as measured, and
      `e2e/tick-renders.spec.ts` sends them.

  - `AppContext.tsx` (the hooks a screen reads
    the store with):

    - `useDashboard('models', 'status')` hands out only the named parts of the dashboard, typed as
      a `Pick`, and the same object until one of them changes;
    - `useLive()` the app's state, the same object while it says the same;
    - `useSharedState(select)` a value built from the state;
    - read what the screen shows and not `state.dashboard` whole, which is a new object on every tick.

  - `liveState.ts` (the one global state the live-model card and the announcements tell);
  - `pause.ts` (the pause contract: `data-window="hidden"` from the shell's window event
    or `document.hidden`, never from a lost focus: the window may stand on a second screen; and `visibleInterval` for loops);
  - `firstRun.ts` (a first launch with nothing set up opens the wizard; a window opened at a
    screen's address does not);
  - `routes.tsx` (the table the sidebar, the top bar and the palette share).
  - A screen is a route whose element replaces its `Placeholder`. The routes `#/__specimen` and
    `#/__crash` (a page that fails on purpose, for the error-boundary spec) exist in the fixture
    build and `vite dev` only.
  - `?lang=xx` asks the pseudo-locale in those builds.

**Settings.** `desktop/ui/src/screens/settings/` is the Settings screen:

  - `Settings.tsx` (the page head, the Simple / Expert switch, which is the app's one `mode`
    preference, and the section navigation);
  - `sections/*` (one file per section);
  - `rows.tsx` and `layout.tsx` (the row anatomy and the controls);
  - `useAction.ts` (`useRunAction` starts a product action and waits for its job in the product
    snapshot; `useSetting` keeps the chosen value on screen until the snapshot agrees and keeps a
    refusal at its row);
  - `model.ts` (the catalog keys the screen writes, their defaults and limits, the checks made at
    the field, and how a hook's last answer is read from the daemon's events).
  - Every control is written through a typed door, never into nowhere:

    - the catalog settings through `save_settings` (including `load_last_model`, read when the
      daemon starts, and `default_port`, read when a launch is built, so it applies at the next
      start of a model);
    - idle sleep and the limits of the saved conversations through the control action
      `set_hibernation` (the daemon's own `POST /hibernation`);
    - "Restart now" after a new key through `restart_daemon`, which only the shell carries out;
    - the electricity price through the control actions `set_tariff` and `clear_tariff` (the
      daemon's own `POST /energy/tariff`, which keeps the price timeline: the dialog of
      `screens/energy/PriceDialog.tsx` is the one place that asks, from Activity, the Energy page,
      a model's page and this section. And `ui.toml` keeps no price any more: its old keys are
      read once and handed over by the core, `desktop::energy_handover`);
    - the credentials section through the `credentials` command, which tells which names the
      product uses and whether the keyring holds each, never a value.
  - A control the daemon has no setting for is drawn off with the reason
    ("Not available yet: ..."): today that is the GPU lending allow-list and the longest loan,
    because the daemon has no lease policy to write.
  - The key never reaches the page except through the three door commands; a credential's value
    lives in its dialog until the save.
  - `tools/settings-contract.test.ts` holds the screen to `docs/configuration.md` (every key it
    writes has a row, and the keys it marks "restart needed" are the ones that row says are read
    when the daemon starts) and to the sentences of the diagnostic package.
  - `e2e/settings.spec.ts` drives it in the fixture build and writes
    `target/desktop-shots/settings/settings-<ready|expert|expertfull>-<theme>-<lang>.png` (and the
    `-small`, `-xx` and `-zoom200` variants and one shot per dialog).

**Copy and language.** `desktop/ui/src/i18n/` holds the typed catalogs: `en.ts` is the shape, `de.ts`
must have its keys (the compiler checks it) and its `{placeholders}` (`i18n.test.ts` checks that), a
key is a dotted path, and `t('notice.modelReloaded', { model })` does not compile without `model`.

  - Sizes count 1024 to the unit (`27,4 GB`), a unit follows its number after a no-break space, and
    numbers, times and lists go through `Intl` with the UI language (`format.ts`).
  - The pseudo-locale (`pseudo.ts`) makes every value 40 % longer with accents and brackets.
  - No component holds a string: `components_contain_no_literal_strings` reads `app/`,
    `components/` and `screens/`.
  - The saved language, theme, contrast and motion are `ui.toml`'s.
  - `index.html` sets `data-theme` before the bundle from the last explicit theme (a hint in
    `localStorage`, never the truth) or the system's.
  - `e2e/shell-states.spec.ts` drives the shell: sidebar, rail, banner, palette, keys, menu,
    toasts, the "Stopping" state, the pause contract, the first launch and the error boundary; it
    writes `target/desktop-shots/shell/shell-<scenario>-<theme>-<lang>[-small].png`
    (and `shell-palette-*`, `shell-menu-*`, `shell-banner-*`, ...) for the by-eye comparison.

**The start page.** `desktop/ui/src/screens/home/` is the Home screen: the pure parts (`headModel.ts`,
`homeData.ts`, `recent.ts`) are run over every scenario by Vitest, the cards are components that take
the numbers they draw, and `Home.tsx` reads the store and binds the buttons to the `IbApi`.

  - `e2e/home.spec.ts` asserts what each state says and offers (the token door and its canary, the
    quick test, the notel reason and gateway counts, the lease and its confirmation, refusals in
    the daemon's words, nothing sticking out of a card in German and in the pseudo-locale) and
    writes `target/desktop-shots/home/home-<scenario>-<theme>-<lang>[-small|-zoom200].png`.
  - The fixture handle can script a refusal for the next mutation,
    `window.ibFixture.fixture.refuseNext({ words, how })`, as the command's rejection or as the
    failed job after it.
  - Two commands exist for this page alone: `daemon_start` (the page head's "Start again",
    `DesktopCore::start_daemon`) and `lease_revoke` ("Take GPU back", `DesktopCore::revoke_lease`),
    each with its own permission.

**The wizard and the recipes in the real window.** Three more commands exist for the setup
wizard, the Models suggestions and the model page's recipe block, each with its own permission. Each
is a few lines over `inference_brain::desktop`:

  - `scan_installs` (the read-only look for installs of other programs,
    `desktop::scan::existing_installs`);
  - `recipes_list` and `recipes_fit` (the validated tuning recipes of this machine and one recipe's
    auto-fit, `DesktopCore::recipes_list` and `recipes_fit`, `desktop::suggestions`).
  - The window reads them through the optional `setup` and `recipes` slices of `IbApi`
    (`api/setup.ts`, `api/recipes.ts`), which `TauriApi` answers and a build without them leaves
    out.
  - The wire is the library's (`FoundInstall`, `RecipeView`, `AutoFit`), and the window's schemas
    were adapted to it, not the other way round.
  - A recipe states the size of its file and its summary in German in its own data (`size_bytes`,
    `summary_de`) and the machine it was measured on as numbers (`gpu_count`, `vram_mib`,
    `ram_mib`), which the window words per language
    ([configuration](configuration.md#tuning-recipes)).
  - The Hugging Face panel sends `download_model` with the row to add (`add`), so the library
    registers the verified file even when no panel is open
    ([operation](operation.md#model-downloads-from-hugging-face)).

**Adopting an engine by its folder (R2-2).** The adopt dialog asks for the engine's folder, not for the
path of a file. The `locate_runtime` command (its own permission, `product::locate_runtime` behind it) finds
the server program in the picked folder by what the engine's adapter declares (`EngineAdapter::program`,
`backends/program.rs`) and reads the version of **every** engine, files first and a program second
(`product::engine_version`, shared with the engines of the catalog, below). It reads a version from:

  - a build record (Strata's and PolyStrata's `engine/BUILD.json`);
  - llama.cpp's `common/build-info.cpp`;
  - the `dist-info/METADATA` of the package in the program's Python environment (vLLM, FreeToken,
    NInfer);
  - the `project(... VERSION)` of a CMake source tree (NInfer);
  - the commit of a git checkout read from the files of `.git` (a tag that names it, else the short
    hash; `git` is never run).

  - Only when no file states a version is a program run, and only two are: llama.cpp's server once
    with `--version`, and the interpreter of FreeToken's environment for its package's metadata,
    through the builds' probe host (an owned child, no shell, at most five seconds, output capped,
    killed with its group at the deadline).

  - NInfer and vLLM are **never** started for a version: `ninfer-serve` reads any first argument but
    `--help` as the model to serve (it binds its port and starts the CUDA runtime for it) and vLLM
    imports its GPU libraries, so their versions are the files' or unknown.

  - The window fills Version and Name (the engine's own name) in, both editable. A version that was
    not found is a hint ("Version not found — you can type one"), not an obstacle, and the engine is
    adopted with the version unknown (the empty string).

  - The id of an adoption is free: `<engine>-<version>`, or, with no version, `<engine>-<folder>`
    (`ninfer-gsq`), with a counter when that is held for another program, so a second adoption never
    replaces the first. The service refuses one that would (`ProductError::RuntimeIdTaken`).

  - It never follows a link out of the folder. It starts a program only when the file has the name
    the adapter declares (a picked installer or script is never started), not while a model serves, and
    only on Unix (the probe is not enabled on Windows yet; the files are read there).

  - The program of a Python engine is the interpreter of a Python environment of its own, one with a
    `pyvenv.cfg` file (venv and uv) or a `conda-meta` folder (conda) beside its `bin` folder.

  - A checkout of Strata or PolyStrata is accepted with or without its build record
    (`engine/BUILD.json`), and a picked file is also accepted where the folder three levels above it
    carries that record (the managed bundle's `python/bin/python3`, which has no marker).

  - The runtime directory it registers is the environment itself (vLLM, FreeToken; for a program
    outside any environment, its own folder) or the folder that holds the environment (Strata,
    PolyStrata), and never `/` or the home folder.

  - A Strata or PolyStrata program that no environment and no build record holds, such as
    `/usr/bin/python3`, is not registered above itself. Picked as a file, the answer says `blocked` and
    `outside_environment` and the window names the reason in its own words, in English and German
    ("This program is not in an environment of its own. Choose the folder of the environment or the
    program file in it."). A folder search leaves such a file out and says `blocked` only.

  - The window's own probe of the look is held the same way the builds' probes are. While a model
    serves the version is not read and the window says so. While the background service has not
    settled yet (its connection is not announced) the probe is held and the window says "Waiting for
    the background service".

  - That look is not left there: when what the window knows about the service changes (its
    connection word, or the first dashboard), the dialog runs the same look again on its own, once per
    change, keeps the program and a version the person typed, and takes the version the new answer
    reads (`useLocate.ts`, `lookAgain`). With no daemon at all (the connection announced as gone, and
    no dashboard ever seen) the core has seen that no model runs, so the probe runs.

  - A picked file that is refused is named in the window, its path above the reason. What the system
    says about a folder it cannot open goes to the shell's log; the window says a sentence of its own.

  - The window reads it through the optional `locate` slice of `IbApi` (`api/locate.ts`; the fixture
    answers by the last part of the path, `fixtureEngines.ts`), and the wire is the library's
    (`api/wire/locate.json`, written by `locate_runtime_wire_tests`, regenerated with
    `cargo test --locked regenerate_locate_wire -- --ignored`). A shell without the command leaves the
    slice out and the dialog asks for the program file instead.

**Engines the catalog defines itself.** A catalog migrated from an older layout, or written by hand, has its engines as
`[backends.*]` blocks, in the catalog or set by the machine overlay (`inference-brain.local.toml`), and the product's
state file knows none of them.

  - `product::configured_runtimes` makes each block that the effective catalog declares
    (`CatalogBinding::load_as_daemon`: catalog, user catalog and overlay, as the daemon loads them) a
    registered runtime with `ownership: "configured"` ("from your configuration"), so that
    `ProductSnapshot::runtimes` — which the Engines screen, the ranking, the wizard, the model pickers'
    availability and the fit verdicts all read — counts it as installed. The product never changes it,
    never rolls it back and never touches its files (`RollbackRuntime` looks in the state file and
    finds nothing).

  - `RemoveRuntime` for an id the state registers nothing for is the **entry's** removal
    (`service::remove_configured`): the `[backends.<id>]` block of the catalog the service edits,
    through the binding's validator and atomic write, never the files (`delete_files` is refused for
    it). It is refused while:

    - a row of the effective catalog runs a model on it (the rows named);
    - the machine overlay pins its program (the file and the step named);
    - the user catalog redefines the block.

  - It is dropped when a managed or adopted registration has the same id or program. A block whose
    program is not there is still an engine, broken, which the facts word as "Program not found:
    <path>".

  - Its version is read from the files only (`engine_version`, never a program: this runs on every
    refresh of the snapshot). A version no file states is the empty string, which the window words as
    "version unknown".

  - The runtimes are worked out where the catalog or the state file is read (the open, `bind`, a
    refresh, a write of the catalog, a registration, and when the daemon's configuration generation
    moves; `service::configured`).

  - The files are read before the snapshot's own lock is taken. A registration reads them while it
    holds the state and operation locks, as it already writes the state file there. The removal of a
    configured block writes no state file, and lets the state lock go before it reads and writes the
    catalog.

  - A configured block is dropped only for the *same engine*: the same id, or the same kind, the
    same absolute program path and the same runtime directory, with no model row naming it, both sides
    read the same way (the folders of a path resolved, the name of the file kept).

  - The file itself is never followed, so two Python environments whose interpreters link to one
    system interpreter are two engines. The price is that a native program that is a link, which an
    adoption resolves whole, can show twice (as adopted and as the owner wrote it), which loses
    nothing.

  - The catalog is loaded as the daemon loads it, with the overlay and user catalog **the daemon
    names** (`CatalogBinding::local_config`, `user_catalog`, from its `/status`). The
    `INFERENCE_BRAIN_BACKEND_<ID>_PROGRAM` and `..._RUNTIME_DIR` overrides of the daemon's own
    environment are not published, so they apply here only when this process has the same environment
    (a known gap).

  - A catalog that does not load whole shows the blocks of the catalog file's own `[backends]`
    table, never an empty list, and the facts carry why (`EngineFacts::configuration_error`, logged by
    the shell; the window says "The configuration could not be read in full.").

  - The starter catalog of a fresh install, whose default model is the placeholder
    `__setup_required__` until the first setup, is no such catalog. It carries no
    `configuration_error`, and neither does a catalog with no `[settings]` and no model (a home that
    was never set up: no file yet, an empty one, or only the engine blocks an install registered). A
    catalog with a model or settings that does not load does.

  - **The service owns the rule that the product never writes over such a block**:
    `install_runtime`, `adopt_runtime` and the roll back write a runtime block only through
    `ProductService::write_runtime_block`, which refuses (`ProductError::ConfiguredRuntimeBlock`,
    naming the block) one the effective catalog defines and the state file does not register. An
    install or an adoption whose default id (`llama-cpp`, `strata`) is such a block gets
    `<id>-<version>` beside it, and is refused when that is one too. The next update of that install
    is planned under the registration's own id, as a revision (it has a roll back), not as another
    `-<version>` sibling.

  - The registration is written before the catalog and taken back when the catalog write is
    refused, so a block the product wrote is never "from the configuration", not even for a moment.
    Removing a registration whose block is already gone succeeds.

  - The library does not log: why the catalog does not load, or could not be read again, is in the
    facts (`configuration_error`), and the shell logs it once for as long as it stays the same
    (`told`). "Check again" on the Engines screen dispatches `refresh`.

  - The window compares the build's own version with the one Inference Brain tested
    (`pinned_version`) instead of using the verdict of the facts, and the "Tested: <version>" of a
    row that would install an engine reads "Installs version <version> (tested)".

  - A build the product installed as the version it pins is never `untested`
    (`engine_facts::verification`: on Windows, where no engine but llama.cpp has a tried version, it
    is `unverified`, "Installation checked").

  - `answered_here` says that a model of the catalog that runs on the build holds output in the
    speed history of this PC, which the window shows instead of "not confirmed here". For an engine
    that reports no figures of its own (vLLM) that output is what the public port counted of its
    answers' `usage` (`active_energy::gateway_output`), kept in the history like the others, so it
    outlasts a daemon restart.

  - A model row without a `backend_runtime` runs on the runtime that carries its kind's name
    (`BackendKind::default_runtime_id`), so `ModelSummary::runtime_id` names it (as the loader
    assigns it, a legacy `llama_cpp_dir` row's own runtime included).

  - The row glyph of the Engines screen is the build's **health** (a check for a build that works,
    in use or not, a cross for a broken one, a ring where nothing is known), the same word the head of
    the page counts. "In use" is a tag of its own.

  - The fixture shows such a PC with `?facts=configured`, and one whose catalog does not load with
    `?facts=unreadable`.

What the support matrix says an engine reads (`BackendSupport::model_formats`) is a code of `ModelFormat` (`gguf`,
`hf_directory`, `ninfer_artifact`, `ftw_directory`, `gguf_pack`, `gguf_single`), never a sentence: the window words each in
`engines.format.<code>` in English and German, and a code it does not know shows as it is.

**The Engines facts in the real window.** Three more commands, each with its own permission and a few
lines over `inference_brain::desktop`: `engine_facts` (`DesktopCore::engine_facts`, which asks
`ProductService::engine_facts`), `engine_offers_set` (`DesktopCore::set_engine_offers`) and
`engine_release_check` (`DesktopCore::check_engine_releases`, which asks
`ProductService::request_release_check`, waits for the check with `release_check_idle` and answers
with the facts it left).

The facts are the library's:

  - `product::engine_facts` reads each registered runtime's files with the daemon's own build
    reading (`backends::builds`, `EngineBuilds::read_now`, through a host that starts no program);
  - it ties the verdict (`tested`, `untested`, `unverified`) to the versions this release has tried
    (`product::recipes::tested_version`, the spec's qualified versions);
  - it checks that the registered program is still an executable file;
  - on Windows only, it lists the WSL distributions once (`wsl.exe --list --verbose`, 5 seconds at
    most, output capped) to tell the first step of the guided setup.
  - A file a rule reads is opened only when it is a regular file of at most 4 GiB
    (`platform::fs::open_regular_within`): a FIFO, a device or a huge file at a registered path
    reads as unknown and the read does not wait.

  - Offers of newer versions are listed unless the setting is off, only for a build the product
    installed, and only from a `ReleaseFeed`: the product's are `product::engine_facts::feed::llama`,
    which offers the digest-pinned build of the newest stable llama.cpp release, and
    `product::engine_facts::feed::releases`, which offers the digest-pinned release archive of the
    engines that publish one (Basalt, NInfer, Strata, PolyStrata, Edge0, vLLM and FreeToken). Both read the document one background check
    wrote under the data root, and both ask GitHub through `feed::github`, the one home of the
    hosts, the caps and the hops.
  - `offers_available` is the **product's** rule — this build installs llama.cpp on this platform
    and architecture — and not the fact that a check has answered: a window that hid the switch
    until a document existed could never get one, because only the switch lets a check run.
  - The offer is `None` while the document is not there.
  - Every engine carries whether the feeds cover it (`newer_source` of `EngineBackendFact`):
    they cover llama.cpp and the engines whose releases carry what the product installs (Basalt,
    Strata and PolyStrata on both systems; NInfer, Edge0, vLLM and FreeToken on Windows), so for every other engine nothing is looked up, and
    the window says that rather than claiming that a check found nothing newer.
  - A facts read never touches the network: it opens the feed once (`FeedReads`) and answers every
    build from that one read.
  - The setting is a flag of `product-state.json` (`offer_newer_engines`, on when absent).
  - The wire is written by the Rust types into `wire/engines.json`
    (`product::engine_facts::wire_tests`, regenerated with
    `cargo test --locked regenerate_engines_wire -- --ignored`) and parsed by `enginesWire.test.ts`.

**The engine recommendation in the window (R2-1).** The setup wizard's engine step lists every engine the
product has an adapter for, in the order the library computed (`product::engine_recommendation`), with the
codes behind each place (`reasons`, and `cautions` for what to know before choosing it) and the way each
engine gets onto the PC.

  - The order is a pure function over this machine's facts (cards, their maker and memory, system
    memory), what each engine declares (`BackendKind::capabilities().profile`) and supports (the
    support rows), the registered runtimes, and the measurements of the tuning recipes
    (`[throughput]`, [configuration](configuration.md#recipesthroughput)). The declared order first,
    and a measurement reorders only the engines it compared.
  - `ProductService::ranked_snapshot` puts the result in `ProductSnapshot::engine_ranking`. It is
    what the window reads (`DesktopCore::product_snapshot`, the product watch), and `snapshot`
    leaves it empty. An install or an adoption changes it through the registered runtimes, a new or
    changed recipe file through the evidence.

  - The window only words the codes (`screens/wizard/engineWords.ts`) and lets the primary button
    follow the chosen card's route. The wire is written by the Rust types into `wire/ranking.json`
    (`product::engine_recommendation::wire_tests`, regenerated with
    `cargo test --locked regenerate_ranking_wire -- --ignored`) and parsed by `rankingWire.test.ts`.
    The fixture's Windows system reads the `nvidia_windows` case of it, and the scenarios carry the
    Linux ranking that `scripts/generate-desktop-scenarios.py` writes, which
    `the_scenarios_state_the_ranking_the_library_computes` holds to the library, with the model
    formats of the support matrix.

**The real-window smoke.** `scripts/desktop-smoke.sh [--scenario ready,lease] [--theme dark|light] [--xvfb]`
starts the dashboard fake daemon on a private socket with a scenario. It starts the built app against it
(`INFERENCE_BRAIN_SOCKET`, `--attach-only`: it never starts, stops or touches a daemon of yours, so
its Quit ends the window and asks the daemon for nothing), saves a screenshot of its window to
`target/desktop-shots/smoke/` and stops everything it started.

  - The fake daemon (`scripts/tui_fake_daemon.py`) leaves, socket and all, when it is asked to
    `POST /shutdown`, as the daemon does, so a shell that does ask and wait is not left waiting
    for ever.
  - It answers `GET /gateway/usage` with a day built from the scenario's own role names — counts
    invented for a working day, one switch between two of the roles, one refusal of a rule — and
    404s it under `--old`, so a shot of the Roles screen shows the "Today" column filled, and an
    old daemon shows the dash.
  - `tests/test_tui_fake_daemon.py` pins both. It shows what Chromium cannot: WebKitGTK, the
    engine that ships on Linux.

  - By default it floats the window on the running Hyprland session (`hyprctl`, `grim`) and puts
    the clipboard back; `--xvfb` uses a virtual X display of its own with `WAYLAND_DISPLAY` unset,
    so nothing appears on a real desktop, and needs Xvfb, xdotool and ImageMagick.
  - Build the binary first:
    `cargo build --locked -p inference-brain-desktop --profile desktop-release --features custom-protocol`.
  - `--screens a,b` passes `--route /<screen>` to the app, which the shell honours from the screen
    tasks on.
  - `--theme` is asked for through the GTK theme and then checked on the shot: WebKitGTK takes its
    colour scheme from the desktop, not from the environment, so on a virtual display the window
    is dark and `--theme light` fails with that message until the shell reads its own theme
    preference.

**Memory in the tray.** Closing the window destroys the webview
(`desktop/src-tauri/src/webview.rs`) and ends its web process first (`webkit.rs`:
`webkit_web_view_terminate_web_process`, because WebKitGTK keeps the web process of a window that
was closed — still alive seven minutes after the close, measured).

  - Showing the window builds it again from the entry of `tauri.conf.json` (`create: false`, so
    the app starts with none), on the page (the fragment of the old address, kept by the core,
    `desktop::route`) and at the size the last one closed with.
  - The shell is the tray between the two, and a page that is built is told where the connection
    stands in the answer of `app_ready`. What a form held that was not saved is gone with the
    page.

  - A window nobody looks at (minimised, or unfocused for a minute) keeps its page, and on Windows
    its webview is asked for a low memory target (`platform/webview2.rs`; the poller tells it,
    `EventSink::rest`). Measured on Windows 11 with an RTX 5090 (0.9.0 before its release, working
    sets of the app, `ib` and the WebView2 processes together, debug port on): 525 MB open and used,
    162 MB fifty seconds after it was minimised, 220 MB twenty-five seconds after it was back.

  - The method of the numbers below, run on a private D-Bus session that starts nothing
    ([Private D-Bus](#private-d-bus)) on a virtual X display (`Xvfb`, 1440 x 900,
    `GDK_BACKEND=x11`), the fake daemon serving the `ready` scenario and `--attach-only`:
  - start the release binary, wait 8 s, sum the `Pss:` line of `/proc/<pid>/smaps_rollup` over
    the app and every descendant, close the window with a `WM_DELETE_WINDOW` message, wait 8 s
    and sum again, then open it again with a second launch (8 s) and sum.
  - WebKitGTK 2.54.2, the NVIDIA driver 615.78 (RTX 5090, 32 GB), an Xvfb with software GL only
    (so the web process is lighter than on a real session: a measurement there of the app with
    its window open was 630 MB, of which the web process was 355):

| State | Before (webview kept) | After (webview destroyed) |
| --- | --- | --- |
| window shown | 305.9 MB (app 114.3, web process 152.6, network process 33.6) | 310.5 MB (118.2, 153.6, 33.2) |
| window closed (hidden) | 306.7 MB, 308.6 MB after 20 s | 165.3 MB, 163.7 MB after 20 s (app 122.9, network process 36.9) |
| window shown again | 304.9 MB | 290.4 MB |
| started with `--no-window` (the tray only) | not measured | 63.7 MB |

What is left of the hidden state is the main process (about 120 MB) and the network process,
which WebKit keeps with its data store. Of the main process, 93 MB are the clean file pages of
the libraries it loaded to build the first window — WebKit, JavaScriptCore, and the EGL stack of
the driver, 27 MB of it one driver library — and 47 MB are heap.

The kernel drops the clean pages and swaps the heap when memory is short: on the measuring
machine, which holds a model, the same hidden process tree stood at 9.6 MB resident (35.6 MB
swapped) a minute later.

Only a shell that never builds a window stays at the 64 MB of the tray (`--no-window`).

### Measuring the window

`INFERENCE_BRAIN_TIMING=1` in the environment of the desktop shell switches on the timing probes
(`inference_brain::desktop::timing`). Off, which is the default, a probe is one atomic load; the
variable is read once, in `run`, and nothing changes while the process lives. The daemon has no
probe, on purpose: a line on its standard error during its start lands in the capture the shell
shows as the reason a daemon died (`app::daemon_child`). The daemon's start is measured from outside
instead (below).

What is timed, each under a name:

| `kind` | `name` | What the time is |
| --- | --- | --- |
| `command` | the command (`dashboard`, `engine_facts`, ...) | the call on the pool for blocking work, from its start to its answer. The name is the `async fn` the wrapper is written in (`commands::core::blocking` reads it from the closure's type name; `commands/timing_tests.rs` walks the whole table and fails on a name that is not a command) |
| `event` | the channel (`ib://dashboard`, `ib://product`, ...) | making the payload and handing it to the toolkit, with the payload's size in bytes as JSON beside it. Detail below |
| `payload` | the channel | the part of an event that makes the payload |
| `poller` | `fetch`, `answer`, `poll`, `revive`, `product`, `tray`, `turn` | What each of the names times. Detail below |
| `window` | `page_paint` | from the build of a page, in the shell, to the page's own report that it painted (`app_ready`): a webview process, the page's load and its first four commands |

Detail of the two cells above, one per row:

- `event`: `ib://dashboard-held-back` is a count and no time: the polls whose dashboard was not
  sent because the window holds that document (`desktop/src-tauri/src/sent.rs`);
  `ib://dashboard-no-list` is the dashboard sent without its model list, because the window holds
  the list of its revision (`ib://dashboard` is then the one that carries the list)
- `poller`:
  - `fetch`: the read of the dashboard, which waits for the daemon;
  - `answer`: what is done with it (the merge, the mailbox, the event, the tray, the notices);
  - `poll`: both and the merge between them;
  - `revive` and `product`: the two other parts of a turn;
  - `tray`: the redraw of the tray after a dashboard (inside `answer`);
  - `turn`: all of it, without the sleep

The table is said, one line per name, when the window is destroyed (`at=window_closed`) and when the
shell leaves (`at=exit`); a window that is never closed leaves its table at the end of the run, and a
shell that is killed leaves none. The start-up timeline is one line, said once, when the first page
reports (`at=startup`). A line is the Unix time and then words, `key=value`, a space apart:

```text
1763337600 inference-brain: timing at=exit kind=command name=engine_facts count=3 p50_ms=2.115 p95_ms=2.340 max_ms=2.340
1763337600 inference-brain: timing at=exit kind=event name=ib://dashboard count=212 p50_ms=0.310 p95_ms=0.620 max_ms=1.904 bytes_p50=26112 bytes_p95=26240 bytes_max=26311
1763337600 inference-brain: timing at=startup prepare_ms=14.210 service_open_ms=11.804 daemon_ms=0.006 attach_ms=21.350 look_ms=1.022 toolkit_at_ms=88.301 core_at_ms=129.774 tray_at_ms=131.020 window_at_ms=131.552 ready_at_ms=402.118 page_paint_ms=270.141
```

`count` and `max_ms` are over every sample of a name; `p50_ms` and `p95_ms` are over its last 1,024.
Each table repeats what the one before said and adds to it: a script takes the last line of a name.

In the start-up line `<step>_ms` is how long a step of the core's own start took:

- `prepare` holds `service_open`, the hardware inventory and the catalog;
- `daemon` is the attach or the start of the idle daemon up to its first answer;
- `attach` the service's attach, waited for;
- `look` the first status read.

In the start-up line `<mark>_at_ms` is the time since the process's first line of Rust:

- `toolkit`: `setup` began;
- `core`: the core is up;
- `tray`;
- `window`: the show of the window was posted;
- `ready`: the first page reported.

`page_paint_ms` is `ready` minus the build of the window as the first-paint watchdog counts it.

To run it on a virtual display without touching the desktop: `scripts/desktop-smoke.sh --xvfb`
with the variable in its environment keeps the shell's log of the run beside the screenshot,
`target/desktop-shots/smoke/<screen>-<scenario>-<theme>.desktop.log` (the script runs the shell on a
fake daemon, attach only, in a private directory it removes at the end):

```bash
INFERENCE_BRAIN_TIMING=1 scripts/desktop-smoke.sh --xvfb --scenario many-models
grep ' timing ' target/desktop-shots/smoke/*many-models*.desktop.log
```

On a real window (Windows too, where the same binary with the same variable is the measurement):
set the variable, open the screens a person opens, close the window, and read `desktop.log` in the
log folder the "Logs" entry opens. Which screens and which actions are timed is whatever the person
or the script does; the tables do not say which screen asked.

The daemon's own start, from spawn to its first answer, is timed from outside with a scratch daemon
on a private socket and a copy of the catalog: start `ib daemon` with `INFERENCE_BRAIN_SOCKET`,
`INFERENCE_BRAIN_LOG_DIR` and the cache directories of the run's own, and loop `ib status` until it
answers.

`time` of the loop is the figure; a model file's cache can be dropped without privileges
with `dd if=FILE iflag=nocache count=0`.

What a window costs on one machine, to compare a change with (2026-11-17, Linux, Ryzen 7 9800X3D, the
built window on Xvfb with WebKitGTK, a scratch daemon on a copy of a 70-model catalog, nothing loaded,
load average 1.5 to 2):

- a poll's own work (`turn`, without the daemon's answer) 3.0 ms median;
- the dashboard event 178 KB once a second before the list was left out, 5.1 KB since (98 % of the
  document is the model list; the rest moves every poll: the daemon's clock and counters, the card's
  power, clock and energy, the host's memory and power, the hibernation's idle time). And 178 KB
  again with the first poll and after a page reports (`ib://dashboard` and `ib://dashboard-no-list`
  in the table; 150 models serving: 229 KB, 12.7 KB);
- the product event 373 KB, sent on a change of the service only;
- `gateway`, `role_usage`, `energy_history` 0.1 to 0.2 ms;
- `engine_facts` 3 ms, 46 ms on its first read;
- `profile_costs` 27 ms on the page's own list of options;
- the core's start on the main thread 44 ms (`prepare` 31 of which the hardware inventory 30,
  `attach` 8, `look` 6) beside a daemon that answers, the first page painted 220 ms after the
  process began.

The probes are for reading, not for a gate: no test asserts a duration (style rule 15), only that
every name is there and that a line has the words above.

## Hooks

Enable the pre-commit hook once per clone:

```bash
git config core.hooksPath .githooks
```

`.githooks/pre-commit` runs `cargo fmt --check` and the privacy gate in staged mode
(`scripts/privacy-gate.sh --staged`), nothing else. Staged mode scans the blob each
staged path will commit, not the working copy, so a staged leak cannot hide behind a
clean file on disk and an unstaged edit does not block a clean commit; deleted paths
and submodule entries have no text to scan. It reads only what the commit changes: an
older leak is the full tree scan's business (step 16). Commit messages and author fields
are not scanned. The hook does not replace `scripts/check.sh`. `git commit --no-verify` skips it
for one commit. Without a private pattern file the privacy gate prints a
warning on every run; that is expected, and only the public patterns run.

## Backend maintenance

Keep backend changes in capability declarations and adapter modules. Validate
portable configuration and preserve operator settings. For a routine external
backend upgrade, review relevant changes, retain local patches, rebuild the
installed product targets, and verify the artifacts without changing the
current running/stopped state. Native tests, inference qualification, or GPU
benchmarks are separate explicit work.

A new build of an engine, or a new engine, is measured on its own against the build the product pins
before it is integrated: [Qualifying an engine build](development/backend-qualification.md).

### Measuring the candidates on your hardware

A measured speed is a tuning recipe in `pairs/measured/`: one candidate, one card, one engine build,
with its provenance. The build ships twelve files, measured as follows:

- five on one 32 GB card by hand (llama.cpp);
- four (Swift 1.5 and Unsloth on Strata) by runs of the product's one-button setup;
- one (Edge0 145B on Linux, [the record](development/linux-acceptance.md#edge0-on-linux)) by hand
  with the engine's own server;
- two (the Basalt packs) with the engine's own `basalt-bench`.

`scripts/measure-candidates.py` is that method as one reproducible run, so anyone with a card can
contribute the figures of their own:

```bash
python3 -B scripts/measure-candidates.py \
  --llama-dir ~/builds/llama-b12359-bin-ubuntu-cuda-13.5-x64 \
  --models-dir ~/models \
  --hardware "one 24 GB GPU (GeForce RTX 4090), a 16-core desktop processor and 64 GiB of system memory"
```

For every candidate of `pairs/candidates.toml` on the llama.cpp engine whose file fits the card —
its `size_bytes` below the card's memory minus 1.5 GiB, `--only` to name them — the script:

- makes sure the GGUF sits in `--models-dir` with the SHA-256 the candidate states (downloaded over
  HTTPS from the hub, no token, verified; a file that does not match is deleted and the run stops);
- runs `llama-bench -ngl 99 -fa on -p 512 -n 128 -r 3 -o jsonl` in the build directory with
  `LD_LIBRARY_PATH` set to it (the release archives ship their libraries beside the programs);
- writes one file per candidate, `<id>-<card>-llama-<build>-<flavour>.toml`, holding the mean
  decode rate of the rows that generated 128 tokens and this PC's provenance.

`--llama-dir` must hold `llama-bench` and `llama-server`; the card's name, its memory and the card
count come from `nvidia-smi` and the system memory from `/proc/meminfo`, none of which needs root.
A build with no card backend is refused, because these files are card figures. Nothing is ever
overwritten, and `--dry-run` prints the plan without downloading, running or writing anything.

What a contribution is: the generated files and the words of `--hardware` — what a person writes
about their machine, never a host name and never a path. The script needs a card and the network, so
it is not a step of `scripts/check.sh`; `tests/test_measure_candidates.py` covers its parsers, its
naming and the file it writes, offline, with the processes and the downloads faked.

External patches need review against the selected upstream revision. Follow
[patches/README.md](../patches/README.md); a patch is not a universal backend
installation recipe. Keep upstream provenance and compatibility markers intact.

## Building a Linux release package

After the Windows round, the first run on a Linux machine follows [Linux acceptance](development/linux-acceptance.md).

`scripts/package-linux.sh` builds the package a person installs without building anything. It runs
the build of `scripts/install-app.sh` — the shared functions of `scripts/lib/app-build.sh`: the
release `ib`, then the front end with pnpm, then the Tauri shell with `--profile desktop-release
--features custom-protocol` — and lays the result out under
`inference-brain-<version>-x86_64-linux/` with:

- `bin/ib` and `bin/inference-brain`;
- the two `.desktop` templates and the tray icons;
- `install.sh` and `uninstall.sh`;
- the package README and both licences.

`--out DIR` chooses where (default `target/package`), `--dry-run` prints the plan — every step with
a `+ `, and one `+ layout <path>` line per packaged file — and writes nothing. The version of the
name is the version of the crate in `Cargo.toml`.

Two things make the tarball the same for the same source:

- the pack is reproducible: `tar --sort=name --mtime=@<commit time> --owner=0 --group=0
  --numeric-owner`, where the mtime is `SOURCE_DATE_EPOCH` when it is set and the time of the
  commit that was built otherwise;
- the binaries carry no path of the machine that built them: they are built with
  `--remap-path-prefix` for the checkout and for `CARGO_HOME`, because a panic location and the
  path of a generated file are strings in the binary, and the privacy gate runs over the unpacked
  tarball.

`install.sh` in the tarball is `--user` (the XDG install of `install-app.sh`) or `--prefix DIR`
(`/usr/local` and the like, with the caller's rights and never with `sudo` of its own). It copies
the two binaries, writes the launcher entries from the templates with the paths they now live at,
installs the icons, and writes `app.toml` **only when absent** — the rule of `install-app.sh`,
without a `config`/`workdir` pin, because a package has no checkout. It records every file it wrote,
with its digest, in a manifest, and `uninstall.sh` follows that manifest: a file that is still what
the install wrote is removed, one a person changed is kept and named, and the catalog, the data,
the models and the settings of a person are left alone and said so.

### Releasing the package

The whole run, in order:

```bash
scripts/package-linux.sh                      # the tarball and SHA256SUMS in target/package
python3 -B -m unittest tests.test_package_layout   # the plan, the two scripts, the AUR recipe
scripts/test-package-linux.sh                 # install, run and remove in two containers (Docker)
```

`scripts/test-package-linux.sh` needs Docker and the network (base images, distro packages) and is
not a step of `scripts/check.sh`: it is a release step. It builds one image per distro, tagged
`ib-pk1-test-arch` and `ib-pk1-test-ubuntu`, installs the runtime libraries the `PKGBUILD` and the
package README name (read out of those files), unpacks the tarball and mounts it read-only, and
runs the checks as a non-root user:

- `install.sh --user` twice for idempotence;
- `ib --help` (the command answers; `ib` has no version flag, so the package's version is the
  version the file is named for);
- `ib --config <the repository's example catalog> doctor` with no daemon running (the socket is
  pointed at a path that cannot exist, and the starter catalog's example row is expected to fail
  on the engine the package does not ship: the test requires that the report names the row and
  that reason);
- `ldd` of both binaries with no `not found`;
- the launcher entries pointing at the installed paths and validated by `desktop-file-validate`;
- an existing `app.toml` kept;
- then `uninstall.sh --user` and a comparison of the file list of the home before the install
  with the list after the removal.

On Arch it also runs `makepkg --printsrcinfo` against the committed `.SRCINFO` and `namcap` over
the `PKGBUILD` when namcap is installed. The images it built are removed when it ends (`--keep`
leaves them).

`scripts/test-package-linux.sh` runs the privacy gate over the package as its first step, in
throw-away git trees of its own (the gate wants one), with the machine's private patterns from
`git config inference-brain.privacyPatterns`, and **any finding stops the release**. Two scans:

- the unpacked tarball, with `--binaries personal`: its text is scanned in full, and the two
  executables are read as their printable strings for home paths, the private patterns and private
  key headers (the remapped build is what keeps the binaries free of the build machine's paths);
- `desktop/ui/dist`, which the package build leaves behind: the front end is compressed inside the
  window binary, where no pattern can read it, so the text it was built from is scanned in full.

The same check by hand, for a tarball from elsewhere (the findings and the notes on stderr, the
count last):

```bash
mkdir -p /tmp/pkgcheck && tar xzf inference-brain-0.1.0-x86_64-linux.tar.gz -C /tmp/pkgcheck
git -C /tmp/pkgcheck init -q
scripts/privacy-gate.sh --root /tmp/pkgcheck --binaries personal
rm -rf /tmp/pkgcheck
```

#### Executables in the privacy gate

By default the gate scans a binary as it is, bytes and all, and an executable then reports what
is not a leak. The first release package printed 14 such lines. One was a three-letter private
pattern in a stretch of compressed data: such a pattern matched random bytes once in about two
15 MB, and 256 MB of random bytes behind an ELF header held 11 such hits and 17 e-mail-shaped
ones. The others were strings that third-party code or this product spells out:

- the contact address in an assembler tag of the `ring` crate (eight times);
- the contact address in a root certificate of `webpki-roots`;
- an icon path that the Tauri context writes beside a package description;
- the secret prefixes of this product's own detector table
  (`src/product/service/scrub/shapes.rs`) next to the neighbouring string literals that the linker
  merges into one run of text.

Reading each of them by hand before every release is the weak step.

`scripts/privacy-gate.sh --binaries personal` makes the check mechanical. A regular file that
starts with the ELF magic number is read as its printable strings (runs of 8 or more bytes in
`0x20`-`0x7e`; a leak is a string, and chance almost never makes a string that long) and is
checked for what is personal to a person:

| In an executable | Result |
| --- | --- |
| a home path | a finding, `path:@OFFSET: home-path` (the offset of the string that holds it) |
| a private pattern | a finding, `path:@OFFSET: private:N` |
| a private key header | a finding, `path:@OFFSET: secret` |
| an e-mail-shaped or a token-shaped string | not a finding; a `privacy-gate: note:` line counts them per file |

Every other file, text or binary, and every file in the default mode, is scanned exactly as
before. Because an executable is not checked for the e-mail class, **the private pattern file
must name the owner's address, handles and hostnames**; those are what an executable must never
hold. The mode's limits: a string stored as UTF-16 in an executable is not read, and data that is
compressed inside an executable is opaque to every pattern, which is why the release test scans
the front end's source form, `desktop/ui/dist`, as text. To see what an executable holds that is
not a finding, read the notes and, for one string, find the crate that spells it (`grep -rlF`
over `~/.cargo/registry/src`, by file name only).

The AUR recipe is `packaging/aur/PKGBUILD`: an `inference-brain-bin` package of this tarball, whose
`depends` are the libraries `readelf -d` of the two release binaries names, plus the tray host and
the credential helper they reach at run time. Its `source` is a placeholder URL until a release
carries the file — `_source=file:///path/to/the/tarball makepkg -si` installs what you built — and
its `sha256sums` is the digest of the built tarball, the first field of `SHA256SUMS`. Regenerate the
committed `.SRCINFO` after every change to the recipe, from the recipe's own directory:

```bash
cd packaging/aur && makepkg --printsrcinfo -p PKGBUILD > .SRCINFO
```

## Hosted packages

`.github/workflows/packages.yml` is the one hosted workflow that builds. It builds the files a person
installs on a Windows PC: an NSIS installer, a portable zip of `ib.exe` and `inference-brain.exe`,
and `SHA256SUMS.txt`; and the Linux package, the tarball a person unpacks, with its
`SHA256SUMS`. It is a packaging step and **not a gate**: it runs no test and none of the
steps of `scripts/check.sh`, which stays the only gate and runs locally. A green run says that the
Windows files could be built, nothing more; a native Windows acceptance run is a separate task. The
workflow uses no secret except the `GITHUB_TOKEN` of the run, which reads the repository
(`contents: read`). Only the release job, which exists on a tag push, has `contents: write`.

What the `build` job does on `windows-latest`, in order:

  - it installs the toolchain of `rust-toolchain.toml` for `x86_64-pc-windows-msvc` and restores
    the cargo cache;
  - it checks and installs the Tauri CLI (`cargo install tauri-cli`, the version in
    `TAURI_CLI_VERSION`; the job fails when its major.minor differs from the `tauri` crate in
    `Cargo.lock`, so a bump of the crate bumps the variable too);
  - it installs Node 24 and pnpm 12.23.0;
  - it builds the front end (`pnpm --dir desktop/ui install --frozen-lockfile`,
    `pnpm --dir desktop/ui run build`);
  - it builds `ib.exe` (`cargo build --locked --release --bin ib`) and stages it as the sidecar
    `desktop/src-tauri/binaries/ib-x86_64-pc-windows-msvc.exe` (ignored by Git);
  - it runs `cargo tauri build --bundles nsis --config ../../packaging/windows/tauri-nsis.conf.json -- --locked --profile desktop-release --features custom-protocol`
    in `desktop/src-tauri`.

That is the profile of the Linux release builds. The feature is passed explicitly: it embeds the
built front end (`desktop/ui/dist`) instead of loading the dev server (`desktop/src-tauri/Cargo.toml`),
and a build without it is a dev build. The files are uploaded as one artifact,
`inference-brain-windows-x64`, kept for 30 days.

What the `linux` job does on `ubuntu-latest`, in order:

  - it installs the toolchain of `rust-toolchain.toml` and the window build tools (a C toolchain,
    `pkg-config`, the WebKitGTK development files, the appindicator library and the SVG one);
  - it installs Node 24 and pnpm 12.23.0;
  - it builds the package with `scripts/package-linux.sh`, the script a person runs on a Linux PC:
    the release `ib`, the front end, the Tauri shell that embeds it, the layout, the tarball and
    its `SHA256SUMS`;
  - it tests the package with `scripts/test-package-linux.sh`, which unpacks the tarball into a
    throw-away container on Arch and on Ubuntu, installs it, runs it and removes it again. That
    test is the test of the package and not of the code, so it is no gate.

The tarball and its checksums are uploaded as one artifact, `inference-brain-linux-x64`, kept for
30 days, and the release job attaches the files of both platforms to the draft.

**How `ib.exe` reaches the app.** The overlay `packaging/windows/tauri-nsis.conf.json` switches the
bundler on for this build only (`tauri.conf.json` keeps `"bundle": {"active": false}`, so a Linux
build is unchanged) and names `binaries/ib` in `bundle.externalBin`.

  - The bundler installs the staged file under the name `ib.exe`, beside `inference-brain.exe`, and
    that is where the desktop shell looks first when it starts its daemon (`control_binary` in
    `src/desktop/start.rs`, after `INFERENCE_BRAIN_CONTROL_BIN`). The portable zip has the same
    layout.
  - The installer is per user (`installMode: currentUser`, `%LOCALAPPDATA%\Inference Brain\`, no
    administrator rights).
  - The desktop shell, not `ib app`, is the tray and autostart program on Windows: "Start at login"
    writes the value `InferenceBrain` under `HKCU\...\CurrentVersion\Run` with the path of
    `inference-brain.exe` and `--autostart` (`src/platform/windows/registry.rs`). The template of
    the bundler removes a value named after the product on uninstall, which is not this one, so
    `packaging/windows/hooks.nsh` removes `InferenceBrain` too.
  - The install-mode page's misspelled `choowHowToInstall` needs no string from the hook: the
    template of the pinned bundler sets it empty for each language and shows `chooseHowToInstall`
    from its own English and German files.

**What the uninstaller deletes.** The template's uninstall page has one box, "Delete the
application data", which removes only the window's web data (`%APPDATA%` and `%LOCALAPPDATA%`
`\io.github.mgeldi.inference-brain`).

  - `hooks.nsh` replaces MUI2's `MUI_UNPAGE_CONFIRM` macro with a wrapper around the template's
    show function: the box is relabelled "Also delete models, engines and settings", and a note
    under it says that models, engines and logs stay in `%LOCALAPPDATA%\InferenceBrain`, settings
    in `%LOCALAPPDATA%\inference-brain` and `%APPDATA%\inference-brain` (the user catalog) and the
    gateway key in the Credential Manager.
  - Ticked, the hook's `NSIS_HOOK_PREUNINSTALL` runs
    `ib.exe uninstall-data --yes` while the program files are still there: the product deletes
    those three folders and the control socket's folder `%ProgramData%\IB-<hex>` itself, resolved
    as it writes them, with paths beyond 260 characters (an engine's Python packages), which
    `RMDir /r` cannot reach.
  - `NSIS_HOOK_POSTUNINSTALL` then removes the three folders with `RMDir /r` as a fallback for
    whatever is left; an update (`/UPDATE`) or a silent run does neither, since the box is off by
    default.
  - The Credential Manager entries are never removed, and a model file registered from another
    folder is not inside any of them.
  - `tests/test_desktop_config.py` pins the command, the three paths and the guard.

**Replacing a running program.** The template closes only `inference-brain.exe`, and a silent run
skips a file it cannot write without an error, so a setup over a running daemon left the old
`ib.exe` and still ended with 0. `NSIS_HOOK_PREINSTALL` and `NSIS_HOOK_PREUNINSTALL` therefore both
run `ibStopProgram`: it closes the window, runs `ib.exe shutdown`, closes an `ib.exe` that is still
there with the Restart Manager, and ends the setup with exit code 2 and a message when the file
cannot be opened for writing after ten seconds.

**What the install says.** The installer finds the data again, so `NSIS_HOOK_PREINSTALL` shows one
information box (`ibEarlierSetup`, English and German) when `%LOCALAPPDATA%\inference-brain` holds
`app.toml` or `inference-brain.models.toml` and the program is not installed any more: the settings,
models and engines will be used again, and to start fresh the uninstaller's box is ticked or
`ib.exe uninstall-data` is run. It is not shown on an update (`/UPDATE`), in a silent or passive run
(`/S`, `/P`) or over a program that is still there, and it deletes nothing.
`tests/test_desktop_config.py` pins the guards, the quoted label and that the hook only looks. What
the box looks like, and how a silent, passive or update run behaves, only a built installer shows.

**Languages and artwork.** The installer and the uninstaller speak English and German
(`languages: ["English", "German"]`, `displayLanguageSelector: false`): Windows' display language
picks German, every other language gets English. The strings of `hooks.nsh` are set for both
(`LangString` with the ids 1033 and 1031, since the hook is included before the language files).
The installer and uninstaller icon is `desktop/src-tauri/icons/icon.ico`; the header
(`header.bmp`, 150×57) and the welcome and finish sidebar (`sidebar.bmp`, 164×314) are the app icon
on white, drawn by `packaging/windows/make-installer-art.py` from `icons/icon.png` with the standard
library only. Run it after the icon changes and commit the two files.

**Licence files.** The project is licensed under `Apache-2.0`, so the overlay lists
`LICENSE-APACHE` of the repository root in `bundle.resources` (paths relative to
`desktop/src-tauri`, like `installerHooks`; the map form installs it under its own name),
with `THIRD-PARTY-NOTICES.txt`, the licences of the crates, npm packages and fonts the programs
include ([Third-party notices](#third-party-notices)). The
installer puts the two beside `inference-brain.exe`, and the uninstaller removes them with the other
program files. There is no licence page in the installer (`bundle.licenseFile` is not set), so the
dialog stays short. The portable zip carries the same two files. `tests/test_desktop_config.py`
asserts the overlay entries and the zip step; what a built installer contains is checked by hand
(`7z l` on the setup file).

**Running it.** Start a build from the Actions tab ("Run workflow") or from a terminal:

```bash
gh workflow run packages.yml                 # the default branch; --ref BRANCH for another
gh run list --workflow packages.yml          # find the run
gh run watch RUN_ID                               # follow it
gh run download RUN_ID -n inference-brain-windows-x64
gh run download RUN_ID -n inference-brain-linux-x64
```

GitHub lists and starts a workflow only when its file is on the default branch. Pushing a tag `v*`
(`git tag v0.1.0 && git push origin v0.1.0`) runs the same build and then creates a
**draft release** with the files of both platforms, which only people with access to the
repository see; a
warning in the log says when the tag does not match the crate version. Publishing the draft is a
decision of the owner: on the release page, or with `.github/workflows/publish.yml`, which checks the
files against their checksums, writes the version's changelog section as the notes and publishes. It
starts from the Actions tab or with a tag (`git tag publish-v0.1.0 && git push origin
publish-v0.1.0`). The files are not code-signed, so Windows SmartScreen warns when they are
run.

Every action in the workflow is pinned by the full commit SHA of its release, with the version in
a comment; update a pin by hand (`git ls-remote --tags https://github.com/OWNER/REPO`, using the
commit a tag points at).

The install steps for a person are in the README, section "Install on Windows (preview)".

The README's pictures in `docs/images/` are captures of the real window on Linux (English, dark
theme, 1600×1000; 2026-11-17, a fresh home set up through the window on a private display: RTX
5090, the setup's own recommendation, all seven engines installed by the app); a newer capture
replaces the file under the same name.

## Building on Windows

The installer in the README is the way to a working copy; this section builds the same files
yourself on Windows 10 or 11 (x86-64). Install first:

- the Microsoft C++ Build Tools (Visual Studio Build Tools, workload "Desktop development with
  C++", with the Windows SDK) and the WebView2 runtime;
- Rust through [rustup](https://rustup.rs/) (the toolchain in `rust-toolchain.toml` is fetched on
  the first build), and Git;
- Node 24 or newer and pnpm (the version in `desktop/ui/package.json`: `corepack enable` installs it
  on Node 24; Node 25 and newer ship no corepack, so there `npm install -g pnpm@12.23.0`).

Then, in PowerShell in the checkout:

```powershell
pnpm --dir desktop/ui install --frozen-lockfile
pnpm --dir desktop/ui run build
cargo build --locked --release --bin ib
cargo build --locked -p inference-brain-desktop --profile desktop-release --features custom-protocol
.\target\desktop-release\inference-brain.exe
```

`inference-brain.exe` looks for `ib.exe` beside itself, so copy `target\release\ib.exe` next to it
(or set `INFERENCE_BRAIN_CONTROL_BIN`). The installer itself is made by the Tauri bundler; the steps
are in [hosted packages](#hosted-packages) and in
[`packages.yml`](../.github/workflows/packages.yml). Where the data of a built copy lives is
in [Runtime data](operation.md#runtime-data).

**The gate on Windows.** `scripts/check.sh` is a bash script; run it from Git Bash in the checkout.
It calls `python3`, which must be Python 3.11 or newer. On a fresh Windows `python3` is often the
Microsoft Store alias, which only opens the Store: install Python from python.org and either turn
the alias off (Settings, Apps, Advanced app settings, App execution aliases) or put a directory
first on `PATH` that holds a `python3` script calling that Python. Node, pnpm and cargo have to be
on the Git Bash `PATH` as well. The Windows cross-check steps 7 and 8 need the
`x86_64-pc-windows-gnu` target and a mingw `x86_64-w64-mingw32-gcc`; without them they are skipped
with a warning, as on Linux.

## Third-party notices

The binaries link Rust crates, the window runs a bundle built from npm packages, and the bundle
carries the Inter and Geist Mono fonts. Their licences ask that their texts and copyright notices go
with the program, so the installer, the portable zip and the Linux package ship
`THIRD-PARTY-NOTICES.txt` beside `LICENSE-APACHE`. The file is committed and
written by `scripts/generate-third-party-notices.py` (Python standard library only), which reads:

- `cargo metadata --locked --all-features` of the workspace, following the normal dependencies of
  the library, `ib` and the desktop shell for every target (build-only and dev-only dependencies
  are left out), with the licence files of each crate's sources in the Cargo registry;
- the production dependencies of `desktop/ui` as installed in `desktop/ui/node_modules`, with the
  licence files of each package;
- the OFL texts of the fonts in `desktop/ui/src/assets/fonts/`.

Packages that ship the same licence text share one copy, and the standard Apache-2.0 terms are
printed once, so the file stays readable. The MPL-2.0 crates (all used unmodified) are listed with
their crates.io source. The output is sorted and written with LF line endings
(`.gitattributes`), so it is the same on Windows and Linux.

After a change to `Cargo.lock` or `desktop/ui/pnpm-lock.yaml`, run
`python3 scripts/generate-third-party-notices.py` (it needs `pnpm --dir desktop/ui install` first)
and commit the file. The desktop gate runs it with `--check` right after its pnpm install and fails
when the file is stale; `tests/test_generate_third_party_notices.py` tests the generator on
synthetic packages. `cargo deny check` (`deny.toml`) is the policy on which licences are allowed;
this file only carries their texts. The copyright lines it quotes name their authors' addresses, so
the privacy gate does not read a file of this name for e-mail addresses; every other pattern reads it.

## Public release preparation

The project is released as open source under `Apache-2.0`
([LICENSE-APACHE](../LICENSE-APACHE)), and contributions are accepted under the
same terms. The patches under `patches/`
change upstream engines and are offered under each upstream's licence
([patches/README.md](../patches/README.md#licences-and-attribution)); the
third-party code the packages ship is listed with its licences in
`THIRD-PARTY-NOTICES.txt` ([Third-party notices](#third-party-notices)).

Before a release, check the tracked tree for private paths, credentials,
captured conversations, logs and model data (the privacy gate covers the
patterns it knows), confirm that every bundled asset has a recorded source and
licence, and work through the checklist below.

Publish measurements only with a stated method, backend/model revisions,
configuration, date, and hardware. Keep reusable findings in documentation;
retain raw experiments and private operational history elsewhere.

### Release checklist

1. The version is the same in `Cargo.toml`, `desktop/src-tauri/Cargo.toml`,
   `desktop/src-tauri/tauri.conf.json` and `desktop/ui/package.json`; the Windows workflow names
   the files after `Cargo.toml` and warns when the tag differs.
2. `scripts/check.sh --release` ends with `[check] ok` on Linux, and the gate passes on Windows
   ([the gate on Windows](#building-on-windows)).
3. `THIRD-PARTY-NOTICES.txt` is current: `python3 scripts/generate-third-party-notices.py --check`
   passes (the desktop gate runs it; see [Third-party notices](#third-party-notices)).
4. `CHANGELOG.md` has the section of the version, with its date, the platforms it was verified on
   and the known issues.
5. The README's pictures in `docs/images/` show the current app (see
   [hosted packages](#hosted-packages)), and every speed the README states names its
   hardware, engine build, configuration and method.
6. Push the tag `v<version>`. The workflow makes a draft release with the installer, the
   portable zip, the Linux package and one `SHA256SUMS.txt` for the files of both platforms; install
   it on a clean Windows account, check the hashes, and publish the draft with the changelog section
   as its notes. The published release is a release, not a prerelease.
7. A Linux package, when one is published, comes from `scripts/package-linux.sh`, tested with
   `scripts/test-package-linux.sh`, with its `SHA256SUMS`. The AUR recipe carries the digest of that
   tarball; it is filled in after the release, as its own commit.
