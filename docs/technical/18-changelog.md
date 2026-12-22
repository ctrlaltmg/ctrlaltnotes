---
title: Changelog
description: What changed in each version.
order: 18
---
# Changelog

## Unreleased

* Docs: the README and the known limits link the iPhone and iPad beta on TestFlight.

## 0.1.0-alpha.7 (2026-12-20)

* **iPhone and iPad on TestFlight.** The release uploads the app to TestFlight, built with Xcode 26 (Apple now refuses uploads built with an older SDK) and signed for the App Store. Before the upload the release checks the signature and runs Apple's own validation, so a refused build stops there with the reason. 0.1.0-alpha.6 never reached TestFlight: App Store Connect refused it for the old SDK, the signature and the icon.
* iPhone and iPad: the app icon no longer has an alpha channel, which App Store Connect refuses even when every pixel is opaque. The icons are laid on the brand green when the iOS project is generated (`scripts/mobile-harden.py`).
* Release: a TestFlight upload can be repeated for an existing tag (Actions › release › Run workflow), without building or publishing anything else.
* Docs: the README and the known limits list every platform, including iPhone, iPad and Android, and the features added since 0.1.0-alpha.4 (drawing and handwriting, the phone editor, fingerprint and face unlock, five languages, foldables). The Mac app is signed and notarized since 0.1.0-alpha.6.

## 0.1.0-alpha.6 (2026-12-18)

