// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! Folder-based sync. The "remote" is just a directory that a cloud client mirrors
//! (Proton Drive, iCloud Drive, Dropbox, OneDrive, Google Drive, ...). It only ever holds ciphertext.
//!
//! Merge rules per object id (hybrid logical clock = (wall_ms, counter, device)):
//!   * identical clock                       -> nothing to do
//!   * only one side changed since last sync -> higher clock wins, copied to the other side
//!   * both changed, same content            -> higher clock wins
//!   * live vs tombstone                     -> live wins (an edit never silently loses to a delete)
//!   * both edited a note's text           -> three-way merge against the text both last synced
//!     (`bases/`); if the edits overlap: higher clock wins, loser kept as a "conflict copy"
//!   * tombstones older than 180 days       -> removed on both sides (see TOMBSTONE_KEEP_MS)
//!   * both changed a folder                 -> higher clock wins
//!
//! Unreadable / tampered / foreign remote files are reported and skipped: never trusted and
//! never overwritten.

use crate::crypto::{is_obj_name, sealed_type, MAX_FILE_BYTES, TYPE_CHUNK};
use crate::error::{Result, VaultError};
use crate::fsutil::{mkdir_private, read_capped, read_head, write_atomic};
use crate::vault::{
    body_eq, fp, header_bytes, now_ms, open_chunk_with_keys, parse_header, parse_with_keys,
    pending_acceptable, text_fp, Obj, Vault,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncReport {
    pub pushed: Vec<String>,
    pub pulled: Vec<String>,
    /// ids of conflict copies created
    pub conflicts: Vec<String>,
    /// remote files that failed authentication
    pub errors: Vec<String>,
    /// stray files (e.g. cloud "name (1)" copies)
    pub ignored: Vec<String>,
    /// ids where one side held a copy OLDER than this device last synced (a cloud provider
    /// restoring old file versions, a restored backup, or a rollback attack). The newer copy
    /// was kept and written back; the user is told, because this should not happen by itself.
    pub rolled_back: Vec<String>,
    /// Files not read again: neither they nor the local copy changed since the last sync.
    pub unchanged: usize,
    /// notes edited on both sides whose edits were combined (no conflict copy needed)
    pub merged: Vec<String>,
    /// deletion records older than `TOMBSTONE_KEEP_MS`, removed here and from the folder
    pub purged: usize,
    /// unchanged notes or folders missing from the folder after this device was away longer
    /// than `TOMBSTONE_KEEP_MS`: moved to the trash here rather than brought back
    pub trashed_missing: Vec<String>,
}

fn same_content(a: &Obj, b: &Obj) -> bool {
    a.kind == b.kind
        && a.parent == b.parent
        && a.title == b.title
        && a.name == b.name
        && body_eq(a, b)
        && a.deleted == b.deleted
        && a.pinned == b.pinned
        && a.favorite == b.favorite
        && a.archived == b.archived
        && a.trashed == b.trashed
        && a.locked == b.locked
        && a.mime == b.mime
}

/// Where it is and its flags (folder, pinned, favourite, archived, trash).
fn meta_fp(o: &Obj) -> String {
    let b = |x: bool| if x { "1" } else { "0" };
    fp(&[
        o.parent.as_deref().unwrap_or(""),
        b(o.pinned),
        b(o.favorite),
        b(o.archived),
        &o.trashed.to_string(),
    ])
}

fn base_of(o: &Obj) -> String {
    format!("{}.{}", text_fp(o), meta_fp(o))
}

pub(crate) fn record_synced(vault: &mut Vault, o: &Obj) {
    vault.state.synced.insert(o.id.clone(), o.hlc.clone());
    let b = base_of(o);
    let changed = vault.state.bases.get(&o.id) != Some(&b);
    vault.state.bases.insert(o.id.clone(), b);
    if o.kind == "note" {
        if o.deleted || o.locked.is_some() || o.body.is_none() {
            vault.remove_base(&o.id); // nothing to merge: deleted, or text only the note password opens
        } else if changed || !vault.has_base(&o.id) {
            vault.save_base(o);
        }
    }
}

/// Both devices edited the text of a note since they last agreed on it: merge the two edits
/// against that shared text, line by line. `None` = no usable base, a locked note, or edits
/// that overlap; the caller then keeps both versions (conflict copy).
fn merge_text(vault: &Vault, oid: &str, base_fp: &str, l: &Obj, r: &Obj, win: &Obj) -> Option<Obj> {
    if l.locked.is_some() || r.locked.is_some() || l.kind != "note" {
        return None;
    }
    let (bt, bb) = vault.load_base(oid)?;
    let mut check = l.clone();
    check.title = Some(bt.clone());
    check.body = Some(bb.clone());
    check.locked = None;
    check.stub = None;
    if text_fp(&check) != base_fp {
        return None; // not the text both sides last agreed on
    }
    let s = |x: &Option<String>| x.clone().unwrap_or_default();
    let (lt, rt, lb, rb) = (s(&l.title), s(&r.title), s(&l.body), s(&r.body));
    let title = crate::merge::merge_value(&bt, &lt, &rt)?.to_string();
    let body = crate::merge::merge3(&bb, &lb, &rb)?;
    let mut m = win.clone();
    m.title = Some(title);
    m.body = Some(body);
    Some(m)
}

/// Text from one side, place and flags from (possibly) the other.
fn merge_obj(text: &Obj, meta: &Obj) -> Obj {
    let mut m = text.clone();
    m.parent = meta.parent.clone();
    m.pinned = meta.pinned;
    m.favorite = meta.favorite;
    m.archived = meta.archived;
    m.trashed = meta.trashed;
    m
}

/// Did the text itself differ? (Only then is a conflict copy worth keeping: a pin, archive or
/// trash on one device and an edit on another must not spawn copies.)
fn text_differs(a: &Obj, b: &Obj) -> bool {
    a.title != b.title || !body_eq(a, b) || a.locked != b.locked
}

/// How long a deletion record is kept (180 days). Every device that syncs within that time sees
/// the deletion; after it the record is removed here and from the sync folder.
pub const TOMBSTONE_KEEP_MS: i64 = 180 * 24 * 60 * 60 * 1000;

pub fn sync_folder(vault: &mut Vault, remote_dir: &Path) -> Result<SyncReport> {
    sync_dir(vault, remote_dir, true)
}

/// `cache`: skip files unchanged since the last sync with this folder. Off for a bundle,
/// whose files are unpacked fresh each time; it then leaves the folder's cache as it is.
pub(crate) fn sync_dir(vault: &mut Vault, remote_dir: &Path, cache: bool) -> Result<SyncReport> {
    let plan = plan_sync(vault, remote_dir, cache)?;
    let scan = scan_remote(plan)?;
    apply_sync(vault, scan)
}

/// What reading the sync folder needs from the vault, copied out of it so the slow part of a
/// sync (listing, reading and authenticating every changed file) can run without the vault,
/// and so without the app's lock. Holds a copy of the master key, wiped on drop.
pub struct SyncPlan {
    /// the current master key, then the earlier ones
    keys: Vec<Zeroizing<[u8; 32]>>,
    vault_id: String,
    remote_dir: PathBuf,
    /// what `state.last_sync` calls this place: the folder, or the bundle file
    pub(crate) place: String,
    cache: bool,
    full: bool,
    seen: BTreeMap<String, (i64, i64, i64, i64)>,
    local_hlc: HashMap<String, (i64, i64)>,
    local_chunks: HashSet<String>,
}

/// The sync folder as read in the first phase: every changed file, authenticated.
pub struct RemoteScan {
    plan: SyncPlan,
    /// (size, mtime ns) of every remote file, taken BEFORE it was read
    stats: HashMap<String, (i64, i64)>,
    /// files not read: unchanged since the last sync (with the clock they held)
    unchanged: HashMap<String, (i64, i64)>,
    /// the exact verified bytes: no re-read later, no TOCTOU
    remote_objs: BTreeMap<String, (Obj, Vec<u8>)>,
    blocked: HashSet<String>,
    errors: Vec<String>,
    ignored: Vec<String>,
    /// attachment parts present in the sync folder (not read unless needed)
    remote_chunks: HashSet<String>,
    /// parts this device lacks that a remote attachment needs: authenticated bytes
    pulled_chunks: Vec<(String, Vec<u8>)>,
}

/// Phase 1 (with the vault, quick): copy out what the read phase needs.
pub fn plan_sync(vault: &Vault, remote_dir: &Path, cache: bool) -> Result<SyncPlan> {
    let keys = vault.all_keys()?;
    let dir_key = remote_dir.to_string_lossy();
    let full = !cache
        || vault.state.seen_dir != dir_key
        || now_ms() - vault.state.full_check > FULL_CHECK_MS;
    Ok(SyncPlan {
        keys,
        vault_id: vault.header.vault_id.clone(),
        remote_dir: remote_dir.to_path_buf(),
        place: dir_key.to_string(),
        cache,
        full,
        seen: if full {
            BTreeMap::new()
        } else {
            vault.state.seen.clone()
        },
        local_hlc: vault
            .objs
            .iter()
            .map(|(k, o)| (k.clone(), (o.hlc.0, o.hlc.1)))
            .collect(),
        local_chunks: vault.chunk_ids.clone(),
    })
}

/// Phase 2 (without the vault, slow): read and authenticate every changed remote file.
/// Writes nothing.
pub fn scan_remote(plan: SyncPlan) -> Result<RemoteScan> {
    let robj = plan.remote_dir.join("objects");
    if fs::symlink_metadata(&robj).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(VaultError::other(
            "remote objects folder is not a plain directory",
        ));
    }
    let mut scan = RemoteScan {
        plan,
        stats: HashMap::new(),
        unchanged: HashMap::new(),
        remote_objs: BTreeMap::new(),
        blocked: HashSet::new(),
        errors: Vec::new(),
        ignored: Vec::new(),
        remote_chunks: HashSet::new(),
        pulled_chunks: Vec::new(),
    };
    let mut names: Vec<String> = match fs::read_dir(&robj) {
        Ok(rd) => rd
            .filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().into_string().ok())
            .collect(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e.into()),
    };
    names.sort();
    for name in names {
        if !is_obj_name(&name) {
            scan.ignored.push(name);
            continue;
        }
        let p = robj.join(&name);
        let stem = name[..32].to_string();
        // attachment parts never change: one this device has is not read; a new one is only
        // recognised by its header here, and read below if an attachment needs it
        if scan.plan.local_chunks.contains(&stem)
            || (!scan.plan.local_hlc.contains_key(&stem)
                && read_head(&p, 5).is_ok_and(|h| sealed_type(&h) == Some(TYPE_CHUNK)))
        {
            scan.remote_chunks.insert(stem);
            continue;
        }
        if let Some(st) = file_stat(&p) {
            scan.stats.insert(stem.clone(), st);
            if let Some(&(sz, mt, w, c)) = scan.plan.seen.get(&stem) {
                if (sz, mt) == st && scan.plan.local_hlc.get(&stem) == Some(&(w, c)) {
                    scan.unchanged.insert(stem, (w, c));
                    continue;
                }
            }
        }
        match read_capped(&p, MAX_FILE_BYTES)
            .and_then(|bytes| Ok((parse_with_keys(&scan.plan.keys, &stem, &bytes)?.0, bytes)))
        {
            Ok((o, bytes)) => {
                scan.remote_objs.insert(o.id.clone(), (o, bytes));
            }
            Err(_) => {
                scan.errors.push(name);
                scan.blocked.insert(stem);
            }
        }
    }
    // parts of remote attachments that this device does not have yet
    let wanted: Vec<String> = scan
        .remote_objs
        .values()
        .filter(|(o, _)| !o.deleted)
        .filter_map(|(o, _)| o.chunks.as_ref())
        .flatten()
        .filter(|c| !scan.plan.local_chunks.contains(*c) && scan.remote_chunks.contains(*c))
        .cloned()
        .collect();
    for id in wanted {
        let name = format!("{id}.can");
        match read_capped(&robj.join(&name), MAX_FILE_BYTES).and_then(|b| {
            open_chunk_with_keys(&scan.plan.keys, &id, &b)?;
            Ok(b)
        }) {
            Ok(b) => scan.pulled_chunks.push((id, b)),
            Err(_) => scan.errors.push(name),
        }
    }
    Ok(scan)
}

