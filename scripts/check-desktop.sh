#!/usr/bin/env bash
# Local gate for the desktop app: the React front end (desktop/ui) and the Tauri shell
# (desktop/src-tauri, crate inference-brain-desktop). scripts/check.sh runs it as one step, before
# the privacy gate; it can also be run alone.
#
# Usage: scripts/check-desktop.sh
#
# Runs the steps below in order, stops at the first failure and prints `[check] <step>` before each
# one, like scripts/check.sh. Exit status 0 means green (or skipped, see below).
#
# CHECK_DESKTOP=auto|1|0 (default auto):
#   auto  run when desktop/ exists and node, pnpm and the platform's native prerequisites exist;
#         Linux also needs pkg-config webkit2gtk-4.1; Windows uses WebView2 instead;
#         otherwise skip with a warning (the gate's pattern for Windows and cargo-deny);
#   1     a missing tool or directory is a failure;
#   0     skip.
#
# The notification test of the desktop crate and the tray menu test of the library (both ignored in
# the plain run) run under `dbus-run-session` when that is installed, and are skipped with a note
# when it is not. The bus is a private one that starts nothing (scripts/private-bus.sh, with
# scripts/dbus-no-activation.conf, which names no service directory), under a XDG_RUNTIME_DIR of its
# own and without DISPLAY and WAYLAND_DISPLAY: a test cannot start the person's keyring or
# notification daemon, and none could reach the person's runtime directory or screen.
#
# Offline: the pnpm install step runs with --offline, so it needs the packages in the pnpm store and
# the registry metadata in its cache. The first install on a machine has to be online, once, with
# the same store: `pnpm --dir desktop/ui install --frozen-lockfile --store-dir <the store>`. The
# Playwright step needs the Chromium that the pinned @playwright/test wants:
# `pnpm --dir desktop/ui exec playwright install chromium`. docs/development.md ("Desktop") has
# the details.
#
# PNPM_STORE_DIR names the pnpm content store (default: ~/.local/share/pnpm/store, or below
# XDG_DATA_HOME). The script always passes it to pnpm explicitly: without a store dir, pnpm falls
# back to a .pnpm-store inside the checkout when its default store is on another file system, and
# the privacy gate then scans that store. A store inside the repository is refused, on Windows
# whether its path is written C:\x, C:/x or /c/x.
#
# Third-party notices: after the install, `scripts/generate-third-party-notices.py --check` compares
# THIRD-PARTY-NOTICES.txt with the licences of the installed npm packages and of the crates
# `cargo metadata` names. It runs here because it needs desktop/ui/node_modules.
#
# The root package is the library; the desktop crate is excluded from the default workspace members
# (so no other step of the gate needs WebKitGTK) and is built here by name. `cargo fmt --check` of
# scripts/check.sh covers the root package only, hence the format step for the desktop crate.
set -euo pipefail

cd "$(dirname "$(readlink -f "${BASH_SOURCE[0]}")")/.."

ui=desktop/ui

# Prints `[check] <command>` with every word shell-quoted, as scripts/check.sh does.
announce() {
  printf '[check]'
  printf ' %q' "$@"
  printf '\n'
}

step() {
  announce "$@"
  "$@"
}

# Runs a command on a private session bus that starts nothing, as a step (scripts/private-bus.sh:
# scripts/dbus-no-activation.conf, a XDG_RUNTIME_DIR of its own that is removed again, and neither
# DISPLAY nor WAYLAND_DISPLAY for the command).
# shellcheck source=scripts/private-bus.sh
. scripts/private-bus.sh
private_bus_step() {
  announce dbus-run-session --config-file=scripts/dbus-no-activation.conf -- "$@"
  on_private_bus "$@"
}

mode=${CHECK_DESKTOP:-auto}
case "$mode" in
  auto | 1 | 0) ;;
  *)
    printf '[check] error: CHECK_DESKTOP must be auto, 1 or 0, not %q\n' "$mode" >&2
    exit 2
    ;;
esac

if [ "$mode" = 0 ]; then
  printf '[check] note: skipping the desktop gate, CHECK_DESKTOP=0\n' >&2
  exit 0
fi

