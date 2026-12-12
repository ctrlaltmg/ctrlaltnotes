#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
# Create the iOS or Android project for the app (app/gen/apple, app/gen/android) with Tauri's
# own generator, then apply the app's security settings to it and check each one is there.
# The generated projects are not kept in the repository: this script is the reviewed recipe.
#   scripts/mobile-project.sh android   (needs the Android SDK and NDK: ANDROID_HOME, NDK_HOME)
#   scripts/mobile-project.sh ios       (needs Xcode and xcodegen)
set -euo pipefail
platform="${1:?usage: mobile-project.sh android|ios}"
cd "$(dirname "$0")/../app"
case "$platform" in
  android | ios) ;;
  *) echo "unknown platform: $platform" >&2; exit 2 ;;
esac
cargo tauri "$platform" init --ci
# The generator fills the project with Tauri's own logo. Put the app's icon in its place: on
# Android an adaptive icon (the page on the brand green, so any launcher shape looks right).
icons="$(mktemp -d)"
trap 'rm -rf "${icons:?}"' EXIT
cargo tauri icon icons/mobile-icons.json --output "$icons" > /dev/null
case "$platform" in
  android)
    res=gen/android/app/src/main/res
    cp -R "$icons"/android/. "$res"/
    test -f "$res/mipmap-anydpi-v26/ic_launcher.xml"
    grep -q '#2F5D50' "$res/values/ic_launcher_background.xml"
    ;;
  ios)
    set=gen/apple/Assets.xcassets/AppIcon.appiconset
    test -d "$set"
    cp "$icons"/ios/*.png "$set"/
    ;;
esac
python3 ../scripts/mobile-harden.py "$platform" gen