* **Drawing in notes**, on iPhone, iPad, Android phones and tablets, and on computers with a mouse, trackpad or pen tablet: pen (with pressure from an Apple Pencil or stylus), eraser, select, five colours, three widths, undo and redo. A drawing keeps its strokes exactly as drawn and looks the same everywhere. It is part of the note's text (a ` ```drawing ` block), so it is encrypted, kept in saved versions and synced like the rest of the note; nothing is stored separately. Shown in the live preview on phones and beside the Markdown on computers. Markdown export writes each drawing as an SVG file with an image link, which Obsidian opens. Search skips the strokes. See [Drawing and handwriting](23-drawing.md).
* iPhone and iPad: **Convert to text** turns handwriting in a drawing (or a selection of it) into text below it, read by Apple Vision on the device; nothing is sent anywhere. Each handwritten line stays a line, so a poem or a list keeps its shape. Not on Android: its only on-device recognizer, Google's ML Kit, downloads its models from Google and reports usage to Google. Not on computers yet.
* Phones: **Lock when leaving the app** (Settings › Security): Immediately (the default on phones), after 30 seconds, 1 minute or 5 minutes, or Off. Switching to another app or the home screen locks the vault; it locks as soon as the app is back in front, or after 3 s away (time to save what was being typed). The app's own file pickers and Face ID or fingerprint prompts do not count as leaving. Computers keep locking when the window closes and after the idle time.
* Phones: the editor is a **live preview**, in the manner of Obsidian: the note stays formatted and only the paragraph, list or table you tap shows its Markdown. Tasks tick with a tap. The side-by-side editor is now for computers only.
* Phones: the formatting bar sits on the keyboard while you write and slides away otherwise, with icons, Indent and Outdent (phones have no Tab key) and Done. Computers get the same icons.
* Phones: swipe right to open the sidebar and left to close it; the drawer follows your finger. The Menu and Preview buttons are gone from the screen (Menu stays for screen readers); until the swipe has been used once, a hint says so and the drawer peeks out. Tablets keep the sidebar on screen and show no hint.
* Phones: with no note open, the screen offers New note and Show all notes. An empty note says "Write in Markdown…" and opens for writing on a tap.
* Android: Back closes what is on top (a menu, a dialog, the sidebar, the paragraph being edited) before it leaves the app.
* iPhone and iPad: the keyboard opens on the first tap in a password field (the app no longer focuses it by itself, which iOS ignores), and sheets such as "Note title" sit above the keyboard instead of behind it. Tablets keep New in the sidebar's footer. Checkboxes use the app's accent colour.
* Windows and macOS: the window's title bar follows the app's theme (Settings › Appearance), so a dark app no longer gets a white title bar when the system is in light mode. "Match system" hands it back to the system. The window starts dark, like the app.
* Touch screens: a menu closes when you touch anywhere outside it. iOS sends no click for a tap on a blank area, and a drawing in a note stopped the click, so a note's menu could stay open over the drawing editor.
* iPhone Duo and other foldables: folding the phone while you write rewraps the paragraph you are editing, so none of it is hidden. On the unfolded screen, unlocking no longer leaves the page zoomed in (every field on a touch screen is now 16 px, the size below which iOS zooms in); the sidebar uses the top of the screen instead of leaving an empty band, while the note column keeps clear of the clock and battery in the corner; and a dialog sits above the keyboard, so its OK button stays in view. Folded, the swipe hint is centred under the buttons.
* iPhone and iPad: no white flash at launch. The launch screen and the window use the app's dark background.
* **Installers that look the part.** The Mac disk image opens on a designed window: the app, an arrow, the Applications folder, on the brand's light background (sharp on Retina screens). The Windows setup has the app's icon and green header and sidebar, asks for its language first (English, Português, Español, Français, Deutsch), shows the AGPL license, and installs for the current user without an administrator prompt. The app always goes into the Start menu; a desktop shortcut is offered, not ticked.
* Windows uninstall: the box that also deletes local data now says what it deletes: "Also delete my notes on this computer (cannot be undone)", in all five languages. It was "Delete the application data", which did not say that it removes the vault. Still not ticked by default.
* Installers and app files carry the publisher (CtrlAltNotes), copyright, license (AGPL-3.0-only) and homepage: Windows' Apps list and file properties, the installer footer, macOS Get Info.
* Release: the Tauri CLI is installed at an exact version (2.13.1) for the desktop builds, since the Windows installer texts are made from it (`scripts/check.sh` checks they match). The macOS build lays out the disk image window on CI too (`TAURI_BUNDLER_DMG_IGNORE_CI`).
* Docs: [Building](11-building.md#official-releases-and-verifying-a-download) says where official releases come from and how to verify a download (checksums, build attestations, signatures, the Android certificate). The maintainer's signing setup is no longer part of the published docs. A public [code signing policy](https://ctrlaltnotes.com/code-signing-policy) says who signs what and who approves each release; release notes link to it.
* Development: every platform is built and tested on one Mac before anything reaches GitHub: macOS, iPhone/iPad simulators, the Android emulator, Linux x86_64 in a container (`scripts/platforms/linux.sh`: tests, browser suites, deb/rpm/AppImage) and Windows x64 in a VM over SSH (`scripts/platforms/windows.sh`: tests, browser suites, NSIS installer). `scripts/test.sh` runs each tier and records its result for the exact content tested; `scripts/alpha.sh` runs every tier not yet passed plus a device checklist before a release tag. Git hooks refuse to push, open a pull request or publish anything whose content has not passed locally. The browser suites run in parallel (about 95 s instead of 134 s) and the fast tier takes about 35 s. Quality of the setup itself: mutation testing of the core (`scripts/test.sh mutants`), a push guard that keeps each commit reviewable, every test run freeing memory and cleaning up after itself, and a vulnerability scan of every lockfile and the Linux build image: [setup](24-development.md).
* Dependencies: Rust 1.100.1; argon2 0.6, chacha20poly1305 0.11, hkdf 0.13, sha2 0.11 and getrandom 0.4 (the known-answer tests and the vaults from every release pass unchanged); Tauri CLI 2.13.1; TypeScript 7.1.2 and Node 26 LTS for the checks (the compiler and npm shipped with Node 22 carried known vulnerabilities); the newest compatible versions of the rest.
* CI: CodeQL runs from a workflow in the repository instead of GitHub's default setup, which could not build the phone plugin and so scanned none of its Kotlin or Swift. Both are now scanned while a real Android or iPhone build runs; the other languages are scanned as before.
* CI: the phone builds on main keep Gradle's downloaded dependencies, and the release and CodeQL jobs only read them (never anything a pull request wrote). This avoids Maven Central's rate limit (HTTP 429), which failed the first 0.1.0-alpha.5 Android build three times.
* Dependencies: CodeQL action 4.39.6 (init, analyze and upload-sarif together; Dependabot now proposes them as one update, since mixed versions stop CodeQL) and Playwright 1.66.0 for the browser tests.
* Design: an on-device AI "second brain" ([design](22-second-brain.md), not built yet). A model on the device, or a local server reached over loopback only, would turn clipped sources into linked wiki pages, answer questions over the vault, suggest links and tags and check the wiki for contradictions. Every change is shown for review before it is written, AI pages are marked, and no note leaves the device. Remote models such as Proton Lumo are out of scope.
* Docs: known limits say what is true since 0.1.0-alpha.5: the Android app is signed in every release but not in Google Play; the iPhone app is not distributed yet.
* iPhone and iPad: ready for TestFlight uploads. The app now has Apple's privacy manifest (no tracking, no data collected; file timestamps only, for its own files and files you pick), and a whole-number build number (5, the same as Android's), since Apple refuses "0.1.0.5". Checked on a release build for a real device.

