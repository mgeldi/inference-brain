#!/usr/bin/env bash
# Real-window smoke of the desktop app: the built binary (Tauri and WebKitGTK, the front end
# embedded), attached to a fake daemon on a private socket, with a screenshot of its window.
# Chromium (the browser specs) and WebKitGTK (what ships on Linux) render differently; this is the
# check of the second.
#
# Usage: scripts/desktop-smoke.sh [--scenario ready,lease] [--screens home,models] [--theme dark|light]
#                                 [--xvfb] [--binary PATH] [--out DIR] [--settle SECONDS]
#                                 [--size 1440x900] [--monitor NAME] [--workspace N]
#
# For every scenario (default `ready`) and screen (default: the window as it opens) it
#   1. starts scripts/tui_fake_daemon.py on a socket of its own, in a private temp directory, serving
#      desktop/ui/src/api/scenarios/<scenario>.json (a scenario without a daemon, `daemon-gone`,
#      starts none: the app is pointed at a socket that nothing listens on);
#   2. starts the app with INFERENCE_BRAIN_SOCKET naming that socket and --attach-only, so it never
#      starts, stops or touches a daemon of the user's, and with XDG_CONFIG_HOME, XDG_STATE_HOME,
#      XDG_DATA_HOME and --app-config below the run's private directory, so that nothing it could
#      write (an autostart entry, app.toml, state) is the user's. It runs on a private session bus
#      that starts nothing (scripts/private-bus.sh), with a runtime directory of its own: its tray
#      icon, its notifications and its credential lookups never reach the person's bus, their
#      notification daemon or their keyring;
#   3. waits for the window to map and for --settle seconds (default 4) so the first paint and the
#      first poll are done;
#   4. saves target/desktop-shots/smoke/<screen>-<scenario>-<theme>.png of the window;
#   5. stops the app, the fake daemon and the display it started, and puts the clipboard back. The
#      shell's own log of the run (desktop.log of its private log folder) is kept first, as
#      <screen>-<scenario>-<theme>.desktop.log beside the shot: with INFERENCE_BRAIN_TIMING=1 in the
#      environment of this script it holds the `timing` lines (docs/development.md, "Measuring the
#      window").
# The theme is asked for with the GTK theme the app is started with (Adwaita, or Adwaita:dark); the
# shot's top-left pixel is then read, and a run whose window rendered the other theme fails, naming
# it, instead of saving a shot with the wrong name. WebKitGTK takes prefers-color-scheme from the
# desktop (the settings portal), not from the environment: on a virtual display it renders dark
# whatever is asked, so `--theme light` needs a shell that reads its own theme preference (ui.toml),
# and fails until then. --screens passes `--route /<screen>` to the app; the
# shell honours it from the screen tasks on, and until then every shot shows the window as it opens.
#
# Two ways to show the window:
#   default  The running Hyprland session: the window is floated to --size on --monitor (default: the
#            focused one) and --workspace (default 9) without taking focus, and grim captures it. This
#            puts a window on the desktop of the person who runs it for a few seconds per shot, so
#            run it only where that is wanted.
#   --xvfb   A virtual X display of its own (Xvfb, :90 to :99), WAYLAND_DISPLAY unset: nothing appears
#            on any real desktop. ImageMagick's `import` captures it. No clipboard is touched.
#
# The binary defaults to target/desktop-release/inference-brain:
#   cargo build --locked -p inference-brain-desktop --profile desktop-release --features custom-protocol
# Needs python3, and: Xvfb, xdotool and ImageMagick for --xvfb; hyprctl and grim otherwise.
set -euo pipefail

cd "$(dirname "$(readlink -f "${BASH_SOURCE[0]}")")/.."
repo=$PWD
# shellcheck source=scripts/private-bus.sh
. scripts/private-bus.sh

scenarios=ready
screens=
theme=dark
use_xvfb=0
binary=$repo/target/desktop-release/inference-brain
out=$repo/target/desktop-shots/smoke
settle=4
size=1440x900
monitor=
workspace=9

