#!/usr/bin/env bash
# Local quality gate for inference-brain. No hosted workflow runs it (the one
# workflow, windows-build.yml, only builds Windows packages): this script is
# the gate. The pre-commit hook runs only formatting and the privacy gate, so run
# this script before handing work over.
#
# Usage: scripts/check.sh [--release]
#
# Runs the steps below in order and stops at the first failure, printing
# `[check] <step>` before each one and `[check] ok` at the end. With --release
# it also builds both release configurations.
#
# Feature matrix: each optional Cargo feature (tray, host-performance,
# systemd-scope) is checked on its own with the default features off, so a
# feature that only builds next to the others fails here.
#
# Windows: the cross-clippy step is skipped with a warning when the
# x86_64-pc-windows-gnu target is not installed (`rustup target add
# x86_64-pc-windows-gnu`). When `rustup target list` itself fails (rustup missing, a
# broken toolchain) both Windows steps are skipped with a warning that quotes rustup's
# own message, so a broken rustup is not reported as a missing target. The test-compile
# step (`cargo test --no-run`, which links the test binaries but runs none) needs the
# target and the mingw linker (x86_64-w64-mingw32-gcc, package mingw-w64-gcc or
# gcc-mingw-w64-x86-64), and is skipped with a warning when either is missing. Running
# the Windows tests needs a Windows runner. With CHECK_WINE=1 and wine installed, an extra
# step runs the library tests of the Windows target under wine (`cargo test --target
# x86_64-pc-windows-gnu --lib`, about ten seconds of tests and a fresh throwaway wine prefix
# that is removed afterwards). It is off by default, because it costs a wine start-up and a
# link of the Windows test binary; without the variable the script prints one line saying how to
# turn it on, and with the variable but without wine it skips the step with a warning. Wine
# rejects AF_UNIX sockets and shows the Linux filesystem as Z:, so a failure there is a lead, not
# a verdict (docs/development.md, "Unix gating").
#
# Advisories and licences: `cargo deny check` (policy in deny.toml) runs when cargo-deny is
# installed and is skipped with a warning when it is not (`cargo install cargo-deny`). It
# fetches the RustSec advisory database, so it needs network access.
#
# Desktop app: `scripts/check-desktop.sh` gates the React front end and the Tauri shell in
# desktop/ (typecheck, lint, unit tests, production and fixture builds with a dist audit, a
# Playwright run, clippy and tests of the shell crate). CHECK_DESKTOP=auto|1|0 (default auto)
# decides what a missing node, pnpm or WebKitGTK does: `auto` skips the step with a warning, `1` makes
# it a failure, `0` skips it. The desktop crate is not a default workspace member, so no other
# step of this script builds it or needs WebKitGTK.
#
# Python locks: `scripts/generate-python-locks.py --check` reads python-locks/ and the Rust module
# generated from it and fails when a file differs from python-locks/spec.toml, a requirement has no
# hash, or the pinned engine is not at the spec's version. It is offline; writing the locks needs uv
# and the network (docs/backend-installers.md, "Pinned Python recipes").
#
# Temp-leak guard: each `cargo test` step and each Python step (the fixture check, the lock check and
# the two unittest runs) runs with TMPDIR pointing at a fresh empty directory and fails, listing the
# entries, when it leaves anything in it. Set CHECK_KEEP_TMP=1 to keep that directory for
# inspection. The same steps run with DBUS_SESSION_BUS_ADDRESS set to a bus that is not running
# (unix:path=/nonexistent/ib-test-bus): left unset, it would fall back to the person's own
# $XDG_RUNTIME_DIR/bus, and a test that reaches for the bus (the keyring, the notification
# service, a tray) is refused at once instead of finding their live session.
#
# Skips: after each of those steps the script prints how many tests the step did not run, and
# which of them skipped themselves because the host lacks something they need. The ignored count is
# the sum of the `N ignored` of cargo's `test result:` lines. A test that skips itself through
# `testkit::skip` appends `<test>: <reason>` to the file named by CHECK_SKIP_LOG, which the script
# sets for the step (libtest hides the stderr of a passing test); a unittest skip is read from the
# verbose output. A test that always skips on this host is therefore listed by name on every run.
#
# The guard sees TMPDIR only. The product's per-user defaults (the control
# socket in $XDG_RUNTIME_DIR/inference-brain or /tmp/inference-brain-<uid>, the
# slot cache and cache staging under /tmp/inference-brain-<uid>/) are not
# under it, so a test that launches a model with the default config would write
# there unseen. Tests avoid them through their config
# (testkit::backend::config_with_fake_server, isolate_cache_dirs,
# cache_dir_settings) and name the default locations themselves
# (platform::paths::use_roots). The test port pool keeps empty lock files in
# /tmp/inference-brain-test-ports/ (or the same name with -<uid>) and in the same
# name beside the build directory of the test binary; the guard does
# not see them and they are meant to stay.
set -euo pipefail

