#!/usr/bin/env bash
# Build a Linux release package: a tarball a person installs and removes without building anything,
# and the checksums of that tarball.
#
# BEGIN usage
#   scripts/package-linux.sh [--out DIR] [--dry-run]
#
#   --out DIR     where the layout, the tarball and SHA256SUMS go (default: target/package)
#   --dry-run     print what would be built, laid out and packed, and change nothing
# END usage
#
# The build is the one `scripts/install-app.sh` runs (the shared functions of
# `scripts/lib/app-build.sh`): the release `ib`, then the front end, then the Tauri shell with
# `--profile desktop-release --features custom-protocol`, which embeds that front end. The layout
# below `inference-brain-<version>-x86_64-linux/` is what a person unpacks:
#
#   bin/ib, bin/inference-brain        the tray app (with its `ib` command) and the window
#   share/applications/*.desktop.in    the two launcher entries, as templates with @EXEC@
#   share/icons/hicolor/…              the tray icon, scalable and at the six tray sizes
#   install.sh, uninstall.sh           the installer of this layout, and its way off again
#   README.md, LICENSE-APACHE, THIRD-PARTY-NOTICES.txt
#
# The tarball is packed reproducibly: sorted by name, one fixed mtime (SOURCE_DATE_EPOCH, else the
# time of the commit that was built, else the epoch), owner and group 0 and numeric. The binaries
# are built with their build-machine paths remapped, so the shipped files carry no path of the
# machine that built them — `scripts/privacy-gate.sh --root <unpacked> --binaries personal` is part
# of the release check, and a panic location is a string in the binary.
#
# The package is x86_64 Linux: the name says so. `pnpm` needs a store outside the repository
# (PNPM_STORE_DIR, default ~/.local/share/pnpm/store), and the window build needs node, pnpm and
# the WebKitGTK development files, checked before anything is built.
set -euo pipefail

repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)
# shellcheck source=lib/app-build.sh
source "$repo/scripts/lib/app-build.sh"
# The group below is what the shared build functions of scripts/lib/app-build.sh read: a
# `source` is not followed, so a file-level directive is the only way to state that (SC2034).
# shellcheck disable=SC2034
{
  target=${CARGO_TARGET_DIR:-$repo/target}
  ui=$repo/desktop/ui
  data=${XDG_DATA_HOME:-${HOME:-/root}/.local/share}
  store=${PNPM_STORE_DIR:-$data/pnpm/store}
}
out=$repo/target/package
dry=0
arch=x86_64
app_id=io.github.mgeldi.inference-brain
sizes=(16 22 24 32 48 64)

usage() {
  sed -n '/^# BEGIN usage$/,/^# END usage$/{/^# BEGIN usage$/d;/^# END usage$/d;s/^# \{0,1\}//;p}' "${BASH_SOURCE[0]}"
}
die() {
  printf 'package-linux.sh: %s\n' "$1" >&2
  exit "${2:-1}"
}
while [[ $# -gt 0 ]]; do
  case $1 in
    --out)
      [[ $# -ge 2 ]] || die '--out needs a directory' 2
      out=$2
      shift 2
      ;;
    --out=*)
      out=${1#--out=}
      shift
      ;;
    --dry-run)
      dry=1
      shift
      ;;
    -h | --help)
      usage
      exit 0
      ;;
    *) die "unknown option $1" 2 ;;
  esac
done
# A relative path is resolved against the working directory, whether or not its parent
# exists yet: the directory of the package is made below, and a path whose parent is
# missing is no path at all.
case $out in
  /*) ;;
  *)
    parent=$(dirname -- "$out")
    out=$(cd -- "$parent" 2>/dev/null && pwd -P || printf '%s/%s' "$PWD" "$parent")/$(basename -- "$out")
    ;;
esac

# The version of the package is the version of the crate, read from Cargo.toml without a build.
version=$(app_version)
[[ -n $version ]] || die 'Cargo.toml has no package version'
name=inference-brain-$version-$arch-linux
layout=$out/$name
tarball=$out/$name.tar.gz
sums=$out/SHA256SUMS

# One mtime for every member of the tarball: what the build is standing on, not when it ran.
epoch=${SOURCE_DATE_EPOCH:-}
if [[ -z $epoch ]]; then
  epoch=$(git -C "$repo" log -1 --format=%ct 2>/dev/null) || epoch=0
fi
case $epoch in '' | *[!0-9]*) epoch=0 ;; esac

run() {
  if ((dry)); then printf '+ %s\n' "$*"; else "$@"; fi
}
say() {
  printf '+ %s\n' "$*"
}
layout_path() { # layout_path <path below the package root>: one file the package holds
  say "layout $name/$1"
}
pack() { # pack <source below the repository root> <path below the package root> <mode>
  layout_path "$2"
  ((dry)) || install -Dm"$3" "$repo/$1" "$layout/$2"
}

# No path of this machine in the shipped binaries: the crate's own sources, everything under the
# checkout (a generated file's path is below the target directory) and the cargo registry are
# remapped to fixed prefixes. RUSTFLAGS is inherited by the shared build functions.
cargo_home=${CARGO_HOME:-${HOME:-/root}/.cargo}
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$repo=/build/inference-brain --remap-path-prefix=$cargo_home=/cargo"
say "env RUSTFLAGS=${RUSTFLAGS# }"

app_require_window_tools ''
run mkdir -p -- "$out"
layout_path bin/ib
layout_path bin/inference-brain
app_build_ib "$layout/bin/ib"
app_build_window "$layout/bin/inference-brain"

pack assets/inference-brain.desktop.in share/applications/inference-brain.desktop.in 644
pack "assets/$app_id.desktop.in" "share/applications/$app_id.desktop.in" 644
pack assets/tray/inference-brain.svg share/icons/hicolor/scalable/apps/inference-brain.svg 644
for size in "${sizes[@]}"; do
  pack "assets/tray/ready-$size.png" "share/icons/hicolor/${size}x${size}/apps/inference-brain.png" 644
done
pack packaging/linux/install.sh install.sh 755
pack packaging/linux/uninstall.sh uninstall.sh 755
pack packaging/linux/README.md README.md 644
pack LICENSE-APACHE LICENSE-APACHE 644
pack THIRD-PARTY-NOTICES.txt THIRD-PARTY-NOTICES.txt 644

run tar --sort=name --mtime="@$epoch" --owner=0 --group=0 --numeric-owner -czf "$tarball" -C "$out" "$name"
if ((dry)); then
  say "sha256sum $name.tar.gz > $sums"
else
  (cd "$out" && sha256sum "$name.tar.gz" >SHA256SUMS)
  printf 'packed: %s (%s bytes)\n' "$tarball" "$(wc -c <"$tarball" | tr -d ' ')"
  printf 'sums:   %s\n' "$sums"
  sed 's/^/          /' "$sums"
fi
