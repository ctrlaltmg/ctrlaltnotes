---
title: Building and running
description: Toolchains, commands and outputs for the tests, the Mac, Windows and Linux apps, the phone apps and signed releases.
order: 11
---
# Building and running

## Get the source

```bash
git clone https://github.com/ctrlaltmg/ctrlaltnotes.git
cd ctrlaltnotes
```

Requirements: [Rust](https://rustup.rs). The exact compiler version is pinned in `rust-toolchain.toml`; `rustup` installs it automatically the first time you run `cargo` in the folder. All commands below run in the repository root.

Prefer a ready-made build? Download a release and verify it as described in [Install and open](../guide/02-install-and-open.md).

## Release gate (before every commit and release)

```bash
./scripts/check.sh
```

See [Testing](12-testing.md#release-gate). CI runs the same checks.

## Tests

```bash
cargo test
```

Builds and tests `core`, `service` and `server` (the desktop shell is excluded from `default-members` on purpose). The first run downloads crates. This executes the RFC known-answer tests, the NFKC test against the **real** crypto crates.

Use `cargo test --release` to speed up Argon2.

## Test host

The browser suites run against the [test host](07-test-host.md) (never released): `cargo build --release -p ctrlaltnotes-test-host`, then see [Testing](12-testing.md).

## macOS app

```bash
xcode-select --install
cargo install tauri-cli --version "^2" --locked
cargo tauri build            # → target/release/bundle/macos and dmg
cargo tauri dev              # live development
```

Universal binary:

```bash
rustup target add aarch64-apple-darwin x86_64-apple-darwin
cargo tauri build --target universal-apple-darwin
```

Unsigned app: System Settings → Privacy & Security → **Open Anyway** after the first launch attempt, or `xattr -dr com.apple.quarantine /Applications/CtrlAltNotes.app` for an app you built or verified yourself.

## Windows app

Build on Windows (Tauri does not reliably cross-compile Windows installers from a Mac).

1. Visual Studio Build Tools with **Desktop development with C++**.
2. Rust (`x86_64-pc-windows-msvc`).
3. WebView2 is part of Windows 10/11; the installer bundles the bootstrapper. For a fully offline installer set `"webviewInstallMode": {"type": "offlineInstaller"}` (about +130 MB).

```powershell
cargo install tauri-cli --version 2.13.1 --locked
cargo tauri build --bundles nsis   # → target\release\bundle\nsis
```

A GitHub Actions `windows-latest` runner can run the same commands.

## Linux app

Build on Linux (x86_64 or aarch64). Tauri uses the system **WebKitGTK 4.1** webview, so the build needs its development headers.

Debian / Ubuntu 22.04+:

```bash
sudo apt install build-essential curl file pkg-config libssl-dev \
  libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev
```

Fedora:

```bash
sudo dnf install gcc pkgconf-pkg-config openssl-devel webkit2gtk4.1-devel gtk3-devel librsvg2-devel libxdo-devel
```

Arch:

```bash
sudo pacman -S --needed base-devel webkit2gtk-4.1 gtk3 librsvg xdotool openssl
```

Then:

```bash
cargo install tauri-cli --version "^2" --locked
cargo tauri build            # → target/release/bundle/deb, rpm and appimage
cargo tauri build --bundles appimage   # only the AppImage
```

The `.deb` and `.rpm` declare WebKitGTK 4.1 and GTK 3 as dependencies (`bundle.linux` in `tauri.conf.json`). The AppImage carries its own libraries. A GitHub Actions `ubuntu-22.04` runner can run the same commands after the `apt install` line.

The app sets `WEBKIT_DISABLE_DMABUF_RENDERER=1` at start (unless you set it yourself) because the DMA-BUF renderer leaves the window blank on many NVIDIA drivers. Start it with `WEBKIT_DISABLE_DMABUF_RENDERER=0` to opt back in.

## Phone apps (iOS and Android)

CI builds both on every pull request (`.github/workflows/mobile.yml`; download the APK or the simulator app from the run). To build locally:

* **Android:** Android Studio (SDK, NDK, JDK), then `export ANDROID_HOME=… NDK_HOME=…`, `rustup target add aarch64-linux-android`, `cargo install tauri-cli --version 2.12.4 --locked`, `scripts/mobile-project.sh android`, then `cd app && cargo tauri android dev` (emulator or phone) or `cargo tauri android build --debug --apk`.
* **iOS:** Xcode and `brew install xcodegen`, `rustup target add aarch64-apple-ios-sim aarch64-apple-ios`, `scripts/mobile-project.sh ios`, then `cd app && cargo tauri ios dev` (simulator). A real iPhone needs an Apple developer team.

`scripts/mobile-project.sh` regenerates `app/gen/android` or `app/gen/apple` and applies the security settings; run it again after a Tauri upgrade. The generated folders are not committed.

## Installers (macOS disk image, Windows setup)

Both are set in `app/tauri.conf.json` (`bundle > macOS > dmg`, `bundle > windows > nsis`) with their files in `app/installer/`:

* **macOS `.dmg`**: a 660 × 400 window with the app on the left, an arrow, and the Applications folder on the right (drag to install). The background is a Retina TIFF (1x and 2x). Finder applies the layout through AppleScript while the image is built; Tauri skips that step when `CI=true`, so the release sets `TAURI_BUNDLER_DMG_IGNORE_CI`. Building it locally may ask once to let your terminal control Finder. No license click-through when the disk image opens.
* **Windows setup (NSIS)**: installs **for the current user** (no administrator prompt, into `%LOCALAPPDATA%\CtrlAltNotes`), asks for the language first (English, Português, Español, Français, Deutsch, the app's languages), shows the license (AGPL-3.0-only, set only for Windows in `app/tauri.windows.conf.json`), then the folder. The app always goes into the Start menu; the Finish page offers a desktop shortcut (not ticked) and to open the app (ticked). Uninstall (Settings → Apps) removes the app, its shortcuts and registry entries and keeps your notes, unless you tick "Also delete my notes on this computer (cannot be undone)", which deletes the vault folder in `%APPDATA%\app.ctrlaltnotes.desktop` and the WebView data. Header and sidebar images, icons and `installer/nsis/hooks.nsh` (header image on the right, desktop shortcut not ticked) complete it.
* **Metadata**: publisher `CtrlAltNotes` (Windows' Apps list and the app's file properties), copyright `Copyright © 2026 CtrlAltNotes contributors` (installer footer, file properties, macOS Get Info), homepage `https://ctrlaltnotes.com` (links in Windows' Apps list), license `AGPL-3.0-only`.

The Windows installer's texts (`app/installer/nsis/<Language>.nsh`) are Tauri's own with the delete-data line reworded. A custom text file replaces Tauri's for that language, so it must come from the Tauri CLI version the release uses; `release.yml` installs an exact version and `scripts/check.sh` fails if the files come from another. To move to a new Tauri CLI: change the version in `release.yml` (step "Tauri CLI"), then

```bash
cargo install tauri-cli --version <version> --locked
python3 scripts/nsis-languages.py <version>
```

and check the installer on Windows.

To check on a Mac that the Windows installer still compiles (texts, images, hooks; it does not run it): `brew install makensis`, put any file at `target/x86_64-pc-windows-msvc/release/ctrlaltnotes-desktop.exe`, then in `app/` run `LC_ALL=en_US.UTF-8 cargo tauri bundle --bundles nsis --target x86_64-pc-windows-msvc` (without a UTF-8 locale makensis crashes on macOS). The setup it makes contains that placeholder, so never ship it.

## Regenerating assets

```bash
python3 brand/make_brand.py          # app icons and logos (needs rsvg-convert, Pillow, fontTools)
python3 brand/make_installer_art.py  # DMG background, Windows installer images (rsvg-convert, Pillow; macOS for the DMG TIFF)
```

## How dependencies are chosen and tracked

* **Chosen**: only when the standard library or existing code can't reasonably do the job. A new
  dependency must be widely used, maintained, under a license on the `deny.toml` allow list, and
  its pull request must say why it is needed. Cryptography comes only from the audited RustCrypto
  crates. The UI has **no** third-party JavaScript.
* **Obtained**: from crates.io only (`deny.toml`, `[sources]`), with exact versions and checksums in
  `Cargo.lock`; every build uses `--locked`. GitHub Actions are pinned to full commit hashes. The
  website's Python tools are pinned in `requirements.txt`.
* **Tracked**: Dependabot opens weekly update pull requests (crypto crates are bumped by hand, see
  below); `cargo audit`, `cargo deny` and OSV-Scanner check every change against the RustSec and
  OSV databases; every release ships a CycloneDX SBOM. See the scanning policy in
  [`SECURITY.md`](https://github.com/ctrlaltmg/ctrlaltnotes/blob/main/SECURITY.md#dependency-and-code-scanning-policy).

## Dependency pins

`argon2 = 0.5.3`, `chacha20poly1305 = 0.10.1`, `hkdf = 0.12`, `sha2 = 0.10`, `getrandom = 0.2`, `base64 = 0.22`. Do not bump the first two to their 0.6 / 0.11 lines without porting `crates/core/src/crypto.rs`.

## Signed releases (no security warning on install)

The release workflow signs when the repository is set up for it, and stays unsigned otherwise. The keys are secrets of the GitHub environment **`release`**, which can require an approval for each release; they are never on a laptop.

**macOS (Developer ID + notarization).** Needs the Apple Developer Program (99 USD a year).
1. In the Apple Developer site, create a **Developer ID Application** certificate; export it from Keychain Access as a `.p12` with a password.
2. In App Store Connect → Users and Access → Integrations, create an **API key** with the Developer role; download the `.p8` once.
3. Secrets of the `release` environment: `APPLE_CERTIFICATE` (the `.p12`, base64), `APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY` (`Developer ID Application: Name (TEAMID)`), `APPLE_API_ISSUER`, `APPLE_API_KEY` (the key id), `APPLE_API_KEY_P8` (the `.p8` text).
4. Repository variable `APPLE_TEAM_ID`. The workflow then signs with the hardened runtime, notarizes, staples, and checks the result with `codesign`, `spctl` (Gatekeeper's verdict) and `stapler`.

**Windows (SignPath Foundation, free for open source).**
1. Apply at signpath.org for the project; once accepted, create a project with two artifact configurations, `app-exe` (a single `.exe`) and `installer` (a single `.exe`), and a signing policy. Link it to this GitHub repository (the connector checks each file was built by this repository's workflow).
2. Secret `SIGNPATH_API_TOKEN` (`release` environment); repository variables `SIGNPATH_ORGANIZATION_ID`, `SIGNPATH_PROJECT_SLUG`, `SIGNPATH_POLICY_SLUG`.
3. The workflow signs the app, builds the installer around the signed app, signs the installer, and refuses any file that comes back without a valid signature. SmartScreen builds reputation per certificate, so the first releases may still show "not commonly downloaded" for a few days.

**Linux.** `.deb`, `.rpm` and `.AppImage` install without a signature warning; the checksums and build attestations let anyone verify them.

**Android (the project's own key).** Android installs only signed apps, and every update must be signed by the **same key**: a lost key means users must uninstall (losing their notes on the phone) to get updates. So the key is created once, on a trusted machine, and backed up offline (a password manager or an encrypted USB drive).
1. Create the key (JDK `keytool`, e.g. the one inside Android Studio; it asks for a password; use a long random one):
   ```bash
   keytool -genkeypair -keystore ctrlaltnotes-release.p12 -storetype PKCS12 -alias ctrlaltnotes -keyalg EC -groupname secp256r1 -sigalg SHA256withECDSA -validity 10000 -dname "CN=CtrlAltNotes"
   ```
2. Secrets of the `release` environment: `ANDROID_KEYSTORE_B64` (`base64 -i ctrlaltnotes-release.p12 | gh secret set ANDROID_KEYSTORE_B64 --env release`) and `ANDROID_KEYSTORE_PASSWORD`. Repository variable `ANDROID_KEY_ALIAS` = `ctrlaltnotes`.
3. The release then builds one `.apk` for phones, tablets, foldables and Chromebooks (arm64, armv7, x86_64), checks its signature with `apksigner`, and prints the certificate's SHA-256 in the release notes so anyone can check updates come from the same key. The key file only exists on the runner for the build, with owner-only permissions, and is deleted after.

An APK from a website always asks the user once to allow installs from that app (their browser or file manager), whoever signed it; only Google Play avoids that (25 USD once, plus Google's identity checks).

**iPhone and iPad (TestFlight).** Apple only installs apps from the App Store or TestFlight, so there is no iOS file in the release. With the Apple Developer Program set up as for macOS:
1. In the Apple Developer site, register the App ID `app.ctrlaltnotes` (explicit, no extra capabilities). In App Store Connect, create the app with that bundle id, and a TestFlight group with a public link.
2. The API key from the macOS steps needs the **App Manager** role (or create a second key with it). For iPhone only, without the Mac signing, the secrets `APPLE_API_ISSUER`, `APPLE_API_KEY` and `APPLE_API_KEY_P8` and the variable `APPLE_TEAM_ID` are enough.
3. Repository variable `IOS_TESTFLIGHT` = `true`. Each release then builds for iPhone and iPad, lets Xcode sign it with the API key (no certificate is stored), and uploads it to TestFlight. The project already has what the upload checks: the Face ID reason, a privacy manifest (no tracking, no data collected; file timestamps for the app's own files and files the user picked) and a whole-number build number. On the first upload, App Store Connect asks about **encryption export compliance** (the app uses standard encryption to protect the user's own data); that answer is a legal declaration for the account holder. After Apple's beta review, testers install it through the TestFlight app with the public link.

## Releases

Releases are built only by `.github/workflows/release.yml`, never on a laptop:

1. Update the version in every `Cargo.toml` and in `app/tauri.conf.json`, raise `versionCode` in `app/tauri.android.conf.json` and `bundleVersion` in `app/tauri.ios.conf.json` by one, to the same number (Android refuses an update with the same or a lower number; TestFlight refuses a build number it has seen; `scripts/mobile-harden.py` fails if the two differ), and add the changelog entry. Run `./scripts/check.sh`.
2. Commit, then create a **signed** tag and push it: `git tag -s v0.1.0-alpha.1 -m "v0.1.0-alpha.1"`, then `git push origin v0.1.0-alpha.1`.
3. The workflow:
   * runs the tests on macOS, Windows and Linux;
   * builds the macOS universal `.dmg`, the Windows NSIS installer, the Linux `.deb`, `.rpm` and AppImage, and the Android `.apk` (when its key is set up);
   * uploads the iPhone and iPad build to TestFlight (when `IOS_TESTFLIGHT` is set);
   * writes `SHA256SUMS` and a CycloneDX SBOM;
   * creates a build-provenance attestation for every file;
   * opens a **draft pre-release**.
4. Review the draft (files, notes), then publish it.

The Windows build produces only the NSIS installer: the MSI format can't carry a pre-release version such as `-alpha.1`. Until macOS and Windows signing is set up (above), users verify downloads with `gh attestation verify` or `SHA256SUMS`.
