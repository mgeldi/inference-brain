#!/usr/bin/env bash
# The private session bus of the gate and of every probe that hands a program a bus. Sourced, not
# run: scripts/check-desktop.sh and scripts/desktop-smoke.sh. This file is the only place that
# names `dbus-run-session` (tests/test_dbus_probe_config.py fails on any other).
#
# A stock private bus lists the machine's service directories, so a call to `org.freedesktop.secrets`
# would start the person's keyring (which finds their own through XDG_RUNTIME_DIR) and one to
# `org.freedesktop.Notifications` their notification daemon (which draws on their screen through
# WAYLAND_DISPLAY). Here the bus is scripts/dbus-no-activation.conf, which starts nothing; the
# runtime directory is one of the caller's own, never the person's; and, unless the caller keeps
# them, neither display variable reaches the command.

ib_bus_config=$(dirname "$(readlink -f "${BASH_SOURCE[0]}")")/dbus-no-activation.conf

# private_bus_prefix RUNTIME_DIR [--keep-display]
#   Sets the array `private_bus` to the words that start a command on the private bus, with
#   RUNTIME_DIR as XDG_RUNTIME_DIR. --keep-display leaves DISPLAY and WAYLAND_DISPLAY to the
#   command (a window that is meant to show on a display the caller chose); a relative
#   WAYLAND_DISPLAY is made absolute, because the runtime directory it was relative to is not the
#   one the command gets.
private_bus_prefix() {
  local runtime=$1 display=${2:-}
  local unset_words=(-u DBUS_SESSION_BUS_ADDRESS -u WAYLAND_SOCKET)
  local set_words=("XDG_RUNTIME_DIR=$runtime")
  if [ "$display" = --keep-display ]; then
    case ${WAYLAND_DISPLAY:-} in
      '' | /*) ;;
      *) [ -z "${XDG_RUNTIME_DIR:-}" ] || set_words+=("WAYLAND_DISPLAY=$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY") ;;
    esac
  else
    unset_words+=(-u DISPLAY -u WAYLAND_DISPLAY)
  fi
  private_bus=(env "${unset_words[@]}" "${set_words[@]}" dbus-run-session "--config-file=$ib_bus_config" --)
}

# on_private_bus COMMAND [ARG...]
#   Runs the command on the private bus in a runtime directory made for it and removed again.
on_private_bus() {
  local sandbox status=0
  sandbox=$(mktemp -d "${TMPDIR:-/tmp}/ib-bus.XXXXXX")
  private_bus_prefix "$sandbox"
  "${private_bus[@]}" "$@" || status=$?
  rm -rf -- "$sandbox"
  return "$status"
}