/// Phase 3 (with the vault): merge what was read into the vault and write the results to
/// both sides. Local changes made since phase 1 are taken into account: an object edited in
/// between is compared with the remote copy as usual (one that was skipped as unchanged is
/// then simply newer here and is written out).
pub fn apply_sync(vault: &mut Vault, scan: RemoteScan) -> Result<SyncReport> {
    vault.key()?;
    let RemoteScan {
        plan,
        stats,
        unchanged,
        remote_objs,
        blocked,
        errors,
        ignored,
        remote_chunks,
        pulled_chunks,
    } = scan;
    if plan.vault_id != vault.header.vault_id {
        return Err(VaultError::other("the vault changed during sync"));
    }
    let remote_dir = plan.remote_dir.as_path();
    let mut rep = SyncReport {
        errors,
        ignored,
        ..SyncReport::default()
    };
    let robj = remote_dir.join("objects");
    mkdir_private(remote_dir)?;
    if fs::symlink_metadata(&robj).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(VaultError::other(
            "remote objects folder is not a plain directory",
        ));
    }
    mkdir_private(&robj)?;

    // ---- header (vault identity + password-change propagation)
    let lh = vault.header.clone();
    let rpath = remote_dir.join("vault.json");
    if !rpath.exists() {
        write_atomic(&rpath, &header_bytes(&lh))?;
    } else {
        let rh = parse_header(&read_capped(&rpath, 65536)?)?;
        if rh.vault_id != lh.vault_id {
            return Err(VaultError::other(
                "remote folder belongs to a different vault",
            ));
        }
        if rh.header_rev > lh.header_rev {
            if pending_acceptable(&rh, &lh) {
                // Can't verify the new wrap without the password: stage it; unlock() adopts it
                // only if it authenticates under the user's own secret.
                write_atomic(&vault.root.join("vault.json.pending"), &header_bytes(&rh))?;
            } else {
                // Implausible header (absurd revision or KDF cost): a hostile or broken file.
                // Never stage it; repair the remote with our own header instead.
                write_atomic(&rpath, &header_bytes(&lh))?;
            }
        } else if rh.header_rev < lh.header_rev {
            write_atomic(&rpath, &header_bytes(&lh))?;
        }
    }

    let now = now_ms();
    if plan.full && plan.cache {
        vault.state.seen.clear();
        vault.state.seen_dir = remote_dir.to_string_lossy().into_owned();
    }
    // skipped files that are still the same as the local copy (not edited since phase 1)
    let skip: HashSet<String> = unchanged
        .iter()
        .filter(|(id, &h)| vault.objs.get(*id).is_some_and(|l| (l.hlc.0, l.hlc.1) == h))
        .map(|(id, _)| id.clone())
        .collect();
    rep.unchanged = skip.len();

    // ---- attachment parts first, so no attachment ever points at a part not yet there
    for (id, bytes) in &pulled_chunks {
        write_atomic(&vault.objects_dir().join(format!("{id}.can")), bytes)?;
        vault.chunk_ids.insert(id.clone());
    }
    let local_parts: Vec<String> = vault
        .objs
        .values()
        .filter(|o| !o.deleted)
        .filter_map(|o| o.chunks.as_ref())
        .flatten()
        .filter(|c| vault.chunk_ids.contains(*c) && !remote_chunks.contains(*c))
        .cloned()
        .collect();
    for id in local_parts {
        write_atomic(&robj.join(format!("{id}.can")), &vault.object_bytes(&id)?)?;
    }

    let local_objs: BTreeMap<String, Obj> = vault.objs.clone();
    let all_ids: BTreeSet<String> = local_objs
        .keys()
        .cloned()
        .chain(remote_objs.keys().cloned())
        .collect();

    // ---- deletion records: kept TOMBSTONE_KEEP_MS, then removed on both sides, but only when
    // every file in the folder could be read (so no unread copy is left behind)
    let can_purge = rep.errors.is_empty();
    let clock = now + vault.sync_skew;
    let expired = |o: &Obj| o.deleted && clock - o.hlc.0 > TOMBSTONE_KEEP_MS;
    // This device has not synced with this place for longer than records are kept: a file it
    // still has, did not change, and no longer finds there may have been deleted and purged
    // in the meantime. It goes to the trash here (recoverable for 30 days) instead of coming
    // back to life everywhere. Within the window a missing file is restored as before (the
    // cloud lost it), and a place never synced before (no record) changes nothing.
    let away = vault
        .state
        .last_sync
        .get(&plan.place)
        .is_some_and(|&t| clock - t > TOMBSTONE_KEEP_MS);

    for oid in all_ids {
        if blocked.contains(&oid) || skip.contains(&oid) {
            continue;
        }
        let l = local_objs.get(&oid);
        let r = remote_objs.get(&oid).map(|(o, _)| o);
        let winner_is_local = match (l, r) {
            (Some(l), None) if expired(l) => {
                if can_purge {
                    vault.forget_tombstone(&oid); // already purged in the folder
                    rep.purged += 1;
                }
                continue;
            }
            (Some(l), None)
                if away
                    && !l.deleted
                    && l.trashed == 0
                    && (l.kind == "note" || l.kind == "folder")
                    && vault.state.synced.get(&oid) == Some(&l.hlc) =>
            {
                let mut t = l.clone();
                t.trashed = now;
                let t = vault.put_synced(t)?;
                write_atomic(&robj.join(format!("{oid}.can")), &vault.object_bytes(&oid)?)?;
                record_synced(vault, &t);
                rep.trashed_missing.push(oid.clone());
                rep.pushed.push(oid);
                continue;
            }
            (Some(_), None) => true,
            (None, Some(r)) if expired(r) => {
                if can_purge {
                    let _ = fs::remove_file(robj.join(format!("{oid}.can")));
                    vault.forget_synced(&oid);
                    rep.purged += 1;
                }
                continue;
            }
            (None, Some(_)) => false,
            (None, None) => continue,
            (Some(l), Some(r)) => {
                if l.hlc == r.hlc {
                    if expired(l) && can_purge {
                        let _ = fs::remove_file(robj.join(format!("{oid}.can")));
                        vault.forget_tombstone(&oid);
                        rep.purged += 1;
                        continue;
                    }
                    record_synced(vault, l);
                    continue;
                }
                let base = vault.state.synced.get(&oid).cloned();
                let both_changed = base.as_ref() != Some(&l.hlc) && base.as_ref() != Some(&r.hlc);
                // Clocks only move forward. A side that is OLDER than the last state we synced
                // is a replayed/rolled-back copy (e.g. a cloud provider restoring an old file
                // version): it must never win, resurrect a deletion or spawn a fake conflict.
                if base.as_ref().is_some_and(|b| r.hlc < *b) && l.hlc >= *base.as_ref().unwrap() {
                    rep.rolled_back.push(oid.clone());
                    true
                } else if base.as_ref().is_some_and(|b| l.hlc < *b)
                    && r.hlc >= *base.as_ref().unwrap()
                {
                    rep.rolled_back.push(oid.clone());
                    false
                } else if both_changed && !same_content(l, r) {
                    if l.deleted != r.deleted {
                        !l.deleted // live beats tombstone
                    } else {
                        let local_wins = l.hlc > r.hlc;
                        let (win, loser) = if local_wins { (l, r) } else { (r, l) };
                        let base = vault.state.bases.get(&oid).cloned();
                        let base = base.as_deref().and_then(|b| b.split_once('.'));
                        match base {
                            Some((bt, bm)) if !l.deleted => {
                                // three-way merge: each part comes from the side that changed it
                                let (lt, rt) = (text_fp(l) != bt, text_fp(r) != bt);
                                let (lm, rm) = (meta_fp(l) != bm, meta_fp(r) != bm);
                                let pick = |a: bool, b: bool| match (a, b) {
                                    (true, false) => l,
                                    (false, true) => r,
                                    _ => win,
                                };
                                let mut text_merged = None;
                                if lt && rt && l.kind == "note" && text_differs(l, r) {
                                    text_merged = merge_text(vault, &oid, bt, l, r, win);
                                    if text_merged.is_some() {
                                        rep.merged.push(oid.clone());
                                    } else {
                                        conflict_copy(vault, loser, &robj, &mut rep)?;
                                    }
                                }
                                let text_src = text_merged.as_ref().unwrap_or(pick(lt, rt));
                                let merged = merge_obj(text_src, pick(lm, rm));
                                if !same_content(&merged, win) {
                                    vault.observe_hlc(&r.hlc);
                                    let m = vault.put_synced(merged)?;
                                    let bytes = vault.object_bytes(&oid)?;
                                    write_atomic(&robj.join(format!("{oid}.can")), &bytes)?;
                                    record_synced(vault, &m);
                                    rep.pushed.push(oid);
                                    continue;
                                }
                            }
                            _ => {
                                if l.kind == "note" && !l.deleted && text_differs(l, r) {
                                    conflict_copy(vault, loser, &robj, &mut rep)?;
                                }
                            }
                        }
                        local_wins
                    }
                } else {
                    l.hlc > r.hlc
                }
            }
        };
        if winner_is_local {
            let bytes = vault.object_bytes(&oid)?;
            write_atomic(&robj.join(format!("{oid}.can")), &bytes)?;
            if let Some(l) = local_objs.get(&oid) {
                record_synced(vault, l);
            }
            rep.pushed.push(oid);
        } else if let Some((ro, bytes)) = remote_objs.get(&oid) {
            write_atomic(&vault.objects_dir().join(format!("{oid}.can")), bytes)?;
            record_synced(vault, ro);
            vault.observe_hlc(&ro.hlc);
            vault.adopt_pulled(ro.clone());
            rep.pulled.push(oid);
        }
    }

    // ---- removed attachments: their parts go on both sides
    let gone: Vec<String> = vault
        .objs
        .values()
        .filter(|o| o.deleted)
        .filter_map(|o| o.chunks.as_ref())
        .flatten()
        .cloned()
        .collect();
    let retired = std::mem::take(&mut vault.state.retired_chunks);
    for id in gone.iter().chain(&retired) {
        if remote_chunks.contains(id) {
            let _ = fs::remove_file(robj.join(format!("{id}.can")));
        }
    }
    vault.remove_chunks(&gone);
    // parts no attachment names any more on this device (replaced by a key change made
    // elsewhere, or left by an interrupted save): nothing can need them
    let named: HashSet<&String> = vault
        .objs
        .values()
        .filter_map(|o| o.chunks.as_ref())
        .flatten()
        .collect();
    let orphans: Vec<String> = vault
        .chunk_ids
        .iter()
        .filter(|c| !named.contains(c))
        .cloned()
        .collect();
    vault.remove_chunks(&orphans);
    // ...and in the sync folder, when every file there could be read (so nothing unread can
    // name a part) and only parts at least an hour old: a device writes an attachment's
    // parts just before the attachment, and that one must not lose them in between
    if rep.errors.is_empty() {
        let named: HashSet<&String> = vault
            .objs
            .values()
            .chain(remote_objs.values().map(|(o, _)| o))
            .filter_map(|o| o.chunks.as_ref())
            .flatten()
            .collect();
        let old_enough = now - ORPHAN_PART_AGE_MS;
        for id in remote_chunks.iter().filter(|c| !named.contains(c)) {
            let p = robj.join(format!("{id}.can"));
            if file_stat(&p).is_some_and(|(_, mt)| mt / 1_000_000 < old_enough) {
                let _ = fs::remove_file(p);
            }
        }
    }

    // ---- remember the remote files that now hold exactly the local copy. Only files read
    // (or skipped) in this pass, with the size and time taken before reading, and only once
    // they are a few seconds old: a file rewritten within the clock's resolution could keep
    // its size and time, so a fresh one is read again next time ("racily clean", as in git).
    let pushed: HashSet<&String> = rep.pushed.iter().collect();
    let settled = now - SETTLE_MS;
    let mut seen = BTreeMap::new();
    for (oid, &(sz, mt)) in &stats {
        if pushed.contains(oid) || blocked.contains(oid) || mt / 1_000_000 > settled {
            continue;
        }
        let Some(l) = vault.objs.get(oid) else {
            continue;
        };
        let same = match remote_objs.get(oid) {
            Some((r, _)) => r.hlc == l.hlc,
            None => skip.contains(oid),
        };
        if same {
            seen.insert(oid.clone(), (sz, mt, l.hlc.0, l.hlc.1));
        }
    }
    if plan.cache {
        vault.state.seen = seen;
        if plan.full {
            vault.state.full_check = now;
        }
    }
    vault.state.last_sync.insert(plan.place.clone(), now);
    vault.save_state()?;
    Ok(rep)
}

