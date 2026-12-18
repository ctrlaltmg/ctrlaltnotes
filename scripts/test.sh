#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
# One entry point for every check, run locally before anything reaches GitHub. Each tier records its
# result in .local/status/ (scripts/status.sh) for the push guard and the alpha gate.
#
#   scripts/test.sh fast     ~35 s: format, lint, every Rust test (debug), UI safety, types, strings.
#                            The pre-commit hook runs this.
#   scripts/test.sh browser  the five browser suites, in parallel, against a release test host.
#   scripts/test.sh gate     the release gate (scripts/check.sh: release tests, audit, deny, secrets).
#   scripts/test.sh full     gate, then browser. Required before a push (scripts/guard.sh checks it).
#   scripts/test.sh ios      iPhone/iPad simulator app            (Mac)
#   scripts/test.sh android  Android APK                          (needs ANDROID_HOME, NDK_HOME, JAVA_HOME)
#   scripts/test.sh mobile   ios and android
#   scripts/test.sh macos    the Mac app bundle and disk image, unsigned (Mac)
#   scripts/test.sh linux    Linux x86_64 in a container: tests, browser suites, deb/rpm/AppImage
#   scripts/test.sh windows  the Windows VM: tests, browser suites, the NSIS installer
#   scripts/alpha.sh         every tier above plus the device checklist, before an alpha.
#
# Python with Playwright: $PYTHON, else .venv/bin/python (scripts/bootstrap.sh makes it).
set -euo pipefail
cd "$(dirname "$0")/.."
# shellcheck source=scripts/status.sh
. scripts/status.sh
# shellcheck source=scripts/resources.sh
. scripts/resources.sh

tier="${1:-fast}"
PY="${PYTHON:-.venv/bin/python}"
step() { printf '\n== %s\n' "$1"; }