windows_target=x86_64-pc-windows-gnu
# The linker rustc uses for $windows_target; linking the test binaries needs it.
windows_linker=x86_64-w64-mingw32-gcc
release=0

case "${1-}" in
  "") ;;
  --release) release=1 ;;
  *)
    printf 'usage: %s [--release]\n' "$0" >&2
    exit 2
    ;;
esac
if [ "$#" -gt 1 ]; then
  printf 'usage: %s [--release]\n' "$0" >&2
  exit 2
fi

cd "$(dirname "$(readlink -f "${BASH_SOURCE[0]}")")/.."

# Prints `[check] <command>` with every word shell-quoted, so a pattern such as
# test_*.py can be pasted back into a shell as it ran.
announce() {
  printf '[check]'
  printf ' %q' "$@"
  printf '\n'
}

step() {
  announce "$@"
  "$@"
}

# The TMPDIR directory of the running test step, and the throwaway wine prefix: removed on exit
# unless CHECK_KEEP_TMP=1 (the wine prefix is always removed).
test_tmp=
wine_prefix=
# Scratch space of the script itself, outside the guarded TMPDIR: the output of the running test
# step (`step_log`) and the skips it recorded (`skip_log`).
check_logs=$(mktemp -d "${TMPDIR:-/tmp}/inference-brain-check-logs.XXXXXX")
step_log=$check_logs/output
skip_log=$check_logs/skips

remove_test_tmp() {
  if [ -n "$test_tmp" ] && [ "${CHECK_KEEP_TMP-0}" != 1 ]; then
    # A test may leave a read-only directory behind; make it removable first.
    chmod -R u+rwx -- "$test_tmp" 2>/dev/null || true
    rm -rf -- "$test_tmp"
  fi
  test_tmp=
}

cleanup() {
  remove_test_tmp
  if [ -n "$wine_prefix" ]; then
    rm -rf -- "$wine_prefix"
  fi
  rm -rf -- "$check_logs"
}
trap cleanup EXIT

# Runs "$@" with its output, both streams, on the terminal and in $step_log, and with
# CHECK_SKIP_LOG pointing at an empty $skip_log. Returns the command's own status. Cargo sees a
# pipe, not the terminal, and would drop its colours, so it is asked to keep them when this
# script writes to a terminal (a setting of the caller wins).
logged() {
  local status
  if [ -t 1 ] && [ -z "${CARGO_TERM_COLOR-}" ]; then
    export CARGO_TERM_COLOR=always
  fi
  : >"$step_log"
  : >"$skip_log"
  set +e
  CHECK_SKIP_LOG="$skip_log" "$@" 2>&1 | tee -- "$step_log"
  status=${PIPESTATUS[0]}
  set -e
  return "$status"
}