# What the gate needs and does not find, as one comma-separated line.
missing=
note_missing() {
  missing=${missing:+$missing, }$1
}
if [ ! -d desktop/ui ] || [ ! -d desktop/src-tauri ]; then
  note_missing 'desktop/ui and desktop/src-tauri'
fi
command -v node >/dev/null 2>&1 || note_missing node
command -v pnpm >/dev/null 2>&1 || note_missing pnpm
case "$(uname -s)" in
  MINGW* | MSYS* | CYGWIN* | Darwin) ;;
  *)
    if ! command -v pkg-config >/dev/null 2>&1 || ! pkg-config --exists webkit2gtk-4.1 >/dev/null 2>&1; then
      note_missing 'pkg-config webkit2gtk-4.1'
    fi
    ;;
esac
if [ -n "$missing" ]; then
  if [ "$mode" = 1 ]; then
    printf '[check] FAIL: the desktop gate needs %s (CHECK_DESKTOP=1)\n' "$missing" >&2
    exit 1
  fi
  printf '[check] warning: skipping the desktop gate, not found: %s (CHECK_DESKTOP=1 makes this a failure)\n' \
    "$missing" >&2
  exit 0
fi

store=${PNPM_STORE_DIR:-${XDG_DATA_HOME:-${HOME:?HOME is not set}/.local/share}/pnpm/store}

# The checkout, and the main checkout when this is a linked worktree (its .git is a file there).
repo_roots=("$PWD")
if common=$(git rev-parse --path-format=absolute --git-common-dir 2>/dev/null); then
  repo_roots+=("$(dirname -- "$common")")
fi
# The path in one form to compare. On Git Bash and MSYS one directory has three spellings (native
# C:\x, mixed C:/x, POSIX /c/x) and the file system ignores case, so all become /c/x in lower case.
# Elsewhere the path is only made absolute and canonical.
compare_form() {
  local path
  case "$OSTYPE" in
    msys* | cygwin*)
      path=${1//\\//}
      case "$path" in
        [A-Za-z]:*) path=/${path:0:1}${path:2} ;;
      esac
      path=$(readlink -m -- "$path")
      case "$path" in
        [A-Za-z]:*) path=/${path:0:1}${path:2} ;;
      esac
      printf '%s\n' "${path,,}"
      ;;
    *) readlink -m -- "$1" ;;
  esac
}

store_form=$(compare_form "$store")
for root in "${repo_roots[@]}"; do
  case "$store_form/" in
    "$(compare_form "$root")"/*)
      printf '[check] FAIL: the pnpm store %s is inside the repository %s; set PNPM_STORE_DIR to a directory outside it\n' \
        "$store" "$root" >&2
      exit 1
      ;;
    *) ;;
  esac
done

if ! step pnpm --dir "$ui" install --frozen-lockfile --offline --store-dir "$store"; then
  printf '[check] hint: the first install on a machine needs the network, once: pnpm --dir %s install --frozen-lockfile --store-dir %s\n' \
    "$ui" "$store" >&2
  exit 1
fi
step python3 -B scripts/generate-third-party-notices.py --check
step pnpm --dir "$ui" run typecheck
step pnpm --dir "$ui" run lint
step pnpm --dir "$ui" run test
step pnpm --dir "$ui" run build
step pnpm --dir "$ui" run build:fixture
step pnpm --dir "$ui" run e2e
step cargo fmt --check -p inference-brain-desktop
step cargo clippy --locked -p inference-brain-desktop --all-targets -- -D warnings
# A test step of the gate: the bus is named to one that is not running, as every other one (the
# tests that need a bus of their own run under `private_bus_step` below).
step env DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent/ib-test-bus cargo test --locked -p inference-brain-desktop
# The notification call is the one thing the shell sends to another process itself; its test needs a
# session bus whose notification service it may own, so it runs under a private one that starts
# nothing (`private_bus_step`).
if command -v dbus-run-session >/dev/null 2>&1; then
  private_bus_step cargo test --locked -p inference-brain-desktop notify_tests -- --ignored
  # The tray app's menu, read over D-Bus the way a desktop reads it, in both languages.
  private_bus_step cargo test --locked --lib tray_menu_dbus -- --ignored
else
  printf '[check] note: skipping the notification and tray menu tests, dbus-run-session is not installed\n' >&2
fi

printf '[check] ok: the desktop gate\n'
