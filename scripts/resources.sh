#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
# Sourced by scripts/test.sh: keeps the machine from running out of memory.
#
# Before every tier: leftover test servers are stopped, iOS simulators are shut down and Android
# emulators closed (no tier needs them running; the device checklist boots them by hand), and
# the two heavy guests never run together: the Linux tier needs the container runtime and shuts
# the Windows VM down cleanly; the Windows tier needs the VM and stops the container runtime.
# After the tier, whatever this script started is stopped again, so the machine is left as it was.
#
# The Windows VM is always asked to shut down (as if its power button were pressed), never
# switched off, so an update in progress finishes first. Set CAN_KEEP_RUNNING=1 to skip all of this.

UTMCTL=/Applications/UTM.app/Contents/MacOS/utmctl
STATE_DIR="$(git rev-parse --show-toplevel)/.local/state"
mkdir -p "$STATE_DIR"

say() { printf '   [resources] %s\n' "$1"; }

free_pct() { command -v memory_pressure >/dev/null || return 0; memory_pressure 2>/dev/null | awk -F': ' '/free percentage/{gsub("%","",$2); print $2}' || true; }

stop_test_hosts() { pkill -f '/ctrlaltnotes-test-host( |$)' 2>/dev/null && say "stopped leftover test servers" || true; }

stop_simulators() {
  command -v xcrun >/dev/null || return 0
  if xcrun simctl list devices booted 2>/dev/null | grep -q Booted; then
    xcrun simctl shutdown all 2>/dev/null; say "shut down iOS simulators"
  fi
}

stop_emulators() {
  local adb="${ANDROID_HOME:-$HOME/Library/Android/sdk}/platform-tools/adb" d
  [ -x "$adb" ] || return 0
  for d in $("$adb" devices 2>/dev/null | awk '/^emulator-/{print $1}'); do
    "$adb" -s "$d" emu kill >/dev/null 2>&1 && say "closed Android emulator $d"
  done
}

docker_running() { docker info >/dev/null 2>&1; }
docker_up() {
  docker_running && return 0
  say "starting Docker Desktop"
  docker desktop start >/dev/null 2>&1 || open -a Docker
  local i; for i in $(seq 1 60); do docker_running && { echo 1 > "$STATE_DIR/started-docker"; return 0; }; sleep 3; done
  echo "Docker Desktop did not start" >&2; return 1
}
docker_down() {
  docker_running || return 0
  say "stopping Docker Desktop (frees its memory)"
  docker desktop stop >/dev/null 2>&1 || osascript -e 'quit app "Docker Desktop"' >/dev/null 2>&1
  rm -f "$STATE_DIR/started-docker"
}

vm_name() {
  [ -x "$UTMCTL" ] || return 1
  local n
  for n in "${CAN_WIN_VM:-}" ctrlaltnotes-win Windows; do
    [ -n "$n" ] && "$UTMCTL" status "$n" >/dev/null 2>&1 && { echo "$n"; return 0; }
  done
  return 1
}
vm_status() { local n; n="$(vm_name)" || { echo none; return; }; "$UTMCTL" status "$n" 2>/dev/null; }
vm_up() {
  local n; n="$(vm_name)" || { echo "no UTM VM named ctrlaltnotes-win or Windows (set CAN_WIN_VM)" >&2; return 1; }
  [ "$(vm_status)" = started ] && return 0
  say "starting the Windows VM ($n)"
  "$UTMCTL" start --hide "$n"
  echo 1 > "$STATE_DIR/started-vm"
  local i; for i in $(seq 1 60); do
    ssh -o BatchMode=yes -o ConnectTimeout=3 "${CAN_WIN:-ctrlaltnotes-win}" 'exit 0' >/dev/null 2>&1 && return 0; sleep 5
  done
  echo "the Windows VM started but SSH did not answer within 5 minutes" >&2; return 1
}
vm_down() {
  local n; n="$(vm_name)" || return 0
  [ "$(vm_status)" = started ] || return 0
  say "asking the Windows VM to shut down (updates in progress finish first)"
  # Windows itself, over SSH: a normal shutdown (Windows may ignore the virtual power button)
  ssh -o BatchMode=yes -o ConnectTimeout=5 "${CAN_WIN:-ctrlaltnotes-win}" 'shutdown /s /t 0' >/dev/null 2>&1 \
    || "$UTMCTL" stop --request "$n" >/dev/null 2>&1 || true
  local i; for i in $(seq 1 120); do [ "$(vm_status)" = stopped ] && { rm -f "$STATE_DIR/started-vm"; return 0; }; sleep 5; done
  echo "the Windows VM is still running after 10 minutes (installing updates?): try again later" >&2; return 1
}

prepare_for() { # tier
  [ "${CAN_KEEP_RUNNING:-0}" = 1 ] && return 0
  stop_test_hosts; stop_simulators; stop_emulators
  case "$1" in
    linux)   vm_down && docker_up ;;
    windows) docker_down; vm_up ;;
  esac
  local f; f="$(free_pct)"
  [ -n "$f" ] && [ "$f" -lt 20 ] && say "warning: only ${f}% memory free; close other apps if the build is slow"
  return 0
}

finish_for() { # tier
  [ "${CAN_KEEP_RUNNING:-0}" = 1 ] && return 0
  stop_test_hosts
  case "$1" in
    linux)   [ -f "$STATE_DIR/started-docker" ] && docker_down ;;
    windows) [ -f "$STATE_DIR/started-vm" ] && vm_down ;;
  esac
  # old Linux build images (the tag changes whenever the recipe does) and dangling build cache
  if docker_running; then
    local keep img; keep="$(cat "$STATE_DIR/linux-image" 2>/dev/null || echo none)"
    docker image ls ctrlaltnotes-linux --format '{{.Repository}}:{{.Tag}}' 2>/dev/null | while read -r img; do
      [ "$img" = "$keep" ] || docker image rm "$img" >/dev/null 2>&1 || true
    done
    docker builder prune -f --filter until=168h >/dev/null 2>&1 || true
  fi
  return 0
}
