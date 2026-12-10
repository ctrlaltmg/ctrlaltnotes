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
cargo install tauri-cli --version "^2" --locked
cargo tauri build            # → target\release\bundle\nsis and msi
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

## Regenerating assets

```bash
python3 brand/make_brand.py          # app icons and logos (needs rsvg-convert, Pillow, fontTools)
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

**Phones.** Apps installed from the App Store, TestFlight or Google Play show no warning; that needs an Apple Developer Program membership and a Google Play developer account (25 USD once), and the store signing keys. An APK installed from a website always asks the user to allow installs from that source, whoever signed it.

## Releases

Releases are built only by `.github/workflows/release.yml`, never on a laptop:

1. Update the version in every `Cargo.toml` and in `app/tauri.conf.json`, and add the changelog entry. Run `./scripts/check.sh`.
2. Commit, then create a **signed** tag and push it: `git tag -s v0.1.0-alpha.1 -m "v0.1.0-alpha.1"`, then `git push origin v0.1.0-alpha.1`.
3. The workflow:
   * runs the tests on macOS, Windows and Linux;
   * builds the macOS universal `.dmg`, the Windows NSIS installer, the Linux `.deb`, `.rpm` and AppImage, and the web binaries;
   * writes `SHA256SUMS` and a CycloneDX SBOM;
   * creates a build-provenance attestation for every file;
   * opens a **draft pre-release**.
4. Review the draft (files, notes), then publish it.

The Windows build produces only the NSIS installer: the MSI format can't carry a pre-release version such as `-alpha.1`. Code signing (Apple Developer ID with notarization, Windows Authenticode) is not set up yet; until it is, users verify downloads with `gh attestation verify` or `SHA256SUMS`.
