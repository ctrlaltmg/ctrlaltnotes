// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! Replacing the master key: after it, the old key (an old header plus the password, or the
//! old recovery key) reads nothing; everything stays readable with the new one, on this
//! device and, after a sync and an unlock, on the others; an interrupted change finishes by
//! itself.
mod common;
use common::*;
use ctrlaltnotes_core::{sync_folder, Vault, KDF_MIN};
use std::path::{Path, PathBuf};
use tempfile::tempdir;

fn png(len: usize) -> Vec<u8> {
    let mut p = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |typ: &[u8], data: &[u8]| {
        p.extend((data.len() as u32).to_be_bytes());
        p.extend_from_slice(typ);
        p.extend_from_slice(data);
        p.extend_from_slice(&[0, 0, 0, 0]);
    };
    chunk(b"IHDR", &[0; 13]);
    chunk(
        b"IDAT",
        &(0..len).map(|i| (i % 251) as u8).collect::<Vec<_>>(),
    );
    chunk(b"IEND", b"");
    p
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &to.join(e.file_name()));
        } else {
            std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
        }
    }
}

/// How many of `dir`'s object files open under the key an old header gives for the password.
fn readable_with_old_header(old_header: &[u8], dir: &Path) -> usize {
    let t = tempdir().unwrap();
    let p = t.path().join("v");
    std::fs::create_dir_all(p.join("objects")).unwrap();
    std::fs::write(p.join("vault.json"), old_header).unwrap();
    for f in objects(dir) {
        std::fs::copy(&f, p.join("objects").join(f.file_name().unwrap())).unwrap();
    }
    let v = Vault::unlock(&p, Some(pw()), None).unwrap();
    let mut n = v.list_tree().unwrap().notes.len();
    n += v.list_trash().unwrap().len();
    n
}

struct Setup {
    _d: tempfile::TempDir,
    dir: PathBuf,
    v: Vault,
    note: String,
    att: String,
    data: Vec<u8>,
    recovery: String,
}

fn setup() -> Setup {
    let d = tempdir().unwrap();
    let dir = d.path().join("v");
    let (mut v, recovery) = Vault::create(&dir, pw(), Some(KDF_MIN)).unwrap();
    let note = v.create_note("Note", "first", None).unwrap();
    v.update_note(&note, Some("second"), None).unwrap();
    let data = png(1_300_000);
    let att = v.add_attachment(&note, "p.png", &data).unwrap().id;
    let gone = v.create_note("Trashed", "t", None).unwrap();
    v.trash(&gone).unwrap();
    Setup {
        _d: d,
        dir,
        v,
        note,
        att,
        data,
        recovery,
    }
}

#[test]
fn after_a_key_change_the_old_key_reads_nothing() {
    let mut s = setup();
    let old_header = std::fs::read(s.dir.join("vault.json")).unwrap();
    assert!(readable_with_old_header(&old_header, &s.dir) >= 2);
    let modified = s.v.get_note(&s.note).unwrap().modified;
    s.v.rotate_master_key(pw(), None).unwrap();
    let rec = s.v.new_recovery_key().unwrap().to_string();
    assert_eq!(readable_with_old_header(&old_header, &s.dir), 0);
    // every file (notes, versions, attachment parts, state) is under the new key
    drop(s.v);
    let v = Vault::unlock(&s.dir, Some(pw()), None).unwrap();
    assert_eq!(v.get_note(&s.note).unwrap().body, "second");
    assert_eq!(
        v.get_note(&s.note).unwrap().modified,
        modified,
        "edit time kept"
    );
    let revs = v.list_revisions(&s.note).unwrap();
    assert_eq!(v.get_revision(&revs[0].id).unwrap().1, "first");
    assert_eq!(v.get_attachment(&s.att).unwrap().2, s.data);
    assert_eq!(v.list_trash().unwrap().len(), 1);
    drop(v);
    assert!(
        Vault::unlock(&s.dir, None, Some(&s.recovery)).is_err(),
        "old recovery key"
    );
    assert!(
        Vault::unlock(&s.dir, None, Some(&rec)).is_ok(),
        "new recovery key"
    );
}

#[test]
fn a_key_change_needs_the_password() {
    let mut s = setup();
    assert!(s.v.rotate_master_key(&fresh_password(), None).is_err());
    assert_eq!(s.v.get_note(&s.note).unwrap().body, "second");
}

