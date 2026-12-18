#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
# Checks (and with --install, installs) everything needed to build and test every platform locally.
#
#   scripts/bootstrap.sh            report what is present and what is missing; changes nothing
#   scripts/bootstrap.sh --install  install what is missing (asks nothing; read the list first)
#
# Installs only from the official sources: rustup, crates.io with --locked, Homebrew, npm with
# the lockfile and no install scripts, pip with hashes. Xcode and Android Studio are not
# installed by this script (sign-in and licenses are yours to accept).
set -euo pipefail
cd "$(dirname "$0")/.."

install=0; [ "${1:-}" = "--install" ] && install=1
missing=0
have() { command -v "$1" >/dev/null 2>&1; }
# the newest Python 3.10+ on PATH (macOS's own /usr/bin/python3 is older)
PY3=""
for c in python3.14 python3.13 python3.12 python3.11 python3.10 python3; do
  if have "$c" && "$c" -c 'import sys; assert sys.version_info >= (3, 10)' 2>/dev/null; then PY3="$(command -v "$c")"; break; fi
done
row() { printf '%-4s %-22s %s\n' "$1" "$2" "$3"; }
need() { # name, check command, install command, note
  if eval "$2" >/dev/null 2>&1; then row ok "$1" ""
  elif [ "$install" = 1 ] && [ -n "$3" ]; then row ...  "$1" "installing: $3"; eval "$3"
  else row MISS "$1" "${4:-$3}"; missing=1; fi
}

echo "== Core (every platform)"
need "rustup"        "have rustup"         ""  "https://rustup.rs"
need "pinned Rust"   "rustup run \"$(sed -n 's/^channel = \"\(.*\)\"/\1/p' rust-toolchain.toml)\" rustc --version" \
                     "rustup show active-toolchain"
need "cargo-audit"   "have cargo-audit"    "cargo install cargo-audit --locked"
need "cargo-deny"    "have cargo-deny"     "cargo install cargo-deny --locked"
need "cargo-mutants" "have cargo-mutants"  "cargo install cargo-mutants --locked"
need "tauri-cli 2.13.1" "cargo tauri --version | grep -q 2.13.1" "cargo install tauri-cli --version 2.13.1 --locked"
need "node (LTS)"    "have node"           ""  "https://nodejs.org (LTS) or: brew install node"
need "python 3.10+"  "test -n \"$PY3\"" "$(have brew && echo 'brew install python')" "https://python.org"
need "gitleaks"      "have gitleaks"       "$(have brew && echo 'brew install gitleaks')" "https://github.com/gitleaks/gitleaks"
need "UI type checker" "test -x tools/ui-check/node_modules/.bin/tsc" \
                     "npm ci --prefix tools/ui-check --ignore-scripts --no-audit --no-fund"
need "Playwright venv" "test -x .venv/bin/python && .venv/bin/python -c 'import playwright'" \
                     "$PY3 -m venv .venv && .venv/bin/pip install --require-hashes --no-deps -r tests/requirements.txt && .venv/bin/python -m playwright install chromium"

if [ "$(uname)" = Darwin ]; then
  echo; echo "== Apple (iPhone, iPad, Mac)"
  need "Xcode"        "xcodebuild -version"  ""  "install Xcode from the App Store, then: sudo xcodebuild -license accept"
  need "iOS simulator" "xcrun simctl list runtimes | grep -q iOS" "" "Xcode > Settings > Components > iOS"
  need "xcodegen"     "have xcodegen"  "brew install xcodegen"
  need "Rust iOS targets" "rustup target list --installed | grep -q aarch64-apple-ios-sim" \
                      "rustup target add aarch64-apple-ios aarch64-apple-ios-sim"
  need "Rust macOS Intel" "rustup target list --installed | grep -q x86_64-apple-darwin" \
                      "rustup target add x86_64-apple-darwin"
fi

echo; echo "== Android"
need "Android SDK"  "test -d \"\${ANDROID_HOME:-\$HOME/Library/Android/sdk}\"" "" "Android Studio, then SDK Platform + NDK; export ANDROID_HOME and NDK_HOME"
need "Android NDK"  "test -n \"\${NDK_HOME:-}\" && test -d \"\$NDK_HOME\"" "" "export NDK_HOME=\$ANDROID_HOME/ndk/<version>"
need "Java 17+"     "java -version" "" "the JDK bundled with Android Studio: export JAVA_HOME"
need "Rust Android targets" "rustup target list --installed | grep -q aarch64-linux-android" \
                    "rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android i686-linux-android"

echo; echo "== Linux and Windows builds (scripts/test.sh linux|windows)"
need "container runtime" "docker info" "" "Docker Desktop, OrbStack or Colima (Linux x86_64 builds in a container)"
need "osv-scanner"  "have osv-scanner" "$(have brew && echo 'brew install osv-scanner')" "https://osv.dev (Python and npm lockfiles)"
need "trivy"        "have trivy" "$(have brew && echo 'brew install trivy')" "https://trivy.dev (scans the Linux build image)"
need "Windows VM"   "ssh -o BatchMode=yes -o ConnectTimeout=4 \"\${CAN_WIN:-ctrlaltnotes-win}\" exit" "" \
                    "UTM + Windows 11 ARM, then scripts/platforms/windows.sh key (docs/technical/24-development.md)"

echo; echo "== Git hooks (fast tier before commit; push only what passed scripts/test.sh full)"
need "hooks enabled" "test \"\$(git config core.hooksPath)\" = .githooks" "git config core.hooksPath .githooks"

if [ "$(uname)" = Linux ]; then
  echo; echo "Linux also needs WebKitGTK: see docs/technical/11-building.md"
fi
echo
if [ "$missing" = 1 ]; then echo "Some tools are missing (MISS). Rerun with --install for the ones it can install."; exit 1; fi
echo "Everything is in place. Next: scripts/test.sh fast"
