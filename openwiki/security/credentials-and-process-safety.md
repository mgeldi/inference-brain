---
type: security
title: Credentials, secrets and process safety
description: How catalog credential markers become secrets only at spawn and never live in plans, events or errors, how the platform layer owns all unsafe code, signals, process spawns and OS paths, and which permissions and privacy rules protect the control socket, state files, caches and logs.
tags: [security, credentials, secrets, platform, unsafe, signals, permissions, privacy]
sources:
  - id: openwiki-source-115b2dad781e2a2c5b5a980d
    resource: repo://docs/architecture.md
  - id: openwiki-source-7d0240bec24cca2745876e4e
    resource: repo://docs/development/style.md
  - id: openwiki-source-2d189e28b5edbe9715440baf
    resource: repo://src/cli/mod.rs
  - id: openwiki-source-faa81a0468b230404a8b1a1f
    resource: repo://src/credentials.rs
  - id: openwiki-source-ee532a2b9376c7c5550fd8cf
    resource: repo://src/daemon/gateway_token.rs
  - id: openwiki-source-07b621d9b420314585cfdf8c
    resource: repo://src/daemon/listener.rs
  - id: openwiki-source-8351ba2bdf3927c0f27bbb93
    resource: repo://src/daemon/lock.rs
  - id: openwiki-source-7225d19d420d75a6427666ce
    resource: repo://src/platform/mod.rs
  - id: openwiki-source-90e2c9585637cce2932b60a3
    resource: repo://src/platform/process/linux.rs
  - id: openwiki-source-4b37e39776b4e7957e75118a
    resource: repo://src/platform/process/mod.rs
  - id: openwiki-source-eba7da327138494c07d3b240
    resource: repo://src/platform/process/unix.rs
  - id: openwiki-source-2a4ec487328089fcfbfb0739
    resource: repo://src/platform/signals.rs
  - id: openwiki-source-ec349e2d81d402bcd4fded57
    resource: repo://src/process_lifecycle.rs
  - id: openwiki-source-bc35cb44dafab7863fd0fd85
    resource: repo://src/supervisor/start.rs
  - id: openwiki-source-214b90275b2b5e9b772a027d
    resource: repo://start-inference-brain.sh
generated: { by: "dsh", at: "2026-12-06T17:06:24.581Z" }
verified:
  - by: openwiki/0.6.1
    at: 2026-12-06T17:06:24.581Z
---

# Credentials, secrets and process safety

These rules are the product's security boundary. Most of them are enforced by a
test or a lint, noted where they apply.

## Credentials

A catalog row's `env` entries may refer to the operating-system credential store
with `@credential:NAME` instead of holding a secret (`docs/configuration.md`).
The marker stays in the catalog, in `LaunchCommand.env` and in the launch plan; a
secret exists only after `LaunchPlan::materialize`.

- **Names.** `NAME` is validated by the shared `ident` validator (ASCII letters,
  digits, `.`, `_`, `-`; at most 128 bytes). Only a value of the marker form is
  looked up.
- **Source.** On Linux the store is the Secret Service keyring read through
  `secret-tool`; on Windows it is Credential Manager (2,560 byte limit). Every
  `secret-tool` call has a deadline, because a locked keyring waits for its owner
  at an unlock prompt and a start must not wait with it. `SystemKeyring` carries
  one budget for all reads of a start, `SECRET_TOOL_TIMEOUT` of 10 s; past it
  `secret-tool` is killed with its process group and the start fails with an error
  naming the credential. Storing or removing a credential for a person (desktop
  GUI) gets 120 s and holds no lock. Short-lived helpers run through
  `OwnedProcess::wait_with_output_within` with a deadline and a 1 MiB output cap.
- **`SecretEnv`** (`src/credentials.rs`) is the only place a resolved secret
  lives. It has no `Display`, no `Clone`, and a `Debug` that prints variable names
  only; dropping it zeroes each value (best effort). `SecretEnv::resolve` reads
  each marker in environment order through a `CredentialSource` and fails on the
  first credential that cannot be read, dropping what was read. `covers(env)` says
  whether the secrets are exactly those a command's markers name.
- **Spawn.** `process_lifecycle::backend_process(command, secrets)` is the one place
  a launch command becomes a process, for the model, the sidecar, a context probe
  and `ib launch`, so they agree on what the backend sees. The resolved secrets live
  in the returned `Command` and nowhere else; a marker the secrets were not read for
  fails the call (`CredentialError::NotRead`) and nothing starts. A log line or
  event shows the command with its marker.
- **Errors never carry values.** Credential errors name the credential, not the
  value (`Missing`, `Unreadable`, `TimedOut`, `Empty`); a non-UTF-8 value's error
  carries only the position of the first bad byte (on Windows that case is
  reported as `Unreadable`, since Credential Manager gives no position to act on).
- **"No such item" is not "could not ask".** `CredentialError::Missing` is the
  keyring's own answer that the credential is not stored and nothing else: on
  Linux `secret-tool lookup` exiting 1 with empty stdout **and** empty stderr
  (`lookup_refusal`), on Windows `CredReadW` failing with `ERROR_NOT_FOUND`
  (`read_answer`, a portable function so its test runs on every target). Every
  other failure (another exit code, text on stderr, a signal, a locked or
  unreachable store, on Windows access denied, no logon session, a credential with
  no value or no text) is `CredentialError::Unreadable { name, detail }`, with the
  store's own text and never a value. The distinction exists for the gateway
  token: the daemon generates and stores a token only on `Missing`, and an
  `Unreadable` keyring yields no token and overwrites nothing, so a refused read can
  never rotate the value clients were given (see
  [access control](../gateway/auth-and-body-budget.md)). `credentials::read` asks
  with the budget of a start, `read_for_operator` (used by `ib gateway token`) with
  the patience of a person at an unlock prompt on Linux.
