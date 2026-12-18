#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
# Release gate: run before every commit and every build you ship. CI runs the same steps.
# Fails on: formatting drift, any clippy warning, any failing test, any known vulnerability
# in any lockfile, a dependency license that is not AGPL-compatible, a committed secret, a JavaScript
# syntax error in ui/.
set -euo pipefail
cd "$(dirname "$0")/.."

step() { printf '\n== %s\n' "$1"; }

step "rustfmt"
cargo fmt --all -- --check
cargo fmt --manifest-path crates/core/fuzz/Cargo.toml -- --check   # fuzz targets (own workspace)

step "clippy (all crates, all targets, warnings are errors)"
cargo clippy --workspace --all-targets --locked -- -D warnings

step "tests (release: real Argon2 cost)"
cargo test --workspace --exclude ctrlaltnotes-desktop --exclude tauri-plugin-can-files --release --locked

step "dependency advisories (RustSec)"
if command -v cargo-audit >/dev/null 2>&1; then
  cargo audit
else
  echo "cargo-audit missing: cargo install cargo-audit --locked" >&2
  exit 1
fi

step "dependency policy: licenses, sources, bans (cargo-deny)"
if command -v cargo-deny >/dev/null 2>&1; then
  cargo deny --locked check licenses bans sources advisories
else
  echo "cargo-deny missing: cargo install cargo-deny --locked" >&2
  exit 1
fi

step "advisories in the other lockfiles: Python tests, npm tools, fuzzing (OSV)"
# cargo audit covers Cargo.lock; OSV (Google's open vulnerability database) covers the rest
if command -v osv-scanner >/dev/null 2>&1; then
  osv-scanner scan source --lockfile tests/requirements.txt --lockfile tools/ui-check/package-lock.json \
    --lockfile crates/core/fuzz/Cargo.lock
else
  npm audit --prefix tools/ui-check --audit-level=low
  echo "osv-scanner missing (Python lockfile not scanned): brew install osv-scanner" >&2
  [ "${CI:-}" = true ] || exit 1
fi

step "secrets in the working tree (gitleaks)"
if command -v gitleaks >/dev/null 2>&1; then
  gitleaks dir . --no-banner --redact --exit-code 1 >/dev/null
  if [ -d .git ]; then gitleaks git . --no-banner --redact --exit-code 1 >/dev/null; fi
else
  echo "gitleaks missing: brew install gitleaks (or see https://github.com/gitleaks/gitleaks)" >&2
  exit 1
fi

step "License and copyright line in every source file"
missing=$(git ls-files '*.rs' '*.js' '*.py' '*.sh' '*.css' '*.html' | while read -r f; do
  head -6 "$f" | grep -q 'SPDX-License-Identifier: AGPL-3.0-only' && head -6 "$f" | grep -q 'SPDX-FileCopyrightText: ' || echo "$f"
done)
if [ -n "$missing" ]; then printf 'missing SPDX lines:\n%s\n' "$missing"; exit 1; fi

step "UI never builds HTML from strings or runs strings as code"
./scripts/ui-safety.sh

step "UI JavaScript syntax"
for f in ui/*.js ui/lang/*.js; do node --check "$f"; done

step "UI types and imports (TypeScript checker over the plain JavaScript; nothing is built)"
# Only TypeScript itself (no dependencies), installed from the lockfile with its hash, no install scripts.
if [ ! -x tools/ui-check/node_modules/.bin/tsc ]; then
  npm ci --prefix tools/ui-check --ignore-scripts --no-audit --no-fund >/dev/null
fi
tools/ui-check/node_modules/.bin/tsc -p tools/ui-check/tsconfig.json

step "Interface text: every string goes through tr() and is in the translation template"
python3 scripts/ui-strings.py --check

step "Windows installer texts come from the Tauri CLI the release uses"
cli=$(sed -n 's/.*cargo install tauri-cli --version "\([0-9][^"]*\)" --locked.*/\1/p' .github/workflows/release.yml | head -1)
for f in app/installer/nsis/*.nsh; do
  [ "$(basename "$f")" = hooks.nsh ] && continue
  head -1 "$f" | grep -q "from tauri-cli $cli " || { echo "$f is not from tauri-cli $cli: python3 scripts/nsis-languages.py $cli" >&2; exit 1; }
done

printf '\nAll checks passed.\n'
