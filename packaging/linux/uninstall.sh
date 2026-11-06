#!/usr/bin/env bash
# Remove what `install.sh` wrote and nothing else.
#
# BEGIN usage
#   ./uninstall.sh [--user] [--prefix DIR]
#
#   --user         remove the install for the current user (the default): the manifest of
#                  $XDG_STATE_HOME/inference-brain/install.manifest says what that install wrote
#   --prefix DIR   remove the install of that prefix, from $prefix/share/inference-brain/
#                  you need the rights that writing there takes; this script never runs sudo
# END usage
#
# The manifest of `install.sh` names every file that install wrote, each with the digest of the
# content it wrote. A file that is still as install wrote it is removed. A file a person changed
# since is kept and named, because a settings file the tray app rewrote is theirs, not the
# install's. The directories the install made are taken away when they hold nothing afterwards.
#
# What is left alone, on purpose, is everything of a person:
#   ~/.config/inference-brain   the catalog and the settings (app.toml), and what the window wrote
#   ~/.local/share/inference-brain   the data root: the model cards and the history
#   ~/.local/state/inference-brain   the logs, this manifest's own directory
#   ~/.cache/inference-brain    the last-model file and the caches
#   the model weights and the engine installations the catalog points at
# A package manager's install of this program (an AUR package) is removed by that package manager,
# not by this script: it says so when it finds no manifest.
set -euo pipefail

mode=user
prefix=

usage() {
  sed -n '/^# BEGIN usage$/,/^# END usage$/{/^# BEGIN usage$/d;/^# END usage$/d;s/^# \{0,1\}//;p}' "${BASH_SOURCE[0]}"
}
die() {
  printf 'uninstall.sh: %s\n' "$1" >&2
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
        printf 'uninstall.sh: --prefix needs a directory\n' >&2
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
      printf 'uninstall.sh: unknown option %s\n' "$1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

if [[ $mode == prefix ]]; then
  [[ -n $prefix && $prefix == /* ]] || die '--prefix needs an absolute directory (for example /usr/local)'
  [[ -d $prefix ]] || die "$prefix is not a directory"
  prefix=$(cd -- "$prefix" && pwd -P)
  meta=$prefix/share/inference-brain
else
  [[ -n ${HOME:-} ]] || die 'HOME is not set: --user needs a home, --prefix DIR removes that prefix'
  meta=${XDG_STATE_HOME:-$HOME/.local/state}/inference-brain
fi
manifest=$meta/install.manifest
[[ -f $manifest ]] ||
  die "no manifest at $manifest: nothing was installed here by install.sh (an installed package is removed by its package manager)"

removed=0
kept=0
gone=0
dirs=()

remove_one() { # remove_one <digest> <path>: the file install wrote, if it is still what it wrote
  local digest=$1 path=$2 now
  if [[ ! -f $path ]]; then
    printf 'gone     %s\n' "$path"
    gone=$((gone + 1))
    return
  fi
  now=$(sha256sum -- "$path" | cut -d' ' -f1)
  if [[ $now != "$digest" ]]; then
    printf 'kept     %s (its content is not what this install wrote)\n' "$path"
    kept=$((kept + 1))
    return
  fi
  rm -f -- "$path"
  printf 'removed  %s\n' "$path"
  removed=$((removed + 1))
}

while IFS= read -r line; do
  case $line in '' | '#'*) continue ;; esac
  digest=${line%%  *}
  path=${line#*  }
  if [[ ${#digest} != 64 || $path != /* ]]; then
    printf 'uninstall.sh: the manifest line is not of the form digest  /absolute/path: %s\n' "$line" >&2
    exit 2
  fi
  remove_one "$digest" "$path"
  dirs+=("$(dirname -- "$path")")
done <"$manifest"

# The manifest itself, then every directory the install made: `rmdir -p` takes a directory only
# when it is empty, and works up to its parents, so an install's own directories go away and a
# directory that holds anything of a person stays.
rm -f -- "$manifest"
printf 'removed  %s\n' "$manifest"
removed=$((removed + 1))
dirs+=("$meta")   # the manifest's own directory, which the list of files cannot name
while IFS= read -r dir; do
  [[ -n $dir ]] || continue
  rmdir -p --ignore-fail-on-non-empty -- "$dir" 2>/dev/null || true
done < <(printf '%s\n' "${dirs[@]}" | sort -u)

printf '\n%s file(s) removed, %s kept, %s already gone.\n' "$removed" "$kept" "$gone"
cat <<'LEAVE'
left alone, on purpose:
  the catalog and the settings      ~/.config/inference-brain (app.toml, the catalog)
  the data                          ~/.local/share/inference-brain (model cards, history)
  the logs                          ~/.local/state/inference-brain
  the caches                        ~/.cache/inference-brain
  the model weights and the engines the catalog points at
Nothing outside the manifest of the install is touched.
LEAVE
