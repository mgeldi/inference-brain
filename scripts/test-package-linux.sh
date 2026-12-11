#!/usr/bin/env bash
# The container test of the Linux release package: a person who does not build installs it, it
# runs, and it removes itself again — inside a throw-away container, never on this machine.
#
# BEGIN usage
#   scripts/test-package-linux.sh [--tarball PATH] [--distros LIST] [--keep]
#
#   --tarball PATH  the package to test (default: the version in target/package, built if absent)
#   --distros LIST  comma-separated base images (default: archlinux:latest,ubuntu:24.04)
#   --keep          keep the test images (they are tagged ib-pk1-test-* and removed at the end)
# END usage
#
# Every step runs in `docker run --rm`: one container per distro, the unpacked tarball and the
# example catalog mounted read-only, nothing written to a volume, no host network, nothing
# privileged. The runtime libraries installed are the ones `packaging/aur/PKGBUILD` and
# `packaging/linux/README.md` name, read out of those files, so the test proves the list the
# package states. The container starts no daemon, opens no window, sends nothing to port 8081 and
# never touches a home directory of this machine.
#
# This needs Docker and the network, for base images and distro packages. It is not a step of
# `scripts/check.sh`: it is the release step, documented in docs/development.md.
set -euo pipefail

repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)
# shellcheck source=lib/app-build.sh
source "$repo/scripts/lib/app-build.sh"
tarball=
distros=(archlinux:latest ubuntu:24.04)
keep=0
label=ib-pk1-test

