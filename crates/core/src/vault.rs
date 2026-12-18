// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! Encrypted vault: notes (Markdown) organised in folders/subfolders.
//!
//! On disk (identical layout locally and in the synced cloud folder):
//!     vault.json            header: KDF params + wrapped master key (safe to be public)
//!     objects/<32hex>.can    one AEAD-sealed file per note / folder / saved version /
//!                            attachment (random ids; no names leak)
//!     state.can              device-local sync state (never uploaded)
//! Folder names, note titles, Markdown bodies and the tree structure exist only inside sealed
//! objects. Nothing plaintext is ever written to disk (search is in-memory).

use crate::crypto::{
    self, b64d, b64e, hkdf, is_hex32, is_obj_name, normalize_password, random_bytes, Kdf,
    KdfParams, CHUNK_BYTES, KDF_DEFAULT, TYPE_CHUNK, TYPE_FILE, TYPE_FOLDER, TYPE_NOTE, TYPE_REV,
    TYPE_STATE,
};
use crate::error::{cannot_unlock, corrupt, malformed, Result, VaultError};
use crate::fsutil::{mkdir_private, read_capped, read_head, write_atomic};
use crate::json::{canonical, get_bool, get_i64, get_str, vi, vs, JMap};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use unicode_normalization::UnicodeNormalization;
use zeroize::{Zeroize, Zeroizing};

pub const FORMAT: &str = "ctrlaltnotes-vault";
/// Header version written for new vaults and after a master-key change. Version 1 headers
/// (vaults made before) are read and kept as they are until the key is changed.
pub const VERSION: i64 = 2;
pub const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_NAME_CHARS: usize = 200;
pub const STATE_ID: &str = "00000000000000000000000000000000";
const MAX_HEADER_BYTES: usize = 65536;
const MAX_TREE_DEPTH: usize = 128;
/// New folders/moves may not nest deeper than this (display/export tolerate more).
const MAX_NEW_DEPTH: usize = 64;
/// Attachment data is base64 inside the object: at most this many characters.
const MAX_FILE_DATA_CHARS: usize = 6 * 1024 * 1024;
/// Parts of one attachment in format v2 (64 MiB).
pub(crate) const MAX_CHUNKS: usize = 64;
const FILE_MIMES: [&str; 6] = [
    "image/png",
    "image/jpeg",
    "image/gif",
    "image/webp",
    "application/pdf",
    "application/octet-stream",
];

mod features;
pub use features::{AttachmentEntry, Graph, ImportReport, RevisionEntry, TrashEntry};
const WIN_RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------- header
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    pub format: String,
    pub version: i64,
    pub vault_id: String,
    pub header_rev: i64,
    pub kdf: Kdf,
    pub wrap_pw: String,
    pub wrap_rec: String,
    /// Version 2: how many times the master key was changed.
    pub key_epoch: i64,
    /// Version 2: the earlier master keys, sealed under the current one (empty: none).
    pub prev_keys: String,
}

/// AAD for the earlier keys: bound to this vault and key epoch.
fn prev_keys_aad(vault_id: &str, epoch: i64) -> Vec<u8> {
    format!("ctrlaltnotes/v2/prev-keys/{vault_id}/{epoch}").into_bytes()
}

fn kdf_value(k: &Kdf) -> Value {
    let mut m = Map::new();
    m.insert("alg".to_string(), vs(&k.alg));
    m.insert("m".to_string(), vi(k.m as i64));
    m.insert("t".to_string(), vi(k.t as i64));
    m.insert("p".to_string(), vi(k.p as i64));
    m.insert("salt".to_string(), vs(&k.salt));
    Value::Object(m)
}

fn header_value(h: &Header) -> Value {
    let mut m = Map::new();
    m.insert("format".to_string(), vs(&h.format));
    m.insert("version".to_string(), vi(h.version));
    m.insert("vault_id".to_string(), vs(&h.vault_id));
    m.insert("header_rev".to_string(), vi(h.header_rev));
    m.insert("kdf".to_string(), kdf_value(&h.kdf));
    m.insert("wrap_pw".to_string(), vs(&h.wrap_pw));
    m.insert("wrap_rec".to_string(), vs(&h.wrap_rec));
    if h.version >= 2 {
        m.insert("key_epoch".to_string(), vi(h.key_epoch));
        m.insert("prev_keys".to_string(), vs(&h.prev_keys));
    }
    Value::Object(m)
}

/// Is a not-yet-authenticated header from the sync folder plausible enough to even try?
/// Rejects absurd revisions and KDF costs above both our current and the default cost, so a
/// hostile file cannot make unlock burn gigabytes of Argon2 memory or pin the remote header.
pub(crate) fn pending_acceptable(candidate: &Header, current: &Header) -> bool {
    let c = &candidate.kdf;
    let k = &current.kdf;
    candidate.vault_id == current.vault_id
        && candidate.header_rev > current.header_rev
        && candidate.header_rev <= current.header_rev + 1000
        && c.m <= k.m.max(crypto::KDF_DEFAULT.m)
        && c.t <= k.t.max(crypto::KDF_DEFAULT.t)
        && c.p <= k.p.max(crypto::KDF_DEFAULT.p)
}

pub fn header_bytes(h: &Header) -> Vec<u8> {
    canonical(&header_value(h))
}

/// AAD for the two key wraps. Covers format, version, vault id, revision and KDF params, so
/// downgrading the KDF or transplanting another vault's header makes unwrap fail.
fn header_aad(h: &Header, label: &[u8]) -> Vec<u8> {
    let mut m = Map::new();
    m.insert("format".to_string(), vs(&h.format));
    m.insert("version".to_string(), vi(h.version));
    m.insert("vault_id".to_string(), vs(&h.vault_id));
    m.insert("header_rev".to_string(), vi(h.header_rev));
    m.insert("kdf".to_string(), kdf_value(&h.kdf));
    if h.version >= 2 {
        m.insert("key_epoch".to_string(), vi(h.key_epoch));
        m.insert("prev_keys".to_string(), vs(&h.prev_keys));
    }
    let mut out = canonical(&Value::Object(m));
    out.extend_from_slice(label);
    out
}

pub fn parse_header(raw: &[u8]) -> Result<Header> {
    let bad = || VaultError::other("malformed vault header");
    if raw.len() > MAX_HEADER_BYTES {
        return Err(bad());
    }
    let v: Value = serde_json::from_slice(raw).map_err(|_| bad())?;
    let m = v.as_object().ok_or_else(bad)?;
    let version = get_i64(m, "version").unwrap_or(0);
    if get_str(m, "format") != Some(FORMAT) || !(1..=VERSION).contains(&version) {
        return Err(VaultError::other("unsupported vault"));
    }
    let (key_epoch, prev_keys) = if version >= 2 {
        let e = get_i64(m, "key_epoch").ok_or_else(bad)?;
        let p = get_str(m, "prev_keys").ok_or_else(bad)?;
        if !(0..=1_000_000).contains(&e) || p.len() > 1024 || (p.is_empty() != (e == 0)) {
            return Err(bad());
        }
        b64d(p)?;
        (e, p.to_string())
    } else {
        (0, String::new())
    };
    let vault_id = get_str(m, "vault_id").ok_or_else(bad)?;
    if !is_hex32(vault_id) {
        return Err(bad());
    }
    let header_rev = get_i64(m, "header_rev").ok_or_else(bad)?;
    if header_rev < 0 {
        return Err(bad());
    }
    let km: &JMap = m.get("kdf").and_then(|k| k.as_object()).ok_or_else(bad)?;
    let alg = get_str(km, "alg").unwrap_or("");
    let (mi, ti, pi) = (
        get_i64(km, "m").unwrap_or(-1),
        get_i64(km, "t").unwrap_or(-1),
        get_i64(km, "p").unwrap_or(-1),
    );
    let kp = crypto::validate_kdf(alg, mi, ti, pi)?;
    let salt = get_str(km, "salt").ok_or_else(bad)?;
    if b64d(salt)?.len() < 16 {
        return Err(bad());
    }
    let wrap_pw = get_str(m, "wrap_pw").ok_or_else(bad)?;
    let wrap_rec = get_str(m, "wrap_rec").ok_or_else(bad)?;
    b64d(wrap_pw)?;
    b64d(wrap_rec)?;
    Ok(Header {
        format: FORMAT.to_string(),
        version,
        vault_id: vault_id.to_string(),
        header_rev,
        kdf: Kdf {
            alg: "argon2id".to_string(),
            m: kp.m,
            t: kp.t,
            p: kp.p,
            salt: salt.to_string(),
        },
        wrap_pw: wrap_pw.to_string(),
        wrap_rec: wrap_rec.to_string(),
        key_epoch,
        prev_keys,
    })
}

// ---------------------------------------------------------------- recovery key
const B32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

fn b32_encode(data: &[u8]) -> String {
    let mut out = String::new();
    let mut buf: u32 = 0;
    let mut bits: u32 = 0;
    for &b in data {
        buf = (buf << 8) | b as u32;
        bits += 8;
        while bits >= 5 {
            out.push(B32[((buf >> (bits - 5)) & 31) as usize] as char);
            bits -= 5;
        }
        buf &= (1u32 << bits) - 1;
    }
    if bits > 0 {
        out.push(B32[((buf << (5 - bits)) & 31) as usize] as char);
    }
    out
}

fn b32_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut buf: u32 = 0;
    let mut bits: u32 = 0;
    for c in s.bytes() {
        let v = B32.iter().position(|&x| x == c)? as u32;
        buf = (buf << 5) | v;
        bits += 5;
        if bits >= 8 {
            out.push((buf >> (bits - 8)) as u8);
            bits -= 8;
            buf &= (1u32 << bits) - 1;
        }
    }
    Some(out)
}

fn fmt_recovery(raw: &[u8]) -> String {
    let s = b32_encode(raw);
    s.as_bytes()
        .chunks(4)
        .map(|c| String::from_utf8_lossy(c).into_owned())
        .collect::<Vec<_>>()
        .join("-")
}

fn recovery_kek(recovery_key: &str, vault_id: &str) -> Result<Zeroizing<[u8; 32]>> {
    let cleaned: String = recovery_key
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .flat_map(|c| c.to_uppercase())
        .collect();
    let raw = Zeroizing::new(b32_decode(&cleaned).ok_or_else(cannot_unlock)?);
    if raw.len() != 32 {
        return Err(cannot_unlock());
    }
    let vid = hex::decode(vault_id).map_err(|_| malformed())?;
    Ok(hkdf(&raw, &vid, b"ctrlaltnotes/v1/recovery"))
}

