---
title: Cryptography
description: Algorithms, key hierarchy, and why each choice was made.
order: 3
---
# Cryptography

All primitives come from audited **RustCrypto** crates. Nothing is hand-rolled.

| Purpose | Algorithm | Crate | Standard |
|---|---|---|---|
| Password → key | **Argon2id** (default 64 MiB, t=3, p=4) | `argon2` 0.5 | RFC 9106 |
| Authenticated encryption | **ChaCha20-Poly1305** | `chacha20poly1305` 0.10 | RFC 8439 |
| Key derivation | **HKDF-SHA256** | `hkdf` 0.12, `sha2` | RFC 5869 |
| Randomness | OS CSPRNG | `getrandom` 0.2 | |
| Password normalisation | Unicode **NFKC** | `unicode-normalization` | NIST SP 800-63B |

!!! warning "Pinned versions"
    `argon2` 0.6 and `chacha20poly1305` 0.11 have different APIs. Do not bump these crates without porting `crates/core/src/crypto.rs`.

## Key hierarchy

```text
password ──NFKC──► Argon2id(salt) ──► KEK_pw ──unwrap──┐
recovery key (256-bit) ──HKDF("…/recovery")──► KEK_rec ─┤──► master key (MK, 256-bit random)
security key secret ─HKDF(vault_id,"…/quick")► KEK_q ───┘        │
                                                                 ▼
                                          per-object subkey = HKDF(MK, file salt, "…/obj/<type>")
                                                                 │
                                                  ChaCha20-Poly1305(nonce, AAD = first 53 bytes)
```

* The **master key** is random and never derived from the password, so a password change re-wraps one key and re-encrypts **no** note (O(1)).
* A new **recovery key** is issued on every password change.
* **Replacing the master key** (Settings → Encryption key, command `rotate_key`, password required) creates a new random key, writes a version 2 header that wraps it (new recovery key, quick-unlock slots removed) and carries the earlier keys sealed under the new one, then writes every object again under the new key (attachments as new parts; the old parts are removed here and, at the next sync, from the sync folder). The header is written first, so after a crash everything still opens with the earlier key it carries and is written again at the next unlock. Someone with an earlier key (an old copy of the header and the password, an old recovery key or quick-unlock secret) can read neither the new key nor anything written after.
* Another device **adopts** a replaced key at its next unlock after syncing, only if the new header authenticates under the user's password or recovery key **and** carries, sealed under its new key, a key that opens this device's own data (`state.can` or local notes). A header that authenticates but has another key and no such proof is ignored, as before. Objects written under an earlier key (by a device that had not switched yet) open with the earlier keys and are written again under the current key at unlock.
* Per-file subkeys mean a nonce collision in one file cannot affect another.

## Note lock (a second password on one note)

```text
note password --NFKC--> Argon2id(random 16-byte salt, 64 MiB, t=3, p=4) --> note key (32 B)
locked = "v1$" m "$" t "$" p "$" b64url(salt) "$" b64url(nonce || ChaCha20-Poly1305(note key, body, AAD))
AAD    = "ctrlaltnotes/v1/note-lock"
```

The result is stored inside the note's sealed object, so it is encrypted twice. Every save while the note is open uses a fresh nonce. The derived key is kept in memory only while the note is open (`Zeroizing`), and is dropped on **Lock again**, on trash and on vault lock. The AAD is a fixed string rather than the note id, so a sync conflict copy of a locked note opens with the same password; the outer seal already binds the object to its id. Cost parameters read from a file are checked against the same bounds as the vault header. A wrong password is an authentication error and goes through the note-password back-off.

## Why these defaults

* **Argon2id** resists GPU and ASIC guessing; 64 MiB / t=3 / p=4 is above the OWASP minimum (19 MiB / t=2 / p=1).
* **ChaCha20-Poly1305** is fast in software on every platform (no AES hardware needed) and misuse-resistant enough with random 96-bit nonces under per-file subkeys.
* **AAD binding** ties ciphertext to its object id and type, so swapping or renaming files is detected.

## Quantum computers

A large quantum computer would break public-key cryptography (RSA, elliptic curves) with Shor's
algorithm, and recordings made today could be decrypted then ("harvest now, decrypt later").
**The vault uses no public-key cryptography**, so this does not apply to notes:

| Part | Algorithm and key size | Best known quantum attack | Security left |
|---|---|---|---|
| Notes, folders, versions, attachments | ChaCha20-Poly1305, 256-bit per-file subkey | Grover search on the key | about 128 bits |
| Per-file subkeys, recovery and security-key KEKs | HKDF-SHA256 from 256-bit keys and salts | Grover search | about 128 bits |
| Master key, recovery key, security-key secret | 256-bit random | Grover search | about 128 bits |
| Password | Argon2id, 64 MiB / t=3 / p=4 | Grover gives at most a square-root speed-up on guessing, and is slowed down a lot by the memory-hard, sequential work | about the same as today; a long password stays the protection |
| Integrity | Poly1305 tag (one-time key per message), SHA-256 | none practical | unchanged |

For comparison, NIST defines its highest post-quantum security level (category 5) as "at least as
hard as finding a 256-bit AES key", which is the size used here. So **no migration to
post-quantum algorithms is needed for the vault**.

Public-key cryptography appears only *around* the vault, for authenticity, never for note
confidentiality:

* **Release signatures and attestations** (Sigstore, ECDSA P-256) and **commit signatures**
  (SSH Ed25519). A quantum computer could forge these only once it exists; it cannot forge them
  retroactively. Releases also carry SHA-256 checksums, which stay safe. When GitHub and Sigstore
  offer ML-DSA (FIPS 204) signatures, releases will use them.
* **Security-key unlock**: the browser and the key agree on a channel with P-256 ECDH to carry the
  PRF salt and output (CTAP2 hmac-secret). This is local USB/NFC/Bluetooth traffic, not stored or
  synced. An attacker would need to record that local traffic now and own a quantum computer
  later, and would still need the vault files. The 32-byte PRF output itself is symmetric.
* **Downloads and the website** use TLS. Checked on 2026-12-04: the host that serves release
  files (`release-assets.githubusercontent.com`) and `ctrlaltnotes.com` (Cloudflare) negotiate the
  hybrid post-quantum key exchange X25519MLKEM768; `github.com` itself does not yet. Downloads
  are public files, so this protects only which file you fetched, and the checksums and
  attestations still prove what you got.

If an algorithm ever has to change, the vault format can carry the change: every file starts
with `CAN1` and the header has a format version and the KDF parameters, so a new version can
introduce new algorithms and re-encrypt existing files on unlock (see the
[roadmap](https://github.com/ctrlaltmg/ctrlaltnotes/blob/main/ROADMAP.md)).

## Memory hygiene

Keys are held in `Zeroizing` buffers and wiped on lock. See [Known limits](15-known-limits.md) for what is **not** covered (decrypted note text in process memory, no `mlock`). Core dumps are turned off at start on macOS and Linux (`crates/service/src/harden.rs`), so a crash does not write that memory to disk.

## Verification

* RFC known-answer tests for HKDF, ChaCha20-Poly1305 and Argon2id (`crates/core/tests/kat.rs`).
* NFKC password test.

These need the real crates, so they run on your machine with `cargo test`.
