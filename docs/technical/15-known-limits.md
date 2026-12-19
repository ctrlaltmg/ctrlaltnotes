---
title: Known limits
description: Honest list of what the design does not protect against.
order: 15
---
# Known limits

## By design

* Anyone who controls your **unlocked** computer (malware, screen capture, keylogger) defeats any local encryption.
* **Metadata leaks** through sync: number of notes, sizes (rounded to 1 KiB) and modification times of files.
* **Export writes plaintext** on purpose.
* Concurrent offline edits to one note make a **conflict copy**, not a merge.
* Unsigned builds show OS warnings; there is no auto-update.
* Not independently audited. The password and recovery key cannot be reset.

## Found by the pentest and documented

* **Only partial rollback detection.** A device that has synced an item before refuses an older copy of it and warns. A **new** device joining the folder, or a device whose `state.can` was lost, has no record to compare with, so whoever controls the folder can show it an older, internally consistent copy of everything. Detecting that needs a trusted counter outside the folder.
* **A password change does not rotate the master key.** Someone holding an old `vault.json` plus the old password (or the recovery key) can still open the vault. After a leak, create a new vault and move the notes.
* A file in the sync folder that is damaged or replaced while keeping its exact size and modification time is found by the daily full check, not by the next sync. It is never used in the meantime.
* A sync in its read phase holds a copy of the master key (wiped when the phase ends), so locking the vault during a slow sync removes the key from the vault at once but this copy only when the read finishes; nothing is merged after the lock.
* **Update every device** before replacing the master key or creating a new vault with 0.1.0-alpha.4: older app versions cannot read a version 2 header or format v2 attachments (they stop syncing with an error instead of damaging anything).
* Attachment parts are authenticated when used, not at unlock or in the daily full sync check: a damaged part in the sync folder is found when the attachment is opened, exported or copied.
* Attachments are still limited to 4 MiB: the format allows 64 MiB, but the interface sends an attachment in one request.
* Until every device has unlocked once after a key replacement, files a not-yet-switched device writes are under the earlier key; they are written again under the new key when a switched device unlocks.
* **Plaintext may remain in process memory** after lock (no `mlock`, ordinary Rust strings). Saved versions and attachments are not kept in memory after unlock: they are decrypted from disk each time one is opened, and dropped afterwards. Core dumps are turned off on macOS and Linux; on Windows a crash report can still include memory.
* A corrupt or hostile file in the sync folder is **reported and skipped**; sync repairs the header only when the garbage is newer and implausible.
* The web launch token is the only credential once unlocked. Windows exclusive port binding is not used.
* Losing `state.can` causes spurious conflict copies on the next sync (nothing is lost).
* The quick-unlock slot survives a password change made on **another** device; the `localhost` relying-party id is shared by all ports.
* A body near the 4 MiB limit can fail to save because JSON escaping can triple its size.
* A raised Argon2 cost above the default does not propagate automatically to a second device (staged headers are capped at `max(local, default)`).
* Android and iOS are **not** part of this Rust edition.

## Note features

* A **locked note's title** stays visible in the list and to anyone with the vault password; only its text is locked. Forgetting a note password loses that text: the vault password and recovery key do not open it.
* **Attachments** are separate files, so the cloud sees their (1 KiB-rounded) sizes. GIF and PDF files are stored as they are (their metadata is not removed). JPEG orientation data is removed with the rest of the EXIF block, so a photo taken sideways may show rotated.
* **Handwriting to text** is on iPhone and iPad only. Android has no recognizer that works without Google's servers, and computers do not have it yet ([why](23-drawing.md#handwriting-to-text)). Drawing itself works everywhere.
* A drawing is part of its note's text, so a large one makes the note larger (at most about 200 000 characters per drawing), and older app versions show it as a code block.
* Deleted versions, attachments and notes leave small tombstone files (needed so the deletion syncs).
* 0.1.0-alpha.1 skips saved versions and attachments as rejected files and drops the new flags if it edits a note: update every device.
* The math renderer covers a TeX subset; unknown commands are shown as text.
* **Import**:
  * Apple Notes and OneNote need a third-party exporter, because neither app can export Markdown itself.
  * Not read: Joplin `.jex`, encrypted backups, Evernote's encrypted text blocks, Notion databases (`.csv`) and ZIP64 archives. Unzip a ZIP64 archive and import the folder.
  * Formatting with no Markdown equivalent (colours, fonts, layouts) is dropped; the text is kept.

## Platform notes

* **Security-key unlock in the Mac app window** may be refused by Apple's WebKit for unsigned apps; the password and recovery key always work. The Mac app is signed and notarized from 0.1.0-alpha.6, which is expected to fix this; not confirmed yet.
* **Windows and Linux** desktop builds are produced by CI but have had less day-to-day use than the macOS app.
* **Phones:** the Android app is signed with the project's key in every release but is not in Google Play, so Play Protect may warn before installing it. The iPhone and iPad app is not in the App Store: from 0.1.0-alpha.7 each release uploads it to TestFlight, and it can be installed once Apple's beta review has accepted that build (the invitation link is on the website then). On phones:
  * **sync on phones uses a single sync file** (`.canb`, picked with the system's file picker, for example in Google Drive or iCloud Drive), not a folder: computers that share with the phone use Settings → Sync → File…. Each sync copies the whole file in and, if it changed, out again, so a large vault uses more data than on a computer;
  * **no export, attachment saving or opening another vault folder** (these need file pickers that give paths);
  * **the app-switcher cover on iOS** is drawn by the page and may not be in place before iOS takes its snapshot; Android blocks the snapshot itself (`FLAG_SECURE`);
  * **Face ID / Touch ID on iPhone** were tested in the iOS Simulator only, not yet on a device; the item is protected by the Keychain, not (yet) by a Secure Enclave key.