fn unwrap_with(
    h: &Header,
    password: Option<&str>,
    recovery_key: Option<&str>,
) -> Result<Zeroizing<[u8; 32]>> {
    if let Some(pw) = password {
        let kek = crypto::derive_kek(pw, &b64d(&h.kdf.salt)?, &h.kdf)?;
        return crypto::unwrap_key(&kek[..], &b64d(&h.wrap_pw)?, &header_aad(h, b"pw"));
    }
    if let Some(rk) = recovery_key {
        let kek = recovery_kek(rk, &h.vault_id)?;
        return crypto::unwrap_key(&kek[..], &b64d(&h.wrap_rec)?, &header_aad(h, b"rec"));
    }
    Err(cannot_unlock())
}

/// Which header version, key epoch and earlier keys a new header carries.
struct KeyInfo {
    version: i64,
    key_epoch: i64,
    prev_keys: String,
}

#[allow(clippy::too_many_arguments)]
fn build_header(
    vault_id: &str,
    rev: i64,
    kp: KdfParams,
    mk: &[u8],
    password: &str,
    rec_raw: &[u8],
    ki: KeyInfo,
) -> Result<Header> {
    let kdf = Kdf {
        alg: "argon2id".to_string(),
        m: kp.m,
        t: kp.t,
        p: kp.p,
        salt: b64e(&random_bytes::<16>()),
    };
    kdf.params()?; // validate (floor / ceiling) before spending time on Argon2
    let mut h = Header {
        format: FORMAT.to_string(),
        version: ki.version,
        vault_id: vault_id.to_string(),
        header_rev: rev,
        kdf,
        wrap_pw: String::new(),
        wrap_rec: String::new(),
        key_epoch: ki.key_epoch,
        prev_keys: ki.prev_keys,
    };
    let kek = crypto::derive_kek(password, &b64d(&h.kdf.salt)?, &h.kdf)?;
    h.wrap_pw = b64e(&crypto::wrap_key(&kek[..], mk, &header_aad(&h, b"pw"))?);
    let vid = hex::decode(vault_id).map_err(|_| malformed())?;
    let rkek = hkdf(rec_raw, &vid, b"ctrlaltnotes/v1/recovery");
    h.wrap_rec = b64e(&crypto::wrap_key(&rkek[..], mk, &header_aad(&h, b"rec"))?);
    Ok(h)
}

// ---------------------------------------------------------------- objects
/// A note, folder, saved version ("rev") or attachment ("file"), decrypted.
///
/// * note:   title, body, optional pinned / favorite / archived / trashed / locked
/// * folder: name, optional trashed
/// * rev:    parent = the note, title + body as they were
/// * file:   parent = the note, name, mime, body = base64 data (JSON key "data")
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Obj {
    pub id: String,
    /// "note", "folder", "rev" or "file"
    pub kind: String,
    pub parent: Option<String>,
    pub title: Option<String>, // notes, revs
    pub body: Option<String>,  // notes, revs; base64 data for files
    pub name: Option<String>,  // folders, files
    pub deleted: bool,
    pub created: i64,
    pub modified: i64,
    /// Hybrid logical clock: (wall ms, counter, device id)
    pub hlc: (i64, i64, String),
    pub pinned: bool,
    pub favorite: bool,
    pub archived: bool,
    /// When it was moved to the trash (ms); 0 = not in the trash.
    pub trashed: i64,
    /// Locked notes: the body encrypted with the note password (`crypto::note_lock_seal`);
    /// `body` is then empty.
    pub locked: Option<String>,
    /// Files: detected media type.
    pub mime: Option<String>,
    /// Files in format v2: the ids of the parts holding the bytes, in order (`body` is then
    /// `None`). Kept in a tombstone, so every device can remove the parts.
    pub chunks: Option<Vec<String>>,
    /// Files in format v2: the number of bytes (0 in a tombstone).
    pub size: i64,
    /// Saved versions and attachments are kept on disk, not in memory: `body` is then `None`
    /// and this holds what the rest of the code needs without reading the file again.
    pub(crate) stub: Option<Stub>,
}

/// What is kept in memory of a saved version or attachment whose content stays on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Stub {
    /// `text_fp` of the full object, so sync compares and merges exactly as with the body.
    pub text_fp: String,
    /// Characters of a saved version; bytes of an attachment.
    pub size: usize,
}

pub(crate) fn fp(parts: &[&str]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    for p in parts {
        h.update((p.len() as u64).to_be_bytes());
        h.update(p.as_bytes());
    }
    hex::encode(&h.finalize()[..6])
}

/// Fingerprint of the text of an object (title, body, name, lock, type), used by sync.
pub(crate) fn text_fp(o: &Obj) -> String {
    if let Some(s) = &o.stub {
        return s.text_fp.clone();
    }
    let opt = |x: &Option<String>| x.clone().unwrap_or_default();
    let mut parts = vec![
        opt(&o.title),
        opt(&o.body),
        opt(&o.name),
        opt(&o.locked),
        opt(&o.mime),
    ];
    // only format v2 files have parts, so every other fingerprint stays as it was
    if let Some(c) = &o.chunks {
        parts.push(format!("{}:{}", o.size, c.join(",")));
    }
    fp(&parts.iter().map(String::as_str).collect::<Vec<_>>())
}

/// Same body? Works when either side is a stub (compares the fingerprints instead).
pub(crate) fn body_eq(a: &Obj, b: &Obj) -> bool {
    if a.stub.is_none() && b.stub.is_none() {
        a.body == b.body
    } else {
        text_fp(a) == text_fp(b)
    }
}

/// Keep a saved version's or attachment's content on disk only.
pub(crate) fn stub_out(o: &mut Obj) {
    if (o.kind == "rev" || o.kind == "file") && !o.deleted && o.stub.is_none() {
        if let Some(b) = &o.body {
            let size = if o.kind == "rev" {
                b.chars().count()
            } else {
                b.len() * 3 / 4
            };
            let text_fp = text_fp(o);
            o.body = None;
            o.stub = Some(Stub { text_fp, size });
        }
    }
}

impl Obj {
    pub fn to_value(&self) -> Value {
        let mut m = Map::new();
        m.insert("id".to_string(), vs(&self.id));
        m.insert("type".to_string(), vs(&self.kind));
        m.insert(
            "parent".to_string(),
            match &self.parent {
                Some(p) => vs(p),
                None => Value::Null,
            },
        );
        if let Some(t) = &self.title {
            m.insert("title".to_string(), vs(t));
        }
        if let Some(b) = &self.body {
            let key = if self.kind == "file" { "data" } else { "body" };
            m.insert(key.to_string(), vs(b));
        }
        if let Some(n) = &self.name {
            m.insert("name".to_string(), vs(n));
        }
        // optional fields are written only when set, so older objects stay byte-identical
        for (k, on) in [
            ("pinned", self.pinned),
            ("favorite", self.favorite),
            ("archived", self.archived),
        ] {
            if on {
                m.insert(k.to_string(), Value::Bool(true));
            }
        }
        if self.trashed > 0 {
            m.insert("trashed".to_string(), vi(self.trashed));
        }
        if let Some(l) = &self.locked {
            m.insert("locked".to_string(), vs(l));
        }
        if let Some(t) = &self.mime {
            m.insert("mime".to_string(), vs(t));
        }
        if let Some(c) = &self.chunks {
            m.insert(
                "chunks".to_string(),
                Value::Array(c.iter().map(|x| vs(x)).collect()),
            );
            m.insert("size".to_string(), vi(self.size));
        }
        m.insert("deleted".to_string(), Value::Bool(self.deleted));
        m.insert("created".to_string(), vi(self.created));
        m.insert("modified".to_string(), vi(self.modified));
        m.insert(
            "hlc".to_string(),
            Value::Array(vec![vi(self.hlc.0), vi(self.hlc.1), vs(&self.hlc.2)]),
        );
        Value::Object(m)
    }

