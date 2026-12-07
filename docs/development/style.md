# Style guide

Binding for every new and changed line of Rust, scripts and tests in this repository.
It is written for people and for coding agents: each rule is one checkable sentence, the
lines under it say how it is checked, and an example follows where one helps. When a rule
and a habit disagree, the rule wins; when a rule is wrong, change this file in the same
commit that departs from it.

How the rules are held:

- **Lints** are set in `Cargo.toml` `[workspace.lints]` (both packages, the library and the desktop shell,
  say `[lints] workspace = true`) with thresholds in `clippy.toml`. Every lint is
  `deny` crate-wide except the five that are `allow` for good: see [Ramp](#ramp).
- **The gate** is `scripts/check.sh` (rule 16). It is the only gate, and it runs locally. The one hosted
  workflow, `.github/workflows/packages.yml`, builds the Windows and the Linux packages and gates
  nothing.
- **The style gate** is `tests/test_style_gate.py`, a step of the gate. It reads the source of `src/`
  and of `desktop/src-tauri/src/` for the rules that are a pattern, in nine checks:
  - lock-guard unwraps (rule 2);
  - a discarded result without `// best effort` (rule 8);
  - `include!`, `#[path]` and blanket `allow(dead_code)` (rule 13);
  - `unsafe` outside `src/platform/` (rule 4);
  - the `//!` header (rule 17);
  - `Result<_, String>` in a signature (rule 3);
  - a missing `// SAFETY:` (rule 4);
  - a bare process call (rule 6);
  - a `/proc`, `/sys` or `/dev` path literal (rule 6).
  Each of those rules names its check. `tests/test_style_gate_timing.py` holds the timing budgets
  of rule 15.
- **Review** holds the rest. A rule with neither a lint nor a gate check is checked by reading
  the diff for the question under "Check".

The module layers, the lock order, the error model and the `unsafe` boundary that
rules 2, 3, 4, 12 and 13 refer to are described in
[architecture.md](../architecture.md); the decisions behind them are its
[decision records](../architecture.md#decision-records).

## Rules

### 1. No panics in production code

No `unwrap`/`expect`/`panic!` in non-test code; an unavoidable one is `#[allow(clippy::expect_used)] // INVARIANT: <why>`.

Check: `clippy::unwrap_used`, `clippy::expect_used` (tests are exempt through `clippy.toml`).

```rust
// bad
let port = text.parse::<u16>().unwrap();

// good
let port = text.parse::<u16>().map_err(|source| ConfigError::Port { text: text.to_owned(), source })?;

// unavoidable: the reason names why it cannot fail
#[allow(clippy::expect_used)] // INVARIANT: SOCKET_NAME is a literal without a NUL byte
let name = CString::new(SOCKET_NAME).expect("literal has no NUL");
```

### 2. One lock policy

Locks: only `LockExt` / `RwLockExt` `*_recover()`; document lock order in a module that owns more than one lock; never hold a lock across file I/O, fsync, DNS, network or `.await` (the Supervisor mutex is the documented lifecycle-lock exception).

Check: check 1 of `tests/test_style_gate.py` fails on a `.lock()`, `.read()` or `.write()` followed by `.unwrap()` or `.expect(..)`. `clippy::disallowed_methods` forbids `std::sync::Mutex::{lock, try_lock}` and `RwLock::{read, write, try_read, try_write}` everywhere, tests included (`clippy.toml` lists them; the lint is `deny` crate-wide and `sync.rs` holds the one `allow`), and `clippy::significant_drop_in_scrutinee` forbids a guard temporary in a `match` or `if let` head: bind the result first. Lock order is a `//!` paragraph naming the locks outermost first. Review: look for a guard alive across a call that touches the disk or network, and for a section that writes several fields with something that can panic between the writes (compute first, assign after).

```rust
// bad: poison turns one panic into a dead daemon, and the guard outlives the disk write
let state = shared.lock().unwrap();
fs::write(&path, state.render())?;

// good: recover, copy out, release, then do the I/O
let text = shared.lock_recover().render();
fs::write(&path, text)?;
```

### 3. Errors are enums

Errors are `thiserror` enums with `Display`, `source()` and `From`; no `Result<_, String>` across module boundaries; never branch on error text.

A variant that wraps a cause is either `#[error(transparent)]` (it only forwards, so a reporter that walks `source()` prints the cause once), or its message interpolates the cause, as `Read` below does, so that `Display` is the whole message. Whatever a user reads (the command line, a control-API reply, the event log) is `Display`, and a reporter stops there: it does not also walk `source()`, which would print an interpolated cause twice (`testkit::error_chain` walks the chain on purpose, to count that). `source()` is for code that matches on the cause. An error that carries a stable wire code next to its text (`HistoryError`, `PerformanceError`) has a `code()` method and one variant per code, never a string field.

Check: check 6 of `tests/test_style_gate.py` fails on `Result<_, String>` in a `pub` or `pub(crate)` signature in `src/`; a `.contains("...")` on an error value is a bug. The `Display` text of a converted error equals the former string. `tests/test_error_display.py` reads every `thiserror` enum and fails on a variant that wraps a cause and neither forwards it nor interpolates it.

```rust
// bad
if error.contains("already running") { ... }

// good
#[derive(Debug, thiserror::Error)]
pub enum DaemonError {
    #[error("daemon already running on {}", .socket.display())]
    AlreadyRunning { socket: PathBuf },
    #[error("cannot read {}: {source}", .path.display())]
    Read { path: PathBuf, #[source] source: io::Error },
}
if matches!(error, DaemonError::AlreadyRunning { .. }) { ... }
```

Every module returns a typed error ([decision 0003](../adr/0003-typed-errors.md)); a new error is an enum from the start.

### 4. `unsafe` is small and explained

Every `unsafe` is one call or one invariant with `// SAFETY:`; raw `libc`/`windows-sys` only under `src/platform/`.

Check: check 4 of `tests/test_style_gate.py` fails on `unsafe` outside `src/platform/`. `clippy::undocumented_unsafe_blocks` and `unsafe_op_in_unsafe_fn` are denied crate-wide, and `test_unsafe_blocks_each_have_a_safety_comment` in the same file (check 7), which reads the source and so also sees the `cfg(windows)` code the Linux clippy run cannot (an `unsafe fn` carries a `# Safety` doc section instead). Review: the block holds one call or one invariant, and the comment names the invariant the caller upholds, not what the call does.

```rust
// SAFETY: `fd` is owned by `self` and open for the whole call.
let rc = unsafe { libc::flock(fd, libc::LOCK_EX) };
```

### 5. Signal only what we spawned

Signal only what we spawned: all signalling lives in `platform::process` (`OwnedProcess::signal`, `ProcessHost::terminate`, `signal_group_if_same`); a PID read from JSON, a file or a socket is never signalled without an identity check.

Check: no `kill`, `killpg` or `TerminateProcess` outside `platform::process`. Review: where did this PID come from, and what proves it is still the process we started (handle, birth time, group leader)?

### 6. Every spawn is owned

Every spawn is owned (`platform::process::spawn_owned`); each thread has a stored `JoinHandle` or a documented lifetime. A child whose parent has to choose its process group itself (backends, the protected runner) arms `platform::process::die_with_owner` and is forked through `spawn_child` or on the main thread. Every backend is started through `process_lifecycle`, the context probe's included. The only kind of unowned spawn allowed is `platform::process::spawn_detached`, for the terminal, file-manager (`xdg-open`) and desktop windows (`inference-brain`) the tray opens for the user and that must outlive it; the daemon is never started that way. The same boundary holds the operating system's own facts: a process's start time, name, group or read counter, the boot id, the host's memory, the sysfs root and the controlling terminal are functions of `platform::process`, `platform::machine` and `platform::tty`, and no other module names a `/proc`, `/sys` or `/dev` path.

Check: check 8 of `tests/test_style_gate.py` fails on a `.spawn()`, `.output()` or `.status()` on a
`Command` outside `src/platform/`. Its ratchet `BARE_PROCESS_CALLS` holds the one exception (the
protected runner of `host_performance`, with its reason). A short-lived helper is run with
`OwnedProcess::wait_with_output_within`, which caps its output at 1 MiB a stream and kills it with
its group at the deadline (`secret-tool`, the engine probes, `nvidia-smi`). A caller that keeps
nothing of the process uses `output_within`, which hands a helper that outlived its kill to a
background reaper (`OwnedProcess` has no `Drop` that kills or waits). `nvidia-smi` adds the
admission queue of `gpu` (`take_pending`: one helper at a time, a killed one reaped by the next
call).

Check 9 fails on a string literal that names a path below `/proc`, `/sys` or `/dev` outside
`src/platform/` (`OS_PATH_LITERALS`, empty). A `thread::spawn` whose handle is dropped carries a
comment saying when it ends ("ends when the channel closes"). A `Drop` that tears down a process
states the longest it may block.

### 7. State files are written atomically

State files are written with `platform::fs::write_atomic(path, bytes, Mode)`.

Check: no `fs::write` for a file a restart reads back. `fs::write` is for scratch files inside a `TempDir`. Use `Mode::Private` (0600 file, 0700 directory) for anything that holds paths, tokens or prompts.

### 8. No silent failures

`let _ =` and `.ok();` carry `// best effort: <reason>`; every other failure is logged to the event log or returned.

Check: check 2 of `tests/test_style_gate.py` fails on a `let _ =`, `_ =` or `.ok();` in non-test code whose `// best effort: <reason>` is not on the same line or the line directly above. A shutdown or cleanup failure is logged once, not repeated per retry.

```rust
let _ = fs::remove_file(&socket); // best effort: a stale socket is replaced on the next bind
```

### 9. Parse once, at the edge

Parse once at the edge into types (`crate::protocol`); `value["a"]["b"]` chains stay inside `protocol` and the control plane's snapshot assembly; states and modes are enums with `FromStr`/`Display`.

Check: `serde_json::Value` is not a parameter or return type outside those two places; a state is never compared to a string literal.

```rust
// bad: a typo in a key silently yields null
if status["startup"]["state"] == "ready" { ... }

// good
if status.startup.state == StartupState::Ready { ... }
```

### 10. Small functions

Functions: at most 60 lines, 5 parameters, 3 nesting levels, 1 `bool` parameter; an `allow` needs a `// why` comment.

Check: `clippy::too_many_lines`, `too_many_arguments` (counts `self`), `excessive_nesting`, `fn_params_excessive_bools`, thresholds in `clippy.toml`. `excessive_nesting` counts the function's own block, and the `impl` block around a method, as levels: threshold 4 is three levels inside a free function and two inside a method. More parameters become a struct; a `bool` that changes behaviour becomes an enum; a deep branch becomes a function with a name. `too_many_lines` counts code lines only (blank and comment-only lines are skipped). An `allow` is only for a case listed in [Exceptions](#exceptions), which includes the one crate-level `#![cfg_attr(test, allow(clippy::too_many_lines))]` for the test crate (linear scenario bodies).

```rust
// bad: what do true, false mean at the call site?
private_file(path, true, false)

// good
private_file(path, PrivateOpen::CreateNew)
```

```rust
#[allow(clippy::too_many_lines)] // why: one table row per preset, no logic between the rows
fn preset_table() -> Vec<Preset> { ... }
```

### 11. One home per helper

One home per helper: search `sync`, `clock`, `args`, `platform`, `http_lite`, `launch::argv`, `testkit` before writing a new one; merge duplicates in the same change.

Check: before adding a clock read, HTTP request, atomic write, temp directory, byte formatter, argument filter or JSON accessor, `grep` those modules for it. If two copies exist, the change that touches the second one merges them.

### 12. Backends differ through data

Backends differ through `BackendKind::capabilities()` data plus an adapter module; shared steps live in `backends/common.rs`.

Check: no `match kind { ... }` chain at a call site to pick behaviour; add a capability field and read it. A step two backends share moves to `backends/common.rs` instead of being copied.

### 13. Library-first

Library-first: logic in the lib module tree, binaries are thin; `pub` means public API, internals are `pub(crate)`; no `#[path]` / `include!` for non-generated code; no blanket `allow(dead_code)`.

Check: a binary file holds argument parsing and a call into the library. Check 3 of `tests/test_style_gate.py` fails on `include!(` in `src/`, on a blanket `allow(dead_code)`, and on a `#[path]` other than the integration tests' view of `test_ports` and `testkit`; there are no other sites, so do not add one. An item that exists ahead of its first user carries `#[expect(dead_code, reason = "<who will use it>")]`, and the change that adds the user deletes the attribute (the compiler flags a stale `expect`).

### 14. Newtypes and checked arithmetic

Newtypes `Pid`, `Port`, `Generation`, `Mib` across module boundaries; `checked_*`/`saturating_*` time arithmetic; `try_from` for width-changing casts.

Check: `clippy::unchecked_time_subtraction`, `cast_possible_truncation`, `cast_sign_loss`, `cast_possible_wrap`. A signature that takes two bare integers of the same width is a review finding.

```rust
// bad: Instant - Duration panics on underflow; `as` truncates silently
let since = Instant::now() - window;
let ms = elapsed.as_millis() as u64;

// good
let since = Instant::now().checked_sub(window).unwrap_or_else(Instant::now);
let ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX);
```

### 15. Tests use the testkit

Tests use `testkit::{TempDir, wait_until, serve_once}`; every I/O side effect is covered by a test that fails when the side effect is removed.

Check: no hand-built `temp_dir().join(format!("...{pid}{nanos}"))`, no `for _ in 0..N { sleep }` wait, no private `TcpListener` thread for a plain `200 OK`, no test config that launches a model with the default cache directories (`/tmp/inference-brain-<uid>/...`, see rule 16). The helper index is the header of `src/testkit/mod.rs`. The gate fails when a test leaves a file in `TMPDIR` (rule 16). To check the side-effect clause, delete the write from the code under test and watch the test fail.

```rust
let temp = TempDir::new("catalog");               // removed on drop and on panic
wait_until("the socket", PATIENCE, || socket.exists());   // a ceiling, not a delay
```

A test that asserts nothing happens cannot wait for the absence of an event: it keeps one short fixed sleep marked `// negative assertion: bounded observation window`.

Timing budgets: a test that waits for an event takes `PATIENCE` (`wait_until`, `wait_for`,
`recv_timeout(PATIENCE)`), not a guessed `Duration::from_millis(100)`. A test does not assert
`elapsed < Duration::from_*(..)`: assert on what held the operation back (a release the test
controls), not on the clock. `tests/test_style_gate_timing.py` holds two ratchets,
`FIXED_UPPER_BOUNDS` and `FIXED_WAITS`, that count the existing sites per file and may only fall,
and a hard zero on `temp_dir().join(format!(..))`. A new site fails the gate; a converted one
lowers its entry.

### 16. The gate is local

The gate is local: `scripts/check.sh` (fmt, clippy `-D warnings` on three targets, tests, privacy gate). It is the only gate. The hosted workflow `.github/workflows/packages.yml` is a packaging step (the installer for Windows and the package for Linux): it runs no test and no step of the gate, and a green run says nothing about the gate.

Check: run `scripts/check.sh` once before handing work over; targeted tests while iterating. The three clippy targets are the default features, `--no-default-features` and `x86_64-pc-windows-gnu` (skipped with a warning when that target is not installed). The pre-commit hook runs only formatting and the privacy gate.

Each `cargo test` step and each Python step runs with `TMPDIR` pointing at a fresh directory and **fails if that directory is not empty afterwards**, printing the entries. A leak means a test wrote outside its `TempDir`, or leaked the `TempDir` itself. `CHECK_KEEP_TMP=1 scripts/check.sh` keeps the directory for inspection.

**Blind spot:** the guard sees `TMPDIR` only. The product defaults are per user and outside it (the slot
cache and the staging area are `/tmp/inference-brain-<uid>/{slot-cache,cache-staging}`, the control socket is in `$XDG_RUNTIME_DIR/inference-brain`, `/run/user/<uid>/inference-brain` or `/tmp/inference-brain-<uid>`), and a running app of
the same user uses the same paths. A test config therefore sets the cache directories into its `TempDir`
itself (`testkit::backend::config_with_fake_server`, `isolate_cache_dirs` for any other parsed config, `cache_dir_settings` for a catalog written to disk and reloaded), and
no test binds the default control socket.

A test of code that makes a default directory (`platform::paths::ensure_default_directory`) names
the locations itself with `platform::paths::use_roots`, and a test of a resolver passes the
environment as arguments (`control_directory_in`), so none depends on the real `XDG_RUNTIME_DIR`
or creates anything below the real `/tmp`. A test of an owner check cannot create a directory or a
socket of a second account, so it names another user id for the calling thread with
`platform::fs::use_effective_uid` (test builds only) and runs the check on a real directory or
socket of its own.

The person's own directories are the same kind of place: `~/.config/autostart` (a "Start at login" entry written there
names the test binary and starts it at the next login), `~/.config/inference-brain/app.toml` and the state directory with the owner's
`app.lock`. The code that uses them takes the path as a parameter (`desktop::start::Tuning::autostart_dir` and `state_dir`, `DesktopOptions::{app_config, state_dir, data_root, autostart_dir}` for a test under `tests/` or
a portable install, the product service's `with_autostart_dir`) and a test passes a `TempDir` (the desktop `Harness` always
does).

The resolvers of the real places refuse a test process, which is the library's own unit-test build
(`cfg(test)`) and every Cargo test binary, recognized by its place in `<profile>/deps` or a matching test fingerprint in
Cargo’s per-unit build directory (`platform::paths::test_process`): `app::config::{app_config_path, app_state_dir, xdg_autostart_dir}` panic with what to pass instead, and the product
service's writer answers `NoAutostartDirectory`. Integration tests under `tests/` and the desktop shell's tests link the
library as it ships, so only this runtime check reaches them; `tests/session_guard.rs` pins it from an integration
binary.

The product data root is guarded the same way: `ProductPaths::default_for_user` (`$XDG_DATA_HOME/inference-brain`, else `~/.local/share/inference-brain`; Windows `%LOCALAPPDATA%\InferenceBrain`) refuses a test
process, so a `Tuning::data_root` left at `None`, or a service opened on the default, fails at the call. The rule that
picks the root (`data_root_in`) takes its environment as an argument and is tested that way, and a test builds
`ProductPaths::from_root` on a `TempDir`.

The keyring is guarded in the same way: `credentials::secret_tool` (the one place that names `secret-tool`, behind every read, store
and removal of a credential) refuses a test process that installed no fake. So a test of code that
reads a credential installs `testkit::credentials::FakeSecretTool` (or hands the code a `Keyring::standing_in` / `StandInSource`), and a fake reaches only the thread
that installed it.

The systemd user manager is guarded too: `platform::scope::Surroundings::manager` answers `Unavailable::TestProcess` in a test process, before any socket is
opened, so the placement of a backend or of the daemon (a transient scope in the person's session)
is never made by a test. A test of the placement hands `place` a fake `UserManager`, a test of the supervisor uses
the fake host (`FakeHost::on_place_in_scope`), and the wire is tested against a fake manager on a socket of the test's own
(`scope/bus_tests.rs`).

Every `cargo test` and Python step of the gate — the plain and headless runs, the desktop crate's run and the
optional Windows run under wine — runs with `DBUS_SESSION_BUS_ADDRESS` set to a bus that is not running (`unix:path=/nonexistent/ib-test-bus`; left unset,
the variable would fall back to the person's own `$XDG_RUNTIME_DIR/bus`). So a test that reaches for the session bus
fails at once, and with `INFERENCE_BRAIN_SYSTEMD_SCOPES=off`, so that a daemon or an app a test starts as a real program makes no
systemd scope in the person's session.

So is the Windows registry writer of the "Start at login" value: `platform::windows::registry::set_value` and `remove_value` (every writer goes
through them) refuse a test process when the value is the product's own, `InferenceBrain` under the `Run` key, and
the wrappers' own tests use a value name of their own. Integration tests that link the library as it
ships reach the data root through `tests/session_guard.rs`; the registry has no integration test.

Every other resolver of a person's own place carries the same guard: `platform::paths::default_socket_path` (the live daemon socket),
`default_log_dir`, `default_last_model_file`, `hibernation_policy::default_policy_path` and `tui::cockpit::config::config_path` (the dashboard's `tui.toml`, beside the tray app's `app.toml`; a test uses `config_path_from` with its own
variables) refuse a test process that names no value of its own.

`INFERENCE_BRAIN_SOCKET`, `INFERENCE_BRAIN_LOG_DIR`, `INFERENCE_BRAIN_LAST_MODEL_FILE` and `INFERENCE_BRAIN_HIBERNATION_FILE` name a place of the test's own. A test process that names the old shared
default control socket by a setting is refused the mapping, which would take it to the live socket
of the person's session.

And so do the defaults `AppConfig::load` fills into a partial `app.toml`: serde reads a full `Default` while deserializing, so
a test that loads an `app.toml` of the shipping library (the integration tests) names `INFERENCE_BRAIN_{SOCKET,LOG_DIR,LAST_MODEL_FILE}` in its own
environment, and the test build's `AppConfig::default` names a directory of the test's own instead of resolving. A
test that saves an `app.toml` names only `INFERENCE_BRAIN_SOCKET`, the single default the comparison that keeps the socket out
of a saved file makes, and `autostart::setting_in` resolves none at all.

The user catalog is a read-only layer with no parameter to pass instead, so a test process is
answered none: `host_config::process_environment` answers the configuration-directory variables of a test process with a directory
that does not exist, while a program the test starts reads the one its environment names.

The daemon's places the doctor's report names come from the caller (`doctor::DaemonPlaces`), and the product service's
in-process validator takes them from the daemon it manages, so a report in a test process never
resolves the person's own. `tests/in_process_validator.rs` pins the in-process report against `ib doctor` from an integration binary,
including the refusal and the absence of the user catalog.

### 17. Every module has a header

Every non-test `src/**/*.rs` file starts with a `//!` header. It says what the module is for, in a sentence or two; where to start reading it (the entry point); and what a reader must not break: the lock order when the module owns more than one lock (rule 2), the invariants it keeps, and the platforms it covers.

Check: check 5 of `tests/test_style_gate.py` fails on a non-test file whose first item is not a `//!` line. Its ratchet `MISSING_MODULE_DOC` is empty and stays empty. Review: the header is true after the change; a header that names a function or type that no longer exists is a finding.

```rust
//! Pre-start hooks: ask a GPU tenant outside Inference Brain to let go before a primary model starts.
//!
//! A hook is one best-effort `POST` to a loopback URL, sent before the running model is stopped.
//! Start at `PreStartHook::run`.
```

## Ramp

The lint set was introduced without breaking the build: each lint started as `allow` in
`Cargo.toml` `[workspace.lints]`, was `deny`ed module by module with an attribute, and then crate-wide.
The ramp is finished: every lint below is `deny` crate-wide and no module carries a lint
attribute of its own for them, except the one
`allow` in `src/sync.rs` that rule 2 names.

| Lint | Config | Crate-wide deny |
|---|---|---|
| rustc `unsafe_op_in_unsafe_fn` | — | on now |
| `disallowed_methods` (std `Mutex::lock/try_lock`, `RwLock::read/write/try_read/try_write`) | clippy.toml | on now |
| `significant_drop_in_scrutinee` | — | on now |
| `unwrap_used`, `expect_used` | `allow-*-in-tests = true` | on now |
| `wildcard_imports`, `redundant_clone`, `needless_pass_by_value`, `needless_pass_by_ref_mut` | — | on now |
| `unchecked_time_subtraction`, `cast_possible_truncation`, `cast_sign_loss`, `cast_possible_wrap` | — | on now |
| rustc `unreachable_pub` | — | on now |
| `undocumented_unsafe_blocks` | — | on now |
| `too_many_lines` | `too-many-lines-threshold = 60` | on now |
| `too_many_arguments` | `too-many-arguments-threshold = 5` | on now |
| `fn_params_excessive_bools` | `max-fn-params-bools = 1` | on now |
| `excessive_nesting` | `excessive-nesting-threshold = 4` | on now |

Allowed crate-wide for good, each with its reason in `Cargo.toml`:

| Lint | Reason |
|---|---|
| `redundant_pub_crate` | contradicts rule 13: internals are `pub(crate)`, also in private modules |
| `use_self` | style churn without a defect behind it |
| `missing_const_for_fn` | noise: almost no call site needs a `const fn` |
| `cast_precision_loss` | telemetry rates and ratios are floats by design |
| `float_cmp` | telemetry maths compares sentinels and exact zero on purpose |

`wildcard_imports`, `redundant_clone`, `needless_pass_by_value` and `needless_pass_by_ref_mut` are denied
crate-wide. `use super::*` in a test module is the one wildcard the lint allows. A test helper that
every caller feeds a literal (`json!`, `vec!`) may take it by value with
`#[allow(clippy::needless_pass_by_value)] // why: <reason>`.

`unchecked_time_subtraction`, `cast_possible_truncation`, `cast_sign_loss` and `cast_possible_wrap` are denied
crate-wide. A step back in time is `clock::instant_ago`, `checked_sub` or `saturating_sub`. A width change is
`try_from` with a handled error, a `units` helper (`saturating_u32`, `saturating_u16`, `saturating_usize`,
`to_i64_saturating`, `f64_to_u64_saturating`, `size_of_u32`, ...), `cast_signed` / `cast_unsigned` for a bit-for-bit
reinterpretation, or a single `#[allow(..)] // why: ..` where the range is proven next to the cast.
`cast_precision_loss` stays allowed.

`undocumented_unsafe_blocks` is denied crate-wide, on every target and in test code. A block that
bundles several calls is split, so that each comment names the one invariant its call relies on.

`too_many_lines`, `too_many_arguments`, `fn_params_excessive_bools` and `excessive_nesting` are denied
crate-wide, with the thresholds of rule 10. The few places that exceed one are the
[Exceptions](#exceptions).

`unwrap_used` and `expect_used` are denied crate-wide. `clippy.toml` exempts `#[test]` functions and
`#[cfg(test)]` modules, but not helpers behind `#[cfg(all(test, unix))]`, so the library carries one
crate-level `#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]` in `src/lib.rs` and each
integration test crate in `tests/` one `#![allow(..)]`; the non-test build keeps the deny.

Test code gets one crate-level `#![cfg_attr(test, allow(clippy::too_many_lines))] // linear scenario bodies`
in `src/lib.rs`, and an integration test crate in `tests/` whose scenarios are long repeats the line at its
root; every other lint applies to tests, except the `unwrap`/`expect` ones that `clippy.toml` exempts.

### Introducing a lint

A new lint that the code does not satisfy yet repeats the ramp, in three steps:

1. Add it to `Cargo.toml` `[workspace.lints.clippy]` as `"allow"` with the comment `# ramp: see docs/development/style.md#ramp`.
2. Each module that is already clean opts in with `#![deny(clippy::lint_a)]` as the first inner attribute **after the
   `//!` header**, before any `use`, and from that commit on stays clean. Fix every finding in the code; the only
   way out is an entry in [Exceptions](#exceptions).
3. The flip commit changes the `"allow"` to `"deny"` and deletes those attributes.

## Exceptions

A function may exceed a rule-10 lint only if it is one of two kinds:

- a **data table**: one `match`, `vec!` or struct literal that maps keys to values, with no logic between the entries;
- a **linear render function**: straight-line drawing or formatting code that reads top to bottom, with no branching beyond one level.

Every exception has an `#[allow(clippy::<lint>)] // why: <reason>` at the function and one row below. The budget is **20 rows**; the 21st means refactor the function or change the rule here first.
The register is complete: every `allow` of a rule-10 lint in the tree has a row here, and every row has its `allow`.

| File | Function | Lint | Kind | Reason |
|---|---|---|---|---|
| `src/desktop/dashboard.rs`, `src/desktop/core.rs`, `desktop/src-tauri/src/commands/core.rs` | `DashboardView::component`, `DashboardView::part`, `DashboardView::document`, `DashboardView::document_without_models`, `DesktopCore::telemetry_history`, and the shell's `telemetry_history` command | rule 9 (a review check, no lint: `#[allow]` has no lint to name) | pass-through | The desktop shell hands the webview the dashboard components the daemon publishes with no DTO of their own (`runtime`, `events`, `telemetry`, `gpu`, `host`, `context_probe`, `requests`) and the hour of chart samples, as the JSON they are. Detail below |
| `src/product/service/diagnostics.rs`, `src/product/service/diagnostics/config_view.rs`, `src/product/service/diagnostics/config_view/typed.rs`, `src/product/service/diagnostics/fault.rs`, `src/product/service/scrub.rs`, `src/product/service/scrub/json.rs` | `read`, `project`, `json_part`, `request_history_part`, `without_sources`, `failed`, `view`, `Walk::table`, `reduce_daemon_error`, `scrub_json`, `Walk` | rule 9 (a review check, no lint: `#[allow]` has no lint to name) | pass-through | The diagnostic package carries the daemon's documents to a person who will read them on another machine. Detail below |

Detail of the rows marked "Detail below", one per row:

- `src/desktop/dashboard.rs`, `src/desktop/core.rs`, `desktop/src-tauri/src/commands/core.rs`: The shell's command is
  one call that forwards what the core read, so no second parse is added on the way. The TypeScript schema of the
  webview is their single parse (`desktop/ui/src/api/schemas.ts`, with the contract test that deserializes the same
  fixtures into the daemon's own types, so a change on one side fails the other). Rust decodes only what it reads
  itself — `status`, for the notices, the paces and the ownership of the model groups. The row is the exception's
  home.
- `src/product/service/diagnostics.rs`, `src/product/service/diagnostics/config_view.rs`,
  `src/product/service/diagnostics/config_view/typed.rs`, `src/product/service/diagnostics/fault.rs`,
  `src/product/service/scrub.rs`, `src/product/service/scrub/json.rs`:
  - `GET /requests` has no DTO (`protocol::telemetry::RequestsDto` is written by the daemon, never read back), so
    the history part is the JSON the daemon answered, scrubbed field by field.
  - `GET /gateway` is kept to the five keys of `GatewayDto` by name for the same reason, and the model rows are
    built from `ModelsDto` and then filtered to the keys of `PublicModelRow`.
  - The configuration is a `toml::Table` cut to the keys and the types of a schema at every level
    (`config_view/schema.rs`) and scrubbed as a tree, the daemon's `configuration.last_error` is replaced in the
    `Value` of its status by a typed summary, and the doctor report is a serialised typed report whose strings are
    rewritten.
  - The scrubbing is the module's whole job, so it runs on the `Value` it is given — no part parses into a type it
    does not have to. The product's typed-JSON surface is the debt architecture.md names for `product`; these modules
    stay inside it.

No function of the library carries a rule-10 `allow`: the table's two rows are both rule-9
pass-throughs, which have no lint to name at the function. The last
rule-10 exception,
`Supervisor::with_host` and its one struct literal, came back inside the 60 code lines when the
groups of fields moved into their own structures (`supervisor/lease.rs`, `supervisor/hibernation.rs`,
`supervisor/performance.rs`, `supervisor/recovery.rs`): the struct its literal fills has 30 fields
left, 28 of them outside a test build. A move that shrinks the state bag lowers that number and
deletes a row here.

These exceptions are wider than a function. They are not counted against the budget:

| Where | Form | Lints | Reason |
|---|---|---|---|
| `src/lib.rs` | one crate-level `#![cfg_attr(test, allow(..))]` | `too_many_lines` | linear scenario bodies in the test build |
| `desktop/src-tauri/src/lib.rs` | the same line at the root of the desktop shell crate | `too_many_lines` | the test build of the shell walks policy tables — the render rows, the tray entries — one case per line |
| `tests/cli_error_output.rs` | the same line at the root of the integration test crate | `too_many_lines` | linear scenario bodies |
| `desktop/src-tauri/src/commands/core.rs` | one module-level `#![allow(clippy::needless_pass_by_value)]` | `needless_pass_by_value` | the argument type of a `#[tauri::command]` is the toolkit's (`State<'_, T>` is a newtype over a reference with no way to consume it), and every command of the shell is a wrapper that borrows the core out of it; taking it by reference is not an option the macro accepts |
| `src/platform/paths/test_process.rs` | one `assert!` in `refuse_in_test_process` | rule 1 (no lint: `clippy::panic` is not denied, `assert!` is a panic in shipped code) | it can fire only when the running executable is a Cargo test binary (the shared `deps` directory or the per-unit test fingerprint). It stops a test that reaches the person's real autostart dir, `app.toml`, state dir, product data root (`product::paths`), `Run` value (`platform::windows::registry`) or keyring (`credentials::secret_tool`) before anything is written, which a returned error could not guarantee at the call sites |

## Known second homes (rule 11)

A duplicate that rule 11 would merge, and that a change leaves in place on purpose, is recorded
here with the reason and the change that merges it.

| Where | The duplicate | Why it stays | Merge when |
|---|---|---|---|
| `src/context_probe/gguf.rs` (`kv_cache_bytes`) | The size of a KV cache type: a bit-rate guess from the catalog row's `kv` label (`q8_0` as 1 byte a value, `turbo4` as 0.5). The engine's block table (`EngineSpec::kv_types`, bytes and values of the real block: q8_0 34 of 32, turbo4 66 of 128) is the one home the memory estimate and R-02 read. | The probe's search is calibrated against measured runs with its own guess; reading the block table would move its figures (q8_0 by about 6 %) and rewrite a calibrated GPU search, which no change to the memory estimate has the licence to do. | The probe's calibration is re-measured with the block table, or the probe reads the cache types of the launch it measures. |
| `src/platform/machine/resident.rs` (`listed_pids`) | The process ids `/proc` lists: `src/platform/process/linux.rs` has `running_pids`, the same read of the `/proc` directory. | `running_pids` is compiled only in a `host-performance` build (`#[cfg(feature = "host-performance")]`), because that is all that asked for it; the backend's resident memory is read in every Linux build, the headless one included. Lifting the listing out of the feature compiles it into a build that has no user, which the crate's `dead_code` deny does not allow. | The host-performance hold stops being a feature, and the listing moves to `platform::process` for both readers (rule 6 keeps it there). |