## 0.1.0-alpha.5 (2026-12-12)

* CI: the Android builds retry when Maven Central rate-limits GitHub's runners (HTTP 429), which failed the first 0.1.0-alpha.4 Android build before it compiled anything. Dependabot no longer proposes pyee majors (Playwright's dependency; 14+ needs Python 3.12).
* Release: the Android signature check uses the tested build-tools 36.0.0 with Java 21, not the newest on the runner image. It failed with no message when the image added 37.0.0. The check now shows apksigner's output and says what went wrong.
* Android: **fingerprint or face unlock** (Settings → Security). The quick-unlock secret is kept encrypted by the Android Keystore under a key that needs a strong fingerprint or face every time and is wiped if one is added to the phone; the phone's PIN is not accepted instead. The password and recovery key still work.
* Android: **open and sync a vault from a sync file** (`.canb`) chosen with Android's picker, for example in Google Drive: "I already have a vault in my cloud storage" on the first screen, and Settings → Sync on the phone. Computers that share with the phone use Settings → Sync → File…. Uses the app's own small Android plugin; the page never sees the file's link.
* **iPhone and iPad: the same as Android.** Open and sync a vault from a sync file chosen in the Files picker (iCloud Drive, Google Drive, On My iPhone…), and **Face ID or Touch ID unlock**, with the secret in the iOS Keychain released only by the current face or finger (no passcode instead). Tested in the iOS Simulator.
* **First run on every platform:** choose the language first (it applies at once; Settings can change it later, and the unlock screen never shows it), then create the vault or open an existing one; on phones, then turn on fingerprint or face unlock for that vault, then choose a sync file if there is none.
* **Motion in the manner of Apple's apps:** screens rise into place, dialogs pop in, and on phones dialogs are sheets from the bottom with full-width buttons; toasts move to the top there. Everything follows the system's "reduce motion" setting.
* Phones: the biometric prompt and its button use the phone's own name (Face ID, Touch ID, fingerprint) and the app's language; a dialog with "Not now" or "Skip" no longer also shows "Cancel"; tapping "Sync failed" shows why.
* Phones: the app's arguments are checked against the command contract before any system prompt or file picker opens.
* Dependencies: Playwright 1.65.3 and greenlet 3.5.6 for the browser tests, TypeScript 7.0.2 for the UI type check, the SignPath signing action 3.2 (same inputs), and the Rust crates at their newest compatible versions.
* Android: the app shows its own icon (the page on the brand green, as an adaptive icon for every launcher shape) instead of Tauri's logo, which 0.1.0-alpha.4 shipped by mistake. The iOS project gets the app icon too.

## 0.1.0-alpha.4 (2026-12-11)

