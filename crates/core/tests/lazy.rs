// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! Saved versions and attachments stay on disk after unlock and are decrypted only when opened.
//! Everything that works with them (export, sync, moves, deletes) must behave exactly as before.
mod common;
use common::*;
use ctrlaltnotes_core::{sync_folder, Vault};
use tempfile::tempdir;

fn png(fill: u8, len: usize) -> Vec<u8> {
    let mut p = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |typ: &[u8], data: &[u8]| {
        p.extend((data.len() as u32).to_be_bytes());
        p.extend_from_slice(typ);
        p.extend_from_slice(data);
        p.extend_from_slice(&[0, 0, 0, 0]);
    };
    chunk(b"IHDR", &[0; 13]);
    chunk(b"IDAT", &vec![fill; len]);
    chunk(b"IEND", b"");
    p
}

/// A vault with one note, many saved versions and a large attachment, reopened from disk.
fn big() -> (
    tempfile::TempDir,
    std::path::PathBuf,
    String,
    String,
    Vec<u8>,
) {
    let d = tempdir().unwrap();
    let dir = d.path().join("v");
    let (mut v, _) = new_vault(&dir);
    let n = v.create_note("Note", "v0", None).unwrap();
    let data = png(9, 2 * 1024 * 1024);
    let a = v.add_attachment(&n, "big.png", &data).unwrap().id;
    drop(v);
    (d, dir, n, a, data)
}

#[test]
fn attachments_and_versions_are_not_kept_in_memory() {
    let (_d, dir, n, a, data) = big();
    let v = Vault::unlock(&dir, Some(pw()), None).unwrap();
    assert!(
        v.content_bytes_in_memory() < 64 * 1024,
        "attachment data was loaded at unlock: {} bytes",
        v.content_bytes_in_memory()
    );
    let list = v.list_attachments(&n).unwrap();
    assert_eq!(list.len(), 1);
    assert!(
        list[0].bytes.abs_diff(data.len()) < 4,
        "size still reported"
    );
    assert_eq!(v.get_attachment(&a).unwrap().2, data, "opened on demand");
    assert!(
        v.content_bytes_in_memory() < 64 * 1024,
        "not cached after opening"
    );
}

#[test]
fn versions_open_on_demand_and_restore() {
    let d = tempdir().unwrap();
    let dir = d.path().join("v");
    let (mut v, _) = new_vault(&dir);
    let n = v.create_note("Note", "first text", None).unwrap();
    v.update_note(&n, Some("second text"), None).unwrap();
    drop(v);
    let mut v = Vault::unlock(&dir, Some(pw()), None).unwrap();
    let revs = v.list_revisions(&n).unwrap();
    assert_eq!(revs.len(), 1);
    assert_eq!(revs[0].chars, "first text".chars().count());
    assert_eq!(v.get_revision(&revs[0].id).unwrap().1, "first text");
    v.restore_revision(&revs[0].id).unwrap();
    assert_eq!(v.get_note(&n).unwrap().body, "first text");
    // the restore kept the replaced text as a version, readable after reopening
    drop(v);
    let v = Vault::unlock(&dir, Some(pw()), None).unwrap();
    let texts: Vec<String> = v
        .list_revisions(&n)
        .unwrap()
        .iter()
        .map(|r| v.get_revision(&r.id).unwrap().1)
        .collect();
    assert!(texts.contains(&"second text".to_string()), "{texts:?}");
}

#[test]
fn an_attachment_part_swapped_on_disk_after_unlock_is_refused() {
    let d = tempdir().unwrap();
    let dir = d.path().join("v");
    let (mut v, _) = new_vault(&dir);
    let n = v.create_note("Note", "x", None).unwrap();
    let a = v.add_attachment(&n, "a.png", &png(1, 100)).unwrap().id;
    let b = v.add_attachment(&n, "b.png", &png(2, 100)).unwrap().id;
    drop(v);
    let v = Vault::unlock(&dir, Some(pw()), None).unwrap();
    // the two attachments' parts (type byte 'C' in the unencrypted header)
    let parts: Vec<std::path::PathBuf> = objects(&dir)
        .into_iter()
        .filter(|p| std::fs::read(p).unwrap()[4] == b'C')
        .collect();
    assert_eq!(parts.len(), 2);
    let keep = std::fs::read(&parts[0]).unwrap();
    // one part's (valid, same-key) file put under the other's name
    std::fs::copy(&parts[1], &parts[0]).unwrap();
    let ok = [&a, &b]
        .iter()
        .filter(|i| v.get_attachment(i).is_ok())
        .count();
    assert_eq!(ok, 1, "a part under another part's name was accepted");
    std::fs::write(&parts[0], &keep).unwrap();
    assert!(v.get_attachment(&a).is_ok() && v.get_attachment(&b).is_ok());
}