# Says what the step that just ran did not run: the tests marked #[ignore] (the `N ignored` of
# cargo's `test result:` lines) and the tests that skipped themselves because the host lacks
# something (CHECK_SKIP_LOG, and the `... skipped 'reason'` lines of a verbose unittest run), each
# by name with its reason.
report_skips() {
  local ignored skipped listing=$check_logs/skipped
  ignored=$(awk '/^test result:/ { for (i = 2; i <= NF; i++) if ($i == "ignored;") total += $(i - 1) } END { print total + 0 }' "$step_log")
  { sed -n "s/^\(.*\) \.\.\. skipped '\(.*\)'\$/\1: \2/p" "$step_log"; cat -- "$skip_log"; } >"$listing"
  skipped=$(wc -l <"$listing")
  printf '[check] not run by this step: %s ignored, %s skipped because the host lacks a capability\n' \
    "$ignored" "$skipped"
  if [ "$skipped" -gt 0 ]; then
    # `|| true`: head may close the pipe early on a long listing.
    { sort -- "$listing" | head -n 20 | sed 's/^/[check]   skipped: /'; } || true
    if [ "$skipped" -gt 20 ]; then
      printf '[check]   ... and %s more\n' "$((skipped - 20))"
    fi
  fi
}

# Runs a test step, a `cargo test` or a Python step, with TMPDIR pointing at a fresh directory.
# Tests keep their files in a testkit::TempDir (or a Python TemporaryDirectory), which removes
# itself; whatever is left in the directory afterwards is a leak, and the step fails and lists it.
# Then it reports the tests the step did not run.
test_step() {
  local status=0 count
  test_tmp=$(mktemp -d "${TMPDIR:-/tmp}/inference-brain-check.XXXXXX")
  announce "$@"
  # The session bus of the person is not handed on: the steps name a bus that is not running, so
  # a test that reaches for it (the keyring, the notification service, a tray) is refused at once
  # instead of falling back to the person's own $XDG_RUNTIME_DIR/bus.
  # Nor is a systemd user manager to put a program in a scope of its own: a daemon or an app that a
  # test starts as a real program would make real units in their session (platform::scope).
  logged env DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent/ib-test-bus TMPDIR="$test_tmp" INFERENCE_BRAIN_SYSTEMD_SCOPES=off "$@" || status=$?
  if [ "$status" -eq 0 ]; then
    report_skips
    count=$(find "$test_tmp" -mindepth 1 -maxdepth 1 | wc -l)
    if [ "$count" -ne 0 ]; then
      printf '[check] FAIL: the tests left %s entries in TMPDIR (%s):\n' "$count" "$test_tmp" >&2
      # `|| true`: head may close the pipe early on a long listing.
      { ls -A -- "$test_tmp" | head -n 20 | sed 's/^/[check]   /' >&2; } || true
      if [ "$count" -gt 20 ]; then
        printf '[check]   ... and %s more\n' "$((count - 20))" >&2
      fi
      status=1
    fi
  fi
  if [ "${CHECK_KEEP_TMP-0}" = 1 ]; then
    printf '[check] kept %s (CHECK_KEEP_TMP=1)\n' "$test_tmp" >&2
  fi
  remove_test_tmp
  return "$status"
}