/// A remote file is read again in full at least this often, so a file damaged or replaced
/// in the sync folder without changing its size and time is still found and reported.
const FULL_CHECK_MS: i64 = 24 * 60 * 60 * 1000;
/// A part in the sync folder that no attachment names is removed once it is this old.
const ORPHAN_PART_AGE_MS: i64 = 60 * 60 * 1000;
/// Files changed more recently than this are not trusted to the size-and-time check.
const SETTLE_MS: i64 = 3000;

/// (size, modification time in ns) of a plain file.
fn file_stat(p: &Path) -> Option<(i64, i64)> {
    let m = fs::symlink_metadata(p).ok()?;
    if !m.is_file() {
        return None;
    }
    let t = m
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    Some((
        i64::try_from(m.len()).ok()?,
        i64::try_from(t.as_nanos()).ok()?,
    ))
}

/// Keep the losing side of an edit conflict as a visible, separate note.
fn conflict_copy(vault: &mut Vault, loser: &Obj, robj: &Path, rep: &mut SyncReport) -> Result<()> {
    let mut parent = loser.parent.clone();
    if let Some(p) = &parent {
        match vault.objs.get(p) {
            Some(po) if !po.deleted => {}
            _ => parent = None,
        }
    }
    let dev: String = loser.hlc.2.chars().take(8).collect();
    let title: String = loser
        .title
        .clone()
        .unwrap_or_default()
        .chars()
        .take(140)
        .collect();
    let name = format!("{} (conflict {} {})", title, dev, utc_stamp());
    let cid = vault.create_note(
        &name,
        loser.body.as_deref().unwrap_or(""),
        parent.as_deref(),
    )?;
    if loser.locked.is_some() {
        // a locked loser stays locked (same note password) in its copy
        if let Some(mut c) = vault.objs.get(&cid).cloned() {
            c.locked = loser.locked.clone();
            c.body = Some(String::new());
            vault.put_synced(c)?;
        }
    }
    // create_note() wrote it locally; make it visible to this sync pass
    let bytes = vault.object_bytes(&cid)?;
    write_atomic(&robj.join(format!("{cid}.can")), &bytes)?;
    if let Some(o) = vault.objs.get(&cid).cloned() {
        record_synced(vault, &o);
    }
    rep.conflicts.push(cid.clone());
    rep.pushed.push(cid);
    Ok(())
}

/// "YYYY-MM-DD HH:MM" in UTC without any date library.
fn utc_stamp() -> String {
    let secs = now_ms() / 1000;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (h, mi) = (rem / 3600, (rem % 3600) / 60);
    // civil-from-days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02} {h:02}:{mi:02}")
}
