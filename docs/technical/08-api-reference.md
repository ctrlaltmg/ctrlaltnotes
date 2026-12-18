---
title: Command API reference
description: Every command accepted by Service::dispatch, with arguments and results.
order: 8
---
# Command API reference

Every host calls the same function:

```rust
Service::dispatch(cmd: &str, args: &Value, host_path: Option<&Path>) -> Result<Value, ApiError>
```

* Web: `POST /api/<cmd>`, body = JSON object, header `Authorization: Bearer <token>`, `Content-Type: application/json`.
* Desktop: `invoke('rpc', { cmd, args })`.

Every call is first checked against the **command contract** (`crates/service/src/contract.rs`): the command must exist, every argument must be one it takes, required ones must be present and each must have its declared type (`string`, `id` = 32 hex characters, `boolean`, `integer`, `id[]`, `string[]`, `{path,text}[]`; an optional argument may be `null`). Anything else is refused with `bad_request` (unknown command: `not_found`) before the command runs; each command's own checks (lengths, ranges, existence) still follow. Tests keep the contract in step with the dispatcher, with every call the interface makes and with this page. `save_attachment` also takes an optional `name`, used only by the desktop app as the file name suggested in its save dialog.

Commands other than `status`, `touch`, `system_sheet`, `create_vault`, `unlock`, `unlock_quick`, `unlock_quick_device`, `join_vault`, `quick_info` need an **unlocked** vault and otherwise fail with `locked`.

## Errors

| Wire string | Meaning |
|---|---|
| `locked` | The vault is locked; the UI returns to the unlock screen |
| `throttled:N` | Too many failed attempts; retry in N seconds |
| `cancelled` | The user closed a native dialog |
| other text | A short, non-sensitive message (`invalid input`, `vault already exists`, …) |

HTTP status codes: 200, 400 (bad request), 401 (token), 403 (host/origin), 404, 405, 413, 415. The error body is `{"error": "<wire string>"}`.

## Session and vault

| Command | Arguments | Result |
|---|---|---|
| `status` | none | `{exists, unlocked, sync, sync_label, can_pick, mobile, theme, language, vault_custom, vault_label, idle_lock, quick, settings}` (`mobile` = running on a phone) |
| `touch` | none | `{ok}`; resets the idle timer |
| `system_sheet` | `open?` (bool, default `true`) | `{ok}`; phones: the app is about to open its own system sheet (a file picker, the fingerprint or Face ID prompt), so the trip away from the screen it may cause does not count as leaving the app (up to 15 minutes). Coming back to the front, or `open: false`, closes it |
| `create_vault` | `password` | `{recovery_key}`; applies the [password policy](05-password-policy.md) |
| `unlock` | `password` **or** `recovery` | `{ok}` |
| `unlock_quick` | `secret` (b64url, 32 bytes) | `{ok}` |
| `join_vault` | `kind` (`folder`/`bundle`), `password`; path from native dialog | `{ok}` (desktop only) |
| `lock` | none | `{ok}` |
| `change_password` | `old`, `new` | `{recovery_key}` (new); throttled; removes the quick slot |
| `rotate_key` | `password` | `{recovery_key}` (new); replaces the master key and writes every object again; throttled; removes the quick slot; refused while a sync runs |
| `open_vault_folder` | none; path from native dialog | `{ok}` (desktop only, vault must be locked). Folder must be absolute, a real directory (not a symlink), and either contain `vault.json` or be empty (dot-files ignored). The current sync target is refused. Locks, loads that vault's own settings and sync target, remembers the choice. Does **not** reset the unlock throttle |
| `use_default_vault` | none | `{ok}` (desktop only, vault must be locked); back to the host's default vault folder |

## Notes and folders

| Command | Arguments | Result |
|---|---|---|
| `tree` | none | nested `{folders:[{id,name,folders,notes}], notes:[…], favorites:[…]}`; a note entry is `{id,title,modified,pinned,favorite,locked,archived}`. Archived and trashed notes are left out |
| `get_note` | `id` | `{id,title,body,parent,created,modified,pinned,favorite,archived,trashed,locked,open}`; also for a note in the trash (read-only). A locked note has an empty `body` unless `open` |
| `create_note` | `title?`, `body?`, `parent?` | `{id}` |
| `create_folder` | `name`, `parent?` | `{id}` (nesting ≤ 64) |
| `update_note` | `id`, `body?`, `title?` | `{ok}` |
| `rename_folder` | `id`, `name` | `{ok}` |
| `move_item` | `id`, `parent` (or null) | `{ok}`; refuses cycles |
| `delete_item` | `id` | `{ok}`; deletes for good (tombstone). The UI uses `trash_item` |
| `search` | `query` (≤ 200 chars) | list of `{id,title,modified}`; in memory only |

`id` and `parent` are 32 lowercase hex characters.

## Note features

See [Note features](20-note-features.md). Every `id` / `note` argument must be a 32-hex object id.

