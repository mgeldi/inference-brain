#!/usr/bin/env bash
set -euo pipefail

# Keep model prompts and KV/context memory out of disk-backed core dumps.
ulimit -c 0 2>/dev/null || true

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
SCRIPT_NAME="${0##*/}"
CONFIG_PATH="${INFERENCE_BRAIN_CONFIG:-$SCRIPT_DIR/inference-brain.models.toml}"
# A relative INFERENCE_BRAIN_CONFIG is read from the checkout, as it always was (commands run there).
case "$CONFIG_PATH" in
  /*) ;;
  *) CONFIG_PATH="$SCRIPT_DIR/$CONFIG_PATH" ;;
esac
CONTROL_BIN="${INFERENCE_BRAIN_CONTROL_BIN:-$SCRIPT_DIR/target/release/ib}"
if [[ -z "${INFERENCE_BRAIN_CONTROL_BIN:-}" && ! -x "$CONTROL_BIN" ]]; then
  CONTROL_BIN="$SCRIPT_DIR/target/debug/ib"
fi
STATE_DIR="${INFERENCE_BRAIN_STATE_DIR:-${XDG_STATE_HOME:-$HOME/.local/state}/inference-brain}"
CACHE_DIR="${INFERENCE_BRAIN_CACHE_DIR:-${XDG_CACHE_HOME:-$HOME/.cache}/inference-brain}"
LOG_DIR="${INFERENCE_BRAIN_LOG_DIR:-$STATE_DIR/logs}"
LAST_MODEL_FILE="${INFERENCE_BRAIN_LAST_MODEL_FILE:-$CACHE_DIR/last-model}"

# BEGIN default-control-socket
# The per-user default control socket, as `ib` computes it (platform::paths): in
# $XDG_RUNTIME_DIR/inference-brain when that is an absolute directory (not a link, also when the
# value ends in a slash) this user owns and neither the group nor others can write to; else the
# same test for /run/user/<uid>; else /tmp/inference-brain-<uid>. A socket path of 108 bytes or
# more does not fit sun_path. tests/runtime_defaults.rs pins this against `ib`.
default_control_socket() {
  local LC_ALL=C uid dir trimmed mode socket
  uid=$(id -u)
  for dir in "${XDG_RUNTIME_DIR:-}" "/run/user/$uid"; do
    # `lstat("link/")` follows the link: look at the directory without its trailing slashes.
    trimmed=${dir%"${dir##*[!/]}"}
    [[ -n $trimmed ]] && dir=$trimmed
    if [[ $dir == /* && -d $dir && ! -L $dir && -O $dir ]] \
      && mode=$(stat -c %a -- "$dir" 2>/dev/null) && (((8#$mode & 8#022) == 0)); then
      socket="${dir%/}/inference-brain/control.sock"
      if ((${#socket} < 108)); then
        printf '%s\n' "$socket"
        return
      fi
    fi
  done
  printf '/tmp/inference-brain-%s/control.sock\n' "$uid"
}

# The socket `ib` uses: INFERENCE_BRAIN_SOCKET, where the old shared default
# (/tmp/inference-brain/control.sock, as an older installer wrote it into app.toml and old docs
# into profiles) counts as "the default", as it does for `ib` itself.
control_socket() {
  local setting="${INFERENCE_BRAIN_SOCKET:-}"
  if [[ -z $setting || $setting == /tmp/inference-brain/control.sock ]]; then
    default_control_socket
  else
    printf '%s\n' "$setting"
  fi
}
# END default-control-socket

SOCKET_PATH="$(control_socket)"

usage() {
  cat <<USAGE
Usage:
  $SCRIPT_NAME                              # start daemon-backed TUI session; closes daemon on TUI exit
  $SCRIPT_NAME --pick                       # interactive model picker; switches daemon if running
  $SCRIPT_NAME --last [args]                # launch/switch last selected model
  $SCRIPT_NAME --list                       # list configured models
  $SCRIPT_NAME --doctor [MODEL]             # validate MODEL (default model if omitted) and the fallback
  $SCRIPT_NAME --doctor --strict            # validate every catalog model
  $SCRIPT_NAME --doctor --inventory         # informational catalog inventory
  $SCRIPT_NAME health                       # show daemon/model/GPU/fallback health
  $SCRIPT_NAME --print-env                  # print resolved environment
  $SCRIPT_NAME --version                    # print the version of ib; reads no catalog
  $SCRIPT_NAME --dry-run [--effective] [opts] <model>  # print the resolved backend command (--effective: as spawned behind the gateway, without the cache and request-log options); start nothing
  $SCRIPT_NAME [opts] <model> [server args] # launch configured model
  $SCRIPT_NAME migrate (--out PATH | --in-place) [opts]  # rewrite the catalog as schema 2 (paths are the caller's; --in-place keeps a .v1.bak; --rename runtime_mode_profile:OLD=NEW; --overlay PATH)
  $SCRIPT_NAME profile set KEY FIELD=VALUE [--write]  # set one knob of a schema 2 row's profile: prints the command and the speed-history and prompt-cache ids before and after; writes the catalog only with --write
  $SCRIPT_NAME import-history [--dry-run] <FILE>  # fold the schema 1 speed history FILE into the catalog's profiles and create the daemon's history from it (never replaces one; refuses while a daemon runs; FILE is relative to your directory; --dry-run writes nothing)

Supervisor controls:
  $SCRIPT_NAME daemon                       # start local brain supervisor
  $SCRIPT_NAME status                       # query supervisor status
  $SCRIPT_NAME telemetry                    # show current model lifetime telemetry
  $SCRIPT_NAME stats                        # show persistent model speed history
  $SCRIPT_NAME hibernation [settings]        # show policy or open its settings editor
  $SCRIPT_NAME events                       # show supervisor event history
  $SCRIPT_NAME logs                         # export raw model/approval logs JSON
  $SCRIPT_NAME requests                     # show daemon endpoint call history
  $SCRIPT_NAME tui                          # open supervisor dashboard
  $SCRIPT_NAME switch [opts] <model>        # ask supervisor to switch models
  $SCRIPT_NAME mode <name> [mode opts]      # relaunch the running model in a runtime mode (needs a runtime_mode_profile)
  $SCRIPT_NAME stop                         # stop current model and boot fallback
  $SCRIPT_NAME fallback                     # switch supervisor to fallback
  $SCRIPT_NAME restart                      # restart current supervised model

Not forwarded by this script: start, unload, shutdown, gateway token, uninstall-data. Run them with the ib binary.
ib unload frees the GPU and allows the next inference request to load a model.

Options before <model>:
  --preset NAME       catalog preset (the starter catalog has: balanced)
  --port PORT         model server port
  --override          with switch: start a model the memory preflight refused (409)
  --log               stream output and save a log
  --log-file FILE     stream output and save to FILE
USAGE
}

control_cmd=()
if [[ -x "$CONTROL_BIN" ]]; then
  control_cmd=("$CONTROL_BIN" --config "$CONFIG_PATH")
else
  control_cmd=(cargo run --quiet --locked --release --manifest-path "$SCRIPT_DIR/Cargo.toml" --bin ib -- --config "$CONFIG_PATH")
fi

run_control() {
  (cd "$SCRIPT_DIR" && "${control_cmd[@]}" "$@")
}

remember_model() {
  mkdir -p "$(dirname -- "$LAST_MODEL_FILE")"
  printf '%s\n' "$1" >"$LAST_MODEL_FILE"
}

read_last_model() {
  [[ -r "$LAST_MODEL_FILE" ]] || return 1
  sed -n '1p' "$LAST_MODEL_FILE"
}

model_keys() {
  run_control models | awk -F '\t' '{print $1}'
}

daemon_available() {
  [[ -S "$SOCKET_PATH" ]] || return 1
  run_control status >/dev/null 2>&1
}

run_selected_model() {
  local key="$1"
  shift
  remember_model "$key"
  if daemon_available; then
    run_control switch "$key" "$@"
  else
    run_control launch "$key" "$@"
  fi
}

pick_model() {
  command -v fzf >/dev/null 2>&1 || {
    printf 'fzf missing. Use %s --list or pass a model key directly.\n' "$SCRIPT_NAME" >&2
    return 1
  }
  [[ -r /dev/tty && -w /dev/tty ]] || {
    printf 'Interactive picker needs /dev/tty. Use %s --list or pass a model directly.\n' "$SCRIPT_NAME" >&2
    return 1
  }
  local query=""
  query="$(read_last_model || true)"
  local selected
  selected="$(run_control models | fzf --query="$query" --delimiter=$'\t' --with-nth=1,2,3,4,5,6,7 --header='key | source | backend | purpose | ctx | kv | hint' --height=50% --layout=reverse --border)" || return 1
  printf '%s\n' "${selected%%$'\t'*}"
}

extract_model_arg() {
  local args=("$@")
  local i
  for ((i = 0; i < ${#args[@]}; i++)); do
    case "${args[$i]}" in
      --preset|--port|--log-file)
        ((i += 1))
        ;;
      --log|--replace)
        ;;
      --*)
        ;;
      *)
        printf '%s\n' "${args[$i]}"
        return 0
        ;;
    esac
  done
  return 1
}

run_launch() {
  local log_enabled=0
  local log_file=""
  local filtered=()
  while (($# > 0)); do
    case "$1" in
      --log)
        log_enabled=1
        shift
        ;;
      --log-file)
        log_enabled=1
        log_file="$2"
        shift 2
        ;;
      --replace)
        # Supervisor owns replacement semantics. Manual launch keeps this as a no-op
        # compatibility flag so existing invocations do not fail.
        shift
        ;;
      *)
        filtered+=("$1")
        shift
        ;;
    esac
  done
  local model
  model="$(extract_model_arg "${filtered[@]}")" || true
  [[ -n "${model:-}" ]] && remember_model "$model"

  if ((log_enabled)); then
    if [[ -z "$log_file" ]]; then
      mkdir -p "$LOG_DIR"
      log_file="$LOG_DIR/$(date +%Y%m%d-%H%M%S)-${model:-manual}.log"
    else
      mkdir -p "$(dirname -- "$log_file")"
    fi
    printf 'log_file=%s\n' "$log_file" >&2
    run_control launch "${filtered[@]}" 2>&1 | tee -a "$log_file"
    return "${PIPESTATUS[0]}"
  fi

  run_control launch "${filtered[@]}"
}

case "${1:-}" in
  "")
    run_control
    ;;
  --pick)
    shift
    key="$(pick_model)"
    run_selected_model "$key" "$@"
    ;;
  --last)
    shift
    key="$(read_last_model)" || {
      printf 'No remembered model yet. Use %s --pick or launch a model once.\n' "$SCRIPT_NAME" >&2
      exit 1
    }
    run_selected_model "$key" "$@"
    ;;
  --list|-l)
    run_control models
    ;;
  --doctor)
    shift
    run_control doctor "$@"
    ;;
  --print-env)
    run_control print-env
    ;;
  --dry-run)
    shift
    run_control dry-run "$@"
    ;;
  --help|-h)
    usage
    ;;
  --version|-V)
    "${control_cmd[@]}" --version
    ;;
  migrate)
    # Not through run_control: --out and --overlay name the caller's files, so the working
    # directory stays the caller's.
    shift
    "${control_cmd[@]}" migrate "$@"
    ;;
  import-history)
    # Not through run_control: FILE is the caller's. The history goes where this launcher's
    # daemon keeps it, which INFERENCE_BRAIN_STATE_DIR can move without INFERENCE_BRAIN_LOG_DIR.
    shift
    INFERENCE_BRAIN_LOG_DIR="$LOG_DIR" "${control_cmd[@]}" import-history "$@"
    ;;
  daemon)
    shift
    run_control daemon --last-model-file "$LAST_MODEL_FILE" --log-dir "$LOG_DIR" "$@"
    ;;
  status|telemetry|stats|hibernation|events|logs|requests|tui|switch|mode|stop|fallback|restart|models|health|profile)
    cmd="$1"
    shift
    run_control "$cmd" "$@"
    ;;
  *)
    run_launch "$@"
    ;;
esac
