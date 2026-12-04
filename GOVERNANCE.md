# Governance

CtrlAltNotes is maintained by one person today. This page says who can change what, and how that
will grow when more people join.

## Members with access to sensitive resources

| Member | Role | Access |
|---|---|---|
| [@ctrlaltmg](https://github.com/ctrlaltmg) | Maintainer | Admin of this repository (code, settings, branch rules, security advisories, releases), the website, and the `ctrlaltnotes.com` domain |

Nobody else has write access to the repository, its settings, its release tags or the domain.
GitHub Actions jobs get a short-lived `GITHUB_TOKEN` with read-only rights by default; only the
release job may write, and only to create a draft release and its attestations.

## Roles and responsibilities

* **Maintainer**: reviews and merges every change, keeps `main` protected, triages issues, handles
  security reports as described in [`SECURITY.md`](SECURITY.md), creates signed release tags,
  reviews and publishes each release draft, and keeps this page up to date.
* **Contributor**: anyone who reports a bug, suggests a change or sends a pull request. They follow
  [`CONTRIBUTING.md`](CONTRIBUTING.md) and the [code of conduct](CODE_OF_CONDUCT.md). Contributors
  have no write access.
* **Security reporter**: reports vulnerabilities privately as described in
  [`SECURITY.md`](SECURITY.md).

## Granting more access

Write access, admin rights, release rights or access to the domain are given only after:

1. a history of reviewed contributions to this project (at least several merged pull requests over
   at least three months);
2. a review by the maintainer of the person's public GitHub history and identity, and a call or
   message exchange where they agree to these rules;
3. two-factor authentication on their GitHub account, and commit signing set up.

New members start with the lowest role that does the job (triage, then write) and are added to the
table above in the same pull request that records the decision. Access is removed when it is no
longer needed, and after 6 months without activity.

## Continuity

If the maintainer can no longer continue, the project must still be able to handle issues, accept
changes and make releases:

* A **successor** is designated in the maintainer's GitHub account settings (GitHub's
  "successor" feature for personal repositories). They can take over the repository, its issues,
  pull requests, security advisories and releases.
* Releases are built by GitHub Actions from a signed tag, not on a personal computer, so a new
  maintainer can release with their own signing key; the change of key is announced in the release
  notes and in [`SECURITY.md`](SECURITY.md).
* The source, the full history, the build and the website source are all in Git; nothing needed to
  continue lives only on one computer.

The goal is a second maintainer with admin rights (see the [roadmap](ROADMAP.md)).

## Decisions

The maintainer decides. Large changes (the vault format, cryptography, sync, the license) are
discussed in a public issue first.
