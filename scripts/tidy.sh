#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
# Keeps the project tidy. Runs after every test run (scripts/test.sh); run it any time.
#
#   scripts/tidy.sh           remove junk and report anything unexpected
#   scripts/tidy.sh --quiet   only print when it removed or found something
#
# Removes only files git ignores and that are never needed: macOS .DS_Store and ._* files, Python
# caches, editor and patch leftovers, test temp folders older than a day, status logs older than
# 30 days. Never touches tracked files, build caches (target/, app/gen/) or anything it does not
# recognise; unknown untracked files are reported so a person decides.
set -euo pipefail
cd "$(dirname "$0")/.."
quiet=0; [ "${1:-}" = "--quiet" ] && quiet=1
removed=0

junk() { # find expression...
  while IFS= read -r -d '' f; do
    git ls-files --error-unmatch "$f" >/dev/null 2>&1 && continue   # tracked: never
    rm -rf "${f:?}"; removed=$((removed + 1))
  done < <(find . \( -path ./target -o -path ./.git -o -path ./app/gen -o -path '*/node_modules' -o -path ./.venv \
                     -o -path ./crates/core/fuzz/target \) -prune -o \( "$@" \) -print0)
}
junk -name .DS_Store -o -name '._*' -o -name '__pycache__' -o -name '*.pyc' -o -name '*.orig' -o -name '*.rej' \
     -o -name '*~' -o -name '*.swp' -o -name '.#*'

# test temp folders left behind by an interrupted run (older than a day)
while IFS= read -r -d '' d; do rm -rf "${d:?}"; removed=$((removed + 1)); done \
  < <(find "${TMPDIR:-/tmp}" /tmp -maxdepth 1 -name 'ctrlaltnotes-*' -user "$(id -u)" -mtime +1 -print0 2>/dev/null)
# old logs
[ -d .local/status/logs ] && find .local/status/logs -type f -mtime +30 -delete

[ "$removed" -gt 0 ] && echo "tidy: removed $removed temporary file(s)"
unknown="$(git status --porcelain --untracked-files=all | awk '/^\?\?/{print $2}' | grep -vE '^(docs/ideas/)' || true)"
if [ -n "$unknown" ] && [ "$quiet" = 0 ]; then
  printf 'tidy: untracked files (commit, ignore or delete them):\n%s\n' "$unknown"
fi
[ "$quiet" = 1 ] || echo "tidy: done"