die() {
  printf 'desktop-smoke: %s\n' "$*" >&2
  exit 1
}

usage() {
  sed -n '2,/^set -euo/p' "${BASH_SOURCE[0]}" | sed -e '$d' -e 's/^# \{0,1\}//'
}

while [ $# -gt 0 ]; do
  case $1 in
    --scenario | --scenarios) scenarios=${2:?--scenario needs a value}; shift 2 ;;
    --screens) screens=${2:?--screens needs a value}; shift 2 ;;
    --theme) theme=${2:?--theme needs a value}; shift 2 ;;
    --xvfb) use_xvfb=1; shift ;;
    --binary) binary=${2:?--binary needs a value}; shift 2 ;;
    --out) out=${2:?--out needs a value}; shift 2 ;;
    --settle) settle=${2:?--settle needs a value}; shift 2 ;;
    --size) size=${2:?--size needs a value}; shift 2 ;;
    --monitor) monitor=${2:?--monitor needs a value}; shift 2 ;;
    --workspace) workspace=${2:?--workspace needs a value}; shift 2 ;;
    -h | --help) usage; exit 0 ;;
    *) die "unknown option $1 (--help lists them)" ;;
  esac
done

case $theme in
  dark) gtk_theme=Adwaita:dark ;;
  light) gtk_theme=Adwaita ;;
  *) die "--theme is dark or light, not $theme" ;;
esac
case $size in
  [0-9]*x[0-9]*) width=${size%x*}; height=${size#*x} ;;
  *) die "--size is WIDTHxHEIGHT, not $size" ;;
esac
[ -x "$binary" ] || die "$binary is not built; build it with: cargo build --locked -p inference-brain-desktop --profile desktop-release --features custom-protocol"
command -v python3 >/dev/null 2>&1 || die 'python3 is needed'
command -v dbus-run-session >/dev/null 2>&1 || die 'dbus-run-session is needed: the app runs on a private session bus that starts nothing'
if [ "$use_xvfb" = 1 ]; then
  for tool in Xvfb xdotool import; do
    command -v "$tool" >/dev/null 2>&1 || die "$tool is needed for --xvfb"
  done
else
  for tool in hyprctl grim; do
    command -v "$tool" >/dev/null 2>&1 || die "$tool is needed without --xvfb (a Hyprland session); --xvfb needs none of it"
  done
fi

work=$(mktemp -d "${TMPDIR:-/tmp}/ib-desktop-smoke.XXXXXX")
chmod 700 "$work"
app_pid=
daemon_pid=
xvfb_pid=
display=
clipboard_saved=0
clipboard=

# --- cleanup: everything started here is stopped here ---------------------------------------------

stop_pid() {
  local pid=${1:-}
  [ -n "$pid" ] || return 0
  kill "$pid" 2>/dev/null || return 0
  for _ in $(seq 1 50); do
    kill -0 "$pid" 2>/dev/null || return 0
    sleep 0.1
  done
  kill -9 "$pid" 2>/dev/null || true
}

stop_app() {
  if [ -n "$app_pid" ]; then
    # The app is its own process group (setsid), so the web process and the GPU helper go with it.
    kill -- "-$app_pid" 2>/dev/null || true
    stop_pid "$app_pid"
  fi
  app_pid=
}

stop_daemon() {
  stop_pid "$daemon_pid"
  daemon_pid=
}

