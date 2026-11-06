#!/usr/bin/env bash
# Install the Inference Brain tray app and its desktop window for the current user. Idempotent.
#
# BEGIN usage
#   scripts/install-app.sh [--dry-run] [--no-desktop]
#
#   --dry-run     print what would be built, installed and written, and change nothing
#   --no-desktop  install the tray app alone: no window, so no node, pnpm or WebKitGTK is needed
# END usage
#
# Builds the release binary and, unless --no-desktop, the desktop window (the front end with
# pnpm, then the Tauri shell — crate `inference-brain-desktop` — with `--profile desktop-release
# --features custom-protocol`), installs both to ~/.local/bin (the window as `inference-brain`),
# removes the window's older installed name, adds the launcher entries and icons, writes
# app.toml from this machine's paths (only if it does not exist yet) and removes a leftover
# inference-brain.service user unit: the app owns the supervisor now.
#
# The window is opened from the tray ("Open Inference Brain") and from the launcher entry
# io.github.mgeldi.inference-brain.desktop, whose name is the application identifier the window
# reports, so notifications and the launcher show "Inference Brain". Beside the tray app it is
# that tray's window and starts no daemon of its own.
#
# INFERENCE_BRAIN_HOME selects the checkout whose catalog and local overlay the daemon
# uses (default: this checkout). PNPM_STORE_DIR names the pnpm store of the front end build
# (default: ~/.local/share/pnpm/store, never inside the checkout).
set -euo pipefail

repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)
# shellcheck source=lib/app-build.sh
source "$repo/scripts/lib/app-build.sh"
home_repo=${INFERENCE_BRAIN_HOME:-$repo}
dry=0
desktop=1
usage() {
  sed -n '/^# BEGIN usage$/,/^# END usage$/{/^# BEGIN usage$/d;/^# END usage$/d;s/^# \{0,1\}//;p}' "${BASH_SOURCE[0]}"
}
for argument in "$@"; do
  case $argument in
    --dry-run) dry=1 ;;
    --no-desktop) desktop=0 ;;
    -h | --help)
      usage
      exit 0
      ;;
    *)
      printf 'install-app.sh: unknown option %s\n' "$argument" >&2
      usage >&2
      exit 2
      ;;
  esac
done
run() {
  if ((dry)); then printf '+ %s\n' "$*"; else "$@"; fi
}
write() { # write <path> <content>
  if ((dry)); then printf '+ write %s\n' "$1"; else mkdir -p "$(dirname -- "$1")" && printf '%s' "$2" >"$1"; fi
}

# BEGIN app-toml
# The text of a new app.toml (needs home_repo, state, cache, prepend and terminal). `socket` is
# written only when INFERENCE_BRAIN_SOCKET names one: without it the app resolves the per-user
# default each time it runs, so the XDG_RUNTIME_DIR of this install session is not frozen into
# the file. tests/runtime_defaults.rs runs this function.
app_toml_text() {
  printf 'config = "%s/inference-brain.models.toml"\n' "$home_repo"
  printf 'workdir = "%s"\n' "$home_repo"
  printf 'log_dir = "%s/logs"\n' "$state"
  printf 'last_model_file = "%s/last-model"\n' "$cache"
  [[ -z ${INFERENCE_BRAIN_SOCKET:-} ]] || printf 'socket = "%s"\n' "$INFERENCE_BRAIN_SOCKET"
  printf 'path_prepend = [%s]\n' "$(IFS=,; echo "${prepend[*]:-}")"
  printf 'terminal = %s\n' "$terminal"
  printf 'autostart = true\n'
}
# END app-toml

data=${XDG_DATA_HOME:-$HOME/.local/share}
config_home=${XDG_CONFIG_HOME:-$HOME/.config}
state=${XDG_STATE_HOME:-$HOME/.local/state}/inference-brain
cache=${XDG_CACHE_HOME:-$HOME/.cache}/inference-brain
# `target`, `ui` and `store` are read by the shared functions of scripts/lib/app-build.sh: a
# `source` is not followed, so a block directive states that (SC2034).
# shellcheck disable=SC2034
{
  target=${CARGO_TARGET_DIR:-$repo/target}
  # The desktop window: the Tauri shell, installed beside `ib` as `inference-brain` (the tray app
  # looks there second, after INFERENCE_BRAIN_DESKTOP_BIN), under the application identifier its
  # launcher entry is named by.
  ui=$repo/desktop/ui
  store=${PNPM_STORE_DIR:-$data/pnpm/store}
}
bin=$HOME/.local/bin/ib
window_bin=$HOME/.local/bin/inference-brain
# The name the window was installed under before the egui removal renamed the bin (task T23):
# a stale file at this name is a second app in the launcher, so the install takes it away.
stale_window_bin=$HOME/.local/bin/inference-brain-desktop
app_id=io.github.mgeldi.inference-brain

# The window needs node, pnpm and the WebKitGTK development files; all of that is checked before
# anything is built, so a missing one stops the install instead of leaving half of it. The checks
# and the builds are the shared ones of `scripts/lib/app-build.sh`, which the release package of
# `scripts/package-linux.sh` runs in exactly the same order.
if ((desktop)); then
  app_require_window_tools '--no-desktop installs the tray app alone'
fi

app_build_ib "$bin"
if ((desktop)); then
  app_build_window "$window_bin"
  if [[ -e $stale_window_bin ]]; then
    echo "removing the stale window binary $stale_window_bin (the window is $window_bin now)"
    run rm -f -- "$stale_window_bin"
  fi
fi

write "$data/applications/inference-brain.desktop" \
  "$(sed "s|@EXEC@|$bin|" "$repo/assets/inference-brain.desktop.in")"$'\n'
if ((desktop)); then
  write "$data/applications/$app_id.desktop" \
    "$(sed "s|@EXEC@|$window_bin|" "$repo/assets/$app_id.desktop.in")"$'\n'
fi
run install -Dm644 "$repo/assets/tray/inference-brain.svg" "$data/icons/hicolor/scalable/apps/inference-brain.svg"
for size in 16 22 24 32 48 64; do
  run install -Dm644 "$repo/assets/tray/ready-$size.png" "$data/icons/hicolor/${size}x${size}/apps/inference-brain.png"
done

app_toml=$config_home/inference-brain/app.toml
if [[ ! -e $app_toml ]]; then
  prepend=()
  [[ -d /opt/cuda/bin ]] && prepend+=('"/opt/cuda/bin"')
  terminal='["xterm", "-e"]'
  command -v kitty >/dev/null && terminal='["kitty", "-e"]'
  write "$app_toml" "$(app_toml_text)"$'\n'
  run "$bin" app --app-config "$app_toml" --check-config
else
  echo "keeping existing $app_toml"
fi

unit=$config_home/systemd/user/inference-brain.service
if [[ -e $unit ]]; then
  echo "removing the old user unit $unit (the app owns the supervisor now)"
  run systemctl --user disable --now inference-brain.service
  run rm -f -- "$unit"
  run systemctl --user daemon-reload
fi

if ((desktop)); then
  window_note="$window_bin (opened from the tray: \"Open Inference Brain\")"
else
  window_note='not installed (--no-desktop); the tray shows "Open Inference Brain (not installed)"'
fi
cat <<NOTE
installed: $bin
window:    $window_note
start now:  $bin app &
autostart:  toggle "Start at login" in the tray menu. Sessions that do not run XDG
            autostart entries (e.g. a compositor config) should call
            '$bin app --autostart' at session start; it follows the toggle.
NOTE