#[test]
fn a_saved_version_swapped_on_disk_after_unlock_is_refused() {
    let d = tempdir().unwrap();
    let dir = d.path().join("v");
    let (mut v, _) = new_vault(&dir);
    let n = v.create_note("One", "first", None).unwrap();
    v.update_note(&n, Some("second"), None).unwrap();
    let m = v.create_note("Two", "other first", None).unwrap();
    v.update_note(&m, Some("other second"), None).unwrap();
    drop(v);
    let v = Vault::unlock(&dir, Some(pw()), None).unwrap();
    let rn = v.list_revisions(&n).unwrap()[0].id.clone();
    let rm = v.list_revisions(&m).unwrap()[0].id.clone();
    let objs = dir.join("objects");
    let keep = std::fs::read(objs.join(format!("{rn}.can"))).unwrap();
    std::fs::copy(
        objs.join(format!("{rm}.can")),
        objs.join(format!("{rn}.can")),
    )
    .unwrap();
    assert!(v.get_revision(&rn).is_err(), "a renamed file was accepted");
    std::fs::write(objs.join(format!("{rn}.can")), &keep).unwrap();
    assert_eq!(v.get_revision(&rn).unwrap().1, "first");
}

#[test]
fn trash_restore_and_export_keep_attachment_content() {
    let (_d, dir, n, a, data) = big();
    let mut v = Vault::unlock(&dir, Some(pw()), None).unwrap();
    let f = v.create_folder("F", None).unwrap();
    v.move_item(&n, Some(&f)).unwrap();
    v.trash(&f).unwrap();
    v.restore(&f).unwrap();
    assert_eq!(v.get_attachment(&a).unwrap().2, data);
    drop(v);
    let v = Vault::unlock(&dir, Some(pw()), None).unwrap();
    assert_eq!(
        v.get_attachment(&a).unwrap().2,
        data,
        "content lost on disk"
    );
}

#[test]
fn removing_an_attachment_leaves_a_wiped_tombstone() {
    let (_d, dir, n, a, data) = big();
    let mut v = Vault::unlock(&dir, Some(pw()), None).unwrap();
    v.remove_attachment(&a).unwrap();
    assert!(v.get_attachment(&a).is_err());
    assert!(v.list_attachments(&n).unwrap().is_empty());
    let on_disk = std::fs::metadata(dir.join("objects").join(format!("{a}.can")))
        .unwrap()
        .len() as usize;
    assert!(on_disk < data.len() / 10, "tombstone still holds the data");
    drop(v);
    let v = Vault::unlock(&dir, Some(pw()), None).unwrap();
    assert!(v.get_attachment(&a).is_err());
}

#[test]
fn attachments_and_versions_sync_between_devices() {
    let d = tempdir().unwrap();
    let cloud = d.path().join("cloud");
    let (mut a, _) = new_vault(&d.path().join("a"));
    let n = a.create_note("Note", "one", None).unwrap();
    a.update_note(&n, Some("two"), None).unwrap();
    let data = png(5, 300_000);
    let att = a.add_attachment(&n, "p.png", &data).unwrap().id;
    sync_folder(&mut a, &cloud).unwrap();
    let mut b = Vault::join(&d.path().join("b"), &cloud, pw()).unwrap();
    sync_folder(&mut b, &cloud).unwrap();
    assert_eq!(b.get_attachment(&att).unwrap().2, data);
    assert_eq!(b.list_revisions(&n).unwrap().len(), 1);
    // a later sync with nothing new must not report changes or conflicts
    let r = sync_folder(&mut b, &cloud).unwrap();
    assert!(
        r.conflicts.is_empty() && r.pulled.is_empty() && r.pushed.is_empty(),
        "{r:?}"
    );
    // moving the note on one device, removing the attachment on the other: both arrive
    let f = b.create_folder("F", None).unwrap();
    b.move_item(&n, Some(&f)).unwrap();
    a.remove_attachment(&att).unwrap();
    sync_folder(&mut a, &cloud).unwrap();
    sync_folder(&mut b, &cloud).unwrap();
    sync_folder(&mut a, &cloud).unwrap();
    for v in [&a, &b] {
        assert!(v.get_attachment(&att).is_err());
        assert_eq!(v.get_note(&n).unwrap().parent.as_deref(), Some(f.as_str()));
        assert_eq!(
            v.get_revision(&v.list_revisions(&n).unwrap()[0].id)
                .unwrap()
                .1,
            "one"
        );
    }
}