    /// Strict validation (defence in depth: only holders of the key can author these).
    fn from_value(v: &Value, typ: u8, oid: &str) -> Result<Obj> {
        let m = v.as_object().ok_or_else(corrupt)?;
        let kind = match typ {
            TYPE_NOTE => "note",
            TYPE_FOLDER => "folder",
            TYPE_REV => "rev",
            TYPE_FILE => "file",
            _ => return Err(corrupt()),
        };
        if get_str(m, "type") != Some(kind) || get_str(m, "id") != Some(oid) {
            return Err(corrupt());
        }
        let parent = match m.get("parent") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) if is_hex32(s) => Some(s.clone()),
            _ => return Err(corrupt()),
        };
        let name_ok = |s: &str| s.chars().count() <= MAX_NAME_CHARS;
        let (mut title, mut body, mut name, mut mime) = (None, None, None, None);
        let (mut chunks, mut size): (Option<Vec<String>>, i64) = (None, 0);
        let deleted = get_bool(m, "deleted").ok_or_else(corrupt)?;
        // optional flags: absent = false / 0; present must have the right type
        let flag = |k: &str| match m.get(k) {
            None => Ok(false),
            Some(Value::Bool(b)) => Ok(*b),
            Some(_) => Err(corrupt()),
        };
        let (pinned, favorite, archived) = (flag("pinned")?, flag("favorite")?, flag("archived")?);
        let trashed = match m.get("trashed") {
            None => 0,
            Some(v) => v.as_i64().filter(|t| *t > 0).ok_or_else(corrupt)?,
        };
        let locked = match m.get("locked") {
            None => None,
            Some(Value::String(l)) if crypto::note_lock_valid(l) => Some(l.clone()),
            Some(_) => return Err(corrupt()),
        };
        if kind != "note" && (pinned || favorite || archived || locked.is_some()) {
            return Err(corrupt());
        }
        if (kind == "rev" || kind == "file") && (trashed > 0 || parent.is_none()) {
            return Err(corrupt());
        }
        match kind {
            "note" | "rev" => {
                let t = get_str(m, "title").ok_or_else(corrupt)?;
                let b = get_str(m, "body").ok_or_else(corrupt)?;
                if !name_ok(t) || b.len() > MAX_BODY_BYTES || (locked.is_some() && !b.is_empty()) {
                    return Err(corrupt());
                }
                title = Some(t.to_string());
                body = Some(b.to_string());
            }
            "folder" => {
                let n = get_str(m, "name").ok_or_else(corrupt)?;
                if !name_ok(n) {
                    return Err(corrupt());
                }
                name = Some(n.to_string());
            }
            _ => {
                let n = get_str(m, "name").ok_or_else(corrupt)?;
                let t = get_str(m, "mime").ok_or_else(corrupt)?;
                let t_ok = FILE_MIMES.contains(&t) || (deleted && t.is_empty());
                if !name_ok(n) || !t_ok {
                    return Err(corrupt());
                }
                match (m.get("chunks"), m.get("data")) {
                    // format v2: the bytes are in separate parts
                    (Some(Value::Array(c)), None) => {
                        let ids: Vec<String> = c
                            .iter()
                            .map(|x| x.as_str().filter(|x| is_hex32(x)).map(String::from))
                            .collect::<Option<_>>()
                            .ok_or_else(corrupt)?;
                        let sz = get_i64(m, "size").ok_or_else(corrupt)?;
                        let fits = |n: usize| {
                            sz > (n as i64 - 1) * CHUNK_BYTES as i64
                                && sz <= n as i64 * CHUNK_BYTES as i64
                        };
                        let ok = ids.len() <= MAX_CHUNKS
                            && if deleted {
                                sz == 0
                            } else {
                                !ids.is_empty() && fits(ids.len())
                            };
                        if !ok || ids.iter().collect::<HashSet<_>>().len() != ids.len() {
                            return Err(corrupt());
                        }
                        chunks = Some(ids);
                        size = sz;
                    }
                    // format v1: base64 bytes inside the object
                    (None, Some(Value::String(d))) if d.len() <= MAX_FILE_DATA_CHARS => {
                        body = Some(d.to_string());
                    }
                    _ => return Err(corrupt()),
                }
                name = Some(n.to_string());
                mime = Some(t.to_string());
            }
        }
        let created = get_i64(m, "created").ok_or_else(corrupt)?;
        let modified = get_i64(m, "modified").ok_or_else(corrupt)?;
        let hv = m
            .get("hlc")
            .and_then(|h| h.as_array())
            .ok_or_else(corrupt)?;
        if hv.len() != 3 {
            return Err(corrupt());
        }
        let hlc = (
            hv[0].as_i64().ok_or_else(corrupt)?,
            hv[1].as_i64().ok_or_else(corrupt)?,
            hv[2].as_str().ok_or_else(corrupt)?.to_string(),
        );
        if hlc.2.chars().count() > 64 {
            return Err(corrupt());
        }
        Ok(Obj {
            id: oid.to_string(),
            kind: kind.to_string(),
            parent,
            title,
            body,
            name,
            deleted,
            created,
            modified,
            hlc,
            pinned,
            favorite,
            archived,
            trashed,
            locked,
            mime,
            chunks,
            size,
            stub: None,
        })
    }

    /// Validation entry for the fuzzers: the checks every decrypted object goes through.
    #[cfg(feature = "fuzzing")]
    pub(crate) fn from_value_for_fuzzing(v: &Value, typ: u8, oid: &str) -> Result<Obj> {
        Obj::from_value(v, typ, oid)
    }

    fn typ(&self) -> u8 {
        match self.kind.as_str() {
            "note" => TYPE_NOTE,
            "rev" => TYPE_REV,
            "file" => TYPE_FILE,
            _ => TYPE_FOLDER,
        }
    }

    /// A new object with every optional field at its default.
    pub(crate) fn blank(id: String, kind: &str, parent: Option<String>) -> Obj {
        let now = now_ms();
        Obj {
            id,
            kind: kind.to_string(),
            parent,
            title: None,
            body: None,
            name: None,
            deleted: false,
            created: now,
            modified: now,
            hlc: (0, 0, String::new()),
            pinned: false,
            favorite: false,
            archived: false,
            trashed: 0,
            locked: None,
            mime: None,
            chunks: None,
            size: 0,
            stub: None,
        }
    }

    /// Shown in the tree, search and export: a note or folder that is not deleted or in the
    /// trash (archived notes are filtered separately).
    pub(crate) fn visible(&self) -> bool {
        !self.deleted && self.trashed == 0 && (self.kind == "note" || self.kind == "folder")
    }
}

fn clean_name(name: &str, what: &str) -> Result<String> {
    let n = name.trim();
    if n.chars().count() > MAX_NAME_CHARS || n.chars().any(|c| (c as u32) < 32 || c as u32 == 127) {
        return Err(VaultError::other(format!("invalid {what}")));
    }
    Ok(if n.is_empty() {
        "Untitled".to_string()
    } else {
        n.to_string()
    })
}

/// Authenticate + decrypt + validate object bytes whose file name stem is `stem`, with the
/// first of `keys` that opens them. Also says whether that was an earlier key.
pub(crate) fn parse_with_keys(
    keys: &[Zeroizing<[u8; 32]>],
    stem: &str,
    data: &[u8],
) -> Result<(Obj, bool)> {
    for (i, k) in keys.iter().enumerate() {
        if let Ok((typ, oid, val)) = crypto::open_sealed(&k[..], data) {
            // anti file-swap / rename: the id inside the AEAD-protected header must match
            if typ == TYPE_STATE || typ == crypto::TYPE_BASE || stem != oid {
                return Err(corrupt());
            }
            return Ok((Obj::from_value(&val, typ, &oid)?, i > 0));
        }
    }
    Err(corrupt())
}

/// One attachment part, opened with the first of `keys` that opens it.
pub(crate) fn open_chunk_with_keys(
    keys: &[Zeroizing<[u8; 32]>],
    id: &str,
    data: &[u8],
) -> Result<Zeroizing<Vec<u8>>> {
    keys.iter()
        .find_map(|k| crypto::open_chunk(&k[..], id, data).ok())
        .ok_or_else(corrupt)
}

/// The earlier master keys a header carries, opened with its current key `mk`.
fn header_prev_keys(h: &Header, mk: &[u8]) -> Result<Vec<Zeroizing<[u8; 32]>>> {
    if h.prev_keys.is_empty() {
        return Ok(Vec::new());
    }
    crypto::open_prev_keys(
        mk,
        &b64d(&h.prev_keys)?,
        &prev_keys_aad(&h.vault_id, h.key_epoch),
    )
}

// ---------------------------------------------------------------- device-local sync state
#[derive(Clone, Debug, Default)]
pub(crate) struct SyncState {
    pub device_id: String,
    pub hlc: (i64, i64),
    pub synced: BTreeMap<String, (i64, i64, String)>,
    /// Fingerprints of each object's text and of its place/flags at the last sync, so sync
    /// can merge a change made on one device with a different change made on another.
    pub bases: BTreeMap<String, String>,
    /// The sync folder the `seen` entries belong to.
    pub seen_dir: String,
    /// For each object: the size and modification time (ns) of its file in the sync folder
    /// when this device last read it, and the clock of what the file held. While the file
    /// still has that size and time and the local copy still has that clock, the two are
    /// the same and sync does not read or decrypt the file again.
    pub seen: BTreeMap<String, (i64, i64, i64, i64)>,
    /// When sync last read every file (ms). At least once a day it reads them all again.
    pub full_check: i64,
    /// Attachment parts replaced by new ones (after a key change): removed from the sync
    /// folder at the next sync.
    pub retired_chunks: Vec<String>,
    /// When this device last finished a sync with each place (folder path or `bundle:` path),
    /// in ms. Tells a device that was away longer than deletion records are kept.
    pub last_sync: BTreeMap<String, i64>,
}

impl SyncState {
    fn to_value(&self) -> Value {
        let mut m = Map::new();
        m.insert("device_id".to_string(), vs(&self.device_id));
        m.insert(
            "hlc".to_string(),
            Value::Array(vec![vi(self.hlc.0), vi(self.hlc.1)]),
        );
        let mut s = Map::new();
        for (k, (a, b, c)) in &self.synced {
            s.insert(k.clone(), Value::Array(vec![vi(*a), vi(*b), vs(c)]));
        }
        m.insert("synced".to_string(), Value::Object(s));
        let mut b = Map::new();
        for (k, v) in &self.bases {
            b.insert(k.clone(), vs(v));
        }
        m.insert("bases".to_string(), Value::Object(b));
        m.insert("seen_dir".to_string(), vs(&self.seen_dir));
        let mut sn = Map::new();
        for (k, (a, b, c, d)) in &self.seen {
            sn.insert(
                k.clone(),
                Value::Array(vec![vi(*a), vi(*b), vi(*c), vi(*d)]),
            );
        }
        m.insert("seen".to_string(), Value::Object(sn));
        m.insert("full_check".to_string(), vi(self.full_check));
        m.insert(
            "retired_chunks".to_string(),
            Value::Array(self.retired_chunks.iter().map(|x| vs(x)).collect()),
        );
        let ls: Map<String, Value> = self
            .last_sync
            .iter()
            .map(|(k, t)| (k.clone(), vi(*t)))
            .collect();
        m.insert("last_sync".to_string(), Value::Object(ls));
        Value::Object(m)
    }

    fn from_value(v: &Value) -> SyncState {
        let mut st = SyncState::default();
        let Some(m) = v.as_object() else { return st };
        if let Some(d) = get_str(m, "device_id") {
            st.device_id = d.chars().take(64).collect();
        }
        if let Some(h) = m.get("hlc").and_then(|h| h.as_array()) {
            if h.len() == 2 {
                if let (Some(a), Some(b)) = (h[0].as_i64(), h[1].as_i64()) {
                    st.hlc = (a, b);
                }
            }
        }
        if let Some(s) = m.get("synced").and_then(|s| s.as_object()) {
            for (k, val) in s.iter() {
                if !is_hex32(k) {
                    continue;
                }
                if let Some(a) = val.as_array() {
                    if a.len() == 3 {
                        if let (Some(x), Some(y), Some(z)) =
                            (a[0].as_i64(), a[1].as_i64(), a[2].as_str())
                        {
                            st.synced.insert(k.clone(), (x, y, z.to_string()));
                        }
                    }
                }
            }
        }
        if let Some(b) = m.get("bases").and_then(|b| b.as_object()) {
            for (k, val) in b.iter() {
                if let Some(v) = val.as_str() {
                    if is_hex32(k) && v.len() <= 32 {
                        st.bases.insert(k.clone(), v.to_string());
                    }
                }
            }
        }
        if let Some(d) = get_str(m, "seen_dir") {
            if d.len() <= 4096 {
                st.seen_dir = d.to_string();
            }
        }
        if let Some(s) = m.get("seen").and_then(|s| s.as_object()) {
            for (k, val) in s.iter() {
                let a: Vec<i64> = val
                    .as_array()
                    .map(|a| a.iter().filter_map(|x| x.as_i64()).collect())
                    .unwrap_or_default();
                if is_hex32(k) && a.len() == 4 {
                    st.seen.insert(k.clone(), (a[0], a[1], a[2], a[3]));
                }
            }
        }
        st.full_check = m.get("full_check").and_then(|x| x.as_i64()).unwrap_or(0);
        if let Some(r) = m.get("retired_chunks").and_then(|r| r.as_array()) {
            st.retired_chunks = r
                .iter()
                .filter_map(|x| x.as_str().filter(|x| is_hex32(x)).map(String::from))
                .take(100_000)
                .collect();
        }
        if let Some(l) = m.get("last_sync").and_then(|l| l.as_object()) {
            for (k, t) in l.iter().take(64) {
                if let Some(t) = t.as_i64() {
                    st.last_sync.insert(k.chars().take(4096).collect(), t);
                }
            }
        }
        st
    }
}