* **Android app in the release.** A signed `.apk` for Android 9 and later (phones, tablets, foldables, Chromebooks), with the signing certificate's fingerprint in the release notes. iPhone and iPad builds go to **TestFlight** once the Apple account is set up (Apple installs apps only from the App Store or TestFlight).
* When security-key unlock isn't available, Settings now says so and that the password and recovery key still work (it used to suggest a browser, which no longer applies).
* **Trash fix:** two items trashed within the same millisecond (a fast machine, a script) were treated as one action, so restoring one brought back the other. Each trash action now has its own time.
* **The web version is gone.** CtrlAltNotes is now the desktop app (macOS, Windows, Linux) and the phone app (iOS, Android). Releases no longer contain `ctrlaltnotes-web`. The server stays in the repository as `ctrlaltnotes-test-host`, only for the browser test suites: it refuses to start outside a test and never opens a browser.
* **Signed releases.** The release workflow signs and notarizes the Mac app (Developer ID) and signs the Windows app and installer (SignPath), so installing from the internet shows no warning, once the accounts are set up (see Building → Signed releases).
* **Foldable phones.** The app follows a Fold being opened or closed without restarting (no lost text), closes the phone drawer when the screen grows, and with the fold across the middle puts the sidebar on one half and the note on the other.
* **The idle lock now counts time asleep.** On macOS the timer stopped while the computer slept, so a Mac closed for longer than the auto-lock time could wake with the vault still open. Fixed: the lock fires when either the system clock or the uptime clock says the limit has passed.
* **The app is told when the vault locks** instead of asking every 3 seconds (it still checks every 30 s). Events go over a channel to the app's own command; the window gets no new permission.
* **iOS and Android (preview).** The same app builds for phones: CI produces a debug APK and an iOS simulator app. On phones the app covers notes when it leaves the screen, Android blocks screenshots and app-switcher previews, and the vault is kept out of cloud backups. Sync, export and face/fingerprint unlock are not available on phones yet.
* **Edits on two devices are combined.** When the same note was edited on two devices, sync now merges the two edits line by line against the text both last agreed on, instead of always keeping a conflict copy. Edits of the same or neighbouring lines still keep both versions as before; nothing is guessed and no conflict markers are written. Each device keeps that shared text encrypted in `bases/`, never synced.
* **Deletion records are cleaned up** after 180 days, on the device and in the sync folder. A device away for longer moves what was deleted elsewhere (and not changed on it) to its trash rather than bringing it back.
* Fuzzing: a new target, `merge3` (14 targets).
* **Phones:** the sidebar is a drawer that closes when you tap beside it or open a note; the formatting toolbar is one line that scrolls sideways; bigger touch targets; **long press** opens the menu a right-click would (iOS has no right-click, so notes could not be renamed, moved or deleted there); a **New** button in the sidebar footer; fields no longer make iOS zoom in; the page keeps clear of the notch and the home bar.
* The interface is split into ES modules (`ui/main.js` and ten others) instead of one 1,200-line script, and is **type-checked** with the TypeScript compiler (JSDoc, nothing is built), in the gate and CI. The checker found two missing imports from the split before any test did.
* **Languages:** the app is now in English, Portuguese, Spanish, French and German. It follows the system language by default; Settings → Appearance → Language picks another (kept app-wide, like the theme). Every string goes through `tr()`; `docs/translations/template.json` lists all 342, and the gate checks each translation (no unknown strings, same placeholders).
* A test checks that the web host serves every script and style sheet in `ui/`. Dependabot also watches the pinned test and checker packages.
* **Format v2.** Attachments are stored as raw encrypted parts of at most 1 MiB instead of base64 text inside one object (about a quarter smaller on disk and in the cloud), are never decrypted at unlock, and sync before the attachment that names them. New vaults use header version 2.
* **Replace the encryption key** (Settings → Encryption key): every note, version and attachment is encrypted again under a new master key, with a new recovery key. Other devices switch at their next unlock after syncing; the new header proves it was made by someone who had the old key. **Update every device first**: older versions cannot read version 2 vaults.
* The app stays responsive during sync: reading and checking the sync folder or bundle now runs without holding the app's lock, which is taken only to plan the sync and to merge the result. Edits made meanwhile are merged as usual.
* Command contract: every command and the type of every argument are declared in one table (`contract.rs`) and checked before any command runs. Tests keep it in step with the interface, the dispatcher and the API reference; they already found that the desktop save dialog's file name was not declared.
* Faster sync: files in the sync folder that did not change since the last sync are no longer read and decrypted again (size, time and clock remembered in the sealed `state.can`). Every file is still read in full at least once a day. Sync no longer re-reads the whole local vault after each run. `sync_now` reports the skipped files as `unchanged`.
* Much less memory: saved versions and attachments stay on disk after unlock and are decrypted only when opened. Their size and a fingerprint are kept so sync, lists and export work as before; a file changed on disk after unlock is refused when opened.
* Tests: a sample vault written by each released version (0.1.0-alpha.1, alpha.2 and alpha.3, built from their tags) must open, read back exactly and accept edits with today's code, by password and by recovery key (`crates/core/tests/old_vaults.rs`).
* CI: a new `browser suites` job runs the end-to-end UI, import, Markdown feature and Markdown robustness tests on every pull request, with Playwright pinned by hash (`tests/requirements.txt`).
* Security: a newer vault header from the sync folder is adopted only if it unlocks the **same master key** the device already uses (checked against the device's own `state.can`, or its notes). A header that passes the password check but carries another key, as a crafted multi-key wrap would, is ignored. Joining a folder also checks that its notes open with its header.
* Security: sync now reports copies that are **older than this device last synced** (a cloud provider restoring old file versions, a restored backup, or a rollback attack). The newer copies are kept as before, and the app now shows a warning.
* Security: the desktop app and the web host turn off **core dumps** at start on macOS and Linux, so a crash cannot write decrypted notes to disk. On Linux the web host also blocks other programs of the same user from reading its memory with a debugger.
* Fuzzing: two new targets, the security-key file (`quick_file`) and the ZIP export writer (`zip_export`), now 12.
* Security: `serde_json` 1.0.157 fixes RUSTSEC-2026-0650 (parsing deeply nested JSON from an untrusted file could overflow the stack and crash the app, for example a hostile `vault.json` in the sync folder). RUSTSEC-2026-0649 is fixed in the same release; it does not affect CtrlAltNotes, which never uses `RawValue`. `serde` 1.0.229 was yanked; moved to 1.0.230. New regression test: deeply nested JSON in a header, an import file or `quick.json` is refused on a small stack.
* Dependencies: Tauri 2.13 and the newer GTK and WebKitGTK bindings it uses on Linux. This drops `glib` 0.18 (RUSTSEC-2024-0429, unsound) and the unmaintained `proc-macro-error`, so the release gate allows 4 advisory warnings instead of 6.

## 0.1.0-alpha.3 (2026-12-04)

* Settings → Editor → **Daily note**: hides the **Today** button for people who don't use it (on by default; existing daily notes are kept).
* The pin and star buttons are gone from the top of a note; **Pin to top** and **Add to favourites** are in the note's **…** menu, as they already were in the left column.
* Markdown: nested lists, numbered lists that start at any number, list items over several lines, hard line breaks, backslash escapes, `***bold italic***`, `~~~` code fences, indented code, underlined (setext) headings, `<autolinks>` and bare `https://` links, footnotes, and callouts (`> [!NOTE]`, `> [!TIP]`, `> [!WARNING]` …). A code block shows its language.
* Charts: new `hbar`, `area` and `donut` types; `stacked`, `unit` and `labels` options; smooth lines that never overshoot the data, tidy axis steps, wrapping legends, percentages on slices, a framed look.
* Flowcharts: `(rounded)`, `{decision}`, `((circle))` and `[/input/]` shapes, dashed `-->` and bold `==>` arrows, `direction: LR`, labels on a pill, long names wrapped; drawn at their natural size.
* Math: matrices and `cases`, limits above and below `\sum`/`\lim` in display math, `\mathbb`/`\mathbf`/`\mathcal` letters, accents, `\binom`, `\overset`, `\not` and many more symbols; one-line `$$…$$`.
* Security: the release gate and CI reject any HTML-string or string-as-code API in `ui/` (`scripts/ui-safety.sh`); the Markdown robustness test also renders 500 seeded random documents mixing every syntax and checks nothing unsafe comes out; the cryptography page explains why the vault needs no post-quantum migration (256-bit symmetric keys only).
* Tests: a new Markdown feature suite (78 checks); the browser test waits for real events instead of fixed pauses and runs against the release server (about 25% faster); CI reuses compiled dependencies between runs (saved only from `main`).
* Docs: [roadmap](https://github.com/ctrlaltmg/ctrlaltnotes/blob/main/ROADMAP.md), [assurance case](21-assurance-case.md), coding style and code review rules in `CONTRIBUTING.md`, continuity plan in `GOVERNANCE.md`.
* Every source file now has an `SPDX-FileCopyrightText` line, checked by the release gate.
* Dependencies: `pin-project-lite` 0.2.17 (used by Tauri on Linux) was yanked; moved to 0.2.19.
* Release build: only CtrlAltNotes packages are attached to a release. 0.1.0-alpha.2 also carries two of Tauri's build tools (`linuxdeploy-*.AppImage`); they are not part of CtrlAltNotes and can be ignored. Releases are immutable, so they stay on that release page.

## 0.1.0-alpha.2 (2026-11-29)

* **Note features** (see [Note features](20-note-features.md)), all inside the encrypted vault:
  * pin notes, **favourites**, **archive**, and a **trash** that empties itself after 30 days;
  * **history**: earlier versions of each note, with restore;
  * **attachments**: images and files in notes, with photo location and camera data removed before storing; Markdown export takes them along in a `<note> files` folder with working links;
  * **lock a note** with its own password (encrypted again, unreadable even while the vault is open);
  * **#tags**, **[[links]]** with backlinks, and a **graph** of linked notes;
  * **charts**, **flowcharts** and **math** drawn by the app itself (no third-party code, no inline styles);
  * **quick switcher** (`Ctrl/Cmd+O`), **templates** and a **daily note**;
  * **import** from most notes apps: Evernote (`.enex`), Notion, Apple Notes and OneNote (via exporters), Google Keep, Obsidian, Joplin, Bear, Standard Notes, Simplenote, Day One, Drafts, Zoho Notebook, Logseq, Notesnook and any Markdown, text or HTML. Zip files are read directly. Folders, tags, checklists, links between notes and images come along, and photos lose their location data. Each import goes into its own folder named after the export.
* **Sync keeps both changes** when a note is pinned, moved or trashed on one device and edited on another (it used to keep only the newer one, or make a conflict copy). Two edits of the text still keep both versions.
* 4 new fuzz targets (decrypted objects, import, photo metadata, tags and links); fuzzing found and fixed 3 parser bugs before release. A new end-to-end test imports sample exports of 12 apps and hostile archives. Hostile-input cases added for charts, math, tags and links.
* Saved versions and attachments are new object types: update every device (0.1.0-alpha.1 skips them).
* **Fuzzing** of the parsers that read untrusted files (`crates/core/fuzz`, 6 targets, CI workflow `fuzz`).
* Fix (found by fuzzing): some floating-point numbers in JSON came back one digit different after encrypting and decrypting an object. JSON is now parsed exactly (`serde_json` `float_roundtrip`). The app itself stores no floats, so no vault was affected.
* Fix: importing HTML or Evernote notes turned every heading into a row of `##` and lost its text. Found while recording the screenshots; the import test now checks headings.
* Fix: two messages shown at once (for example "Version restored" and "Note locked") were drawn on top of each other. They now stack.
* The macOS web version is now one universal binary (`ctrlaltnotes-web-…-macos-universal`) for Apple silicon and Intel Macs; it was Apple silicon only. macOS CI and the macOS release build run on GitHub's Intel runners, because the Apple-silicon ones were repeatedly out of capacity.
* CI: the weekly fuzz run was stopped by its 45-minute limit since the number of targets grew to 10; it now has 130 minutes.
* Dependencies: `sha2` 0.11.2 (used by Tauri at build time) was yanked; moved to 0.11.3.
* New: [`GOVERNANCE.md`](https://github.com/ctrlaltmg/ctrlaltnotes/blob/main/GOVERNANCE.md); dependency and code-scanning thresholds and a secrets policy in [`SECURITY.md`](https://github.com/ctrlaltmg/ctrlaltnotes/blob/main/SECURITY.md); a VEX document (`docs/vex.openvex.json`); a `sign-off` CI check; releases now include `LICENSE.txt`.
* Fix: the Code block button mangled selected text that contained `$'`, `$&` or `` $` `` (for example shell snippets).

## 0.1.0-alpha.1

First public release, for testing. Not code-signed yet; verify downloads as described in [Install and open](../guide/02-install-and-open.md).


* **Hardening** (see [Hardening checklist](19-hardening.md)):
  * desktop window: no default Tauri permissions, frozen JavaScript prototypes, navigation guard;
  * Rust: overflow checks in release builds, workspace lints, exact toolchain pin;
  * CI: every GitHub Action pinned to a commit SHA, OpenSSF Scorecard;
  * website: Trusted Types, COEP and Origin-Agent-Cluster headers, a check that fails on any third-party load.
  * dependencies: `url` 2.5.9 (RUSTSEC-2026-0592, stack overflow on nested `blob:` URLs) and `cookie` 0.18.3 (RUSTSEC-2026-0594, used inside Tauri).
* **Website:** Markdown version of the home page for AI agents; shorter titles and description; features now list Linux, themes and multiple vaults.
* Fix: docs search showed no results because of a wrong field name.
* **Theme setting** (Settings → Appearance, first option): Dark (default), Light, or Match system. Stored app-wide; applied before first paint by `theme.js`.
* **Open a different vault folder** from the create and unlock screens (desktop). Each vault keeps its own settings and sync target; the choice is remembered; **Use the default vault** goes back.
* **Linux** desktop app: `.deb`, `.rpm` and AppImage bundles from the same backend.
* Collapsed sidebar shows the app icon at the top.
* Fix: highlighted inline code (`==`code`==`) was unreadable in the dark theme and grey in the light theme; content inside a highlight now keeps the yellow background and dark text.
* Release gate `scripts/check.sh` and a CI workflow (Linux, macOS, Windows); `forbid(unsafe_code)` extended to the desktop shell and the web binary.
* User guide rewritten in plain language.

## Development before the first release

* New **When the app opens** setting (blank page or last edited note). Live preview and toolbar are switched on or off in Settings only.
* **Live preview is a side-by-side editor**: Markdown on the left, the formatted note on the right. Turned off in Settings, only the Markdown editor shows. The **Preview** button shows only the rendered text.
* **Selectable auto-lock**: 1 to 120 minutes, or Never (Settings → Security).
* **Sidebar**: logo spans the sidebar at a fixed width; the sidebar can be resized (280 px up to a quarter of the window) and collapsed to a strip. New note / New folder are right-click options only.
* **Drag and drop** of notes and folders between folders and to the top level.
* The top bar has only Preview and Settings; Lock sits at the bottom of the sidebar.
* Single product name everywhere: crates, vault format labels (`ctrlaltnotes-vault`, `CAN1`), object files (`.can`), data folder and app identifier. There is no compatibility layer for earlier prototypes.
* Renamed to **CtrlAltNotes**; new notes icon and logo; icons regenerated for every platform.
* Sync button removed; automatic sync is a switch in **Settings** (on by default).
* Settings in a popup window; live Markdown preview; optional formatting toolbar with extended syntax (tables, task lists, underline, highlight).
* Selective export; the web version downloads the selection as `.md` or `.zip` through the browser.
* Security key / fingerprint unlock (WebAuthn PRF).
* New password policy (NIST SP 800-63B-4).
* Editor scrollbars hidden; wheel, touch and keyboard scrolling kept.
* Penetration-test fixes (see the [report](14-pentest-report.md)).
* Fix: dialogs had no background and export checkboxes stretched across the dialog.
* Web binary renamed to `ctrlaltnotes-web`.
