#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
# The UI builds every node with createElement/textContent. These APIs would bypass that (XSS) or
# run strings as code, so none may appear in ui/. Run by scripts/check.sh and by CI.
set -euo pipefail
cd "$(dirname "$0")/.."
banned=$(grep -nE '\.(inner|outer)HTML\b|insertAdjacentHTML|document\.write|\beval\(|new Function\b|setTimeout\(\s*["'\'']|setInterval\(\s*["'\'']|setAttribute\(\s*["'\'']style|\bsrcdoc\b|createContextualFragment' ui/*.js ui/lang/*.js || true)
if [ -n "$banned" ]; then printf 'unsafe DOM API in ui/:\n%s\n' "$banned"; exit 1; fi
echo "ui/: no HTML strings, no string code"