cleanup() {
  stop_app
  stop_daemon
  stop_pid "$xvfb_pid"
  if [ "$clipboard_saved" = 1 ]; then
    if [ -n "$clipboard" ]; then
      printf %s "$clipboard" | wl-copy 2>/dev/null || true
    else
      wl-copy --clear 2>/dev/null || true
    fi
  fi
  rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 130' INT TERM

# --- the display ----------------------------------------------------------------------------------

if [ "$use_xvfb" = 1 ]; then
  for number in $(seq 90 99); do
    if [ ! -e "/tmp/.X11-unix/X$number" ] && [ ! -e "/tmp/.X$number-lock" ]; then
      display=:$number
      break
    fi
  done
  [ -n "$display" ] || die 'no free X display between :90 and :99'
  Xvfb "$display" -screen 0 "${width}x${height}x24" -nolisten tcp >"$work/xvfb.log" 2>&1 &
  xvfb_pid=$!
  for _ in $(seq 1 50); do
    [ -e "/tmp/.X11-unix/X${display#:}" ] && break
    kill -0 "$xvfb_pid" 2>/dev/null || die "Xvfb did not start: $(cat "$work/xvfb.log")"
    sleep 0.1
  done
elif command -v wl-paste >/dev/null 2>&1 && command -v wl-copy >/dev/null 2>&1; then
  # The clipboard is the user's: put back what was in it (text only) once the run is over.
  clipboard=$(wl-paste --no-newline --type text/plain 2>/dev/null || true)
  clipboard_saved=1
fi

# --- helpers --------------------------------------------------------------------------------------

start_daemon() {
  local scenario=$1
  socket=$work/control.sock
  daemon_log=$work/daemon-$scenario.log
  if [ "$scenario" = daemon-gone ]; then
    return 0
  fi
  python3 -B scripts/tui_fake_daemon.py --socket "$socket" --dir desktop/ui/src/api/scenarios \
    --fixture "$scenario" >"$daemon_log" 2>&1 &
  daemon_pid=$!
  for _ in $(seq 1 100); do
    [ -S "$socket" ] && return 0
    kill -0 "$daemon_pid" 2>/dev/null || die "the fake daemon did not start: $(cat "$daemon_log")"
    sleep 0.1
  done
  die 'the fake daemon did not open its socket'
}

# The process started for the app and everything below it, one id a line: the app runs on the
# private bus, so it is a descendant of the process this script started, not that process.
family_of() {
  ps -eo pid=,ppid= | awk -v root="$1" '
    { parent[$1] = $2 }
    END {
      for (pid in parent) {
        for (up = pid; up != "" && up != 0; up = parent[up]) {
          if (up == root) { print pid; break }
        }
      }
    }'
}

# The window of the app, by process id: its Hyprland address, or its X window id.
window_of() {
  local family pid
  family=$(family_of "$app_pid")
  if [ "$use_xvfb" = 1 ]; then
    # The visible window of the app with the largest area: the top-level, not a child of it.
    local id best= area best_area=0 geometry
    for pid in $family; do
      for id in $(DISPLAY=$display xdotool search --onlyvisible --pid "$pid" 2>/dev/null); do
        geometry=$(DISPLAY=$display xdotool getwindowgeometry --shell "$id" 2>/dev/null) || continue
        area=$(printf '%s\n' "$geometry" | awk -F= '/^WIDTH/ {w=$2} /^HEIGHT/ {h=$2} END {print w*h}')
        if [ "${area:-0}" -gt "$best_area" ]; then
          best=$id
          best_area=$area
        fi
      done
    done
    printf %s "$best"
  else
    # shellcheck disable=SC2086 # $family is one process id a line, and each is one argument
    hyprctl -j clients 2>/dev/null | python3 -c '
import json, sys
pids = {int(pid) for pid in sys.argv[1:]}
for client in json.load(sys.stdin):
    if client.get("pid") in pids:
        print(client["address"])
        break
' $family
  fi
}

wait_for_window() {
  local found=
  for _ in $(seq 1 150); do
    found=$(window_of || true)
    if [ -n "$found" ]; then
      printf %s "$found"
      return 0
    fi
    kill -0 "$app_pid" 2>/dev/null || die "the app exited before it showed a window: $(tail -n 5 "$work/app.log")"
    sleep 0.1
  done
  die 'the app showed no window within 15 s'
}

# Floats the Hyprland window at --size on the chosen monitor, without taking focus from the window
# the user is in. Prints the geometry "x,y WxH" that grim captures.
float_on_hyprland() {
  local address=$1 previous focus_monitor
  previous=$(hyprctl -j activewindow 2>/dev/null | python3 -c 'import json,sys; print(json.load(sys.stdin).get("address",""))' || true)
  focus_monitor=${monitor:-$(hyprctl -j monitors | python3 -c 'import json,sys; print(next((m["name"] for m in json.load(sys.stdin) if m.get("focused")), ""))')}
  local target="window = \"address:$address\""
  hyprctl dispatch "hl.dsp.window.float({ action = \"enable\", $target })" >/dev/null
  hyprctl dispatch "hl.dsp.window.resize({ x = $width, y = $height, $target })" >/dev/null
  hyprctl dispatch "hl.dsp.window.move({ monitor = \"$focus_monitor\", $target })" >/dev/null
  hyprctl dispatch "hl.dsp.window.move({ workspace = $workspace, follow = false, $target })" >/dev/null
  if [ -n "$previous" ] && [ "$previous" != "$address" ]; then
    hyprctl dispatch "hl.dsp.focus({ window = \"address:$previous\" })" >/dev/null
  fi
  sleep 1.5
  hyprctl -j clients | python3 -c '
import json, sys
address = sys.argv[1]
for client in json.load(sys.stdin):
    if client["address"] == address:
        (x, y), (w, h) = client["at"], client["size"]
        print(f"{x},{y} {w}x{h}")
' "$address"
}

launch_app() {
  local scenario=$1 screen=$2 route=()
  [ -z "$screen" ] || route=(--route "/$screen")
  local env_display=(env)
  if [ "$use_xvfb" = 1 ]; then
    # WAYLAND_DISPLAY unset, so that nothing can open on a real session; GDK and WebKitGTK on X11,
    # software rendering (the virtual display has no GPU).
    env_display=(env -u WAYLAND_DISPLAY "DISPLAY=$display" GDK_BACKEND=x11 WEBKIT_DISABLE_DMABUF_RENDERER=1
      LIBGL_ALWAYS_SOFTWARE=1)
  fi
  # Every app has a shell log of its own: the one of the run before it is gone (keep_shell_log).
  find "$work/xdg" -name 'desktop.log*' -delete 2>/dev/null || true
  # A person who has been through the setup, so that the window opens on the start page and not on the setup.
  mkdir -p "$work/xdg/config/inference-brain"
  printf 'wizard_done = true\n' >"$work/xdg/config/inference-brain/ui.toml"
  # SMOKE_UI_SIZE (compact, standard, large) draws the window at that size, as a person who chose it.
  [[ -n ${SMOKE_UI_SIZE:-} ]] && printf 'ui_size = "%s"\n' "$SMOKE_UI_SIZE" >>"$work/xdg/config/inference-brain/ui.toml"
  # SMOKE_LANG (en, de) draws the window in that language.
  [[ -n ${SMOKE_LANG:-} ]] && printf 'language = "%s"\n' "$SMOKE_LANG" >>"$work/xdg/config/inference-brain/ui.toml"
  # GSETTINGS_BACKEND=memory: the colour scheme is the theme named here, not the user's setting.
  # The XDG directories and the app.toml are the run's own, under $work: a window that is shown
  # (a first run with a fake daemon serving a model opens the setup, whose last step asks for the
  # "Start at login" entry) must not write the person's autostart directory, app.toml or state.
  # The bus is a private one that starts nothing, with a runtime directory of the run's own. The
  # display is the run's too: the virtual one, or (without --xvfb) the session's, which is the point
  # of that mode.
  local bus_display=()
  [ "$use_xvfb" = 1 ] || bus_display=(--keep-display)
  mkdir -p "$work/run"
  chmod 700 "$work/run"
  private_bus_prefix "$work/run" "${bus_display[@]}"
  setsid "${private_bus[@]}" "${env_display[@]}" GSETTINGS_BACKEND=memory "GTK_THEME=$gtk_theme" "INFERENCE_BRAIN_SOCKET=$socket" \
    "XDG_CONFIG_HOME=$work/xdg/config" "XDG_STATE_HOME=$work/xdg/state" "XDG_DATA_HOME=$work/xdg/data" \
    "$binary" --attach-only --app-config "$work/xdg/config/inference-brain/app.toml" "${route[@]}" >"$work/app.log" 2>&1 &
  app_pid=$!
}

capture() {
  local address=$1 file=$2
  mkdir -p "$out"
  if [ "$use_xvfb" = 1 ]; then
    local have= wanted="WIDTH=$width HEIGHT=$height"
    for _ in $(seq 1 20); do
      DISPLAY=$display xdotool windowmove "$address" 0 0 windowsize "$address" "$width" "$height" 2>/dev/null || true
      sleep 0.3
      have=$(DISPLAY=$display xdotool getwindowgeometry --shell "$address" 2>/dev/null | awk -F= '/^(WIDTH|HEIGHT)/ {printf "%s%s=%s", sep, $1, $2; sep=" "}')
      [ "$have" = "$wanted" ] && break
    done
    [ "$have" = "$wanted" ] || die "the window is $have, not $size"
    sleep 1
    DISPLAY=$display import -window root "$file"
  else
    grim -g "$(float_on_hyprland "$address")" "$file"
  fi
}

# The ground of the window is near black in the dark theme and near white in the light one.
check_theme() {
  local file=$1 mean rendered
  mean=$(magick "$file[1x1+5+5]" -colorspace Gray -format '%[fx:mean]' info: 2>/dev/null || printf 0.5)
  rendered=$(awk -v m="$mean" 'BEGIN { print (m < 0.3) ? "dark" : (m > 0.7) ? "light" : "unknown" }')
  if [ "$rendered" != "$theme" ]; then
    mv "$file" "${file%.png}-rendered-$rendered.png"
    die "asked for the $theme theme and the window rendered $rendered (see ${file%.png}-rendered-$rendered.png); WebKitGTK takes the colour scheme from the desktop, not from the environment"
  fi
}

# Keeps the shell's own log of the run beside the shot, once the app has left: the private directory
# is removed at the end, and the log is where the timing probes say their table at exit. The app
# says it about a second after the signal (its watch looks once a second), so a run with the probes
# on waits for the line, at most ten seconds; launch_app starts every app on a log of its own.
keep_shell_log() {
  local file=$1 log
  log=$(find "$work/xdg" -name desktop.log -print -quit 2>/dev/null || true)
  [ -n "$log" ] || return 0
  if [ "${INFERENCE_BRAIN_TIMING:-}" = 1 ]; then
    for _ in $(seq 1 100); do
      grep -q ' timing at=exit ' "$log" 2>/dev/null && break
      sleep 0.1
    done
  fi
  cp -- "$log" "${file%.png}.desktop.log"
}

# --- the run --------------------------------------------------------------------------------------

IFS=, read -r -a scenario_list <<<"$scenarios"
IFS=, read -r -a screen_list <<<"${screens:-}"
[ ${#screen_list[@]} -gt 0 ] || screen_list=("")

for scenario in "${scenario_list[@]}"; do
  [ -f "desktop/ui/src/api/scenarios/$scenario.json" ] || die "no scenario $scenario in desktop/ui/src/api/scenarios"
  start_daemon "$scenario"
  for screen in "${screen_list[@]}"; do
    launch_app "$scenario" "$screen"
    address=$(wait_for_window)
    sleep "$settle"
    kill -0 "$app_pid" 2>/dev/null || die "the app exited during the settle time: $(tail -n 5 "$work/app.log")"
    file=$out/${screen:-window}-$scenario-$theme.png
    capture "$address" "$file"
    check_theme "$file"
    printf '[smoke] %s\n' "$file"
    stop_app
    keep_shell_log "$file"
  done
  stop_daemon
done
printf '[smoke] ok\n'