// ---------------------------------------------------------------- public result types
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteEntry {
    pub id: String,
    pub title: String,
    pub modified: i64,
    pub pinned: bool,
    pub favorite: bool,
    pub locked: bool,
    pub archived: bool,
}

impl NoteEntry {
    pub(crate) fn of(o: &Obj) -> NoteEntry {
        NoteEntry {
            id: o.id.clone(),
            title: o.title.clone().unwrap_or_default(),
            modified: o.modified,
            pinned: o.pinned,
            favorite: o.favorite,
            locked: o.locked.is_some(),
            archived: o.archived,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderNode {
    pub id: String,
    pub name: String,
    pub folders: Vec<FolderNode>,
    pub notes: Vec<NoteEntry>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tree {
    pub folders: Vec<FolderNode>,
    pub notes: Vec<NoteEntry>,
    /// Favourite notes anywhere in the tree (not archived), by title.
    pub favorites: Vec<NoteEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteData {
    pub id: String,
    pub title: String,
    /// Empty for a locked note that has not been opened with its password.
    pub body: String,
    pub parent: Option<String>,
    pub created: i64,
    pub modified: i64,
    pub pinned: bool,
    pub favorite: bool,
    pub archived: bool,
    pub trashed: bool,
    pub locked: bool,
    /// A locked note whose password was entered in this session.
    pub open: bool,
}

// ---------------------------------------------------------------- the vault
pub struct Vault {
    pub(crate) root: PathBuf,
    pub(crate) mk: Option<Zeroizing<[u8; 32]>>,
    pub(crate) header: Header,
    pub(crate) state: SyncState,
    pub(crate) objs: BTreeMap<String, Obj>,
    new_recovery: Option<String>,
    /// Keys of locked notes opened with their password in this session (memory only).
    pub(crate) note_keys: HashMap<String, crypto::NoteKey>,
    /// Ids of the attachment parts (format v2) in the objects folder. They are not decrypted
    /// at unlock: only when the attachment is opened, exported or synced.
    pub(crate) chunk_ids: HashSet<String>,
    /// Earlier master keys (newest first), from the header: objects written before the key
    /// was changed, and not yet written again, open with one of them.
    pub(crate) old_keys: Vec<Zeroizing<[u8; 32]>>,
    /// Objects found under an earlier key at the last reload (written again by `reseal_old`).
    old_key_ids: Vec<String>,
    /// tests only: added to the clock sync uses for keeping deletion records (ms)
    pub(crate) sync_skew: i64,
}

impl Vault {
    // ------------------------------------------------------------ lifecycle
    pub(crate) fn open_with_key(
        root: &Path,
        mk: Zeroizing<[u8; 32]>,
        header: Header,
    ) -> Result<Vault> {
        let mut v = Vault {
            root: root.to_path_buf(),
            mk: Some(mk),
            header,
            state: SyncState::default(),
            objs: BTreeMap::new(),
            new_recovery: None,
            note_keys: HashMap::new(),
            chunk_ids: HashSet::new(),
            old_keys: Vec::new(),
            old_key_ids: Vec::new(),
            sync_skew: 0,
        };
        v.old_keys = header_prev_keys(&v.header, &v.key()?[..])?;
        v.load_state()?;
        if !root.join("state.can").exists() {
            // Always keep a device-local file sealed under the master key: it is never synced,
            // so it proves which key is this vault's real one (see `key_opens_local`).
            v.save_state()?;
        }
        v.reload()?;
        v.reseal_old()?;
        v.upgrade_attachments()?;
        Ok(v)
    }

    /// Create a brand-new vault. Returns the vault and the **recovery key** (show it once).
    pub fn create(path: &Path, password: &str, kdf: Option<KdfParams>) -> Result<(Vault, String)> {
        if path.join("vault.json").exists() {
            return Err(VaultError::other("vault already exists"));
        }
        normalize_password(password)?; // fail fast on a bad password, before touching disk
        mkdir_private(path)?;
        mkdir_private(&path.join("objects"))?;
        let mk = Zeroizing::new(random_bytes::<32>());
        let rec_raw = Zeroizing::new(random_bytes::<32>());
        let vault_id = hex::encode(random_bytes::<16>());
        let header = build_header(
            &vault_id,
            1,
            kdf.unwrap_or(KDF_DEFAULT),
            &mk[..],
            password,
            &rec_raw[..],
            KeyInfo {
                version: VERSION,
                key_epoch: 0,
                prev_keys: String::new(),
            },
        )?;
        write_atomic(&path.join("vault.json"), &header_bytes(&header))?;
        let v = Vault::open_with_key(path, mk, header)?;
        Ok((v, fmt_recovery(&rec_raw[..])))
    }

    /// Unlock with the password or the recovery key.
    pub fn unlock(
        path: &Path,
        password: Option<&str>,
        recovery_key: Option<&str>,
    ) -> Result<Vault> {
        let mut header = parse_header(&read_capped(&path.join("vault.json"), MAX_HEADER_BYTES)?)?;
        let pending = path.join("vault.json.pending");
        let mut mk: Option<Zeroizing<[u8; 32]>> = None;
        if pending.exists() {
            // A header from a password change made on another device: adopt it only if it
            // authenticates under the user's own secret.
            if let Ok(raw) = read_capped(&pending, MAX_HEADER_BYTES) {
                if let Ok(ph) = parse_header(&raw) {
                    if pending_acceptable(&ph, &header) {
                        // ...and only if it unwraps the SAME master key this device already
                        // uses. A header that authenticates but carries another key (a crafted
                        // multi-key wrap) would otherwise hide every note and make new notes
                        // readable by whoever wrote it.
                        // A key change made elsewhere is adopted only if the new header carries,
                        // sealed under its new key, a key that opens this device's data: whoever
                        // wrote it had the vault's key already.
                        if let Ok(k) = unwrap_with(&ph, password, recovery_key).and_then(|k| {
                            let ok = key_opens_local(path, &k[..])
                                || header_prev_keys(&ph, &k[..])
                                    .is_ok_and(|p| p.iter().any(|o| key_opens_local(path, &o[..])));
                            ok.then_some(k).ok_or_else(cannot_unlock)
                        }) {
                            write_atomic(&path.join("vault.json"), &header_bytes(&ph))?;
                            let _ = fs::remove_file(&pending);
                            header = ph;
                            mk = Some(k);
                        }
                    }
                }
            }
        }
        let mk = match mk {
            Some(k) => k,
            None => unwrap_with(&header, password, recovery_key)?,
        };
        Vault::open_with_key(path, mk, header)
    }

    /// Set up a new device from a synced cloud folder that already contains a vault.
    pub fn join(path: &Path, remote_dir: &Path, password: &str) -> Result<Vault> {
        let raw = read_capped(&remote_dir.join("vault.json"), MAX_HEADER_BYTES)?;
        parse_header(&raw)?;
        if path.join("vault.json").exists() {
            return Err(VaultError::other("vault already exists"));
        }
        mkdir_private(path)?;
        mkdir_private(&path.join("objects"))?;
        write_atomic(&path.join("vault.json"), &raw)?;
        // The folder's own files must open with the key this header gives: a header that
        // authenticates but holds a different key than the notes were written with is refused.
        let joined =
            Vault::unlock(path, Some(password), None).and_then(|v| {
                match opens_any_object(&remote_dir.join("objects"), &v.key()?[..]) {
                    Some(false) => Err(VaultError::other(
                        "this folder's notes do not open with its vault header",
                    )),
                    _ => Ok(v),
                }
            });
        if joined.is_err() {
            let _ = fs::remove_file(path.join("vault.json"));
            let _ = fs::remove_file(path.join("state.can"));
        }
        joined
    }

    /// Wipe the key (guaranteed by `zeroize`) and all decrypted content from memory.
    pub fn lock(&mut self) {
        self.mk = None; // Zeroizing<[u8;32]> wipes on drop
        for o in self.objs.values_mut() {
            if let Some(b) = o.body.as_mut() {
                b.zeroize();
            }
            if let Some(t) = o.title.as_mut() {
                t.zeroize();
            }
            if let Some(n) = o.name.as_mut() {
                n.zeroize();
            }
        }
        self.note_keys.clear(); // NoteKey holds a Zeroizing key: wiped on drop
        self.objs.clear();
        self.state = SyncState::default();
        self.new_recovery = None;
    }

    pub fn is_unlocked(&self) -> bool {
        self.mk.is_some()
    }

    pub(crate) fn key(&self) -> Result<Zeroizing<[u8; 32]>> {
        match &self.mk {
            Some(k) => Ok(Zeroizing::new(**k)),
            None => Err(VaultError::other("vault is locked")),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn header(&self) -> &Header {
        &self.header
    }

    pub fn objects_dir(&self) -> PathBuf {
        self.root.join("objects")
    }

    /// All decrypted objects (including tombstones). Empty while locked.
    pub fn objects(&self) -> &BTreeMap<String, Obj> {
        &self.objs
    }

    // ------------------------------------------------------------ credentials
    /// Re-authenticate: true only if `password` is the vault password (used before adding
    /// a new way to unlock). Costs one Argon2 evaluation.
    pub fn verify_password(&self, password: &str) -> Result<()> {
        self.key()?;
        unwrap_with(&self.header, Some(password), None).map(|_| ())
    }

    /// Re-wrap the master key under a new password; no object is re-encrypted (O(1)).
    /// A NEW recovery key is issued (see `new_recovery_key`).
    pub fn change_password(
        &mut self,
        old_password: &str,
        new_password: &str,
        kdf: Option<KdfParams>,
    ) -> Result<()> {
        let key = self.key()?; // must be unlocked
        unwrap_with(&self.header, Some(old_password), None)?; // proves possession of old password
        let rec_raw = Zeroizing::new(random_bytes::<32>());
        let kp = match kdf {
            Some(k) => k,
            None => self.header.kdf.params()?,
        };
        let new = build_header(
            &self.header.vault_id,
            self.header.header_rev + 1,
            kp,
            &key[..],
            new_password,
            &rec_raw[..],
            // a password change keeps the header version and the keys as they are
            KeyInfo {
                version: self.header.version,
                key_epoch: self.header.key_epoch,
                prev_keys: self.header.prev_keys.clone(),
            },
        )?;
        write_atomic(&self.root.join("vault.json"), &header_bytes(&new))?;
        // A password change is usually a response to a suspected leak: drop every quick-unlock
        // slot (security key / biometrics) so it has to be re-enrolled on purpose.
        crate::quick::remove(&self.root)?;
        self.header = new;
        self.new_recovery = Some(fmt_recovery(&rec_raw[..]));
        Ok(())
    }

    /// Replace the master key: every object is written again under a new key, so a copy of
    /// the old key (or of an old quick-unlock secret) no longer reads anything written from
    /// now on. Needs the password; issues a new recovery key (shown once) and removes every
    /// quick-unlock slot. Other devices adopt the new key at their next unlock after syncing:
    /// the new header keeps the earlier keys, sealed under the new one, so everything stays
    /// readable while devices catch up.
    ///
    /// Crash safety: the new header is written first. Until every object is written again,
    /// the rest still opens with the earlier key it carries, and is written again at the
    /// next unlock.
    pub fn rotate_master_key(&mut self, password: &str, kdf: Option<KdfParams>) -> Result<()> {
        let old = self.key()?;
        unwrap_with(&self.header, Some(password), None)?; // proves possession of the password
        let mut prev = vec![old];
        prev.extend(self.old_keys.iter().cloned());
        prev.truncate(crypto::MAX_PREV_KEYS);
        let mk = Zeroizing::new(random_bytes::<32>());
        let epoch = self.header.key_epoch + 1;
        let sealed =
            crypto::seal_prev_keys(&mk[..], &prev, &prev_keys_aad(&self.header.vault_id, epoch))?;
        let rec_raw = Zeroizing::new(random_bytes::<32>());
        let kp = match kdf {
            Some(k) => k,
            None => self.header.kdf.params()?,
        };
        let new = build_header(
            &self.header.vault_id,
            self.header.header_rev + 1,
            kp,
            &mk[..],
            password,
            &rec_raw[..],
            KeyInfo {
                version: VERSION,
                key_epoch: epoch,
                prev_keys: b64e(&sealed),
            },
        )?;
        write_atomic(&self.root.join("vault.json"), &header_bytes(&new))?;
        crate::quick::remove(&self.root)?;
        // merge bases were sealed under the old key: drop them (the next sync writes new ones;
        // until then a two-sided edit keeps a conflict copy, as without a base)
        let _ = fs::remove_dir_all(self.root.join("bases"));
        self.header = new;
        self.mk = Some(mk);
        self.old_keys = prev;
        self.new_recovery = Some(fmt_recovery(&rec_raw[..]));
        self.save_state()?;
        // attachments: their parts are written again under new ids (parts never change),
        // and the old parts are removed here and, at the next sync, in the sync folder
        let files: Vec<String> = self
            .objs
            .values()
            .filter(|o| o.kind == "file" && !o.deleted)
            .map(|o| o.id.clone())
            .collect();
        for id in files {
            self.rewrite_attachment(&id)?;
        }
        let all: Vec<String> = self.objs.keys().cloned().collect();
        self.reseal(&all)
    }

    /// Store an attachment's bytes again as new parts under the current key (format v1
    /// attachments become format v2). The old parts are retired.
    fn rewrite_attachment(&mut self, id: &str) -> Result<()> {
        let Some(o) = self.objs.get(id).cloned() else {
            return Ok(());
        };
        let data = self.attachment_bytes(&o, usize::MAX)?;
        let mut n = self.full(id)?;
        let old = n.chunks.take().unwrap_or_default();
        n.size = data.len() as i64;
        n.chunks = Some(self.write_chunks(&data)?);
        n.body = None;
        self.put_keep_modified(n)?;
        self.remove_chunks(&old);
        self.state.retired_chunks.extend(old);
        self.save_state()
    }

    /// Write objects again under the current key (same content, new clock so every device
    /// takes the new copy; the modification time shown stays as it was).
    fn reseal(&mut self, ids: &[String]) -> Result<()> {
        for id in ids {
            if self.objs.contains_key(id) {
                let o = self.full(id)?;
                self.put_keep_modified(o)?;
            }
        }
        Ok(())
    }

    /// Objects still under an earlier key after an interrupted key change, or written by a
    /// device that had not adopted the new key yet: write them again under the current one.
    fn reseal_old(&mut self) -> Result<()> {
        let ids = std::mem::take(&mut self.old_key_ids);
        self.reseal(&ids)
    }

    /// In a version 2 vault (which older app versions cannot open anyway), store format v1
    /// attachments (base64 inside the object) as raw parts.
    fn upgrade_attachments(&mut self) -> Result<()> {
        if self.header.version < 2 {
            return Ok(());
        }
        let v1: Vec<String> = self
            .objs
            .values()
            .filter(|o| o.kind == "file" && !o.deleted && o.chunks.is_none())
            .map(|o| o.id.clone())
            .collect();
        for id in v1 {
            self.rewrite_attachment(&id)?;
        }
        Ok(())
    }

    /// Recovery key issued by the last `change_password` (show once, then discard).
    pub fn new_recovery_key(&self) -> Option<&str> {
        self.new_recovery.as_deref()
    }

    // ------------------------------------------------------------ persistence
    fn load_state(&mut self) -> Result<()> {
        let keys = self.all_keys()?;
        let p = self.root.join("state.can");
        let mut st = SyncState::default();
        let mut old = false;
        if p.exists() {
            if let Ok(data) = read_capped(&p, crypto::MAX_FILE_BYTES) {
                for (i, k) in keys.iter().enumerate() {
                    if let Ok((typ, oid, val)) = crypto::open_sealed(&k[..], &data) {
                        if typ == TYPE_STATE && oid == STATE_ID {
                            st = SyncState::from_value(&val);
                            old = i > 0;
                        }
                        break;
                    }
                }
            }
        }
        if st.device_id.is_empty() {
            st.device_id = hex::encode(random_bytes::<4>());
        }
        self.state = st;
        if old {
            self.save_state()?; // seal it under the current key
        }
        Ok(())
    }

    // ------------------------------------------------------------ merge bases (device-local)
    // The text of each note as it was when this device last synced it, so that two edits of
    // the same note can be merged line by line (`merge::merge3`). Sealed like every object
    // (type B, bound to the note id), kept in `bases/`, never synced. `state.bases` holds its
    // fingerprint: a base file that does not match it (stale, swapped, restored) is not used.

    fn base_path(&self, id: &str) -> Option<PathBuf> {
        crypto::is_hex32(id).then(|| self.root.join("bases").join(format!("{id}.can")))
    }

    /// Keep `o`'s text as the merge base of note `o.id` (best effort: a merge without a base
    /// falls back to a conflict copy).
    pub(crate) fn save_base(&self, o: &Obj) {
        let (Some(p), Ok(key)) = (self.base_path(&o.id), self.key()) else {
            return;
        };
        let v = serde_json::json!({
            "title": o.title.clone().unwrap_or_default(),
            "body": o.body.clone().unwrap_or_default(),
        });
        if let Ok(sealed) = crypto::seal(&key[..], crypto::TYPE_BASE, &o.id, &v) {
            if let Some(dir) = p.parent() {
                let _ = mkdir_private(dir);
            }
            let _ = write_atomic(&p, &sealed);
        }
    }

    pub(crate) fn has_base(&self, id: &str) -> bool {
        self.base_path(id).is_some_and(|p| p.exists())
    }

    /// (title, body) of the merge base of note `id`, if it opens and belongs to that note.
    pub(crate) fn load_base(&self, id: &str) -> Option<(String, String)> {
        let data = read_capped(&self.base_path(id)?, crypto::MAX_FILE_BYTES).ok()?;
        for k in self.all_keys().ok()? {
            if let Ok((typ, oid, v)) = crypto::open_sealed(&k[..], &data) {
                if typ != crypto::TYPE_BASE || oid != id {
                    return None;
                }
                let s = |f: &str| v.get(f).and_then(|x| x.as_str()).map(str::to_string);
                return Some((s("title")?, s("body")?));
            }
        }
        None
    }

    pub(crate) fn remove_base(&self, id: &str) {
        if let Some(p) = self.base_path(id) {
            let _ = fs::remove_file(p);
        }
    }

    /// Drop a deletion record entirely (here; sync removes the folder's copy): its file, and
    /// everything the device remembered about it.
    pub(crate) fn forget_tombstone(&mut self, id: &str) {
        if !self.objs.get(id).is_some_and(|o| o.deleted) || !crypto::is_hex32(id) {
            return;
        }
        let _ = fs::remove_file(self.objects_dir().join(format!("{id}.can")));
        self.objs.remove(id);
        self.forget_synced(id);
    }

    pub(crate) fn forget_synced(&mut self, id: &str) {
        self.state.synced.remove(id);
        self.state.bases.remove(id);
        self.state.seen.remove(id);
        self.remove_base(id);
    }

    pub(crate) fn save_state(&self) -> Result<()> {
        let key = self.key()?;
        let sealed = crypto::seal(&key[..], TYPE_STATE, STATE_ID, &self.state.to_value())?;
        write_atomic(&self.root.join("state.can"), &sealed)
    }

    /// Authenticate + decrypt + validate one object file.
    pub fn read_object_file(&self, path: &Path) -> Result<Obj> {
        Ok(self.read_object_file_keys(path)?.0)
    }

    fn read_object_file_keys(&self, path: &Path) -> Result<(Obj, bool)> {
        let data = read_capped(path, crypto::MAX_FILE_BYTES)?;
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        parse_with_keys(&self.all_keys()?, stem, &data)
    }

    /// Authenticate + decrypt + validate already-loaded object bytes whose file name stem is
    /// `stem`. Sync uses this so the bytes it verifies are exactly the bytes it later copies.
    pub fn parse_object_bytes(&self, stem: &str, data: &[u8]) -> Result<Obj> {
        Ok(parse_with_keys(&self.all_keys()?, stem, data)?.0)
    }

    /// The current master key, then the earlier ones.
    pub(crate) fn all_keys(&self) -> Result<Vec<Zeroizing<[u8; 32]>>> {
        let mut v = vec![self.key()?];
        v.extend(self.old_keys.iter().cloned());
        Ok(v)
    }

    /// (Re)load all objects from disk. Returns the names of unreadable files.
    pub fn reload(&mut self) -> Result<Vec<String>> {
        self.key()?;
        self.objs.clear();
        self.chunk_ids.clear();
        self.old_key_ids.clear();
        let mut bad = Vec::new();
        let dir = self.objects_dir();
        if dir.is_dir() {
            let mut names: Vec<String> = fs::read_dir(&dir)?
                .filter_map(|e| e.ok())
                .filter_map(|e| e.file_name().into_string().ok())
                .collect();
            names.sort();
            for n in names {
                if !is_obj_name(&n) {
                    continue;
                }
                // attachment parts are only listed here, never decrypted at unlock
                let head = read_head(&dir.join(&n), 5).unwrap_or_default();
                if crypto::sealed_type(&head) == Some(TYPE_CHUNK) {
                    self.chunk_ids.insert(n[..32].to_string());
                    continue;
                }
                match self.read_object_file_keys(&dir.join(&n)) {
                    Ok((mut o, old)) => {
                        if old {
                            self.old_key_ids.push(o.id.clone());
                        }
                        stub_out(&mut o);
                        self.objs.insert(o.id.clone(), o);
                    }
                    Err(_) => bad.push(n),
                }
            }
        }
        Ok(bad)
    }

    /// Write an attachment's bytes as sealed parts (format v2). Returns the part ids.
    pub(crate) fn write_chunks(&mut self, data: &[u8]) -> Result<Vec<String>> {
        let key = self.key()?;
        if data.is_empty() || data.len() > MAX_CHUNKS * CHUNK_BYTES {
            return Err(VaultError::other("file too large"));
        }
        let mut ids = Vec::new();
        for part in data.chunks(CHUNK_BYTES) {
            let id = hex::encode(random_bytes::<16>());
            self.store_raw(&id, &crypto::seal_chunk(&key[..], &id, part)?)?;
            self.chunk_ids.insert(id.clone());
            ids.push(id);
        }
        Ok(ids)
    }

    /// The bytes of an attachment, from its parts (format v2) or from the object (format v1).
    pub(crate) fn attachment_bytes(&self, o: &Obj, cap: usize) -> Result<Vec<u8>> {
        match &o.chunks {
            Some(ids) => {
                let keys = self.all_keys()?;
                if o.size as usize > cap {
                    return Err(VaultError::other("attachment too large"));
                }
                let mut out = Vec::with_capacity(o.size as usize);
                for id in ids {
                    let raw = self.object_bytes(id)?;
                    out.extend_from_slice(&open_chunk_with_keys(&keys, id, &raw)?);
                }
                if out.len() as i64 != o.size {
                    return Err(corrupt());
                }
                Ok(out)
            }
            None => {
                let full = self.full(&o.id)?;
                let data =
                    crypto::b64d_max(full.body.as_deref().unwrap_or(""), MAX_FILE_DATA_CHARS)?;
                if data.len() > cap {
                    return Err(VaultError::other("attachment too large"));
                }
                Ok(data)
            }
        }
    }

    /// Remove attachment parts from this device's objects folder (best effort).
    pub(crate) fn remove_chunks(&mut self, ids: &[String]) {
        for id in ids {
            if is_hex32(id) && self.chunk_ids.remove(id) {
                let _ = fs::remove_file(self.objects_dir().join(format!("{id}.can")));
            }
        }
    }

    /// Take an object sync just copied from the sync folder (already authenticated).
    pub(crate) fn adopt_pulled(&mut self, mut o: Obj) {
        stub_out(&mut o);
        self.objs.insert(o.id.clone(), o);
    }

    pub(crate) fn object_bytes(&self, oid: &str) -> Result<Vec<u8>> {
        if !is_hex32(oid) {
            return Err(VaultError::other("bad object id"));
        }
        read_capped(
            &self.objects_dir().join(format!("{oid}.can")),
            crypto::MAX_FILE_BYTES,
        )
    }

    pub(crate) fn store_raw(&self, oid: &str, data: &[u8]) -> Result<()> {
        if !is_hex32(oid) {
            return Err(VaultError::other("bad object id"));
        }
        write_atomic(&self.objects_dir().join(format!("{oid}.can")), data)
    }

    // ------------------------------------------------------------ hybrid logical clock
    fn tick(&mut self) -> (i64, i64, String) {
        let (w, c) = self.state.hlc;
        let now = now_ms();
        let (w2, c2) = if now > w { (now, 0) } else { (w, c + 1) };
        self.state.hlc = (w2, c2);
        (w2, c2, self.state.device_id.clone())
    }

    pub(crate) fn observe_hlc(&mut self, h: &(i64, i64, String)) {
        if (h.0, h.1) > self.state.hlc {
            self.state.hlc = (h.0, h.1);
        }
    }

    /// `put` for sync code (conflict copies).
    pub(crate) fn put_synced(&mut self, o: Obj) -> Result<Obj> {
        self.put(o)
    }

    /// Tests: make sync behave as if `ms` had passed (deletion records age, this device looks
    /// away from its sync places). Affects nothing else.
    #[doc(hidden)]
    pub fn pretend_time_passed_for_sync(&mut self, ms: i64) {
        self.sync_skew = ms;
    }

    /// Make the next sync read every file in the sync folder again (tests; normally daily).
    #[doc(hidden)]
    pub fn force_full_sync_check(&mut self) {
        self.state.full_check = 0;
    }

    /// Bytes of text and attachment data held in memory (tests check versions and attachments
    /// stay on disk).
    #[doc(hidden)]
    pub fn content_bytes_in_memory(&self) -> usize {
        self.objs
            .values()
            .map(|o| o.body.as_ref().map_or(0, |b| b.len()))
            .sum()
    }

    /// The whole object, reading a saved version's or attachment's content from disk when only
    /// its stub is in memory. The file is authenticated again and must still be the object that
    /// was loaded (same id, kind and clock), so a file swapped on disk since is refused.
    pub(crate) fn full(&self, oid: &str) -> Result<Obj> {
        let o = self
            .objs
            .get(oid)
            .ok_or_else(|| VaultError::other("not found"))?;
        if o.stub.is_none() {
            return Ok(o.clone());
        }
        let f = self.read_object_file(&self.objects_dir().join(format!("{oid}.can")))?;
        if f.kind != o.kind || f.hlc != o.hlc || f.deleted || text_fp(&f) != text_fp(o) {
            return Err(corrupt());
        }
        Ok(f)
    }

    /// `put` that keeps the modification time (the object is written again, not edited).
    fn put_keep_modified(&mut self, o: Obj) -> Result<Obj> {
        self.put_with(o, true)
    }

    fn put(&mut self, o: Obj) -> Result<Obj> {
        self.put_with(o, false)
    }

    fn put_with(&mut self, mut o: Obj, keep_modified: bool) -> Result<Obj> {
        let key = self.key()?; // refuse (error) when locked, before touching any state
        if o.deleted {
            o.stub = None;
        } else if o.stub.is_some() {
            // only the place or flags changed: write the content that is on disk
            o.body = self.full(&o.id)?.body;
            o.stub = None;
        }
        o.hlc = self.tick();
        if !keep_modified {
            o.modified = o.hlc.0;
        }
        let sealed = crypto::seal(&key[..], o.typ(), &o.id, &o.to_value())?;
        self.store_raw(&o.id, &sealed)?;
        let mut kept = o.clone();
        stub_out(&mut kept);
        self.objs.insert(o.id.clone(), kept);
        self.save_state()?;
        Ok(o)
    }

    // ------------------------------------------------------------ tree operations
    fn live(&self, oid: Option<&str>, kind: &str) -> Result<&Obj> {
        self.key()?;
        match oid.and_then(|i| self.objs.get(i)) {
            Some(o) if !o.deleted && o.trashed == 0 && o.kind == kind => Ok(o),
            _ => Err(VaultError::other(format!("{kind} not found"))),
        }
    }

    fn check_parent(&self, parent: Option<&str>) -> Result<()> {
        self.key()?; // every mutator calls this first: locked vault => error
        if let Some(p) = parent {
            self.live(Some(p), "folder")?;
            let mut depth = 1usize;
            let mut cur = self.objs.get(p).and_then(|o| o.parent.as_deref());
            while let Some(c) = cur {
                depth += 1;
                if depth > MAX_NEW_DEPTH {
                    return Err(VaultError::other("folders are nested too deeply"));
                }
                cur = self.objs.get(c).and_then(|o| o.parent.as_deref());
            }
        }
        Ok(())
    }

    pub fn create_folder(&mut self, name: &str, parent: Option<&str>) -> Result<String> {
        self.check_parent(parent)?;
        let id = hex::encode(random_bytes::<16>());
        let mut o = Obj::blank(id.clone(), "folder", parent.map(|p| p.to_string()));
        o.name = Some(clean_name(name, "name")?);
        self.put(o)?;
        Ok(id)
    }

    pub fn create_note(&mut self, title: &str, body: &str, parent: Option<&str>) -> Result<String> {
        self.check_parent(parent)?;
        if body.len() > MAX_BODY_BYTES {
            return Err(VaultError::other("note too large"));
        }
        let id = hex::encode(random_bytes::<16>());
        let mut o = Obj::blank(id.clone(), "note", parent.map(|p| p.to_string()));
        o.title = Some(clean_name(title, "title")?);
        o.body = Some(body.to_string());
        self.put(o)?;
        Ok(id)
    }

    /// Read a note (also one in the trash, for a read-only preview). A locked note's body is
    /// decrypted only when its password was entered in this session.
    pub fn get_note(&self, oid: &str) -> Result<NoteData> {
        self.key()?;
        let n = match self.objs.get(oid) {
            Some(o) if !o.deleted && o.kind == "note" => o,
            _ => return Err(VaultError::other("note not found")),
        };
        let (body, open) = match (&n.locked, self.note_keys.get(oid)) {
            (None, _) => (n.body.clone().unwrap_or_default(), false),
            (Some(l), Some(k)) => (crypto::note_lock_open_with(k, l)?.to_string(), true),
            (Some(_), None) => (String::new(), false),
        };
        Ok(NoteData {
            id: n.id.clone(),
            title: n.title.clone().unwrap_or_default(),
            body,
            parent: n.parent.clone(),
            created: n.created,
            modified: n.modified,
            pinned: n.pinned,
            favorite: n.favorite,
            archived: n.archived,
            trashed: n.trashed > 0,
            locked: n.locked.is_some(),
            open,
        })
    }

    pub fn update_note(
        &mut self,
        oid: &str,
        body: Option<&str>,
        title: Option<&str>,
    ) -> Result<()> {
        let old = self.live(Some(oid), "note")?.clone();
        let mut n = old.clone();
        if let Some(b) = body {
            if b.len() > MAX_BODY_BYTES {
                return Err(VaultError::other("note too large"));
            }
            match &n.locked {
                None => n.body = Some(b.to_string()),
                Some(_) => {
                    // a locked note can only be changed while it is open with its password
                    let k = self
                        .note_keys
                        .get(oid)
                        .ok_or_else(|| VaultError::other("this note is locked"))?;
                    if self.get_note(oid)?.body != b {
                        n.locked = Some(crypto::note_lock_seal(k, b)?);
                    }
                }
            }
        }
        if let Some(t) = title {
            n.title = Some(clean_name(t, "title")?);
        }
        if n == old {
            return Ok(()); // nothing changed: no new version, no sync traffic
        }
        if old.locked.is_none() {
            self.snapshot_if_due(&old)?;
        }
        self.put(n)?;
        Ok(())
    }

    pub fn rename_folder(&mut self, oid: &str, name: &str) -> Result<()> {
        let mut f = self.live(Some(oid), "folder")?.clone();
        f.name = Some(clean_name(name, "name")?);
        self.put(f)?;
        Ok(())
    }

    pub fn move_item(&mut self, oid: &str, new_parent: Option<&str>) -> Result<()> {
        self.key()?;
        let o = match self.objs.get(oid) {
            Some(o) if o.visible() => o.clone(),
            _ => return Err(VaultError::other("not found")),
        };
        self.check_parent(new_parent)?;
        if o.kind == "folder" {
            // cycle prevention: walk up from the destination
            let mut cur: Option<String> = new_parent.map(|s| s.to_string());
            let mut guard = 0usize;
            while let Some(c) = cur {
                if c == oid {
                    return Err(VaultError::other("cannot move a folder into itself"));
                }
                guard += 1;
                if guard > 10_000 {
                    return Err(VaultError::other("folder tree too deep"));
                }
                cur = self.objs.get(&c).and_then(|x| x.parent.clone());
            }
        }
        let mut o = o;
        o.parent = new_parent.map(|s| s.to_string());
        self.put(o)?;
        Ok(())
    }

    /// Tombstone (needed so deletes sync). Content is wiped from the tombstone.
    pub fn delete(&mut self, oid: &str) -> Result<()> {
        self.key()?;
        match self.objs.get(oid) {
            Some(o) if !o.deleted => {}
            _ => return Err(VaultError::other("not found")),
        }
        let mut todo = vec![oid.to_string()];
        let mut seen: Vec<String> = Vec::new();
        let mut seen_set: HashSet<String> = HashSet::new();
        while let Some(cur) = todo.pop() {
            if !seen_set.insert(cur.clone()) {
                continue;
            }
            seen.push(cur.clone());
            for (i, c) in &self.objs {
                if c.parent.as_deref() == Some(cur.as_str()) && !c.deleted {
                    todo.push(i.clone());
                }
            }
        }
        for i in seen {
            let mut t = match self.objs.get(&i) {
                Some(x) => x.clone(),
                None => continue,
            };
            t.deleted = true;
            if t.stub.take().is_some() {
                t.body = Some(String::new());
            }
            // wipe every content field; only the id, kind, parent and clock remain (and the
            // ids of an attachment's parts, so every device removes them)
            for f in [&mut t.body, &mut t.title, &mut t.name, &mut t.mime] {
                if f.is_some() {
                    *f = Some(String::new());
                }
            }
            t.size = 0;
            t.locked = None;
            t.pinned = false;
            t.favorite = false;
            t.archived = false;
            self.note_keys.remove(&i);
            let parts = t.chunks.clone().unwrap_or_default();
            self.put(t)?;
            self.remove_chunks(&parts);
        }
        Ok(())
    }

    pub fn list_tree(&self) -> Result<Tree> {
        self.tree_with(false)
    }

    /// The folder tree; archived notes are left out unless `archived` (export includes them).
    fn tree_with(&self, archived: bool) -> Result<Tree> {
        self.key()?;
        let live: Vec<&Obj> = self
            .objs
            .values()
            .filter(|o| o.visible() && (archived || !o.archived))
            .collect();
        let folders: HashSet<&str> = live
            .iter()
            .filter(|o| o.kind == "folder")
            .map(|o| o.id.as_str())
            .collect();
        let eff = effective_parents(&live, &folders);
        let (f, n) = build_tree(&live, &folders, &eff, None, 0);
        let mut favorites: Vec<NoteEntry> = live
            .iter()
            .filter(|o| o.kind == "note" && o.favorite && !o.archived)
            .map(|o| NoteEntry::of(o))
            .collect();
        favorites.sort_by_cached_key(|a| a.title.to_lowercase());
        Ok(Tree {
            folders: f,
            notes: n,
            favorites,
        })
    }

    /// In-memory only. No plaintext index is ever persisted.
    pub fn search(&self, query: &str) -> Result<Vec<NoteEntry>> {
        self.key()?;
        let q = query.to_lowercase();
        let mut hits: Vec<NoteEntry> = self
            .objs
            .values()
            .filter(|o| o.kind == "note" && o.visible())
            .filter(|o| {
                // a locked note's text is never searched (only its title, which is visible)
                // a drawing's encoded strokes are not words (crate::ink)
                o.title.as_deref().unwrap_or("").to_lowercase().contains(&q)
                    || crate::ink::searchable(o.body.as_deref().unwrap_or(""))
                        .to_lowercase()
                        .contains(&q)
            })
            .map(NoteEntry::of)
            .collect();
        hits.sort_by_cached_key(|a| a.title.to_lowercase());
        Ok(hits)
    }

    // ------------------------------------------------------------ plaintext export
    /// Write a plaintext `.md` tree. Names are sanitised so nothing can escape `dest`.
    /// `selected = None` exports everything; otherwise only the listed notes/folders
    /// (a selected folder includes everything inside it; ancestors are created as needed).
    /// WARNING: the result is NOT encrypted.
    pub fn export_markdown(&self, dest: &Path) -> Result<usize> {
        self.export_selected(dest, None)
    }

    pub fn export_selected(
        &self,
        dest: &Path,
        selected: Option<&HashSet<String>>,
    ) -> Result<usize> {
        self.key()?;
        let tree = self.tree_with(true)?;
        let (folders, notes) = match selected {
            None => (tree.folders, tree.notes),
            Some(sel) => {
                if sel.is_empty() {
                    return Err(VaultError::other("nothing selected"));
                }
                prune(&tree.folders, &tree.notes, sel, false)
            }
        };
        mkdir_private(dest)?;
        let dest = dest.canonicalize()?;
        let mut count = 0usize;
        self.export_node(&folders, &notes, &dest, &dest, &mut count, 0)?;
        Ok(count)
    }

    /// The same selection as `export_selected`, but as in-memory entries (`name/` = folder)
    /// for a browser-style download. Names are sanitised and unique exactly like on disk.
    pub fn export_entries(
        &self,
        selected: Option<&HashSet<String>>,
    ) -> Result<Vec<(String, Vec<u8>)>> {
        self.key()?;
        let tree = self.tree_with(true)?;
        let (folders, notes) = match selected {
            None => (tree.folders, tree.notes),
            Some(sel) => {
                if sel.is_empty() {
                    return Err(VaultError::other("nothing selected"));
                }
                prune(&tree.folders, &tree.notes, sel, false)
            }
        };
        let mut out = Vec::new();
        let mut total = 0usize;
        self.collect_node(&folders, &notes, "", &mut out, &mut total, 0)?;
        Ok(out)
    }

    fn collect_node(
        &self,
        folders: &[FolderNode],
        notes: &[NoteEntry],
        prefix: &str,
        out: &mut Vec<(String, Vec<u8>)>,
        total: &mut usize,
        depth: usize,
    ) -> Result<()> {
        if depth > MAX_TREE_DEPTH {
            return Err(VaultError::other("folder tree too deep"));
        }
        let mut used: HashSet<String> = HashSet::new();
        for f in folders {
            let name = safe_name(&f.name, "", None, &mut used);
            let sub = format!("{prefix}{name}/");
            out.push((sub.clone(), Vec::new()));
            self.collect_node(&f.folders, &f.notes, &sub, out, total, depth + 1)?;
        }
        for n in notes {
            let name = safe_name(&n.title, ".md", None, &mut used);
            let (body, files) = self.export_with_files(&n.id, &name, None, &mut used)?;
            *total += body.len()
                + files
                    .as_ref()
                    .map_or(0, |(_, f)| f.iter().map(|x| x.1.len()).sum());
            if *total > 32 * 1024 * 1024 {
                return Err(VaultError::other("the selection is too large to download"));
            }
            out.push((format!("{prefix}{name}.md"), body.into_bytes()));
            if let Some((folder, list)) = files {
                out.push((format!("{prefix}{folder}/"), Vec::new()));
                for (f, data) in list {
                    out.push((format!("{prefix}{folder}/{f}"), data));
                }
            }
        }
        Ok(())
    }

    fn export_node(
        &self,
        folders: &[FolderNode],
        notes: &[NoteEntry],
        dir: &Path,
        root: &Path,
        count: &mut usize,
        depth: usize,
    ) -> Result<()> {
        if depth > MAX_TREE_DEPTH {
            return Err(VaultError::other("folder tree too deep"));
        }
        // Names already on disk count as taken (case-insensitively: macOS/Windows volumes are),
        // so an export can never overwrite or merge into what is there.
        let mut used: HashSet<String> = fs::read_dir(dir)
            .map(|rd| {
                rd.filter_map(|e| e.ok())
                    .map(|e| e.file_name().to_string_lossy().to_lowercase())
                    .collect()
            })
            .unwrap_or_default();
        for f in folders {
            let sub = dir.join(safe_name(&f.name, "", Some(dir), &mut used));
            mkdir_private(&sub)?;
            self.export_node(&f.folders, &f.notes, &sub, root, count, depth + 1)?;
        }
        for n in notes {
            let stem = safe_name(&n.title, ".md", Some(dir), &mut used);
            let file = dir.join(format!("{stem}.md"));
            if file.parent() != Some(dir) || !file.starts_with(root) {
                return Err(VaultError::other("unsafe export path"));
            }
            let (body, files) = self.export_with_files(&n.id, &stem, Some(dir), &mut used)?;
            write_atomic(&file, body.as_bytes())?;
            if let Some((folder, list)) = files {
                let sub = dir.join(&folder);
                if sub.parent() != Some(dir) || !sub.starts_with(root) {
                    return Err(VaultError::other("unsafe export path"));
                }
                mkdir_private(&sub)?;
                for (f, data) in list {
                    let p = sub.join(&f);
                    if p.parent() != Some(sub.as_path()) {
                        return Err(VaultError::other("unsafe export path"));
                    }
                    write_atomic(&p, &data)?;
                }
            }
            *count += 1;
        }
        Ok(())
    }
}

impl Vault {
    /// A note's exported text plus its attachments: they go into a folder "<note> files"
    /// beside the `.md` (a name not used by anything else there), and every
    /// `attachment:<id>` reference in the text becomes a relative link to the file.
    #[allow(clippy::type_complexity)]
    fn export_with_files(
        &self,
        id: &str,
        md_stem: &str,
        dir: Option<&Path>,
        used: &mut HashSet<String>,
    ) -> Result<(String, Option<(String, Vec<(String, Vec<u8>)>)>)> {
        // drawings become SVG files beside the note, linked where they were (crate::ink)
        let (mut body, drawings) = crate::ink::export(&self.export_body(id));
        let atts: Vec<&Obj> = self
            .objs
            .values()
            .filter(|o| o.kind == "file" && !o.deleted && o.parent.as_deref() == Some(id))
            .collect();
        if atts.is_empty() && drawings.is_empty() {
            return Ok((body, None));
        }
        let folder = safe_name(&format!("{md_stem} files"), "", dir, used);
        let mut inner: HashSet<String> = HashSet::new();
        let mut files = Vec::with_capacity(atts.len() + drawings.len());
        for (k, (did, svg)) in drawings.into_iter().enumerate() {
            let fname = format!(
                "{}.svg",
                safe_name(&format!("Drawing {}", k + 1), ".svg", None, &mut inner)
            );
            body = body.replace(
                &format!("](drawing:{did})"),
                &format!("]({}/{})", url_path(&folder), url_path(&fname)),
            );
            files.push((fname, svg.into_bytes()));
        }
        for a in atts {
            let (stem, ext) = export_file_name(
                a.name.as_deref().unwrap_or(""),
                a.mime.as_deref().unwrap_or(""),
            );
            let fname = format!("{}{ext}", safe_name(&stem, &ext, None, &mut inner));
            let data = self.attachment_bytes(a, usize::MAX)?;
            body = body.replace(
                &format!("attachment:{}", a.id),
                &format!("{}/{}", url_path(&folder), url_path(&fname)),
            );
            files.push((fname, data));
        }
        Ok((body, Some((folder, files))))
    }

    /// What an export writes for a note. A locked note's text is never exported in plaintext.
    fn export_body(&self, id: &str) -> String {
        match self.objs.get(id) {
            Some(o) if o.locked.is_some() => {
                "> This note is locked with its own password. Open it in \
                 CtrlAltNotes and remove the lock to export its text.\n"
                    .to_string()
            }
            Some(o) => o.body.clone().unwrap_or_default(),
            None => String::new(),
        }
    }
}

impl Drop for Vault {
    fn drop(&mut self) {
        self.lock();
    }
}

/// Most object files tried when checking which key a folder's files were written with.
const KEY_CHECK_FILES: usize = 64;

/// Does `mk` open any object file in `dir`? `None` when the folder holds no object file.
fn opens_any_object(dir: &Path, mk: &[u8]) -> Option<bool> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| is_obj_name(n))
        .collect();
    if names.is_empty() {
        return None;
    }
    names.sort();
    Some(names.iter().take(KEY_CHECK_FILES).any(|n| {
        read_capped(&dir.join(n), crypto::MAX_FILE_BYTES)
            .is_ok_and(|d| crypto::open_sealed(mk, &d).is_ok_and(|(t, _, _)| t != TYPE_STATE))
    }))
}

/// Is `mk` the key of the data already on this device? `state.can` is never synced, and every
/// local object was authenticated under the current key before it was stored, so only the
/// vault's real master key opens them. With no local data at all there is nothing to confirm
/// against, and the key is refused.
fn key_opens_local(root: &Path, mk: &[u8]) -> bool {
    if let Ok(d) = read_capped(&root.join("state.can"), crypto::MAX_FILE_BYTES) {
        if crypto::open_sealed(mk, &d).is_ok_and(|(t, id, _)| t == TYPE_STATE && id == STATE_ID) {
            return true;
        }
    }
    opens_any_object(&root.join("objects"), mk) == Some(true)
}

/// Keep only selected notes/folders (plus the folders needed to reach them).
fn prune(
    folders: &[FolderNode],
    notes: &[NoteEntry],
    sel: &HashSet<String>,
    inherited: bool,
) -> (Vec<FolderNode>, Vec<NoteEntry>) {
    let keep_notes: Vec<NoteEntry> = notes
        .iter()
        .filter(|n| inherited || sel.contains(&n.id))
        .cloned()
        .collect();
    let mut keep_folders = Vec::new();
    for f in folders {
        let all = inherited || sel.contains(&f.id);
        let (sub_f, sub_n) = prune(&f.folders, &f.notes, sel, all);
        if all || !sub_f.is_empty() || !sub_n.is_empty() {
            keep_folders.push(FolderNode {
                id: f.id.clone(),
                name: f.name.clone(),
                folders: sub_f,
                notes: sub_n,
            });
        }
    }
    (keep_folders, keep_notes)
}

fn parent_key<'a>(o: &'a Obj, folders: &HashSet<&str>) -> Option<&'a str> {
    match o.parent.as_deref() {
        Some(p) if folders.contains(p) => Some(p),
        _ => None, // orphans (parent deleted/missing after a sync) surface at the root
    }
}

/// Parent of every live folder after repairing what concurrent moves on two devices can
/// produce: cycles (A in B and B in A) and absurdly deep chains. The offending link is
/// treated as "at the root" so nothing silently disappears from the tree.
fn effective_parents<'a>(
    live: &[&'a Obj],
    folders: &HashSet<&'a str>,
) -> HashMap<&'a str, Option<&'a str>> {
    let mut eff: HashMap<&'a str, Option<&'a str>> = live
        .iter()
        .filter(|o| o.kind == "folder")
        .map(|o| (o.id.as_str(), parent_key(o, folders)))
        .collect();
    for _ in 0..=eff.len() {
        let mut changed = false;
        let ids: Vec<&str> = eff.keys().copied().collect();
        for start in ids {
            let mut seen: HashSet<&str> = HashSet::new();
            let mut cur = start;
            loop {
                if !seen.insert(cur) || seen.len() > MAX_NEW_DEPTH + 32 {
                    eff.insert(cur, None);
                    changed = true;
                    break;
                }
                match eff.get(cur).copied().flatten() {
                    Some(p) => cur = p,
                    None => break,
                }
            }
        }
        if !changed {
            break;
        }
    }
    eff
}

fn build_tree(
    live: &[&Obj],
    folders: &HashSet<&str>,
    eff: &HashMap<&str, Option<&str>>,
    fid: Option<&str>,
    depth: usize,
) -> (Vec<FolderNode>, Vec<NoteEntry>) {
    if depth > MAX_TREE_DEPTH {
        return (Vec::new(), Vec::new());
    }
    let mut kids: Vec<&Obj> = live
        .iter()
        .copied()
        .filter(|o| {
            o.kind == "folder"
                && eff.get(o.id.as_str()).copied().flatten() == fid
                && Some(o.id.as_str()) != fid
        })
        .collect();
    kids.sort_by_key(|o| o.name.clone().unwrap_or_default().to_lowercase());
    let mut notes: Vec<&Obj> = live
        .iter()
        .copied()
        .filter(|o| o.kind == "note" && parent_key(o, folders) == fid)
        .collect();
    // pinned notes first, then by title
    notes.sort_by_key(|o| {
        (
            !o.pinned,
            o.title.clone().unwrap_or_default().to_lowercase(),
        )
    });
    let fnodes = kids
        .iter()
        .map(|k| {
            let (f, n) = build_tree(live, folders, eff, Some(k.id.as_str()), depth + 1);
            FolderNode {
                id: k.id.clone(),
                name: k.name.clone().unwrap_or_default(),
                folders: f,
                notes: n,
            }
        })
        .collect();
    let entries = notes.iter().map(|n| NoteEntry::of(n)).collect();
    (fnodes, entries)
}

/// (stem, ".ext") for an exported attachment. The extension is kept only when it is short and
/// plain; otherwise it comes from the detected type.
fn export_file_name(name: &str, mime: &str) -> (String, String) {
    let from_mime = match mime {
        "image/png" => ".png",
        "image/jpeg" => ".jpg",
        "image/gif" => ".gif",
        "image/webp" => ".webp",
        "application/pdf" => ".pdf",
        _ => "",
    };
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e))
            if !s.is_empty()
                && (1..=8).contains(&e.len())
                && e.bytes().all(|b| b.is_ascii_alphanumeric()) =>
        {
            (s.to_string(), format!(".{}", e.to_ascii_lowercase()))
        }
        _ => (name.to_string(), from_mime.to_string()),
    };
    let stem = if stem.trim().is_empty() {
        "attachment".to_string()
    } else {
        stem
    };
    (stem, ext)
}

