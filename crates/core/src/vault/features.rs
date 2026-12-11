// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! Note features on top of the vault: pin / favourite / archive, trash, note history,
//! attachments, a second password on one note, #tags, [[links]] with backlinks and the graph,
//! and importing from other apps.
//!
//! Everything is stored inside sealed objects, like notes. Indexes (tags, links, graph) are
//! computed in memory from decrypted notes and never written to disk; locked notes are
//! never read for them.

use super::{clean_name, now_ms, NoteEntry, Obj, Vault, MAX_NAME_CHARS};
use crate::crypto::{self, random_bytes, KDF_DEFAULT};
use crate::error::{Result, VaultError};
use crate::import::{self, ImportedNote};
use crate::knowledge::{self, link_key};
use crate::media::{self, MAX_ATTACHMENT_BYTES};
use crate::policy;
use std::collections::{BTreeMap, HashMap, HashSet};

/// A new saved version is kept at most this often while a note is being edited.
pub const REVISION_EVERY_MS: i64 = 10 * 60 * 1000;
/// Saved versions kept per note (the oldest are deleted).
pub const MAX_REVISIONS: usize = 30;
/// Items in the trash are deleted for good after this long.
pub const TRASH_KEEP_MS: i64 = 30 * 24 * 60 * 60 * 1000;
/// Most notes one import may create.
pub const MAX_IMPORT_NOTES: usize = 20_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrashEntry {
    pub id: String,
    /// "note" or "folder"
    pub kind: String,
    pub title: String,
    pub trashed: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RevisionEntry {
    pub id: String,
    pub created: i64,
    pub title: String,
    pub chars: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttachmentEntry {
    pub id: String,
    pub name: String,
    pub mime: String,
    pub bytes: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Graph {
    /// (id, title, number of links touching it)
    pub nodes: Vec<(String, String, usize)>,
    /// (from id, to id), each pair once
    pub edges: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportReport {
    pub notes: usize,
    pub folders: usize,
    pub skipped: usize,
    /// The folder everything was imported into.
    pub folder_id: Option<String>,
    /// Notes that link to files of the export: (note id, [(link as written, path)]).
    pub refs: Vec<(String, Vec<(String, String)>)>,
}

impl Vault {
    fn note_mut_clone(&self, oid: &str) -> Result<Obj> {
        self.key()?;
        match self.objs.get(oid) {
            Some(o) if !o.deleted && o.trashed == 0 && o.kind == "note" => Ok(o.clone()),
            _ => Err(VaultError::other("note not found")),
        }
    }

    // ------------------------------------------------------------ pin / favourite / archive
    /// Change any of the three flags of a note (`None` = leave as it is).
    pub fn set_note_flags(
        &mut self,
        oid: &str,
        pinned: Option<bool>,
        favorite: Option<bool>,
        archived: Option<bool>,
    ) -> Result<()> {
        let mut n = self.note_mut_clone(oid)?;
        let before = n.clone();
        if let Some(p) = pinned {
            n.pinned = p;
        }
        if let Some(f) = favorite {
            n.favorite = f;
        }
        if let Some(a) = archived {
            n.archived = a;
        }
        if n != before {
            self.put(n)?;
        }
        Ok(())
    }

    /// Archived notes (hidden from the tree, still searchable), by title.
    pub fn list_archive(&self) -> Result<Vec<NoteEntry>> {
        self.key()?;
        let mut v: Vec<NoteEntry> = self
            .objs
            .values()
            .filter(|o| o.kind == "note" && o.visible() && o.archived)
            .map(NoteEntry::of)
            .collect();
        v.sort_by_cached_key(|a| a.title.to_lowercase());
        Ok(v)
    }

    // ------------------------------------------------------------ trash
    /// Ids of `oid` and every note/folder inside it that is not deleted.
    fn subtree(&self, oid: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut todo = vec![oid.to_string()];
        while let Some(cur) = todo.pop() {
            if !seen.insert(cur.clone()) {
                continue;
            }
            out.push(cur.clone());
            for (i, c) in &self.objs {
                if c.parent.as_deref() == Some(cur.as_str())
                    && !c.deleted
                    && (c.kind == "note" || c.kind == "folder")
                {
                    todo.push(i.clone());
                }
            }
        }
        out
    }

    /// Move a note or folder (with everything inside it) to the trash. Content is kept.
    pub fn trash(&mut self, oid: &str) -> Result<()> {
        self.key()?;
        match self.objs.get(oid) {
            Some(o) if o.visible() => {}
            _ => return Err(VaultError::other("not found")),
        }
        // Items trashed by one action share its time (restore brings them back together), so
        // two actions must never share one: two trashes within the same millisecond would
        // otherwise look like one, and restoring one item would bring back the other.
        let latest = self.objs.values().map(|o| o.trashed).max().unwrap_or(0);
        let when = now_ms().max(latest + 1);
        for i in self.subtree(oid) {
            if let Some(mut o) = self.objs.get(&i).cloned() {
                if o.trashed == 0 {
                    o.trashed = when;
                    self.note_keys.remove(&i);
                    self.put(o)?;
                }
            }
        }
        Ok(())
    }

    /// Put an item back from the trash, with what was trashed together with it. If its
    /// folder is gone or still in the trash, it comes back at the top level.
    pub fn restore(&mut self, oid: &str) -> Result<()> {
        self.key()?;
        let (when, parent) = match self.objs.get(oid) {
            Some(o) if !o.deleted && o.trashed > 0 => (o.trashed, o.parent.clone()),
            _ => return Err(VaultError::other("not in the trash")),
        };
        let parent_ok = parent.as_deref().is_some_and(|p| {
            self.objs
                .get(p)
                .is_some_and(|po| po.kind == "folder" && po.visible())
        });
        for i in self.subtree(oid) {
            if let Some(mut o) = self.objs.get(&i).cloned() {
                if o.trashed == when {
                    o.trashed = 0;
                    if i == oid && !parent_ok {
                        o.parent = None;
                    }
                    self.put(o)?;
                }
            }
        }
        Ok(())
    }

    /// What is in the trash: only the top items (a trashed folder stands for its contents).
    pub fn list_trash(&self) -> Result<Vec<TrashEntry>> {
        self.key()?;
        let mut v: Vec<TrashEntry> = self
            .objs
            .values()
            .filter(|o| !o.deleted && o.trashed > 0 && (o.kind == "note" || o.kind == "folder"))
            .filter(|o| {
                // hide an item that was trashed together with its folder
                !o.parent.as_deref().is_some_and(|p| {
                    self.objs
                        .get(p)
                        .is_some_and(|po| !po.deleted && po.trashed == o.trashed)
                })
            })
            .map(|o| TrashEntry {
                id: o.id.clone(),
                kind: o.kind.clone(),
                title: if o.kind == "note" {
                    o.title.clone().unwrap_or_default()
                } else {
                    o.name.clone().unwrap_or_default()
                },
                trashed: o.trashed,
            })
            .collect();
        v.sort_by_key(|e| std::cmp::Reverse(e.trashed));
        Ok(v)
    }

    /// Delete one trashed item for good (its versions and attachments too).
    pub fn delete_forever(&mut self, oid: &str) -> Result<()> {
        match self.objs.get(oid) {
            Some(o) if !o.deleted && o.trashed > 0 => {}
            _ => return Err(VaultError::other("not in the trash")),
        }
        self.delete(oid)
    }

    /// Empty the trash. Returns how many items were deleted.
    pub fn empty_trash(&mut self) -> Result<usize> {
        let ids: Vec<String> = self.list_trash()?.into_iter().map(|e| e.id).collect();
        for i in &ids {
            self.delete(i)?;
        }
        Ok(ids.len())
    }

    /// Delete trash items older than `TRASH_KEEP_MS` (run after unlocking).
    pub fn purge_trash(&mut self, now: i64) -> Result<usize> {
        let old: Vec<String> = self
            .list_trash()?
            .into_iter()
            .filter(|e| now - e.trashed > TRASH_KEEP_MS)
            .map(|e| e.id)
            .collect();
        for i in &old {
            self.delete(i)?;
        }
        Ok(old.len())
    }

    // ------------------------------------------------------------ note history
    fn revisions_of(&self, note: &str) -> Vec<&Obj> {
        let mut v: Vec<&Obj> = self
            .objs
            .values()
            .filter(|o| o.kind == "rev" && !o.deleted && o.parent.as_deref() == Some(note))
            .collect();
        v.sort_by_key(|o| std::cmp::Reverse((o.created, o.id.clone())));
        v
    }

    /// Before a note changes: keep its current text as a saved version, at most every
    /// `REVISION_EVERY_MS`, and at most `MAX_REVISIONS` per note.
    pub(crate) fn snapshot_if_due(&mut self, old: &Obj) -> Result<()> {
        let body = old.body.as_deref().unwrap_or("");
        if body.is_empty() || old.locked.is_some() {
            return Ok(());
        }
        let now = now_ms();
        let revs = self.revisions_of(&old.id);
        if revs
            .first()
            .is_some_and(|r| now - r.created < REVISION_EVERY_MS)
        {
            return Ok(());
        }
        let newest = revs.first().map(|r| r.id.clone());
        if let Some(r) = newest.map(|i| self.full(&i)).transpose()? {
            if r.body.as_deref() == Some(body) && r.title == old.title {
                return Ok(());
            }
        }
        let mut r = Obj::blank(
            hex::encode(random_bytes::<16>()),
            "rev",
            Some(old.id.clone()),
        );
        r.title = old.title.clone();
        r.body = Some(body.to_string());
        self.put(r)?;
        let extra: Vec<String> = self
            .revisions_of(&old.id)
            .iter()
            .skip(MAX_REVISIONS)
            .map(|o| o.id.clone())
            .collect();
        for i in extra {
            self.delete(&i)?;
        }
        Ok(())
    }

    /// Saved versions of a note, newest first.
    pub fn list_revisions(&self, note: &str) -> Result<Vec<RevisionEntry>> {
        self.key()?;
        Ok(self
            .revisions_of(note)
            .into_iter()
            .map(|o| RevisionEntry {
                id: o.id.clone(),
                created: o.created,
                title: o.title.clone().unwrap_or_default(),
                chars: match &o.stub {
                    Some(s) => s.size,
                    None => o.body.as_deref().map(|b| b.chars().count()).unwrap_or(0),
                },
            })
            .collect())
    }

    /// The text of one saved version: (title, body).
    pub fn get_revision(&self, rev: &str) -> Result<(String, String)> {
        self.key()?;
        match self.objs.get(rev).map(|_| self.full(rev)).transpose()? {
            Some(o) if o.kind == "rev" && !o.deleted => Ok((
                o.title.clone().unwrap_or_default(),
                o.body.clone().unwrap_or_default(),
            )),
            _ => Err(VaultError::other("version not found")),
        }
    }

    /// Bring a saved version back. The current text is kept as a version first, so a
    /// restore can itself be undone.
    pub fn restore_revision(&mut self, rev: &str) -> Result<String> {
        let (title, body) = self.get_revision(rev)?;
        let note = self
            .objs
            .get(rev)
            .and_then(|o| o.parent.clone())
            .ok_or_else(|| VaultError::other("version not found"))?;
        let cur = self.note_mut_clone(&note)?;
        if cur.locked.is_some() {
            return Err(VaultError::other("this note is locked"));
        }
        // force a version of the current text, whatever the interval
        let mut keep = Obj::blank(hex::encode(random_bytes::<16>()), "rev", Some(note.clone()));
        keep.title = cur.title.clone();
        keep.body = cur.body.clone();
        if keep.body.as_deref().is_some_and(|b| !b.is_empty()) {
            self.put(keep)?;
        }
        let mut n = cur;
        n.title = Some(title);
        n.body = Some(body);
        self.put(n)?;
        Ok(note)
    }

    // ------------------------------------------------------------ attachments
    /// Attach a file to a note. The type is detected from the bytes; photo metadata
    /// (including GPS location) is removed before anything is stored.
    pub fn add_attachment(
        &mut self,
        note: &str,
        name: &str,
        data: &[u8],
    ) -> Result<AttachmentEntry> {
        let n = self.note_mut_clone(note)?;
        if n.locked.is_some() {
            return Err(VaultError::other(
                "remove the note's lock first: attachments cannot be locked",
            ));
        }
        if data.is_empty() {
            return Err(VaultError::other("the file is empty"));
        }
        let (kind, clean) = media::clean(data)?;
        let id = hex::encode(random_bytes::<16>());
        let mut f = Obj::blank(id.clone(), "file", Some(note.to_string()));
        let name = clean_name(
            &name.chars().take(MAX_NAME_CHARS).collect::<String>(),
            "name",
        )?;
        f.name = Some(name.clone());
        f.mime = Some(kind.mime().to_string());
        f.size = clean.len() as i64;
        // the parts first: a file object never points at parts that are not written yet
        f.chunks = Some(self.write_chunks(&clean)?);
        self.put(f)?;
        Ok(AttachmentEntry {
            id,
            name,
            mime: kind.mime().to_string(),
            bytes: clean.len(),
        })
    }

    /// (name, media type, bytes) of an attachment.
    pub fn get_attachment(&self, id: &str) -> Result<(String, String, Vec<u8>)> {
        self.key()?;
        match self.objs.get(id) {
            Some(o) if o.kind == "file" && !o.deleted => {
                let data = self.attachment_bytes(o, MAX_ATTACHMENT_BYTES)?;
                Ok((
                    o.name.clone().unwrap_or_default(),
                    o.mime.clone().unwrap_or_default(),
                    data,
                ))
            }
            _ => Err(VaultError::other("attachment not found")),
        }
    }

    pub fn list_attachments(&self, note: &str) -> Result<Vec<AttachmentEntry>> {
        self.key()?;
        let mut v: Vec<AttachmentEntry> = self
            .objs
            .values()
            .filter(|o| o.kind == "file" && !o.deleted && o.parent.as_deref() == Some(note))
            .map(|o| AttachmentEntry {
                id: o.id.clone(),
                name: o.name.clone().unwrap_or_default(),
                mime: o.mime.clone().unwrap_or_default(),
                bytes: match (&o.stub, &o.chunks) {
                    (_, Some(_)) => o.size as usize,
                    (Some(s), None) => s.size,
                    (None, None) => o.body.as_deref().map(|b| b.len() * 3 / 4).unwrap_or(0),
                },
            })
            .collect();
        v.sort_by_cached_key(|a| a.name.to_lowercase());
        Ok(v)
    }

    pub fn remove_attachment(&mut self, id: &str) -> Result<()> {
        self.key()?;
        match self.objs.get(id) {
            Some(o) if o.kind == "file" && !o.deleted => {}
            _ => return Err(VaultError::other("attachment not found")),
        }
        self.delete(id)
    }

    /// A file an imported note links to: store it as an attachment of that note (metadata
    /// removed, like any attachment) and point the links at it. `links` are the link texts as
    /// they appear in the note (from [`ImportReport::refs`]).
    pub fn attach_imported(
        &mut self,
        note: &str,
        links: &[String],
        name: &str,
        data: &[u8],
    ) -> Result<AttachmentEntry> {
        let e = self.add_attachment(note, name, data)?;
        let mut n = self.note_mut_clone(note)?;
        let mut body = n.body.clone().unwrap_or_default();
        let to = format!("attachment:{}", e.id);
        let label = e.name.replace(['[', ']'], "");
        for l in links.iter().filter(|l| !l.is_empty() && l.len() <= 1000) {
            body = body
                .replace(&format!("]({l})"), &format!("]({to})"))
                .replace(&format!("]({l} "), &format!("]({to} "))
                .replace(&format!("![[{l}]]"), &format!("![{label}]({to})"));
            // Obsidian size suffix: ![[pic.png|200]]
            while let Some(i) = body.find(&format!("![[{l}|")) {
                let Some(j) = body[i..].find("]]") else { break };
                body.replace_range(i..i + j + 2, &format!("![{label}]({to})"));
            }
        }
        if body.len() <= super::MAX_BODY_BYTES && Some(&body) != n.body.as_ref() {
            n.body = Some(body);
            self.put(n)?;
        }
        Ok(e)
    }

    // ------------------------------------------------------------ note lock
    /// Encrypt a note's text with its own password. Its saved versions are deleted (they
    /// hold the plain text). The note is closed afterwards.
    pub fn lock_note(&mut self, oid: &str, password: &str) -> Result<()> {
        let mut n = self.note_mut_clone(oid)?;
        if n.locked.is_some() {
            return Err(VaultError::other("this note is already locked"));
        }
        if !self.list_attachments(oid)?.is_empty() {
            return Err(VaultError::other(
                "remove the attachments first: they cannot be locked",
            ));
        }
        policy::check_new_password(password)?;
        let nk = crypto::note_key_new(password, KDF_DEFAULT)?;
        n.locked = Some(crypto::note_lock_seal(
            &nk,
            n.body.as_deref().unwrap_or(""),
        )?);
        n.body = Some(String::new());
        let revs: Vec<String> = self
            .revisions_of(oid)
            .iter()
            .map(|o| o.id.clone())
            .collect();
        self.put(n)?;
        for r in revs {
            self.delete(&r)?;
        }
        self.note_keys.remove(oid);
        Ok(())
    }

    /// Open a locked note with its password for this session. Wrong password = `Auth` error.
    pub fn open_locked_note(&mut self, oid: &str, password: &str) -> Result<()> {
        let n = self.note_mut_clone(oid)?;
        let blob = n
            .locked
            .ok_or_else(|| VaultError::other("this note is not locked"))?;
        let (nk, _body) = crypto::note_lock_open(password, &blob)?;
        self.note_keys.insert(oid.to_string(), nk);
        Ok(())
    }

    /// Close a locked note again (forget its key).
    pub fn close_locked_note(&mut self, oid: &str) {
        self.note_keys.remove(oid);
    }

    /// Remove the lock (needs the note password): the text is stored like any other note.
    pub fn unlock_note_permanently(&mut self, oid: &str, password: &str) -> Result<()> {
        let mut n = self.note_mut_clone(oid)?;
        let blob = n
            .locked
            .clone()
            .ok_or_else(|| VaultError::other("this note is not locked"))?;
        let (_nk, body) = crypto::note_lock_open(password, &blob)?;
        n.locked = None;
        n.body = Some(body.to_string());
        self.put(n)?;
        self.note_keys.remove(oid);
        Ok(())
    }

    // ------------------------------------------------------------ tags, links, graph
    /// Notes whose text may be read for indexes: visible, not archived, not locked.
    fn indexable(&self) -> impl Iterator<Item = &Obj> {
        self.objs
            .values()
            .filter(|o| o.kind == "note" && o.visible() && o.locked.is_none())
    }

    /// Every tag with the number of notes using it, by name.
    pub fn tags(&self) -> Result<Vec<(String, usize)>> {
        self.key()?;
        let mut count: BTreeMap<String, (String, usize)> = BTreeMap::new();
        for o in self.indexable() {
            for t in knowledge::tags(o.body.as_deref().unwrap_or("")) {
                let e = count.entry(t.to_lowercase()).or_insert((t, 0));
                e.1 += 1;
            }
        }
        Ok(count.into_values().collect())
    }

    /// Notes with a tag (case-insensitive; `#a` also matches `#a/b`), by title.
    pub fn notes_with_tag(&self, tag: &str) -> Result<Vec<NoteEntry>> {
        self.key()?;
        let want = tag.trim_start_matches('#').to_lowercase();
        let sub = format!("{want}/");
        let mut v: Vec<NoteEntry> = self
            .indexable()
            .filter(|o| {
                knowledge::tags(o.body.as_deref().unwrap_or(""))
                    .iter()
                    .any(|t| {
                        let t = t.to_lowercase();
                        t == want || t.starts_with(&sub)
                    })
            })
            .map(NoteEntry::of)
            .collect();
        v.sort_by_cached_key(|a| a.title.to_lowercase());
        Ok(v)
    }

    /// Title key -> note id. When titles repeat, the most recently changed note wins.
    fn title_index(&self) -> HashMap<String, String> {
        let mut best: HashMap<String, (i64, String)> = HashMap::new();
        for o in self
            .objs
            .values()
            .filter(|o| o.kind == "note" && o.visible())
        {
            let k = link_key(o.title.as_deref().unwrap_or(""));
            let e = best.entry(k).or_insert((i64::MIN, String::new()));
            if (o.modified, &o.id) > (e.0, &e.1) {
                *e = (o.modified, o.id.clone());
            }
        }
        best.into_iter().map(|(k, (_, id))| (k, id)).collect()
    }

    /// The note a `[[Title]]` link points to, if there is one.
    pub fn resolve_link(&self, title: &str) -> Result<Option<String>> {
        self.key()?;
        Ok(self.title_index().get(&link_key(title)).cloned())
    }

    fn link_pairs(&self) -> Vec<(String, String)> {
        let idx = self.title_index();
        let mut pairs = Vec::new();
        let mut seen = HashSet::new();
        for o in self.indexable() {
            for t in knowledge::links(o.body.as_deref().unwrap_or("")) {
                if let Some(to) = idx.get(&link_key(&t)) {
                    if *to != o.id && seen.insert((o.id.clone(), to.clone())) {
                        pairs.push((o.id.clone(), to.clone()));
                    }
                }
            }
        }
        pairs
    }

    /// Notes that link to `oid`, by title.
    pub fn backlinks(&self, oid: &str) -> Result<Vec<NoteEntry>> {
        self.key()?;
        let mut v: Vec<NoteEntry> = self
            .link_pairs()
            .into_iter()
            .filter(|(_, to)| to == oid)
            .filter_map(|(from, _)| self.objs.get(&from).map(NoteEntry::of))
            .collect();
        v.sort_by_cached_key(|a| a.title.to_lowercase());
        Ok(v)
    }

    /// Every visible note (archived ones excluded) and the links between them.
    pub fn graph(&self) -> Result<Graph> {
        self.key()?;
        let edges: Vec<(String, String)> = self
            .link_pairs()
            .into_iter()
            .filter(|(a, b)| {
                [a, b]
                    .iter()
                    .all(|i| self.objs.get(*i).is_some_and(|o| !o.archived))
            })
            .collect();
        let mut degree: HashMap<&str, usize> = HashMap::new();
        for (a, b) in &edges {
            *degree.entry(a.as_str()).or_default() += 1;
            *degree.entry(b.as_str()).or_default() += 1;
        }
        let mut nodes: Vec<(String, String, usize)> = self
            .objs
            .values()
            .filter(|o| o.kind == "note" && o.visible() && !o.archived)
            .map(|o| {
                (
                    o.id.clone(),
                    o.title.clone().unwrap_or_default(),
                    degree.get(o.id.as_str()).copied().unwrap_or(0),
                )
            })
            .collect();
        nodes.sort_by_cached_key(|n| n.1.to_lowercase());
        Ok(Graph { nodes, edges })
    }

    // ------------------------------------------------------------ import
    /// A live sub-folder of `parent` with this name (case-insensitive), if there is one.
    fn child_folder(&self, parent: &str, name: &str) -> Option<String> {
        let want = name.trim().to_lowercase();
        self.objs
            .values()
            .find(|o| {
                o.kind == "folder"
                    && o.visible()
                    && o.parent.as_deref() == Some(parent)
                    && o.name.as_deref().unwrap_or("").to_lowercase() == want
            })
            .map(|o| o.id.clone())
    }

    /// Import files from other apps. `files` are (relative path, text). Everything goes into
    /// a new top-level folder `folder_name`, or into the existing folder `into` (a large import
    /// arrives in several batches); folders from the files' paths are recreated beneath it,
    /// reusing ones that already exist.
    pub fn import_files(
        &mut self,
        folder_name: &str,
        into: Option<&str>,
        files: &[(String, String)],
    ) -> Result<ImportReport> {
        self.key()?;
        if let Some(i) = into {
            self.live(Some(i), "folder")?;
        }
        let mut rep = ImportReport::default();
        let mut notes: Vec<ImportedNote> = Vec::new();
        for (path, text) in files {
            let (n, skipped) = import::parse_file(path, text);
            rep.skipped += skipped;
            for x in n {
                if notes.len() >= MAX_IMPORT_NOTES {
                    rep.skipped += 1;
                } else {
                    notes.push(x);
                }
            }
        }
        if notes.is_empty() {
            return Ok(rep);
        }
        let root = match into {
            Some(i) => i.to_string(),
            None => {
                rep.folders += 1;
                self.create_folder(folder_name, None)?
            }
        };
        let mut dirs: HashMap<Vec<String>, String> = HashMap::new();
        for n in notes {
            let mut parent = root.clone();
            for depth in 1..=n.folders.len() {
                let key = n.folders[..depth].to_vec();
                parent = match dirs.get(&key) {
                    Some(id) => id.clone(),
                    None => {
                        let name = &n.folders[depth - 1];
                        let id = match self.child_folder(&parent, name) {
                            Some(id) => id,
                            None => {
                                rep.folders += 1;
                                self.create_folder(name, Some(&parent))?
                            }
                        };
                        dirs.insert(key, id.clone());
                        id
                    }
                };
            }
            let id = self.create_note(&n.title, &n.body, Some(&parent))?;
            if !n.refs.is_empty() {
                rep.refs.push((id, n.refs));
            }
            rep.notes += 1;
        }
        rep.folder_id = Some(root);
        Ok(rep)
    }
}
