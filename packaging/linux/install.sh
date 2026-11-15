#!/usr/bin/env bash
# Install a release build of Inference Brain from the unpacked tarball: the tray app (`ib`), the
# desktop window, their launcher entries and the tray icons. No build, no network, nothing
# compiled: this copies the files of the package into place and writes the launcher entries with
# the paths they now live at. Idempotent: running it twice writes the same files again.
#
# BEGIN usage
#   ./install.sh [--user] [--prefix DIR]
#
#   --user         install for the current user (the default): the binaries go to ~/.local/bin,
#                  the launcher entries and the icons below $XDG_DATA_HOME, the settings file
#                  below $XDG_CONFIG_HOME
#   --prefix DIR   install for everyone on this machine (e.g. /usr/local): you need the rights
#                  that writing there takes; this script never runs sudo itself
# END usage
#
# Every file this install writes is recorded in a manifest, as `digest  path` (the shape of
# `sha256sum`): `$XDG_STATE_HOME/inference-brain/install.manifest`, and
# `$prefix/share/inference-brain/` with --prefix. `uninstall.sh` follows that manifest and removes
# exactly those files, so an install leaves its own tracks and nothing else. A person's catalog,
# data, models and settings are not part of an install and are not part of its removal: see
# uninstall.sh.
#
# The launcher entries are the package's templates, `@EXEC@` replaced by the installed path, the
# same two entries scripts/install-app.sh writes for a source install. The window is
# `inference-brain` beside `ib`; the tray's "Open Inference Brain" looks for it there.
set -euo pipefail

here=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)
mode=user
prefix=
# The application identifier of the window, which is the name of its launcher entry.
app_id=io.github.mgeldi.inference-brain
sizes=(16 22 24 32 48 64)
wrote=()

usage() {
  sed -n '/^# BEGIN usage$/,/^# END usage$/{/^# BEGIN usage$/d;/^# END usage$/d;s/^# \{0,1\}//;p}' "${BASH_SOURCE[0]}"
}
die() {
  printf 'install.sh: %s\n' "$1" >&2
  exit "${2:-1}"
}

while [[ $# -gt 0 ]]; do
  case $1 in
    --user)
      mode=user
      shift
      ;;
    --prefix)
      [[ $# -ge 2 ]] || {
        printf 'install.sh: --prefix needs a directory\n' >&2
        usage >&2
        exit 2
      }
      mode=prefix
      prefix=$2
      shift 2
      ;;
    --prefix=*)
      mode=prefix
      prefix=${1#--prefix=}
      shift
      ;;
    -h | --help)
      usage
      exit 0
      ;;
    *)
      printf 'install.sh: unknown option %s\n' "$1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