/// Percent-encode a path segment for a Markdown link (spaces and anything unusual).
fn url_path(seg: &str) -> String {
    let mut out = String::with_capacity(seg.len());
    for b in seg.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// File-system-safe name (Windows + Unix): no separators, no reserved device names, unique.
fn safe_name(name: &str, ext: &str, dir: Option<&Path>, used: &mut HashSet<String>) -> String {
    let norm: String = name.nfkc().collect();
    let replaced: String = norm
        .chars()
        .map(|c| {
            if "<>:\"/\\|?*".contains(c) || (c as u32) < 32 || c as u32 == 127 {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trim = |s: &str| s.trim_matches(|c| c == ' ' || c == '.').to_string();
    let mut s = trim(&replaced);
    if s.is_empty() {
        s = "Untitled".to_string();
    }
    s = trim(&s.chars().take(100).collect::<String>());
    if s.is_empty() {
        s = "Untitled".to_string();
    }
    let stem = s.split('.').next().unwrap_or("").to_uppercase();
    if WIN_RESERVED.contains(&stem.as_str()) {
        s = format!("_{s}");
    }
    // Unique among siblings (folders and notes share one namespace, case-insensitively, with
    // the extension included) and never overwriting something already on disk.
    let base = s.clone();
    let mut n = 1;
    while used.contains(&format!("{s}{ext}").to_lowercase())
        || dir.is_some_and(|d| fs::symlink_metadata(d.join(format!("{s}{ext}"))).is_ok())
    {
        n += 1;
        s = format!("{base} ({n})");
    }
    used.insert(format!("{s}{ext}").to_lowercase());
    s
}

#[cfg(any(test, feature = "test-hooks"))]
impl Vault {
    /// Test hook: set a parent link without the cycle checks (simulates a merged state).
    #[doc(hidden)]
    pub fn force_parent_for_test(&mut self, oid: &str, parent: Option<&str>) {
        if let Some(o) = self.objs.get_mut(oid) {
            o.parent = parent.map(|s| s.to_string());
        }
    }

    /// Test hook: a well-formed, newer header for this vault that wraps a DIFFERENT master
    /// key under `password` (what a crafted multi-key wrap would amount to).
    #[doc(hidden)]
    pub fn header_with_other_key_for_test(&self, password: &str) -> Vec<u8> {
        let mk = random_bytes::<32>();
        let rec = random_bytes::<32>();
        let kp = self.header.kdf.params().expect("kdf");
        let h = build_header(
            &self.header.vault_id,
            self.header.header_rev + 1,
            kp,
            &mk,
            password,
            &rec,
            KeyInfo {
                version: self.header.version,
                key_epoch: self.header.key_epoch,
                prev_keys: self.header.prev_keys.clone(),
            },
        )
        .expect("header");
        header_bytes(&h)
    }

    /// Test hook: make every saved version and trash entry `ms` older (simulates time passing).
    #[doc(hidden)]
    pub fn age_for_test(&mut self, ms: i64) {
        for o in self.objs.values_mut() {
            if o.kind == "rev" {
                o.created -= ms;
            }
            if o.trashed > 0 {
                o.trashed -= ms;
            }
        }
    }
}
