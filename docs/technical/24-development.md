---
title: Development setup
description: How CtrlAltNotes is built and tested locally on every platform before anything reaches GitHub, and how to reuse the setup.
order: 24
---
# Development setup

**Rule: everything passes on your machine first. CI confirms; it never discovers.** A push that fails
CI means a local check is missing, and the fix is to add that check here.

## One-time setup

```bash
scripts/bootstrap.sh            # reports what is missing; changes nothing
scripts/bootstrap.sh --install  # installs what it can (Rust targets, cargo tools, venv, hooks)
```

| Need | For | Installed by |
|---|---|---|
| Rust (exact version in `rust-toolchain.toml`) | everything | rustup, automatically |
| `cargo-audit`, `cargo-deny`, `gitleaks` | the release gate | bootstrap |
| `tauri-cli` (version pinned in CI) | apps | bootstrap |
| Node LTS | UI type check (`tools/ui-check`, TypeScript from its lockfile) | you; bootstrap installs TypeScript |
| Python 3.10+ and `.venv` with Playwright | browser suites | bootstrap (hash-pinned `tests/requirements.txt`) |
| Xcode, iOS simulator runtime, `xcodegen` | iPhone, iPad, Mac | you (App Store), bootstrap (`xcodegen`, Rust targets) |
| Android Studio (SDK, NDK, JDK 17+) | Android | you; set `ANDROID_HOME`, `NDK_HOME`, `JAVA_HOME` |
| WebKitGTK packages | Linux desktop | see [Building](11-building.md) |

Git hooks: `git config core.hooksPath .githooks` (bootstrap does it). Before a commit they run the
fast tier, and before a push the full tier.

## Test tiers

The tiers follow the usual test pyramid: many small, hermetic tests that run in seconds; fewer
end-to-end tests against the real binary; manual device checks only for what automation cannot see.
Every tier records its result for the exact content it tested (`.local/status/`, git-ignored), which
the push guard and the alpha gate read.

| Command | Runs | Time (M4, warm) | When |
|---|---|---|---|
| `scripts/test.sh fast` | rustfmt, clippy, every Rust test (debug, optimised dependencies), UI safety, syntax, types, strings | ~35 s | while working; pre-commit hook |
| `scripts/test.sh browser` | the five Playwright suites **in parallel**, each with its own vault, port and browser | ~95 s (134 s in sequence) | after UI changes |
| `scripts/test.sh gate` | `scripts/check.sh`: release tests, audit, deny, gitleaks, licence lines | a few minutes | before a push |
| `scripts/test.sh full` | gate, then browser | | **required before every push** |
| `scripts/test.sh ios` / `android` / `mobile` | iPhone/iPad simulator app, Android APK | minutes | phone or tablet changes |
| `scripts/test.sh macos` | Mac app and disk image (unsigned) into `.local/artifacts/macos` | minutes | before an alpha |
| `scripts/test.sh linux` | Linux x86_64 in a container: fast checks, browser suites, deb, rpm and AppImage | ~20 min first run (image), then incremental | before an alpha |
| `scripts/test.sh windows` | the Windows VM: fast checks, browser suites, NSIS installer | first run long, then incremental | before an alpha |
| `scripts/test.sh mutants` | mutation testing of the `crates/core` lines changed since `main`: every deliberate bug must make a test fail | minutes | after changing crypto, vault, sync or import code |
| `scripts/test.sh mutants-all` | mutation testing of all of `crates/core` | hours | weekly |
| `scripts/alpha.sh` | every tier above that has not yet passed for this content, then the device checklist | | **required before every v\* tag** |

## Every platform on one Mac

| Platform | Where it runs | What you install |
|---|---|---|
| macOS | the Mac itself | Xcode (already needed for iOS) |
| iPhone, iPad | iOS simulators | Xcode's iOS platform |
| Android | Android emulator | Android Studio |
| Linux x86_64 | a container (`scripts/platforms/linux.Dockerfile`, Ubuntu 22.04 like CI, x86_64 through Rosetta) | Docker Desktop, OrbStack or Colima |
| Windows x64 | a Windows 11 VM reached over SSH (`scripts/platforms/windows.sh`) | UTM (free), Parallels or VMware Fusion, and Windows 11 on ARM |