#[test]
fn an_interrupted_key_change_finishes_at_the_next_unlock() {
    let s = setup();
    let before = s._d.path().join("before");
    copy_dir(&s.dir.join("objects"), &before);
    let old_header = std::fs::read(s.dir.join("vault.json")).unwrap();
    let mut v = s.v;
    v.rotate_master_key(pw(), None).unwrap();
    drop(v);
    // as if the app stopped right after writing the new header: every object still old
    for f in objects(&s.dir) {
        std::fs::remove_file(f).unwrap();
    }
    copy_dir(&before, &s.dir.join("objects"));
    let v = Vault::unlock(&s.dir, Some(pw()), None).unwrap();
    assert_eq!(v.get_note(&s.note).unwrap().body, "second");
    assert_eq!(v.get_attachment(&s.att).unwrap().2, s.data);
    drop(v);
    // ...and the objects were written again under the new key
    assert_eq!(readable_with_old_header(&old_header, &s.dir), 0);
}

#[test]
fn other_devices_adopt_the_new_key_and_keep_their_edits() {
    let d = tempdir().unwrap();
    let cloud = d.path().join("cloud");
    let (mut a, _) = new_vault(&d.path().join("a"));
    let n = a.create_note("Shared", "one", None).unwrap();
    let att = a.add_attachment(&n, "p.png", &png(1_100_000)).unwrap().id;
    sync_folder(&mut a, &cloud).unwrap();
    let bdir = d.path().join("b");
    let mut b = Vault::join(&bdir, &cloud, pw()).unwrap();
    sync_folder(&mut b, &cloud).unwrap();
    let old_header = std::fs::read(cloud.join("vault.json")).unwrap();

    a.rotate_master_key(pw(), None).unwrap();
    sync_folder(&mut a, &cloud).unwrap();
    // b has not seen the new key yet: it edits and adds a note, then syncs
    let mine = b
        .create_note("From b", "while a changed the key", None)
        .unwrap();
    sync_folder(&mut b, &cloud).unwrap();
    drop(b);
    // at its next unlock b adopts the new key (the header carries b's key, sealed)
    let mut b = Vault::unlock(&bdir, Some(pw()), None).unwrap();
    sync_folder(&mut b, &cloud).unwrap();
    sync_folder(&mut a, &cloud).unwrap();
    sync_folder(&mut b, &cloud).unwrap();
    for v in [&a, &b] {
        assert_eq!(v.get_note(&n).unwrap().body, "one");
        assert_eq!(v.get_note(&mine).unwrap().body, "while a changed the key");
        assert_eq!(v.get_attachment(&att).unwrap().2, png(1_100_000));
    }
    // in the end nothing in the cloud opens with the old key, and no old part is left
    // (parts nothing names are removed once they are an hour old)
    let hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(7200);
    for e in std::fs::read_dir(cloud.join("objects")).unwrap() {
        let f = std::fs::File::options()
            .write(true)
            .open(e.unwrap().path())
            .unwrap();
        f.set_modified(hour_ago).unwrap();
    }
    sync_folder(&mut a, &cloud).unwrap();
    assert_eq!(readable_with_old_header(&old_header, &cloud), 0);
    let parts = std::fs::read_dir(cloud.join("objects"))
        .unwrap()
        .filter(|e| std::fs::read(e.as_ref().unwrap().path()).unwrap()[4] == b'C')
        .count();
    assert_eq!(parts, 2, "only the new parts of the one attachment");
}

#[test]
fn a_header_with_another_key_is_not_adopted_even_with_copied_earlier_keys() {
    let d = tempdir().unwrap();
    let dir = d.path().join("v");
    let (mut v, _) = new_vault(&dir);
    let n = v.create_note("N", "x", None).unwrap();
    v.rotate_master_key(pw(), None).unwrap();
    // a crafted newer header: another key, but this vault's (sealed) earlier keys copied in
    std::fs::write(
        dir.join("vault.json.pending"),
        v.header_with_other_key_for_test(pw()),
    )
    .unwrap();
    drop(v);
    let v = Vault::unlock(&dir, Some(pw()), None).unwrap();
    assert_eq!(v.get_note(&n).unwrap().body, "x");
}
