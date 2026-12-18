---
title: Testing
description: Test suites, what each proves, and what was and was not run in the authoring environment.
order: 12
---
# Testing

| Suite | Where | What it proves |
|---|---|---|
| Core unit + integration | `crates/core/tests/` (`vault`, `sync`, `security`, `kat`, `features`) | Format, sync convergence, password policy, quick-unlock binding, RFC known answers; pin/favourite/archive, trash, history, attachments (metadata removal), note lock (never on disk or in search), tags, links, graph, import, and the sync field merge |
| Versions and attachments on demand | `crates/core/tests/lazy.rs` | After unlock, attachment data and old versions are not in memory; they open, restore, export, move, trash, delete and sync exactly as before; a file swapped on disk after unlock is refused |
| Incremental sync | `crates/core/tests/incremental_sync.rs` | Edits made while the folder is read are kept and synced; a vault locked or switched meanwhile merges nothing; unchanged files are not read again; changes from another device (even with the same size) and local edits still sync; a removed file is written again; a tampered file that keeps its size and time is never used and is reported by the full check; another folder starts with a full read; the record survives lock and unlock; bundle sync leaves it alone |
| Command contract | `crates/service/tests/contract.rs` | Every command the dispatcher handles is in the contract and back; every argument it reads is declared; every call in the interface modules and `ui/import.js` uses a known command and declared arguments; the API reference lists every command; calls with unknown, missing or mistyped arguments are refused |
| Format v2 | `crates/core/tests/format_v2.rs` | Large attachments are split into raw 1 MiB parts (no base64 growth, nothing in the clear), not decrypted at unlock, removed with the attachment or note, synced before the attachment and removed everywhere, carried in bundles; a tampered part is never copied; fresh parts nothing names yet are kept |
| Master-key replacement | `crates/core/tests/key_rotation.rs` | After a replacement an old header plus the password reads no file; notes, versions, attachments and trash stay readable with edit times kept; the old recovery key fails and the new one works; the password is required; an interrupted replacement finishes at the next unlock; another device adopts the key, keeps edits made meanwhile, and in the end nothing in the cloud opens with the old key; a crafted header with another key and copied earlier keys is ignored |
| Three-way merge | `crates/core/src/merge.rs` (unit), `crates/core/tests/three_way_merge.rs` | Edits in different places of one note are combined on both devices; the same line keeps a conflict copy; a swapped or restored base file is not used; locked notes keep no base; a key change drops the bases |
| Deletion records | `crates/core/tests/tombstones.rs` | Kept 180 days then removed on both sides, never while a folder file is unreadable; a device away longer puts unchanged deleted items in its trash, keeps edited ones; a file the cloud lost within the window is restored |
| Events, sleep and phones | `crates/service/tests/service.rs` (events and sleep section), `.github/workflows/mobile.yml` | Idle lock counts time asleep; a short sleep or a clock set back does not lock; coming to the front locks before the UI is told; events carry no note content. CI builds the Android APK and the iOS simulator app with the security settings checked |
| Vaults from every release | `crates/core/tests/old_vaults.rs`, `crates/core/tests/fixtures/vaults/` | A sample vault written by each released version's own code (built from its tag: folders, Unicode notes, saved versions, an attachment, pinned/favourite/archived/trashed and locked notes) opens with today's code by password and by recovery key, every item reads back exactly, and it can be edited and reopened. A folder is added for every release and never regenerated |
| Service | `crates/service/tests/service.rs` | Command validation, throttling (including note passwords), settings, quick unlock, export, locked-state refusals, every new command |
| Test host | `crates/test-host/tests/http.rs` | 16 raw-socket tests: headers, token, Host/Origin, smuggling, limits, slowloris, IPv6 bind |
| Browser end-to-end | `tests/e2e_ui.py` (CI job `browser suites`, like the three below) | 185 checks of the real UI against the real server binary, including drawings (shown as drawn beside the Markdown, drawing with the mouse, search skipping the strokes), a phone-size touch screen (drawer, long press, toolbar, field text size) and languages (system default, switching, kept) (Playwright, WebAuthn virtual authenticator), including every note feature and that no attachment name, image or location data reaches the disk unencrypted |
| Phone app | `tests/e2e_phone.py` (CI job `browser suites`) | the test host with `--phone` in a phone-size touch screen, real touches through Chromium: the live-preview editor (blocks formatted, only the tapped one as Markdown, the note kept byte for byte, tasks tick in place, writing at the end), the formatting bar on the keyboard and Done, swiping the sidebar open and closed (flick, springing back, vertical scrolling never opens it), the “Lock when leaving the app” setting, and drawing (finger and pen with pressure, palm rejection, eraser, undo, Back keeps it, an empty new drawing is removed; on an iPad, Convert to text with a stand-in for the device's recognizer) |
| Import from other apps | `tests/import_formats.py` | 34 checks: realistic sample exports of Notion, Evernote, Google Keep, Obsidian, Day One, Bear, Simplenote, Standard Notes, Drafts, HTML and a OneNote exporter go through the real UI; notes, folders, headings, tags, links and attachments are checked in the vault; zip bombs, ZIP64, `../` paths, broken zips and broken `.enex` files are handled; scripts in imported HTML never run; nothing reaches the disk unencrypted |
| Markdown features | `tests/md_features.py` | 78 checks: every Markdown construct (headings, emphasis, escapes, links and autolinks, nested and numbered lists, tasks, tables, quotes, callouts, code, footnotes), every chart type and option, every flowchart shape and arrow, and the math commands render to the right structure; all of it together has no inline style, script, loaded image or unsafe link |
| Markdown robustness | `tests/md_robustness.py` | 28 adversarial notes (also tags, links, math, charts and flowcharts) and 500 seeded random documents mixing every syntax render quickly and never throw, with no inline style, script, image, event attribute or unsafe link; no image is loaded without the app's resolver; charts have no inline styles or scripts |
| UI types | `tools/ui-check` (TypeScript `checkJs` over `ui/*.js`, in `scripts/check.sh` and CI) | Every name a module uses is imported or defined, properties exist, no unused imports |
| Interface text | `scripts/ui-strings.py --check` (in `scripts/check.sh` and CI) | Every `tr()` call has a plain English string, `docs/translations/template.json` lists exactly those strings, and each translation in `ui/lang/` has only known strings with the same placeholders |
| Fuzzing | `crates/core/fuzz/` (`cargo fuzz`, 14 targets, including `merge3`) | Vault header, `.can` objects, decrypted-object validation and round trip (`object_json`), seal/open round trip, padding, bundle files, password and base64 input, import parsers (`import_file`), photo metadata removal (`media_clean`), tag and link parsing (`tags_and_links`), the security-key file (`quick_file`), the ZIP export writer (`zip_export`, whose output must match its entries), attachment parts and the sealed earlier keys (`chunk_and_keys`): no panic, no wrong result on any bytes. CI workflow `fuzz`: 2 min per target on changes, 10 min weekly |

## Running

Everyday use goes through one script (tiers, timings and the local-first rule: [Development setup](24-development.md)):

```bash
scripts/test.sh fast      # format, lint, every Rust test, UI checks (~35 s)
scripts/test.sh browser   # the browser suites in parallel
scripts/test.sh full      # the release gate and then the browser suites
scripts/test.sh mobile    # iPhone/iPad simulator app and Android APK (Mac)
```

The suites one by one:

```bash
cargo test
pip install playwright && playwright install chromium
cargo build --release -p ctrlaltnotes-test-host   # release build: Argon2id is much faster than in a debug build
python3 tests/e2e_ui.py target/release/ctrlaltnotes-test-host
python3 tests/import_formats.py target/release/ctrlaltnotes-test-host
python3 tests/md_features.py
python3 tests/md_robustness.py
```

Fuzzing needs a nightly compiler (only for the fuzzers; the apps use the pinned stable one):

```bash
rustup toolchain install nightly-2026-11-28 --profile minimal && cargo install cargo-fuzz --version 0.13.2 --locked   # once
cd crates/core/fuzz && cargo +nightly-2026-11-28 fuzz run bundle_unpack -- -max_total_time=60   # any target: cargo fuzz list
```

A failing input is saved under `crates/core/fuzz/artifacts/`. Fix the bug, add it as a regular test (see `crates/core/tests/json_roundtrip.rs`), then rerun the target.

## Coverage

Measured with [cargo-llvm-cov](https://github.com/taiki-e/cargo-llvm-cov) over the Rust test suites
(the core, service and web server: all of the cryptography, vault format, sync, import and API
code), on 2026-12-04 at 0.1.0-alpha.2:

| Measure | Coverage |
|---|---|
| Lines | 90.9% |
| Regions (statements and sub-expressions) | 88.9% |
| Functions | 90.0% |
| Branches (nightly compiler) | 70.5% |

`crates/test-host/src/main.rs` (0%) only parses arguments and starts the server; the server itself
is tested through `crates/test-host/src/lib.rs` (93% of lines). The least-covered file is
`crates/core/src/media.rs` (63% of lines), the photo-metadata remover, which is also fuzzed (`media_clean`).
The desktop shell (`app/`) and the JavaScript UI are not part of these numbers; the UI is covered
by the browser end-to-end, import and Markdown suites above.

```bash
cargo install cargo-llvm-cov --locked && rustup component add llvm-tools   # once
cargo llvm-cov --release --workspace --exclude ctrlaltnotes-desktop --summary-only
cargo +nightly llvm-cov --release --branch --workspace --exclude ctrlaltnotes-desktop --summary-only
```

Tests run in release mode, as in the gate: a few auto-lock tests use short timers, and an
unoptimised build spends longer than those timers deriving the Argon2id key.

## Release gate

```bash
cargo install cargo-audit --locked   # once
./scripts/check.sh
```

Runs `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --release`, `cargo audit` and `node --check ui/*.js`, and stops on the first failure. `.github/workflows/ci.yml` runs the same on Linux, macOS and Windows for every push and pull request, and builds the desktop crate on each.

`cargo audit` currently reports no vulnerabilities. It does report five warnings (unmaintained or unsound crates), all in Tauri's Linux GTK/WebKitGTK/D-Bus dependency chain (`glib 0.18`, `zbus`/`zvariant`, `proc-macro-error`); none are called by CtrlAltNotes code. They clear when Tauri moves to gtk-rs 0.20+.

## Verification status (honest)

* On macOS with the real crypto crates: the full release gate passes, including the RFC known-answer tests and the NFKC test.
* The macOS desktop app is built and used day to day.
* The backend type-checks for `x86_64-unknown-linux-gnu`. The Linux and Windows desktop bundles have not yet been built on those systems (CI covers the build).