The container and the VM receive only the files git would commit (`git ls-files -co
--exclude-standard`: never vaults, keys or other ignored files), and only the built packages come
back, into `.local/artifacts/`. The Linux image starts from the Docker Official Ubuntu image pinned by
digest, applies every Ubuntu security update, checks every other download by SHA-256 or hash, and
the tier fails if [Trivy](https://trivy.dev) finds a high or critical vulnerability that has a fix.

**Windows VM, once** (UTM; Parallels or VMware work the same way):
1. Download the Windows 11 **Arm64** ISO from Microsoft's own page ("Download Windows 11 for Arm-based PCs").
2. In UTM: Create a New Virtual Machine, choose Virtualize, then Windows. Tick "Install drivers and SPICE
   tools", pick the ISO, give it 8 GB memory and 4 cores, an 80 GB disk, and name it `ctrlaltnotes-win`.
   Keep the network on Shared (private to this Mac).
3. Install Windows with a **local account** (no Microsoft account needed for a build machine). When it
   has started, run the SPICE guest tools installer from the CD drive, so networking and the display work.
4. On the Mac: `scripts/platforms/windows.sh key` (a key used only for this VM), then
   `scripts/platforms/windows.sh serve`, and run the three lines it prints in the VM's PowerShell as
   Administrator. `windows-setup.ps1` installs Git, Rust, the Visual Studio C++ build tools, Node,
   Python and the Tauri CLI with winget, and turns on SSH for that key only (no passwords, private
   network only). It prints the VM's address and user at the end.
5. Add to `~/.ssh/config` on the Mac, then check with `scripts/platforms/windows.sh check`:
   ```
   Host ctrlaltnotes-win
     HostName <address printed by the setup>
     User <user printed by the setup>
     IdentityFile ~/.ssh/ctrlaltnotes_vm
     IdentitiesOnly yes
   ```
6. `scripts/test.sh windows`. The first run downloads crates and builds everything (long); later runs
   are incremental. With 16 GB of memory, quit Docker Desktop while the Windows VM builds.

A Windows PC or a Linux machine on the network works the same way (`CAN_WIN=<ssh host>`).

## Nothing reaches GitHub that has not passed here

- **Pre-commit hook:** the fast tier.
- **Pre-push hook** (`scripts/guard.sh pre-push`): every pushed commit must have passed the gate and
  the browser suites with exactly its content; a `v*` tag must also have passed `scripts/alpha.sh`.
  The hook reads the recorded results, so a push right after `scripts/test.sh full` is instant.
- CI runs the same commands and only confirms.

## Small changes

Each commit is one concern a person can review in one sitting (Google's code review guidance; the
same holds for any reviewer). The pre-push guard counts hand-written lines (lockfiles,
translations and fixtures excluded): over 400 it warns, over 1000 it blocks. The maintainer can push a
larger commit with a reason: `CAN_LARGE_CHANGE="why it cannot be split" git push`.
Larger features are split into a design page, then steps that each pass `scripts/test.sh full`.

## Tests that test the tests

Coverage says a line ran; **mutation testing** says a test would notice if it were wrong.
`cargo-mutants` changes the core on purpose (a `<` becomes `<=`, a check returns early, a function
returns a default) and runs the tests: each change must make one fail. A survivor is a gap: add the
test, or explain in the code why that change is harmless. `scripts/test.sh mutants` covers only what
changed since `main`, so it is fast enough for every crypto, vault or sync change.

## Keeping tests fast

Rules this setup keeps:
- **Debug builds optimise dependencies** (`[profile.dev.package."*"] opt-level = 3`), so Argon2id
  and the ciphers run at release speed in the fast tier while our crates still build quickly.
- **Suites are independent processes** and run in parallel. A new suite must not share state
  (vault, port, files) with another.
- **Wait on conditions, not time.** Playwright `expect(...)` instead of fixed sleeps. Fixed waits
  are allowed only for animations and timers that are the thing under test, with a comment.
- **No flaky tests.** A test that fails at random is fixed or removed the same day, never retried
  until green.
- **Every bug fix adds the test that would have caught it**, at the lowest tier that can.

### Manual device checks

For changes to phone or tablet behaviour, after `scripts/test.sh mobile`:

- iPhone and iPad simulators: `xcrun simctl install <device> app/gen/apple/build/arm64-sim/CtrlAltNotes.app`.
  The simulator's typing tool can drop characters; paste long text with `xcrun simctl pbcopy`.
- Android emulator: AVD `Medium_Phone_API_37.0` (some newer images start with a black screen).
  Screenshots need `FLAG_SECURE` off: change it only in the generated, git-ignored
  `MainActivity.kt`, then restore it and reinstall the normal build.
- Walk through: first run, unlock, edit, drawing, Back (Android), lock on leaving, rotation, tablet size.

## Dependencies

**Policy: always the latest stable release, and at once when a vulnerability is known.**

- *Stable only.* No alpha, beta, release candidate or nightly versions in anything shipped (the
  fuzzing toolchain is the one exception: `cargo fuzz` needs nightly, and it ships nothing).
- *Weekly:* Dependabot opens pull requests for what is behind. Update, then `scripts/test.sh full` and the platform tiers the update touches.
- *Vulnerabilities, any day:* every `scripts/check.sh` (so every push) fails on a known advisory in any
  lockfile: RustSec for `Cargo.lock` (`cargo audit`, `cargo deny`), OSV for the Python, npm and fuzz
  lockfiles (`osv-scanner`), Trivy for the Linux build image. The fix is the patched version, even
  mid-release; if none exists yet, the advisory is ignored only in `deny.toml` or `audit.toml`, with
  the reason and a review date, and only when the vulnerable code is unreachable.
- *Held back on purpose, written down where they are held:* crypto crates move together and only
  when `crates/core/tests/kat.rs` and `old_vaults.rs` pass unchanged; `pyee` follows Playwright.
- The Rust toolchain is pinned (`rust-toolchain.toml`) and `rust-version` in every crate matches it,
  so the resolver may use the newest compatible crates. Tooling is pinned too: TypeScript by
  lockfile, Playwright by hash, the Tauri CLI by version, the Linux image by digest. Bump them
  deliberately, then run `scripts/test.sh full`.

## Keeping the project tidy

`scripts/tidy.sh` runs after every test run (and any time by hand). It removes
macOS `.DS_Store`/`._*` files, Python caches and editor or patch leftovers that git ignores, test
temporary folders left by interrupted runs and logs older than 30 days, and lists untracked files so
they are committed, ignored or deleted rather than piling up. Tests keep their temporary files in one
folder per run outside the project, removed when the run ends. Build caches (`target/`, `app/gen/`)
stay: they make the next build fast; `cargo clean` frees them when space is short.

## Memory: one heavy thing at a time

Every tier first stops leftover test servers, shuts down iOS simulators and closes Android
emulators. The Linux tier shuts the Windows VM down (asking Windows, so updates finish) and starts
Docker; the Windows tier stops Docker and starts the VM. Whatever a tier started, it stops afterwards,
and old Linux build images are removed. `CAN_KEEP_RUNNING=1` skips all of this when you are debugging.

## Reusing this setup in another project

Copy `.githooks/`, `scripts/bootstrap.sh`, `scripts/status.sh`,
`scripts/test.sh`, `scripts/guard.sh`, `scripts/alpha.sh` and
`scripts/platforms/`, then:
1. make `scripts/test.sh` call that project's own fast, browser and full checks;
2. keep the rule: fast tier before commit, full tier before push, CI only confirms.