- **When they are read** relative to the lifecycle lock, how kept secrets cross a
  restart, and why a fallback after an unexpected exit reads again are in
  [the supervisor page](../lifecycle/supervisor.md). `ib dry-run` and `--effective`
  print the markers and read no credential.

## The platform boundary

`src/platform/` (L0) is the operating-system boundary and the **only** home of:

- **`unsafe` code and raw `libc` / `windows-sys` calls** (style rule 4). Each
  `unsafe` block is one call or one invariant with a `// SAFETY:` comment naming
  the invariant the caller upholds. `undocumented_unsafe_blocks` and
  `unsafe_op_in_unsafe_fn` are denied crate-wide, and `tests/test_style_gate.py`
  checks `src/` and `tests/` for the same comments so `cfg(windows)` code the Linux
  clippy cannot see is also covered. A Windows kernel handle is owned by
  `OwnedHandle`, which closes on drop.
- **Bare process calls** (rule 6): a `Command` is spawned only by
  `platform::process` (`spawn_owned`, `wait_with_output_within`, `spawn_detached`),
  by `process_lifecycle` (backends), or by the one protected runner of
  `host_performance`. A style-gate check fails on a bare `.spawn()`, `.output()` or
  `.status()` elsewhere (`BARE_PROCESS_CALLS` holds the exception).
- **OS facts as paths** (`/proc`, `/sys`, `/dev`): a process's start time, name,
  group and read counter, the boot id, memory and the sysfs root are functions with
  one signature for both systems; a style-gate check fails on such a path literal
  elsewhere (`OS_PATH_LITERALS`, empty).

A cross-platform API is declared once and implemented in `unix.rs` and
`windows.rs`; `platform::process` carries a compile-time check that the signatures
agree.

## Process ownership and signals

- **Every spawn is owned.** `spawn_owned` starts a child that leads its own process
  group (Unix) or runs in a job object (Windows) and dies with its owner
  (`PR_SET_PDEATHSIG` / `KILL_ON_JOB_CLOSE`). Children are forked on one long-lived
  `owned-spawner` thread, because `PR_SET_PDEATHSIG` fires when the *creating thread*
  ends, not the process. A backend is a group leader when its `process_group`
  capability says so and arms `die_with_owner(Kill)`; Linux does not inherit
  `PDEATHSIG` across a later fork, so backend grandchildren rely on the group being
  killed on stop (and the tray killing groups itself when the daemon did not).
- **Signal only what we spawned** (rule 5). All signalling lives in
  `platform::process` (`OwnedProcess::signal`, `ProcessHost::terminate`,
  `signal_group_if_same`). `signal_pid` refuses PIDs 0 and 1 and anything beyond
  `pid_t`. A PID read from JSON, a file or a socket is signalled only through
  `signal_group_if_same`, which compares the birth time with the recorded
  `ProcessIdentity` and so refuses a recycled PID. Lease holders are checked the same
  way.
- **Core dumps are disabled** in `ib` (`disable_core_dumps`, `RLIMIT_CORE` 0) and in
  the launcher script, to keep prompts and KV state out of disk-backed dumps.
- **A spawned backend** is made a likelier OOM-killer victim than the daemon
  (`oom_score_adj` 500 on Linux, only raised, recorded as an event on refusal).
  Context-probe backends are not adjusted.

## Files, sockets and permissions

- **Control socket** (`daemon/listener.rs`): the runtime directory is created `0700`
  (and forced to `0700` and owner-checked when the daemon just created it; a
  directory in a per-user default location, `$XDG_RUNTIME_DIR/inference-brain` or
  `/tmp/inference-brain-<uid>`, is checked whether just created or not), a link is refused, the daemon lock file is
  created `0600` with `O_NOFOLLOW`, the socket is `0600`, and only a stale socket
  owned by the current user is replaced. The window between `bind` and `chmod` is an
  accepted residual risk: the `0700` parent makes the socket unreachable to other
  users. A directory chosen with `--socket` is not re-moded. On Windows a protected
  DACL plays the same role.
- **State files** are written atomically with `platform::fs::write_atomic`
  (rule 7); anything holding paths, tokens or prompts uses `Mode::Private` (0600
  file, 0700 directory). The catalog edit path keeps the original's permissions.
- **Caches and archives**: the conversation archive directory must be private and not
  on a RAM filesystem; the prompt cache only touches files it owns
  ([caches](../caches/hibernation-and-caches.md)).
- **The gateway port** is reachable by whoever can reach its host, so it bounds every
  wait and allocation and refuses lifecycle paths ([gateway](../gateway/inference-gateway.md)).
  It also authenticates every peer with a bearer token that lives in the OS keyring
  and in memory only, checks `Host` and `Origin` against DNS rebinding, and publishes
  a tokenless port on the loopback only
  ([access control](../gateway/auth-and-body-budget.md)). The control API itself is
  not a network service.

## Privacy of data

Raw logs, crash diagnostics, request history, prompt-cache and conversation
snapshots may contain sensitive data: keep them private and outside the repository.
Metadata for conversations stores digests, never message text or caller ids. The
repository boundary is enforced by `scripts/privacy-gate.sh` (personal identifiers,
home paths, secret tokens) and `tests/test_repository_boundary.py` (no machine
state, weights or overlays); see [testing](../development/testing-and-gate.md).
