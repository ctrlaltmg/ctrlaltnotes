#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
# Sourced by the test scripts. Records each check's result in .local/status/<name>.json (git-ignored,
# never leaves this machine) for the push guard and the alpha gate.
#
# "tree" identifies the exact content tested: the git tree of the working copy (tracked and new,
# non-ignored files). After a commit with no further edits it equals HEAD^{tree}, which is how the
# push guard knows the commit being pushed is the one that passed.

# python3, or python where only that exists (Windows; its "python3" may be a Store stub)
py3() { if python3 -c "" >/dev/null 2>&1; then python3 "$@"; else python "$@"; fi; }

STATUS_DIR="${STATUS_DIR:-$(git rev-parse --show-toplevel)/.local/status}"

worktree_id() {
  local idx; idx="$(mktemp)"
  GIT_INDEX_FILE="$idx" git read-tree HEAD
  GIT_INDEX_FILE="$idx" git add -A
  GIT_INDEX_FILE="$idx" git write-tree
  rm -f "$idx"
}

# record <name> <pass|fail> <seconds> <summary> [tree]
record() {
  mkdir -p "$STATUS_DIR"
  local tree="${5:-$(worktree_id)}"
  py3 - "$STATUS_DIR/$1.json" "$1" "$2" "$3" "$4" "$tree" "$(git rev-parse HEAD)" "$(git rev-parse --abbrev-ref HEAD)" <<'PY'
import json, sys, time, platform
path, name, result, secs, summary, tree, head, branch = sys.argv[1:9]
json.dump({"name": name, "result": result, "seconds": int(secs), "summary": summary[:300],
           "tree": tree, "head": head, "branch": branch, "finished": int(time.time()),
           "host": platform.system() + " " + platform.machine()}, open(path, "w"), indent=1)
PY
}

# run_recorded <name> <command...>: runs the command, records pass/fail, duration and its last line
run_recorded() {
  local name="$1"; shift
  local start=$SECONDS log rc tree
  tree="$(worktree_id)"
  log="$(mktemp)"
  local had_e=0; case $- in *e*) had_e=1 ;; esac
  set +e; ( set -e; "$@" ) 2>&1 | tee "$log"; rc=${PIPESTATUS[0]}; [ "$had_e" = 1 ] && set -e
  record "$name" "$([ "$rc" = 0 ] && echo pass || echo fail)" "$((SECONDS - start))" \
    "$(grep -v '^\s*$' "$log" | tail -1)" "$tree"
  mkdir -p "$STATUS_DIR/logs"; cp "$log" "$STATUS_DIR/logs/$name.log"; rm -f "$log"
  return "$rc"
}
