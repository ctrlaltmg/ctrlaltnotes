# Security policy

CtrlAltNotes is an end-to-end encrypted notes app. Security reports are the most important
issues we receive and are handled before anything else.

## Reporting a vulnerability

**Do not open a public issue, discussion or pull request for a vulnerability.**

Report it privately through GitHub:
**Security → Advisories → Report a vulnerability**
(<https://github.com/ctrlaltmg/ctrlaltnotes/security/advisories/new>).

Please include:

* the affected version or commit, and platform (macOS, Windows, Linux, iOS, Android);
* steps to reproduce or a proof of concept;
* the impact you expect (for example: plaintext disclosure, key recovery, code execution in the
  window, bypass of the unlock throttle).

## What to expect

| Step | Target |
|---|---|
| Acknowledgement | within 72 hours |
| First assessment (confirmed or not, severity) | within 7 days |
| Fix released for critical and high issues | within 90 days, usually much sooner |
| Public advisory | after a fix is available, with credit if you want it |

We follow coordinated disclosure. If a report is not acted on within these times, you are free to
publish after notifying us.

## Scope

In scope: everything in this repository: `crates/core` (cryptography, vault format, sync),
`crates/service`, `app/` (desktop and phone app), `ui/`. `crates/test-host` (the server the browser tests drive) is not released, but reports about it are welcome too.

Out of scope: an attacker who controls the unlocked computer (malware, a keylogger), lost
passwords or recovery keys, denial of service from your own cloud provider. See
[`docs/technical/13-security-model.md`](docs/technical/13-security-model.md) and
[`docs/technical/15-known-limits.md`](docs/technical/15-known-limits.md).

## Supported versions

Until 1.0, only the **latest release** receives security fixes and bug fixes. A release stops
receiving them the day the next one is published: update to it. Alpha and beta releases are for
testing and come with no other support promise. When 1.0 is released, this section will say for how
long each version is supported.

## Published vulnerabilities

Fixed vulnerabilities are published as
[GitHub security advisories](https://github.com/ctrlaltmg/ctrlaltnotes/security/advisories) and
listed in the [changelog](docs/technical/18-changelog.md). Advisories in our dependencies that
**do not** affect CtrlAltNotes are recorded, with the reason, in [`osv-scanner.toml`](osv-scanner.toml)
and as a machine-readable VEX document in [`docs/vex.openvex.json`](docs/vex.openvex.json).

## Dependency and code scanning policy

Every pull request and every push to `main` is checked automatically, and a failing check blocks
the merge (required status checks on `main`):

* **Known vulnerabilities in dependencies** (`cargo audit`, `cargo deny`, OSV-Scanner, Dependabot):
  any vulnerability advisory, of any severity, fails the build. Only crates from crates.io are
  allowed (`deny.toml`, `[sources]`); a new dependency must be justified in its pull request.
* **Licenses** (`cargo deny`): a dependency whose license is not on the allow list in `deny.toml`
  fails the build.
* **Code weaknesses**: `clippy` with warnings as errors, and CodeQL on every pull request and weekly (`.github/workflows/codeql.yml`), for Rust, JavaScript/TypeScript, Python, the workflows, and the phone plugin's Kotlin and Swift, which are scanned while they are built.

Thresholds for fixing what they find:

| Finding | Fixed within |
|---|---|
| Critical or high vulnerability in a dependency, or critical or high CodeQL alert | 14 days, and always before the next release |
| Medium or low vulnerability, or medium or low CodeQL alert | before the next release, at most 90 days |
| License violation | before the merge (the build fails) |

**No release is made while a scan reports an open finding.** A finding may be accepted only when it
does not affect CtrlAltNotes (for example the vulnerable function is never called). It is then
recorded with the reason and an expiry date in `osv-scanner.toml` and `docs/vex.openvex.json`, or
dismissed in GitHub code scanning with a written reason, and reviewed again when it expires.

## Secrets and credentials

* The project stores **no long-lived secrets** in GitHub: no repository or organisation secrets,
  no deploy keys, no package-registry tokens. CI uses only the per-job `GITHUB_TOKEN`, read-only
  by default, which GitHub creates for each run and revokes when it ends. Release attestations are
  signed with a short-lived Sigstore certificate tied to the workflow (no stored key).
* The maintainer's GitHub account uses two-factor authentication. Commit and tag signing keys live
  only on the maintainer's computer, protected by a passphrase, and are never copied to CI.
* Secrets never go into the repository: gitleaks runs in the release gate, in a pre-commit hook and
  in CI over the full history (`.gitleaks.toml`).
* If a key or token may have leaked, it is revoked at once and replaced, the affected releases are
  checked, and the event is published as an advisory. Signing keys are replaced at least every two
  years, and whenever a maintainer leaves.

## Verifying releases

Release artifacts are built in GitHub Actions from a signed tag and published with SHA-256 checksums
and build provenance attestations. Verify a download with:

```bash
gh attestation verify <file> --repo ctrlaltmg/ctrlaltnotes
```
