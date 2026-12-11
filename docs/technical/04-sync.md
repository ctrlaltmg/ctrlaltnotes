---
title: Sync engine
description: Folder and single-file sync, the hybrid logical clock, conflict handling and what hostile cloud files cannot do.
order: 4
---
# Sync engine

The cloud holds ciphertext only. Any client that mirrors a folder works: Proton Drive, iCloud Drive, Dropbox, OneDrive, Google Drive.

## Targets

| Target | Description |
|---|---|
| **Folder** | A directory that mirrors the vault's `vault.json` and `objects/` |
| **Bundle (`.canb`)** | A single file (`CANB` container) holding the same objects. Good for providers that handle one file better |

## Automatic by default

`Settings.auto_sync` is **true** by default and only acts once a target exists. The UI schedules `sync_now {auto:true}` every `sync_interval` seconds (15 to 3600, default 60) while the vault is unlocked and the editor is idle. There is no Sync button; the switch lives in **Settings → Sync**.

Background calls (`status`, `sync_now` with `auto:true`) do **not** reset the idle timer, so an unattended unlocked vault still auto-locks.

## Merge rules

Every object carries a hybrid logical clock `hlc = (wall_ms, counter, device)`.

1. Objects only on one side are copied.
2. If both sides have the object and the contents are equal, nothing happens.
3. `state.can` remembers the clock last seen in sync (`base`).
4. If only one side moved past `base`, that side wins.
5. If **both** moved and contents differ:
    * **Field merge**: `state.can` also remembers a fingerprint of each object's **text** (title, body, name, lock) and of its **place and flags** (folder, pinned, favourite, archived, trash) at the last sync. Each part is taken from the side that changed it, so a pin, move or trash on one device and an edit on another are both kept, and the merged result is written as a new version.
    * **Notes whose text changed on both sides: three-way merge.** Each device keeps the text it last synced of every note (`bases/<id>.can`, sealed like an object, type `B`, never synced). The two edits are compared with that shared text line by line (`merge.rs`, Myers diff) and combined when they change different lines; the title is taken from the side that changed it. The merge refuses, and the old rule applies, when both changed the same or neighbouring lines (or both changed the title), when the note is locked (its text is only readable with the note password, so it has no base file), when the text is very large or very different (over 20,000 lines or 1,000 edit steps), and when the base file does not match the fingerprint in `state.can` (stale, swapped or restored). No conflict markers are ever written into a note.
    * **Old rule (no merge possible)**: the newer (by clock) wins; the other becomes a **conflict copy** (a new note), so no text is lost. A locked note's copy stays locked with the same password.
    * **Live vs tombstone**: live wins (an edit beats a delete).
    * Objects synced before this version have no fingerprint yet: for them the newer side wins and a conflict copy is kept if the text differs, as before.
6. A side **older than `base`** is a replay or rollback and never wins (see [pentest F-02](14-pentest-report.md)).

### Deletion records

Deleting for good leaves a **tombstone** (a small sealed object saying "deleted", with its clock), so every device learns of the deletion. Tombstones are kept **180 days** (`TOMBSTONE_KEEP_MS`); after that, a sync removes them from this device and from the sync folder, but only when every file in the folder could be read (otherwise an unread newer copy could be left behind). A device that already lost the folder's copy drops its own and does not push it back.

A device that has not synced with that folder (or bundle file) for longer than 180 days may still hold a live copy of something deleted and purged in the meantime. For it, an item it did **not change** since its last sync and no longer finds in the folder is moved to **its trash** (and synced so), where it can be restored for 30 days, instead of coming back to life everywhere. An item it **did** change is kept as a note, as an edit always beats a deletion. Within the 180 days a missing file is restored from the device as before (the cloud lost it), and a folder never synced before changes nothing. `state.can` keeps the time of the last sync with each place for this.

## Trust rules for remote files

* Every remote file is parsed and authenticated before use. Failures are **reported and skipped**, never overwritten.
* Only regular files are read (no FIFOs, devices or symlinks), with size caps.
* A symlinked `objects/` directory is refused.
* A remote `vault.json` from a different vault is refused ("foreign vault").
* A newer remote header is staged as `vault.json.pending` only if it is plausible: same vault id, revision at most +1000, KDF cost no higher than `max(local, default)`. Otherwise sync repairs the remote from the local header.
* At the next unlock a staged header is adopted only if it authenticates under the user's password or recovery key **and** unwraps the same master key as before: the key must open the device's `state.can` (never synced) or one of its local notes. A header that authenticates but carries another key (a crafted multi-key wrap) is ignored, and the device keeps its own header.
* Joining checks that the folder's notes open with the key its header gives; otherwise nothing is set up.
* When a side holds a copy **older than the last sync** (step 6 above), the report lists it as `rolled_back` and the app shows a warning: this happens when a cloud provider restores old file versions, after restoring a backup, or in a rollback attack. The newer copy is kept and written back.
* The bytes verified are the bytes copied.
* **Only changed files are read.** For every file in the sync folder the device remembers, inside its sealed `state.can`, the file's size and modification time when it last read it and the clock of what it held. A file whose size and time are unchanged, while the local copy still has that clock, is not read or decrypted again: the two are known to be the same. Anything else (a new, changed or removed file, or a local edit) goes through the full rules above. Files are trusted to this check only once they are 3 seconds old, so a file rewritten within the clock's resolution is read again ("racily clean", as in git). A file that is skipped is never used, so it cannot change local notes. At least once a day, and whenever the sync folder changes, every file is read and authenticated again, so a file damaged or replaced in a way that kept its size and time is still reported. Bundle sync does not use or change this record.

## Attachment parts

Parts (format v2) are handled apart from the clock-based merge, because they never change: a part this device already has is never read from the folder; a new one is recognised by its type byte and read (and authenticated) only if an attachment that this sync reads names it. Parts are copied before the attachments that name them, on both sides, so an attachment never points at a part that is not there yet. When an attachment is removed, its tombstone keeps the part ids and every device removes those parts locally and from the folder. Parts that no attachment names any more are removed locally, and from the folder only when every file there could be read and the part is at least an hour old (a device writes the parts just before the attachment). A tampered part is reported and never copied.

## Phases (the app stays usable during a sync)

A sync runs in three phases (four for a bundle): **plan** (with the vault: copy out the key, the record of unchanged files and the clock of each local object), **read** (without the vault and without the app's lock: list, read and authenticate every changed file in the folder, or unpack the bundle; nothing is written), **apply** (with the vault: header checks, merge, writes to both sides), and for a bundle **write** (pack and save the bundle). Reading a cloud folder can be slow; meanwhile the app keeps answering, and the idle lock still works. Only one sync runs at a time. Edits made during the read phase are merged as usual: an object edited meanwhile is compared with what was read, and one that was skipped as unchanged is then newer here and is written out. If the vault is locked or another vault is opened meanwhile, the apply phase refuses and nothing is merged.

## Password change propagation

Device A changes the password (header_rev+1). Device B's next sync stages the new header. B adopts it **only when the user unlocks with a secret that authenticates against it**. A hostile file therefore cannot lock the user out.

## Reports

`SyncReport` lists `pushed`, `pulled`, `conflicts` and `problems`. The UI shows a short status line (`Synced 10:42`).