| Command | Arguments | Result |
|---|---|---|
| `set_note_flags` | `id`, any of `pinned`, `favorite`, `archived` (bool) | `{ok}` |
| `archive` | none | list of note entries |
| `trash_item` / `restore_item` | `id` | `{ok}`; a folder takes everything inside with it |
| `trash` | none | `[{id,type,title,trashed}]`, newest first |
| `delete_forever` | `id` (must be in the trash) | `{ok}` |
| `empty_trash` | none | `{count}` |
| `revisions` | `id` | `[{id,created,title,chars}]`, newest first |
| `get_revision` | `id` | `{title,body}` |
| `restore_revision` | `id` | `{id}` of the note |
| `add_attachment` | `note`, `name`, `data` (base64url, ≤ 4 MB decoded) | `{id,name,mime,bytes}`; metadata removed |
| `attachments` | `note` | list of `{id,name,mime,bytes}` |
| `get_attachment` | `id` | `{name,mime,data}` |
| `save_attachment` | `id`, `name` (suggested); path from a native save dialog | `{ok}` (desktop only; not inside the vault folder) |
| `remove_attachment` | `id` | `{ok}` |
| `lock_note` | `id`, `password` (password policy applies) | `{ok}`; refused if the note has attachments |
| `open_note` | `id`, `password` | `{ok}`; throttled separately from the vault |
| `close_note` | `id` | `{ok}` |
| `remove_note_lock` | `id`, `password` | `{ok}`; throttled |
| `tags` | none | `[{tag,count}]` |
| `tag_notes` | `tag` | list of note entries (`#a` includes `#a/b`) |
| `backlinks` | `id` | list of note entries that link to it |
| `resolve_link` | `title` | `{id}` or `{id: null}` |
| `graph` | none | `{nodes:[{id,title,links}], edges:[[from,to]]}` |
| `import_files` | `files` (≤ 5000 × `{path,text}`), `folder?`, `into?` (folder id) | `{notes,folders,skipped,folder,refs}`; `refs` = `[{note, refs:[[link, path]]}]`, the files of the export each note links to (`*/name` = find by file name) |
| `import_attachment` | `note`, `links` (≤ 500, as returned in `refs`), `name`, `data` (base64url, ≤ 4 MB) | `{id,name,mime,bytes}`; the file becomes an attachment (metadata removed) and those links point to it |

## Sync

| Command | Arguments | Result |
|---|---|---|
| `sync_now` | `auto?` (bool) | report `{pushed,pulled,conflicts,errors,rolled_back,unchanged,merged,purged,trashed_missing}` (counts; `rolled_back` = older copies found and repaired, the app warns; `unchanged` = files not read again because nothing changed; `merged` = notes edited on both sides and combined; `purged` = deletion records older than 180 days removed; `trashed_missing` = unchanged items missing after this device was away over 180 days, moved to the trash, the app warns); `auto:true` does not reset the idle timer |
| `set_sync` | `kind`, `create?`; path from native dialog | `{ok}` (desktop; Android: `kind` `bundle` only, picked with the system picker, `create` makes a new file) |
| `clear_sync` | none | `{ok}` |

## Settings

`set_theme` takes `theme` = `"dark"` (default), `"light"` or `"system"`. Allowed while locked (not secret); stored app-wide, not per vault. `status.theme` reports it.

`set_language` takes `language` = `"system"` (default: the operating system's language, English if the app has no translation for it), `"en"`, `"pt"`, `"es"`, `"fr"` or `"de"`. Allowed while locked; stored app-wide next to the theme. `status.language` reports it.

`set_settings` accepts any of: `auto_sync` (bool), `sync_interval` (15–3600), `live_preview` (bool), `toolbar` (bool), `daily_note` (bool: show the **Today** button), `start_note` (`"blank"` or `"last"`), `auto_lock` (seconds: `0` = never, otherwise 60–7200), `leave_lock` (lock when the app leaves the screen: `-1` = off, `0` = at once, or `30`, `60`, `300` seconds away). Defaults: `true`, `60`, `true`, `true`, `true`, `"blank"`, the host's idle limit (300 s), at once on a phone and off on a computer (computers lock when the window closes and after `auto_lock`). With "at once" the vault locks as soon as the app is back in front, or after 3 s away, which leaves the page time to save. `status.settings.auto_lock` and `status.idle_lock` report the effective value; `0` means never. With `start_note = "last"` the UI opens the most recently modified note after unlocking. `status.settings` returns the current values.

## Export

| Command | Arguments | Result |
|---|---|---|
| `export_markdown` | `ids` (32-hex array; absent = everything); folder from native dialog | `{count}` (desktop) |
| `export_download` | `ids` | `{name, mime, count, data}` where `data` is base64url; a single note returns the `.md`, anything else a `.zip` (≤ 32 MiB) |

A selected folder includes everything inside it. An empty `ids` array is an error. A note's attachments are written to a `<note> files` folder beside its `.md`, and its `attachment:` links become relative links to them (a note with attachments is therefore always a `.zip` in `export_download`). `count` is the number of notes.

## Security key

| Command | Arguments | Result |
|---|---|---|
| `quick_info` | none | `{enrolled, cred_id, salt, rp_id, label}` |
| `quick_enroll` | `password`, `secret`, `cred_id`, `salt`, `rp_id`, `label?` | `{ok}`; password check is throttled |
| `quick_enroll_device` | `password`, `label?`, `lang?` | `{ok}`. Phones only: the app shell asks for a fingerprint or face and keeps the secret in the Android Keystore or the iOS Keychain; `lang` (`en`, `de`, `es`, `fr`, `pt`) picks the system prompt's words; elsewhere `bad` |
| `unlock_quick_device` | `lang?` | `{ok}`. Phones only, as above |
| `quick_remove` | none | `{ok}` |

## Handwriting to text

| Command | Arguments | Result |
|---|---|---|
| `recognize_ink` | `image`, `lang?` | `{text}`. iPhone and iPad only: the app shell reads the handwriting in `image` (a PNG of a drawing's strokes, standard base64, at most 12 MB encoded) with Apple Vision on the device; `lang` (`en`, `de`, `es`, `fr`, `pt`) is a hint. Nothing is sent anywhere. Elsewhere `bad`; `status` has `ink_text: true` only where it works |

## Example

```bash
# the token is printed in the URL after '#'
curl -s -X POST http://localhost:PORT/api/status \
  -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" -d '{}'
```
