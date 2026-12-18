#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
# The alpha gate: every platform, built and tested on this machine, before a release tag.
#
#   scripts/alpha.sh           run every tier that has not yet passed for exactly this content,
#                              then ask for the device checklist; records .local/status/alpha.json
#   scripts/alpha.sh --status  only report
#
# A tier counts only if it passed for the same content (the same git tree) as the one being
# released, so a change after a run makes that tier run again. scripts/guard.sh refuses to push a
# v* tag whose content has no passing alpha gate.
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/status.sh

TIERS=(fast gate browser macos ios android linux windows)
now="$(worktree_id)"
status_of() { # tier -> pass|fail|stale|missing
  local f="$STATUS_DIR/$1.json"
  [ -f "$f" ] || { echo missing; return; }
  py3 - "$f" "$now" <<'PY'
import json, sys
s = json.load(open(sys.argv[1]))
print(s["result"] if s["tree"] == sys.argv[2] else "stale")
PY
}

report() {
  local all=0 t
  for t in "${TIERS[@]}" devices; do
    local st; st="$(status_of "$t")"; printf '%-8s %s\n' "$st" "$t"; [ "$st" = pass ] || all=1
  done
  return "$all"
}

if [ "${1:-}" = "--status" ]; then report; exit $?; fi
if [ -n "$(git status --porcelain)" ]; then
  echo "note: uncommitted changes are part of what is tested; commit them before tagging" >&2
fi

for t in "${TIERS[@]}"; do
  if [ "$(status_of "$t")" = pass ]; then echo "== $t: already passed for this content"; continue; fi
  echo; echo "######## $t"
  scripts/test.sh "$t" || { echo "alpha gate stopped: $t failed (log: .local/status/logs/$t.log)"; exit 1; }
done

if [ "$(status_of devices)" != pass ]; then
  echo; echo "######## device checklist (answer y only if you saw it work on this build)"
  items=(
    "iPhone simulator: first run, unlock, edit, drawing and Convert to text, lock on leaving"
    "iPad simulator: wide layout, Pencil or touch drawing, rotation, unlock"
    "Android emulator: unlock, edit, drawing, Back closes layers, lock on leaving, tablet size"
    "Mac app (.local/artifacts/macos): installs from the disk image, unlock, sync to a folder"
    "Windows installer (.local/artifacts/windows): installs, unlock, sync to a folder"
    "Linux packages (.local/artifacts/linux): AppImage or deb starts, unlock"
    "A vault from the previous release opens and its notes read back"
  )
  ok=1
  for i in "${items[@]}"; do
    read -r -p "  $i? [y/N] " a </dev/tty || a=n
    [ "$a" = y ] || [ "$a" = Y ] || { ok=0; echo "    not confirmed"; }
  done
  record devices "$([ "$ok" = 1 ] && echo pass || echo fail)" 0 "${#items[@]} device checks confirmed by hand" "$now"
fi

echo
if report; then
  record alpha pass 0 "every tier and the device checklist passed for this content" "$now"
  [ -x .local/after-test ] && .local/after-test >/dev/null 2>&1 || true
  echo "ALPHA GATE PASSED for tree $now. Commit (if needed), then tag and push."
else
  record alpha fail 0 "not every tier passed for this content" "$now"
  [ -x .local/after-test ] && .local/after-test >/dev/null 2>&1 || true
  echo "ALPHA GATE NOT PASSED"; exit 1
fi
