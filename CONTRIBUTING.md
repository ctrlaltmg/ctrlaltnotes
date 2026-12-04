# Contributing

Thank you for helping. Because CtrlAltNotes protects people's private notes, every change goes
through the same checks, and changes to cryptography get extra review.

## Before you start

* **Security issues**: do not open an issue. Follow [`SECURITY.md`](SECURITY.md).
* **Bugs and ideas**: open an issue first so the approach can be agreed before you write code.
* **Code contributions**: see [Licensing of contributions](#licensing-of-contributions) below.

## Project layout

```
crates/core/      cryptography, vault format, sync, ZIP export (no UI, no OS APIs)
crates/service/   the command dispatcher every host calls (one API for all apps)
crates/server/    web host: hardened localhost HTTP server (binary ctrlaltnotes-web)
app/              Tauri 2 app: macOS, Windows, Linux (iOS and Android planned)
ui/               the single front end (HTML/CSS/JS, no framework, no build step)
docs/technical/   technical documentation, published at ctrlaltnotes.com/docs
docs/             security design, architecture and pentest notes, README media
brand/            icon and logo generator
tests/            browser end-to-end and Markdown robustness tests
scripts/check.sh  the release gate
.github/          CI, release and Scorecard workflows, Dependabot, templates
```

Architecture in depth: [`docs/technical/01-overview.md`](docs/technical/01-overview.md). Building every target: [`docs/technical/11-building.md`](docs/technical/11-building.md).

## Development setup

```bash
# Rust (stable, 1.80+): https://rustup.rs
cargo install cargo-audit cargo-deny --locked
brew install gitleaks            # or see https://github.com/gitleaks/gitleaks
git clone https://github.com/ctrlaltmg/ctrlaltnotes.git && cd ctrlaltnotes
cargo test                       # backend tests
cargo run -p ctrlaltnotes-server # web version
cargo install tauri-cli --version "^2" --locked
cargo tauri dev                  # desktop app
```

Linux needs the WebKitGTK packages listed in [`docs/technical/11-building.md`](docs/technical/11-building.md).

## The release gate

Every commit must pass:

```bash
./scripts/check.sh
```

It runs rustfmt, clippy with warnings as errors, the release-mode tests, `cargo audit`,
`cargo deny` (licenses, sources, advisories), a gitleaks secret scan and a JavaScript syntax
check. CI runs the same on Linux, macOS and Windows; a pull request cannot be merged while it fails.

## Rules for changes

* Every new feature and every bug fix comes with an automated test (Rust tests in `crates/*/tests`,
  browser checks in `tests/e2e_ui.py`) that fails without the change.
* No `unsafe` code (`#![forbid(unsafe_code)]` everywhere).
* New dependencies need a reason in the pull request, a license on the `deny.toml` allow-list, and
  should be widely used and maintained. Fewer dependencies is better.
* Anything that touches `crates/core/src/crypto.rs`, the vault format or sync needs a test and an
  update to the matching page in `docs/technical/`.
* The UI never builds HTML from strings; paths are never accepted from the page.
* Update `docs/technical/18-changelog.md` for user-visible changes.
* Every source file starts with an `SPDX-License-Identifier: AGPL-3.0-only` line and an
  `SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors` line (the release gate checks both).

## Coding style

* **Rust**: the standard [Rust style guide](https://doc.rust-lang.org/style-guide/) as applied by
  `rustfmt` with its default settings, and every `clippy` lint at its default level, with warnings
  as errors. Both are enforced by the release gate and CI.
* **JavaScript** (`ui/`): plain modern JavaScript with no third-party code; DOM built with
  `document.createElement` only, never HTML strings; no inline styles or scripts (the CSP forbids
  them). `node --check` runs on every file in CI.
* **Python** (tests and tools): [PEP 8](https://peps.python.org/pep-0008/).
* **Shell**: `set -euo pipefail`, quoted variables.

## Code review

Every change reaches `main` through a pull request; direct pushes are blocked. Before merging, the
reviewer checks that:

1. all required checks pass (tests on three systems, audit, deny, secrets, UI, sign-off);
2. the change does what its description says, and nothing else;
3. there is a test that fails without the change;
4. no new dependency, permission, network access or file path from the UI slipped in;
5. cryptography, the vault format and sync are unchanged, or the change comes with known-answer or
   compatibility tests and an updated page in `docs/technical/`;
6. user-visible changes are in the changelog and the docs.

A change is acceptable when all six hold. Review comments must be resolved before merging. Until
there is a second maintainer, the maintainer reviews outside contributions and their own changes
with this same list; see [`GOVERNANCE.md`](GOVERNANCE.md).

New here? Issues labelled
[`good first issue`](https://github.com/ctrlaltmg/ctrlaltnotes/labels/good%20first%20issue) are
small tasks that need no knowledge of the cryptography.

## Commits

* Sign your commits (SSH or GPG): `main` only accepts signed commits.
* Add a `Signed-off-by:` line (`git commit -s`) to **every commit**, certifying the
  [Developer Certificate of Origin](https://developercertificate.org/): that you wrote the change or
  have the right to submit it under the project's license. The `sign-off` check in CI fails a pull
  request with a commit that has none (`git rebase --signoff main` adds them).
* Write the subject in the imperative ("Add theme setting"), 72 characters or less.

## Licensing of contributions

The project is licensed under **AGPL-3.0-only**. The apps are also distributed through the Apple
App Store and Google Play, whose terms are not compatible with the AGPL for code owned by third
parties. Projects in the same situation (for example Signal) therefore ask contributors to sign a
Contributor License Agreement.

Until a CLA is published in this repository, **external code contributions cannot be merged**.
Issues, bug reports, reproductions, documentation feedback and security reports are very welcome.