# Where the files go. The user install is the XDG one of the source installer; the prefix install
# is the FHS layout below the directory the caller names.
if [[ $mode == prefix ]]; then
  [[ -n $prefix && $prefix == /* ]] || die '--prefix needs an absolute directory (for example /usr/local)'
  if [[ ! -d $prefix ]]; then
    die "the directory $prefix does not exist; create it first: this script does not escalate rights"
  fi
  prefix=$(cd -- "$prefix" && pwd -P)
  [[ -w $prefix ]] || die "$prefix is not writable by this account; run it with the rights that write there"
  bin=$prefix/bin
  entries=$prefix/share/applications
  icons=$prefix/share/icons
  meta=$prefix/share/inference-brain
  app_toml=
else
  [[ -n ${HOME:-} ]] || die 'HOME is not set: --user needs a home, --prefix DIR installs for everyone'
  data=${XDG_DATA_HOME:-$HOME/.local/share}
  config_home=${XDG_CONFIG_HOME:-$HOME/.config}
  state=${XDG_STATE_HOME:-$HOME/.local/state}/inference-brain
  cache=${XDG_CACHE_HOME:-$HOME/.cache}/inference-brain
  bin=$HOME/.local/bin
  entries=$data/applications
  icons=$data/icons
  meta=$state
  app_toml=$config_home/inference-brain/app.toml
fi
manifest=$meta/install.manifest

copy() { # copy <source> <target> <mode>: one file of the package, recorded for uninstall
  install -Dm"$3" "$1" "$2"
  wrote+=("$2")
  printf 'wrote %s\n' "$2"
}
write_entry() { # write_entry <template> <executable> <target>: the entry with the real path in it
  # `sed` does the substitution, so a path that contains `|` or `&` is not supported: a home
  # directory of that shape is a corner this installer does not claim.
  install -Dm644 /dev/null "$3"
  sed "s|@EXEC@|$2|" "$1" >"$3"
  wrote+=("$3")
  printf 'wrote %s\n' "$3"
}

# The settings file of the tray app, written only when it is absent, as install-app.sh writes it
# (rule 16 of the style guide: a person's settings are never overwritten). A release install has
# no checkout to point a catalog at, so it pins no `config` and no `workdir`: the app then uses
# the per-user catalog beside this file, which the desktop window writes on its first run.
app_toml_text() {
  printf 'log_dir = "%s/logs"\n' "$state"
  printf 'last_model_file = "%s/last-model"\n' "$cache"
  [[ -z ${INFERENCE_BRAIN_SOCKET:-} ]] || printf 'socket = "%s"\n' "$INFERENCE_BRAIN_SOCKET"
  printf 'path_prepend = [%s]\n' "$(IFS=,; echo "${prepend[*]:-}")"
  printf 'terminal = %s\n' "$terminal"
  printf 'autostart = true\n'
}

mkdir -p -- "$bin"
copy "$here/bin/ib" "$bin/ib" 755
if [[ -f $here/bin/inference-brain ]]; then
  copy "$here/bin/inference-brain" "$bin/inference-brain" 755
  window_note="$bin/inference-brain (the launcher entry \"Inference Brain\")"
  # A new install has no catalog, and the tray app starts only with one: the window's setup makes it.
  start_note="$bin/inference-brain &   (the setup; after it, the tray app: $bin/ib app &)"
  login_note='toggle "Start at login" in the settings of the window or in the tray menu'
else
  window_note='no window in this package: the tray shows "Open Inference Brain (not installed)"'
  start_note="$bin/ib --config CATALOG app &   (the tray app needs a catalog)"
  login_note='toggle "Start at login" in the tray menu'
fi

write_entry "$here/share/applications/inference-brain.desktop.in" "$bin/ib" \
  "$entries/inference-brain.desktop"
if [[ -f $here/share/applications/$app_id.desktop.in ]]; then
  write_entry "$here/share/applications/$app_id.desktop.in" "$bin/inference-brain" \
    "$entries/$app_id.desktop"
fi

copy "$here/share/icons/hicolor/scalable/apps/inference-brain.svg" \
  "$icons/hicolor/scalable/apps/inference-brain.svg" 644
for size in "${sizes[@]}"; do
  copy "$here/share/icons/hicolor/${size}x${size}/apps/inference-brain.png" \
    "$icons/hicolor/${size}x${size}/apps/inference-brain.png" 644
done

if [[ -n $app_toml ]]; then
  if [[ -e $app_toml ]]; then
    printf 'keeping existing %s\n' "$app_toml"
  else
    prepend=()
    [[ -d /opt/cuda/bin ]] && prepend+=('"/opt/cuda/bin"')
    terminal='["xterm", "-e"]'
    command -v kitty >/dev/null 2>&1 && terminal='["kitty", "-e"]'
    install -Dm644 /dev/null "$app_toml"
    app_toml_text >"$app_toml"
    wrote+=("$app_toml")
    printf 'wrote %s\n' "$app_toml"
  fi
else
  printf 'no settings file in a --prefix install: the tray app uses the per-user defaults\n'
fi

# The manifest last: an install that did not finish has no manifest to uninstall from. One line
# per file: the digest install wrote, two spaces, the absolute path (the shape of `sha256sum`), so
# that uninstall can tell the file it wrote from a file a person changed since.
install -Dm644 /dev/null "$manifest"
{
  printf '# Inference Brain: the files this install wrote, one per line, as `digest  path`.\n'
  printf '# uninstall.sh removes these and nothing else; a file whose content changed stays.\n'
  printf '# A path with a newline in it is not supported by this file.\n'
  for path in "${wrote[@]}"; do
    printf '%s  %s\n' "$(sha256sum -- "$path" | cut -d' ' -f1)" "$path"
  done
} >"$manifest"
printf 'wrote %s\n' "$manifest"

cat <<NOTE
installed: $bin/ib
window:    $window_note
manifest:  $manifest
command:   $bin/ib --help
catalog:   $bin/ib --config CATALOG doctor   (validates a catalog, loads no model)
start now:  $start_note
path:      add $bin to PATH, or call the binaries by their full path.
NOTE
if [[ $mode == user ]]; then
  printf 'autostart:  %s; sessions without XDG autostart\n' "$login_note"
  printf '            should call `%s app --autostart` at session start.\n' "$bin/ib"
fi