usage() {
  sed -n '/^# BEGIN usage$/,/^# END usage$/{/^# BEGIN usage$/d;/^# END usage$/d;s/^# \{0,1\}//;p}' "${BASH_SOURCE[0]}"
}
die() {
  printf 'test-package-linux.sh: %s\n' "$1" >&2
  exit "${2:-1}"
}
while [[ $# -gt 0 ]]; do
  case $1 in
    --tarball)
      [[ $# -ge 2 ]] || die '--tarball needs a file' 2
      tarball=$2
      shift 2
      ;;
    --distros)
      [[ $# -ge 2 ]] || die '--distros needs a comma-separated list' 2
      IFS=, read -r -a distros <<<"$2"
      shift 2
      ;;
    --keep)
      keep=1
      shift
      ;;
    -h | --help)
      usage
      exit 0
      ;;
    *) die "unknown option $1" 2 ;;
  esac
done

command -v docker >/dev/null 2>&1 || die 'the package test runs in containers and needs docker' 1
docker info >/dev/null 2>&1 || die 'the docker daemon is not reachable' 1
version=$(app_version)
[[ -n $version ]] || die 'the version of the crate is not in Cargo.toml'

# write_inside <file>: the script one container runs, from the unpacked package at /pkg.
write_inside() {
  cat >"$1" <<'INSIDE'
#!/usr/bin/env bash
# One distro, one container, no display, no daemon, no window: the release package is installed
# for a person who does not build it, checked, and taken off again. /pkg is the unpacked tarball
# (read-only), /catalog.toml the repository's example catalog, /aur the AUR recipe, $1 the distro
# kind (`arch` or `debian`). Everything happens in the container's own test account `user`,
# below `/home/user`: the machine that runs the test keeps its home untouched.
set -euo pipefail
kind=${1:-debian}
account=user
home=/home/user
bin=$home/.local/bin
applications=$home/.local/share/applications
icons=$home/.local/share/icons/hicolor
run_as() { runuser -u "$account" -- env -i HOME="$home" PATH="$bin:/usr/local/bin:/usr/bin:/bin" "$@"; }
as_root() { env -i HOME=/root PATH=/usr/local/bin:/usr/bin:/bin "$@"; }

install_as() { run_as bash /pkg/install.sh "$@"; }

# The account the install runs as: a plain user of the container, with its own home. The test
# never runs the installer as root in --user mode, which is what a person does.
useradd -m -- "$account"
test -d "$home" || { echo "FAIL: useradd made no $home"; exit 1; }

echo "--- the home before the install"
before=$(find "$home" -mindepth 1 | sort)

echo "--- install.sh --user, twice (idempotent)"
install_as --user | sed 's/^/  /'
first=$(find "$home" -mindepth 1 | sort)
install_as --user >/dev/null
again=$(find "$home" -mindepth 1 | sort)
test "$first" = "$again" || { echo 'FAIL: a second install wrote files the first did not'; exit 1; }
test -x "$bin/ib" || { echo 'FAIL: no ib'; exit 1; }
test -x "$bin/inference-brain" || { echo 'FAIL: no window binary'; exit 1; }
test -f "$home/.local/state/inference-brain/install.manifest" || { echo 'FAIL: no manifest'; exit 1; }

echo "--- the libraries of both binaries (ldd, no 'not found')"
missing=$(ldd "$bin/ib" "$bin/inference-brain" 2>&1 | grep 'not found' || true)
test -z "$missing" || { echo "FAIL: $missing"; exit 1; }
echo "  $(ldd "$bin/ib" | wc -l) lines for ib, $(ldd "$bin/inference-brain" | wc -l) for the window"

# The installed command answers. The brief named `ib --version`; `ib` has no version flag (its help
# lists no such command), so the check is the one the binary really has: `ib --help` answers with
# its usage and exit 0, and the version of the package is the version the file is named for.
echo "--- ib --help (the installed command answers; ib has no --version)"
run_as "$bin/ib" --help >/tmp/help.log 2>&1
head -n 3 /tmp/help.log | sed 's/^/  /'
grep -q "^Usage:" /tmp/help.log || { echo "FAIL: the installed ib does not answer"; exit 1; }

# The catalog check, with no daemon and no engine: the socket is pointed at a path that cannot
# exist, so the command reaches no supervisor, and the starter catalog's example row cannot pass —
# the package ships no engine, which is what its README says. The test is that the installed `ib`
# reads the catalog and reports on it.
echo "--- ib --config /catalog.toml doctor (no daemon, no engine: the report, not a pass)"
doctor_log=/tmp/doctor.$kind.log
doctor_status=0
run_as env INFERENCE_BRAIN_SOCKET=/tmp/no-daemon.sock "$bin/ib" --config /catalog.toml doctor \
  >"$doctor_log" 2>&1 || doctor_status=$?
tail -n 4 "$doctor_log" | sed 's/^/  /'
grep -q 'example-gguf' "$doctor_log" || { echo "FAIL: doctor did not read the catalog"; exit 1; }
grep -q '^SOCKET=/tmp/no-daemon.sock' "$doctor_log" || { echo 'FAIL: doctor did not use the named socket'; exit 1; }
if [[ $doctor_status != 0 ]]; then
  grep -q 'backend executable missing' "$doctor_log" || {
    echo "FAIL: doctor exited $doctor_status for a reason that is not the missing engine"
    exit 1
  }
  echo '  doctor: read the catalog, named the missing engine (not shipped by the package), exit 1'
else
  echo '  doctor: exit 0'
fi

echo "--- the launcher entries point at what was installed"
grep -qx "Exec=$bin/ib app" "$applications/inference-brain.desktop" ||
  { echo 'FAIL: the tray entry does not name the installed ib'; exit 1; }
window_entry=$(ls "$applications"/io.github.*.desktop)
grep -qx "Exec=$bin/inference-brain" "$window_entry" ||
  { echo 'FAIL: the window entry does not name the installed window'; exit 1; }
grep -qx 'Icon=inference-brain' "$window_entry" || { echo 'FAIL: no icon name'; exit 1; }
test -f "$icons/scalable/apps/inference-brain.svg" || { echo 'FAIL: no scalable icon'; exit 1; }
test -f "$icons/64x64/apps/inference-brain.png" || { echo 'FAIL: no 64px icon'; exit 1; }
if command -v desktop-file-validate >/dev/null 2>&1; then
  for entry in "$applications"/*.desktop; do
    desktop-file-validate "$entry" || { echo "FAIL: $entry is not a valid entry"; exit 1; }
  done
  echo '  desktop-file-validate: 0 findings'
fi

echo "--- the settings file rule: an existing app.toml is kept"
marker='autostart = false'
printf '%s\n' "$marker" >>"$home/.config/inference-brain/app.toml"
# The install of a kept file is written to a log, not piped: a pipe that closes early kills the
# installer with a broken pipe and the check then says the wrong thing.
install_as --user >/tmp/keep.log 2>&1
grep -q 'keeping existing' /tmp/keep.log || {
  echo 'FAIL: app.toml was rewritten'
  sed 's/^/  /' /tmp/keep.log
  exit 1
}
grep -qx "$marker" "$home/.config/inference-brain/app.toml" || { echo 'FAIL: the edit was lost'; exit 1; }

echo "--- uninstall.sh --user: nothing it wrote is left"
rm -f -- "$home/.config/inference-brain/app.toml"   # the file of this test, not of the install
install_as --user >/dev/null
run_as bash /pkg/uninstall.sh --user >/tmp/uninstall.log 2>&1
sed 's/^/  /' /tmp/uninstall.log
after=$(find "$home" -mindepth 1 | sort)
test "$before" = "$after" || {
  echo 'FAIL: the home differs from before the install'
  diff <(printf '%s\n' "$before") <(printf '%s\n' "$after") | sed 's/^/  /'
  exit 1
}
echo '  the home is as it was before the install'

echo "--- install.sh --prefix /usr/local as root, and its removal"
watch=(/usr/local/bin /usr/local/share/applications /usr/local/share/icons /usr/local/share/inference-brain)
# `|| true` because the watched directories need not exist before the install, and a
# missing one is `find` with status 1, which `set -o pipefail` would take for a failure.
seen() { find "${watch[@]}" -mindepth 1 2>/dev/null | sort || true; }
pre=$(seen)
as_root bash /pkg/install.sh --prefix /usr/local >/tmp/prefix-install.log 2>&1 || {
  echo 'FAIL: install.sh --prefix exited nonzero'
  sed 's/^/  /' /tmp/prefix-install.log
  exit 1
}
test -x /usr/local/bin/ib || { echo 'FAIL: --prefix installed no ib'; exit 1; }
test -x /usr/local/bin/inference-brain || { echo 'FAIL: --prefix installed no window'; exit 1; }
grep -qx 'Exec=/usr/local/bin/ib app' /usr/local/share/applications/inference-brain.desktop || {
  echo 'FAIL: the prefix tray entry does not name /usr/local/bin/ib'
  exit 1
}
test -f /usr/local/share/inference-brain/install.manifest || { echo 'FAIL: no prefix manifest'; exit 1; }
test -f /root/.config/inference-brain/app.toml && {
  echo 'FAIL: a prefix install wrote a settings file into a home'; exit 1
}
as_root bash /pkg/uninstall.sh --prefix /usr/local >/tmp/prefix-uninstall.log 2>&1 || {
  echo 'FAIL: uninstall.sh --prefix exited nonzero'; exit 1
}
post=$(seen)
test "$pre" = "$post" || {
  echo 'FAIL: --prefix left files behind'
  diff <(printf '%s\n' "$pre") <(printf '%s\n' "$post") | sed 's/^/  /'
  exit 1
}
echo '  the prefix install wrote the entries at its own paths and removed them again'

if [[ $kind == arch ]]; then
  echo "--- makepkg --printsrcinfo against the committed .SRCINFO"
  # The recipe is mounted read-only, and makepkg wants a writable build directory: work on a copy
  # and compare its generated srcinfo with the committed file.
  cp -r /aur /tmp/aur
  chown -R "$account" /tmp/aur
  cd /tmp/aur
  # makepkg will not run as root, so the recipe is checked as the unprivileged account.
  run_as makepkg --printsrcinfo -p PKGBUILD >/tmp/srcinfo || { echo 'FAIL: makepkg --printsrcinfo'; exit 1; }
  diff -u /tmp/srcinfo /aur/.SRCINFO || { echo 'FAIL: .SRCINFO is not what the PKGBUILD generates'; exit 1; }
  echo '  .SRCINFO matches'
  echo "--- namcap"
  if command -v namcap >/dev/null 2>&1; then
    # namcap 6 takes the file itself: on a PKGBUILD it reports what the recipe states.
    run_as namcap /tmp/aur/PKGBUILD || true
    echo "  namcap ran (findings above, not a gate)"
  else
    echo '  namcap is not installed in this image: skipped'
  fi
fi

echo 'PASS'
INSIDE
}

# The run's own directory, below the repository's `target/`: the containers mount files out of
# it, so it has to be a path the container runtime sees, not a private temporary directory of
# a sandbox. `target/` is not versioned, and the trap below removes the directory.
mkdir -p -- "$repo/target"
work=$(mktemp -d "$repo/target/package-test.XXXXXX")
# The docker client keeps its build state below $DOCKER_CONFIG: point it into this run's own
# directory, so the test writes nothing in the account's home and leaves no state behind.
export DOCKER_CONFIG=$work/docker
mkdir -p -- "$DOCKER_CONFIG"
images=()
cleanup() {
  rm -rf -- "$work"
  for image in "${images[@]:-}"; do
    [[ -n $image ]] && docker rmi --force "$image" >/dev/null 2>&1 || true
  done
}
trap cleanup EXIT

# The package under test, unpacked; the example catalog and the AUR recipe, mounted read-only.
if [[ -z $tarball ]]; then
  tarball=$repo/target/package/inference-brain-$version-x86_64-linux.tar.gz
  [[ -f $tarball ]] || {
    echo 'building the package first'
    "$repo/scripts/package-linux.sh"
  }
fi
[[ -f $tarball ]] || die "$tarball is not a file"
tarball=$(cd -- "$(dirname -- "$tarball")" && pwd -P)/$(basename -- "$tarball")
root=$(basename -- "$(tar -tzf "$tarball" | head -n 1)")
pkgdir=$work/$root
tar xzf "$tarball" -C "$work"
[[ -d $pkgdir ]] || die "the tarball has no $root directory"
cp -- "$repo/inference-brain.models.toml" "$work/catalog.toml"
cp -R -- "$repo/packaging/aur" "$work/aur"
write_inside "$work/inside.sh"

# The runtime libraries, read out of the two files that state them: the Arch names of the recipe,
# the Debian and Ubuntu names of the package README's table.
arch_needs=$(awk '/^depends=\(/ { inlist = 1; next } /^\)/ { if (inlist) exit } inlist { gsub(/[(),'"'"']/, ""); printf "%s ", $0 }' "$repo/packaging/aur/PKGBUILD")
[[ -n $arch_needs ]] || die 'the PKGBUILD names no dependency'
debian_needs=$(awk -F'|' '
  /^\|/ && $2 !~ /The binary needs/ && $2 !~ /^ *-/ {
    gsub(/`/, "", $4); gsub(/ /, "\n", $4); printf "%s\n", $4
  }
' "$repo/packaging/linux/README.md" | awk 'NF' | tr '\n' ' ')
[[ -n $debian_needs ]] || die 'the package README names no Debian dependency'
printf 'runtime libraries to install, Arch:    %s\n' "$arch_needs"
printf 'runtime libraries to install, Debian:  %s\n' "$debian_needs"

mounts=(-v "$pkgdir:/pkg:ro" -v "$work/catalog.toml:/catalog.toml:ro" -v "$work/inside.sh:/inside.sh:ro")
mkdir -p -- "$work/ctx"
failures=()

# privacy_check: the tarball is public content, so the privacy gate runs over it, and anything it
# finds stops the release. The two executables are read as their printable strings
# (`--binaries personal`): home paths, the private patterns and private key headers are checked in
# them, while the e-mail and the token shapes that third-party code and the detector tables of this
# product spell out are counted in the gate's notes, not failed. The front end is compressed inside
# the window binary, which no pattern can read, so the text it was built from (`desktop/ui/dist`,
# left by the package build) is scanned as well, in full. The gate wants a git tree, so each goes
# into a throw-away one below this run's own directory.
privacy_check() {
  local tree=$work/privacy ui_tree=$work/privacy-ui patterns failed=0
  patterns=$(git -C "$repo" config --get inference-brain.privacyPatterns 2>/dev/null || true)
  # gate_tree DIR [FLAGS]: the gate over DIR, its output indented; a finding, or a gate that could
  # not run, is a failure.
  gate_tree() {
    local output code=0
    output=$(INFERENCE_BRAIN_PRIVACY_PATTERNS=$patterns "$repo/scripts/privacy-gate.sh" --root "$1" "${@:2}" 2>&1) || code=$?
    printf '%s\n' "$output" | sed 's/^/  /'
    ((code == 0)) || printf '  privacy gate exit %s: a finding, or the gate could not run\n' "$code" >&2
    return "$code"
  }
  mkdir -p -- "$tree"
  tar xzf "$tarball" -C "$tree"
  git -C "$tree" init -q
  printf '\n===== the privacy gate over the unpacked package (executables as strings) =====\n'
  gate_tree "$tree" --binaries personal || failed=1
  if [[ -d $repo/desktop/ui/dist ]]; then
    mkdir -p -- "$ui_tree"
    cp -a -- "$repo/desktop/ui/dist/." "$ui_tree/"
    git -C "$ui_tree" init -q
    printf '\n===== the privacy gate over the front end the window embeds (desktop/ui/dist) =====\n'
    gate_tree "$ui_tree" || failed=1
  else
    printf '\n  no desktop/ui/dist: the front end compressed into the window binary was not scanned as text\n'
  fi
  if ((failed)); then
    printf 'privacy gate: findings in the package or the front end it embeds: fix them before a release\n' >&2
    return 1
  fi
  printf '  clean: no home path, private pattern or key header in the executables, nothing in the rest\n'
}
if ! privacy_check; then
  failures=(${failures[*]+"${failures[@]}"} privacy-gate)
fi

for image in "${distros[@]}"; do
  case $image in
    archlinux*) kind=arch ;;
    ubuntu*) kind=debian ;;
    *) die "--distros takes archlinux:* and ubuntu:* images, got $image" 2 ;;
  esac
  test_image=$label-$kind
  images+=("$test_image")
  printf '\n===== %s as %s =====\n' "$image" "$test_image"
  {
    printf 'FROM %s\n' "$image"
    if [[ $kind == arch ]]; then
      printf 'RUN pacman -Syu --noconfirm --needed shadow desktop-file-utils diffutils %s\n' "$arch_needs"
      printf 'RUN pacman -Syu --noconfirm namcap || true\n'
    else
      printf 'ENV DEBIAN_FRONTEND=noninteractive\n'
      printf 'RUN apt-get update && apt-get install -y --no-install-recommends desktop-file-utils %s && rm -rf /var/lib/apt/lists/*\n' \
        "$debian_needs"
    fi
  } >"$work/Dockerfile.$kind"
  docker build --quiet -t "$test_image" -f "$work/Dockerfile.$kind" "$work/ctx" >/dev/null
  if ! docker run --rm --label "$label=1" "${mounts[@]}" -v "$work/aur:/aur:ro" "$test_image" bash /inside.sh "$kind"; then
    failures+=("$image")
  fi
done

if ((keep)); then
  printf 'kept test images: %s\n' "${images[*]}"
fi
if ((${#failures[@]})); then
  printf 'test-package-linux.sh: %s distro(s) failed: %s\n' "${#failures[@]}" "${failures[*]}" >&2
  exit 1
fi
printf '\ntest-package-linux.sh: %s distros passed (%s)\n' "${#distros[@]}" "${distros[*]}"
