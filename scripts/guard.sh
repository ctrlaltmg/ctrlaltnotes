#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
# Nothing reaches GitHub that has not passed here first.
#
#   scripts/guard.sh pre-push   (the git pre-push hook) every commit pushed must have passed the gate
#                               and the browser suites with exactly its content; a v* tag must also
#                               have passed the alpha gate (scripts/alpha.sh)
#   scripts/guard.sh head       the same check for HEAD, with no uncommitted changes, for tools that
#                               publish without git's hooks; it takes no size override
#
# Small changes: each commit should be one concern that a person can review in one sitting. Hand-
# written lines (lockfiles, translations, fixtures and images not counted) over 400 get a warning,
# over 1000 are blocked. A maintainer can push a larger commit with a reason:
#   CAN_LARGE_CHANGE="why it cannot be split" git push ...
# (only through git push: "head" ignores that variable).
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/status.sh

passed_for() { # tier tree
  local f="$STATUS_DIR/$1.json"
  [ -f "$f" ] && py3 - "$f" "$2" <<'PY'
import json, sys
s = json.load(open(sys.argv[1]))
sys.exit(0 if s["result"] == "pass" and s["tree"] == sys.argv[2] else 1)
PY
}

WARN_LINES=400; MAX_LINES=1000
size_of() { # sha: hand-written lines changed by that commit
  git rev-parse -q --verify "$1^" >/dev/null || { echo 0; return; }
  git diff --numstat "$1^" "$1" -- . ':!*.lock' ':!**/package-lock.json' ':!tests/requirements.txt' \
    ':!ui/lang/**' ':!**/fixtures/**' ':!docs/technical/18-changelog.md' \
    | awk '$1 != "-" {n += $1 + $2} END {print n + 0}'
}
check_size() { # sha
  local n; n="$(size_of "$1")"
  local what; what="$(git rev-parse --short "$1") \"$(git log -1 --format=%s "$1")\""
  if [ "$n" -gt "$MAX_LINES" ]; then
    if [ -n "${CAN_LARGE_CHANGE:-}" ] && [ "${GUARD_NO_OVERRIDE:-0}" != 1 ]; then
      echo "guard: $what changes $n lines; allowed: $CAN_LARGE_CHANGE" >&2
    else
      echo "BLOCKED: $what changes $n hand-written lines (limit $MAX_LINES). Split it into one concern per commit," >&2
      echo "or, as the maintainer, push with CAN_LARGE_CHANGE=\"reason\"." >&2
      return 1
    fi
  elif [ "$n" -gt "$WARN_LINES" ]; then
    echo "guard: warning: $what changes $n lines; over $WARN_LINES is hard to review well" >&2
  fi
}

check() { # sha ref
  local tree; tree="$(git rev-parse "$1^{tree}")"
  local missing=()
  for t in gate browser; do passed_for "$t" "$tree" || missing+=("$t"); done
  case "$2" in refs/tags/v*) passed_for alpha "$tree" || missing+=(alpha) ;; esac
  if [ "${#missing[@]}" -gt 0 ]; then
    echo "BLOCKED: $2 ($(git rev-parse --short "$1")) has not passed locally: ${missing[*]}" >&2
    echo "Run scripts/test.sh full (and scripts/alpha.sh for a release tag) on this exact content." >&2
    return 1
  fi
}

case "${1:-}" in
  pre-push)
    zero=0000000000000000000000000000000000000000
    while read -r _lref lsha rref rsha; do
      [ "$lsha" = "$zero" ] && continue          # deleting a remote ref
      check "$lsha" "$rref"
      case "$rref" in refs/tags/*) continue ;; esac
      if [ "$rsha" = "$zero" ]; then range=("$lsha" --not --remotes); else range=("$rsha..$lsha"); fi
      for c in $(git rev-list --no-merges "${range[@]}"); do check_size "$c"; done
    done ;;
  head)
    if [ -n "$(git status --porcelain)" ]; then
      echo "BLOCKED: uncommitted changes. Commit them and run scripts/test.sh full first." >&2; exit 1
    fi
    check HEAD "refs/heads/$(git rev-parse --abbrev-ref HEAD)"
    GUARD_NO_OVERRIDE=1
    for c in $(git rev-list --no-merges HEAD --not --remotes); do check_size "$c"; done ;;
  *) echo "usage: scripts/guard.sh pre-push|head" >&2; exit 2 ;;
esac
echo "guard: passed locally"