# The optional run of the Windows library tests under wine; the caller has checked that the
# Windows target and linker are there. One line says how to turn it on, a missing wine skips it
# with a warning. The prefix is a fresh directory that is removed afterwards, and the display is
# unset: wine would otherwise open its setup dialog. The overrides keep it from installing Mono
# and Gecko and from writing menu entries into the home directory.
wine_tests() {
  local status=0 runner
  if [ "${CHECK_WINE-0}" != 1 ]; then
    printf '[check] note: not running the Windows tests under wine; set CHECK_WINE=1 to run them (needs wine)\n' >&2
    return 0
  fi
  if ! command -v wine >/dev/null 2>&1; then
    printf '[check] warning: skipping the Windows test run, CHECK_WINE=1 but wine is not installed\n' >&2
    return 0
  fi
  wine_prefix=$(mktemp -d "${TMPDIR:-/tmp}/inference-brain-wine.XXXXXX")
  # cargo reads the runner of a target from CARGO_TARGET_<TARGET IN CAPITALS, - AS _>_RUNNER.
  runner=CARGO_TARGET_$(printf '%s' "$windows_target" | tr 'a-z-' 'A-Z_')_RUNNER
  # A subshell, so that these settings reach no later step.
  (
    unset DISPLAY WAYLAND_DISPLAY
    export WINEPREFIX="$wine_prefix" WINEDEBUG=-all
    export WINEDLLOVERRIDES='mscoree,mshtml=d;winemenubuilder.exe=d'
    export "$runner=wine"
    set +e
    # A test step of the gate, like every other one: the bus is named to one that is not running,
    # so a test that reaches for it is refused instead of falling back to the person's own
    # $XDG_RUNTIME_DIR/bus (the wine run is not a `test_step`, so it does not get it on its own).
    step env DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent/ib-test-bus cargo test --locked --target "$windows_target" --lib -- --test-threads=4
    run_status=$?
    set -e
    # The wineserver of the prefix lingers for a few seconds after the run. Waiting for it here,
    # where WINEPREFIX is set, keeps it from complaining that it cannot save the registry of a
    # prefix removed under it. Whatever the wait does, the status is the run's.
    if command -v wineserver >/dev/null 2>&1; then
      timeout 30 wineserver -w >/dev/null 2>&1 || true
    fi
    exit "$run_status"
  ) || status=$?
  rm -rf -- "$wine_prefix"
  wine_prefix=
  return "$status"
}

step cargo fmt --check
step cargo clippy --locked --all-targets -- -D warnings
test_step cargo test --locked
step cargo clippy --locked --all-targets --no-default-features -- -D warnings
test_step cargo test --locked --no-default-features

step cargo check --locked --no-default-features --features tray
step cargo check --locked --no-default-features --features host-performance
step cargo check --locked --no-default-features --features systemd-scope

# `if !` keeps a failing rustup from ending the script under `set -e`; the warning quotes
# the first line of what rustup (or the shell, when rustup is missing) printed.
newline=$'\n'
if ! installed_targets=$(rustup target list --installed 2>&1); then
  printf '[check] warning: skipping the Windows steps, rustup target list --installed failed: %s\n' \
    "${installed_targets%%"$newline"*}" >&2
elif grep -qx "$windows_target" <<<"$installed_targets"; then
  step cargo clippy --locked --target "$windows_target" --all-targets -- -D warnings
  if command -v "$windows_linker" >/dev/null 2>&1; then
    step cargo test --locked --target "$windows_target" --no-run
    wine_tests
  else
    printf '[check] warning: skipping the Windows test compile, linker %s is not installed\n' \
      "$windows_linker" >&2
  fi
else
  printf '[check] warning: skipping the Windows clippy step, target %s is not installed\n' \
    "$windows_target" >&2
  printf '[check] warning: skipping the Windows test compile, target %s is not installed\n' \
    "$windows_target" >&2
fi

if cargo deny --version >/dev/null 2>&1; then
  step cargo deny check
else
  printf '[check] warning: skipping the advisory and licence check, cargo-deny is not installed (cargo install cargo-deny)\n' >&2
fi

test_step python3 -B scripts/generate-tui-fixtures.py --check
test_step python3 -B scripts/generate-python-locks.py --check
test_step python3 -B -m unittest discover -v -s tests -p 'test_*.py'
test_step python3 -B -m unittest discover -v -s src/backends -p 'test_*.py'
step scripts/check-desktop.sh
step scripts/privacy-gate.sh

if [ "$release" -eq 1 ]; then
  step cargo build --locked --release
  step cargo build --locked --release --no-default-features
fi

printf '[check] ok\n'
