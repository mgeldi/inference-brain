# shellcheck shell=bash
# The caller assigns the variables these functions read (`repo`, `target`, `ui`, `store`, `dry`)
# and defines `run`: shellcheck does not follow a `source`, so it reports them unset (SC2154) and
# the pnpm store as unused (SC2034).
# shellcheck disable=SC2034,SC2154
# The build pieces the Linux installers share, so a release package is built the way a source
# install is built: the same profiles, the same order, the same checks, written once.
#
# Sourced, never run. The caller sets `repo` (the checkout), `target` (the cargo target directory),
# `ui` (the front end), `store` (the pnpm store), `dry` (1: print the plan, change nothing) and
# defines `run` (`run <command…>`: print it with a `+ ` marker in a dry run, execute it otherwise).
# Every step goes through `run`, so a dry run of either caller builds nothing.
#
# Callers: `scripts/install-app.sh` (build and install for the current user) and
# `scripts/package-linux.sh` (build and lay out a release package for people who do not build).

# app_require_window_tools <way-out>: the window needs node, pnpm and the WebKitGTK development
# files; all of that is checked before anything is built, so a missing one stops the install
# instead of leaving half of it. `<way-out>` is the option the message names; empty names none.
app_require_window_tools() {
  local missing=()
  local way=$1
  command -v node >/dev/null 2>&1 || missing+=(node)
  command -v pnpm >/dev/null 2>&1 || missing+=(pnpm)
  if ! command -v pkg-config >/dev/null 2>&1 || ! pkg-config --exists webkit2gtk-4.1 >/dev/null 2>&1; then
    missing+=('pkg-config webkit2gtk-4.1')
  fi
  if ((${#missing[@]})); then
    printf '%s: the desktop window needs %s%s\n' "${0##*/}" \
      "$(printf '%s, ' "${missing[@]}" | sed 's/, $//')" "${way:+ ($way)}" >&2
    exit 1
  fi
  case "$(readlink -m -- "$store")/" in
    "$repo"/*)
      printf '%s: the pnpm store %s is inside the repository; set PNPM_STORE_DIR to a directory outside it\n' \
        "${0##*/}" "$store" >&2
      exit 1
      ;;
    *) ;;
  esac
}

# app_build_ib <destination>: the tray app and the library, in the release profile the product
# ships, installed to `<destination>`.
app_build_ib() {
  run cargo build --release --locked --manifest-path "$repo/Cargo.toml"
  run install -Dm755 "$target/release/ib" "$1"
}

# app_build_window <destination>: the front end, then the Tauri shell that embeds it — the order
# is the one the embedding needs, and the profile is the shipping one (`desktop-release`, with the
# `custom-protocol` feature that reads the built front end out of the binary).
app_build_window() {
  run pnpm --dir "$ui" install --frozen-lockfile --store-dir "$store"
  run pnpm --dir "$ui" run build
  run cargo build --locked --manifest-path "$repo/Cargo.toml" -p inference-brain-desktop \
    --profile desktop-release --features custom-protocol
  run install -Dm755 "$target/desktop-release/inference-brain" "$1"
}

# app_version: the version of the root package in Cargo.toml, read without a build. The release
# package and its container test are named for it, and the AUR recipe carries the same number.
app_version() {
  awk '
    /^\[package\]/ { inpackage = 1; next }
    /^\[/ { inpackage = 0 }
    inpackage && /^version = / { gsub(/"/, ""); sub(/^version = /, ""); print; exit }
  ' "$repo/Cargo.toml"
}
