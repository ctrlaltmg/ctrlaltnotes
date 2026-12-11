---
title: Vault format v1
description: Exact layout of the header, object files and plaintext, as implemented in `crates/core/src`.
order: 2
---
# Vault format (v1 and v2)

The format is defined by `crates/core/src` and exercised by the tests in `crates/core/tests`.

## Header (`vault.json`)

Canonical JSON: sorted keys, compact separators, ASCII-escaped.

```json
{
  "format": "ctrlaltnotes-vault",
  "version": 2,
  "vault_id": "<32 hex>",
  "header_rev": 1,
  "kdf": { "alg": "argon2id", "m": 65536, "t": 3, "p": 4, "salt": "<b64url>" },
  "wrap_pw": "<b64url>",
  "wrap_rec": "<b64url>",
  "key_epoch": 0,
  "prev_keys": ""
}
```

* **Version 2** (new vaults, and any vault after its master key is replaced) adds `key_epoch` (how many times the key was replaced) and `prev_keys`: the earlier master keys, newest first and at most 8, encrypted under the current one (ChaCha20-Poly1305 with a key `HKDF(MK, "ctrlaltnotes/v2/prev-keys")`, AAD = vault id and epoch). Empty exactly when `key_epoch` is 0. Both are part of the authenticated data. A **version 1** header (vaults made before) has neither and is kept as it is: changing the password keeps the version, only replacing the key writes version 2, because rewriting the header needs the password and issues a new recovery key. App versions before 0.1.0-alpha.4 refuse a version 2 header.

* `header_rev` increases on every password change and key replacement and is part of the authenticated data.
* KDF parameters are validated on read: floor `m=19456 KiB, t=2, p=1` (OWASP minimum), ceilings `m=1,048,576, t=20, p=16` so a hostile file cannot demand gigabytes.
* The header is the AAD of both key wraps. Changing any field (a KDF downgrade, a swapped vault id) makes unwrap fail.

## Object file (`objects/<id>.can`)

```text
offset  size  field
0       4     magic "CAN1"
4       1     type: N note, F folder, R saved version, A attachment, C attachment part, S sync state
5       16    object id
21      32    per-file random salt
53      12    nonce
65      ...   ciphertext || 16-byte Poly1305 tag
```

* **AAD** = the first 53 bytes (magic, type, id, salt).
* **Subkey** = HKDF-SHA256(master key, salt = the 32-byte file salt, info = `"ctrlaltnotes/v1/obj/" + type`).
* **Cipher**: ChaCha20-Poly1305 with a fresh random nonce on every write.

## Plaintext

`u32 length || canonical JSON`, padded with zeros to a multiple of 1 KiB, so file sizes only reveal rounded lengths. An **attachment part** (`C`, format v2) holds raw bytes instead of JSON: `u32 length || up to 1 MiB of the attachment`, padded the same way. Parts are never changed once written, have random ids, and are not decrypted at unlock (only their type byte is read): only when an attachment that names them is opened, exported or synced.

The JSON holds: `id`, `type`, `parent`, `deleted`, `created`, `modified`, the hybrid logical clock `hlc = [wall_ms, counter, device]`, and per type:

| Type | Fields |
|---|---|
| note (`N`) | `title`, `body`; optional `pinned`, `favorite`, `archived` (bool), `trashed` (ms, > 0), `locked` (the body encrypted with a note password; `body` is then empty) |
| folder (`F`) | `name`; optional `trashed` |
| saved version (`R`) | `title`, `body`; `parent` = the note |
| attachment (`A`) | `name`, `mime` (one of PNG, JPEG, GIF, WebP, PDF, octet-stream); `parent` = the note; **v2**: `chunks` (the ids of its parts, in order, at most 64) and `size` (bytes; it must fit the number of parts); **v1**: `data` (base64url). A removed attachment keeps `chunks` (ids only, `size` 0), so every device removes the parts |

Optional fields are written only when set, so a note without them is byte-for-byte what 0.1.0-alpha.1 wrote. Every field is validated when a file is read (types, lengths, a well-formed `locked` value, no flags on the wrong type, versions and attachments must have a parent); anything else is rejected as corrupt.

Attachments are written in format v2. In a version 2 vault, format v1 attachments are written again as parts at unlock; in a version 1 vault they are left as they are (older app versions on other devices can still read them) until the key is replaced.

Limits: body ≤ 4 MiB; attachment ≤ 4 MiB (the format allows 64 MiB); names and titles are cleaned (control characters, length). See [Note features](20-note-features.md).

## Device-local files

| File | Content | Synced? |
|---|---|---|
| (in memory) | At unlock every object is authenticated, but only notes and folders are kept whole. Of a saved version or attachment the app keeps its place, clock, size and a fingerprint of its content; the content is read and authenticated again from disk when it is opened, and refused unless it is still the same object (id, clock and fingerprint), so a file swapped on disk after unlock is not shown | — |
| `state.can` | Which clock value of every object was last in sync, and a fingerprint of its text and of its place/flags at that moment (used to detect and merge concurrent edits), and when this device last synced with each place (folder or bundle file). Written at the first unlock; because it is sealed under the master key and never synced, it also proves which key is the vault's own (see [Sync](04-sync.md)) | **Never** |
| `bases/<id>.can` | The text (title and body) of each note as this device last synced it, for three-way merges. Sealed under the master key like an object (type `B`, bound to the note id) and only used when it matches the fingerprint in `state.can`. Not kept for locked notes. Removed when the master key is replaced (the next sync writes new ones) | **Never** |
| `quick.json` | Security-key slot: wrapped master key + credential metadata | **Never** |
| `vault.json.pending` | A newer header seen in the sync folder, adopted at the next unlock only if it authenticates | Written by sync |

Writes are atomic (temp file + rename) and files/folders are created with private permissions (`0600` / `0700` on Unix).