fast() {
  step "rustfmt"
  cargo fmt --all -- --check
  step "clippy (warnings are errors)"
  cargo clippy --workspace --all-targets --locked -q -- -D warnings
  step "unit and integration tests (debug build, optimised dependencies)"
  cargo test --workspace --exclude ctrlaltnotes-desktop --exclude tauri-plugin-can-files --locked -q
  step "UI safety, syntax, types, strings"
  ./scripts/ui-safety.sh
  for f in ui/*.js ui/lang/*.js; do node --check "$f"; done
  if [ ! -x tools/ui-check/node_modules/.bin/tsc ]; then
    npm ci --prefix tools/ui-check --ignore-scripts --no-audit --no-fund >/dev/null
  fi
  tools/ui-check/node_modules/.bin/tsc -p tools/ui-check/tsconfig.json
  py3 scripts/ui-strings.py --check
  echo "fast checks passed"
}

browser() {
  [ -x "$PY" ] || { echo "no Python with Playwright at $PY: run scripts/bootstrap.sh or set PYTHON" >&2; return 1; }
  step "test host (release)"
  cargo build -q --release --locked -p ctrlaltnotes-test-host
  local host="${CARGO_TARGET_DIR:-target}/release/ctrlaltnotes-test-host" logs
  logs="$(mktemp -d)"
  step "browser suites, in parallel (each has its own vault, port and browser)"
  local pids=() names=(e2e_ui e2e_phone import_formats md_features md_robustness) start=$SECONDS
  for t in "${names[@]}"; do
    case "$t" in md_*) "$PY" "tests/$t.py" > "$logs/$t.log" 2>&1 & ;;
                 *)    "$PY" "tests/$t.py" "$host" > "$logs/$t.log" 2>&1 & ;; esac
    pids+=($!)
  done
  local failed=0 i counts=""
  for i in "${!names[@]}"; do
    if wait "${pids[$i]}"; then
      printf 'ok   %-15s %s\n' "${names[$i]}" "$(tail -1 "$logs/${names[$i]}.log")"
      counts="$counts $(grep -Eo '^[0-9]+' <(tail -1 "$logs/${names[$i]}.log") || true)"
    else
      printf 'FAIL %s\n' "${names[$i]}"; tail -30 "$logs/${names[$i]}.log" | sed 's/^/     /'; failed=1
    fi
  done
  rm -rf "${logs:?}"
  echo "browser suites in $((SECONDS - start))s, checks per suite:$counts"
  return "$failed"
}

ios() {
  [ "$(uname)" = Darwin ] || { echo "the iPhone build needs a Mac" >&2; return 1; }
  [ -d app/gen/apple ] || ./scripts/mobile-project.sh ios
  (cd app && cargo tauri ios build --debug --target aarch64-sim)
  echo "iOS simulator app: app/gen/apple/build/arm64-sim/CtrlAltNotes.app"
}

android() {
  : "${ANDROID_HOME:?set ANDROID_HOME}" "${NDK_HOME:?set NDK_HOME}" "${JAVA_HOME:?set JAVA_HOME}"
  [ -d app/gen/android ] || ./scripts/mobile-project.sh android
  (cd app && cargo tauri android build --debug --apk --target aarch64)
  echo "Android APK: app/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk"
}

# Mutation testing of the core (crypto, vault, sync, import). "mutants" checks only the lines changed
# since origin/main and fails if a change there survives the tests (the review signal, minutes);
# "mutants-all" checks the whole crate (weekly, hours). Reports in .local/mutants.
mutants() {
  command -v cargo-mutants >/dev/null || { echo "cargo-mutants missing: cargo install cargo-mutants --locked" >&2; return 1; }
  local diff; diff="$(mktemp)"
  git fetch -q https://github.com/ctrlaltmg/ctrlaltnotes.git main 2>/dev/null || true
  git diff "$(git merge-base HEAD FETCH_HEAD 2>/dev/null || echo HEAD)" -- crates/core/src > "$diff"
  if [ ! -s "$diff" ]; then echo "no changes to crates/core/src since main: nothing to mutate"; return 0; fi
  cargo mutants -p ctrlaltnotes-core --in-diff "$diff" --output .local/mutants --jobs 2
}
mutants_all() {
  command -v cargo-mutants >/dev/null || { echo "cargo-mutants missing: cargo install cargo-mutants --locked" >&2; return 1; }
  cargo mutants -p ctrlaltnotes-core --output .local/mutants --jobs 2 \
    || { echo "surviving mutants: .local/mutants/mutants.out/missed.txt"; return 1; }
}
macos() {
  [ "$(uname)" = Darwin ] || { echo "the Mac build needs a Mac" >&2; return 1; }
  (cd app && cargo tauri build --bundles app,dmg)
  mkdir -p .local/artifacts/macos
  find target/release/bundle -maxdepth 2 \( -name '*.dmg' -o -name '*.app' \) -exec cp -R {} .local/artifacts/macos/ \;
  echo "Mac app and disk image (unsigned) in .local/artifacts/macos"
}

# temporary files of this run (test vaults, browser profiles) go in one folder outside the project,
# removed afterwards
ORIG_TMPDIR="${TMPDIR:-/tmp}"; TMPDIR="${ORIG_TMPDIR}"; TMPDIR="$(mktemp -d "${TMPDIR%/}/ctrlaltnotes-$tier.XXXXXX")"; export TMPDIR
case "$tier" in fast|browser|gate|full|ios|android|mobile|macos|linux|windows|mutants|mutants-all) prepare_for "$tier" ;; esac
set +e
case "$tier" in
  fast)    run_recorded fast fast ;;
  browser) run_recorded browser browser ;;
  gate)    run_recorded gate ./scripts/check.sh ;;
  full)    run_recorded gate ./scripts/check.sh && run_recorded browser browser ;;
  ios)     run_recorded ios ios ;;
  android) run_recorded android android ;;
  mobile)  run_recorded ios ios && run_recorded android android ;;
  macos)   run_recorded macos macos ;;
  mutants) run_recorded mutants mutants ;;
  mutants-all) run_recorded mutants-all mutants_all ;;
  linux)   run_recorded linux ./scripts/platforms/linux.sh ;;
  windows) run_recorded windows ./scripts/platforms/windows.sh run ;;
  *) echo "usage: scripts/test.sh fast|browser|gate|full|ios|android|mobile|macos|linux|windows|mutants|mutants-all" >&2; exit 2 ;;
esac
rc=$?
finish_for "$tier"
rm -rf "${TMPDIR:?}"; export TMPDIR="$ORIG_TMPDIR"
./scripts/tidy.sh --quiet || true
[ -x .local/after-test ] && .local/after-test >/dev/null 2>&1 || true
[ "$rc" = 0 ] && printf '\n%s: all passed.\n' "$tier"
exit "$rc"
