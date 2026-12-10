// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! Folder-based sync. The "remote" is just a directory that a cloud client mirrors
//! (Proton Drive, iCloud Drive, Dropbox, Syncthing, ...). It only ever holds ciphertext.
//!
//! Merge rules per object id (hybrid logical clock = (wall_ms, counter, device)):
//!   * identical clock                       -> nothing to do
//!   * only one side changed since last sync -> higher clock wins, copied to the other side
//!   * both changed, same content            -> higher clock wins
//!   * live vs tombstone                     -> live wins (an edit never silently loses to a delete)
//!   * both edited a note, different content -> higher clock wins, loser kept as a "conflict copy"
//!   * both changed a folder                 -> higher clock wins
//!
//! Unreadable / tampered / foreign remote files are reported and skipped: never trusted and
//! never overwritten.

use crate::crypto::{is_obj_name, MAX_FILE_BYTES};
use crate::error::{Result, VaultError};
use crate::fsutil::{mkdir_private, read_capped, write_atomic};
use crate::vault::{
    body_eq, fp, header_bytes, now_ms, parse_header, pending_acceptable, text_fp, Obj, Vault,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::Path;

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
    vault.state.bases.insert(o.id.clone(), base_of(o));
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

pub fn sync_folder(vault: &mut Vault, remote_dir: &Path) -> Result<SyncReport> {
    sync_dir(vault, remote_dir, true)
}

/// `cache`: skip files unchanged since the last sync with this folder. Off for a bundle,
/// whose files are unpacked fresh each time; it then leaves the folder's cache as it is.
pub(crate) fn sync_dir(vault: &mut Vault, remote_dir: &Path, cache: bool) -> Result<SyncReport> {
    vault.key()?;
    let mut rep = SyncReport::default();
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

    // ---- which remote files changed since this device last read them
    let dir_key = remote_dir.to_string_lossy().into_owned();
    let now = now_ms();
    let full =
        !cache || vault.state.seen_dir != dir_key || now - vault.state.full_check > FULL_CHECK_MS;
    if full && cache {
        vault.state.seen.clear();
        vault.state.seen_dir = dir_key;
    }
    // (size, mtime ns) of every remote file, taken BEFORE it is read
    let mut stats: HashMap<String, (i64, i64)> = HashMap::new();
    // files skipped because neither they nor the local copy changed since the last sync
    let mut unchanged: HashSet<String> = HashSet::new();

    // ---- read remote objects (keep the exact verified bytes: no re-read, no TOCTOU)
    let mut remote_objs: BTreeMap<String, (Obj, Vec<u8>)> = BTreeMap::new();
    let mut blocked: HashSet<String> = HashSet::new();
    let mut names: Vec<String> = fs::read_dir(&robj)?
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    names.sort();
    for name in names {
        if !is_obj_name(&name) {
            rep.ignored.push(name);
            continue;
        }
        let p = robj.join(&name);
        let stem = name[..32].to_string();
        if let Some(st) = file_stat(&p) {
            stats.insert(stem.clone(), st);
            let same = !full
                && vault.state.seen.get(&stem).is_some_and(|&(sz, mt, w, c)| {
                    (sz, mt) == st
                        && vault
                            .objs
                            .get(&stem)
                            .is_some_and(|l| (l.hlc.0, l.hlc.1) == (w, c))
                });
            if same {
                unchanged.insert(stem);
                rep.unchanged += 1;
                continue;
            }
        }
        match read_capped(&p, MAX_FILE_BYTES) {
            Ok(bytes) => match vault.parse_object_bytes(&stem, &bytes) {
                Ok(o) => {
                    remote_objs.insert(o.id.clone(), (o, bytes));
                }
                Err(_) => {
                    rep.errors.push(name);
                    blocked.insert(stem);
                }
            },
            Err(_) => {
                rep.errors.push(name);
                blocked.insert(stem);
            }
        }
    }

    let local_objs: BTreeMap<String, Obj> = vault.objs.clone();
    let all_ids: BTreeSet<String> = local_objs
        .keys()
        .cloned()
        .chain(remote_objs.keys().cloned())
        .collect();

    for oid in all_ids {
        if blocked.contains(&oid) || unchanged.contains(&oid) {
            continue;
        }
        let l = local_objs.get(&oid);
        let r = remote_objs.get(&oid).map(|(o, _)| o);
        let winner_is_local = match (l, r) {
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => continue,
            (Some(l), Some(r)) => {
                if l.hlc == r.hlc {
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
                                if lt && rt && l.kind == "note" && text_differs(l, r) {
                                    conflict_copy(vault, loser, &robj, &mut rep)?;
                                }
                                let merged = merge_obj(pick(lt, rt), pick(lm, rm));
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
        let remote_hlc = match remote_objs.get(oid) {
            Some((r, _)) => Some(&r.hlc),
            None if unchanged.contains(oid) => Some(&l.hlc),
            None => None,
        };
        if remote_hlc == Some(&l.hlc) {
            seen.insert(oid.clone(), (sz, mt, l.hlc.0, l.hlc.1));
        }
    }
    if cache {
        vault.state.seen = seen;
        if full {
            vault.state.full_check = now;
        }
    }
    vault.save_state()?;
    Ok(rep)
}

/// A remote file is read again in full at least this often, so a file damaged or replaced
/// in the sync folder without changing its size and time is still found and reported.
const FULL_CHECK_MS: i64 = 24 * 60 * 60 * 1000;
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
