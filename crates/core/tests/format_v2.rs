// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! Format v2: attachment bytes are stored raw (not base64 in JSON), split into sealed parts of
//! at most 1 MiB that are never decrypted at unlock, synced before the attachment that names
//! them, and removed everywhere with it.
mod common;
use common::*;
use ctrlaltnotes_core::{sync_bundle, sync_folder, Vault};
use std::path::{Path, PathBuf};
use tempfile::tempdir;

fn png(seed: u8, len: usize) -> Vec<u8> {
    let mut p = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |typ: &[u8], data: &[u8]| {
        p.extend((data.len() as u32).to_be_bytes());
        p.extend_from_slice(typ);
        p.extend_from_slice(data);
        p.extend_from_slice(&[0, 0, 0, 0]);
    };
    chunk(b"IHDR", &[0; 13]);
    let data: Vec<u8> = (0..len)
        .map(|i| (i as u8).wrapping_mul(31) ^ seed)
        .collect();
    chunk(b"IDAT", &data);
    chunk(b"IEND", b"");
    p
}

/// Files in `dir/objects` that are attachment parts (type byte 'C' in the clear header).
fn parts(dir: &Path) -> Vec<PathBuf> {
    let o = dir.join("objects");
    if !o.is_dir() {
        return Vec::new();
    }
    std::fs::read_dir(o)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| std::fs::read(p).unwrap().get(4) == Some(&b'C'))
        .collect()
}

#[test]
fn a_large_attachment_is_split_into_raw_parts() {
    let d = tempdir().unwrap();
    let dir = d.path().join("v");
    let (mut v, _) = new_vault(&dir);
    let n = v.create_note("N", "x", None).unwrap();
    let data = png(1, 2_500_000);
    let a = v.add_attachment(&n, "big.png", &data).unwrap().id;
    let p = parts(&dir);
    assert_eq!(p.len(), 3, "2.5 MB in 1 MiB parts");
    // raw: the parts together are about the size of the data, not 4/3 of it (base64)
    let total: u64 = p.iter().map(|f| std::fs::metadata(f).unwrap().len()).sum();
    assert!(
        total < data.len() as u64 + 8 * 1024,
        "{total} bytes on disk"
    );
    drop(v);
    let v = Vault::unlock(&dir, Some(pw()), None).unwrap();
    assert_eq!(v.get_attachment(&a).unwrap().2, data);
    assert_eq!(v.list_attachments(&n).unwrap()[0].bytes, data.len());
    assert!(
        v.content_bytes_in_memory() < 4096,
        "parts were decrypted at unlock"
    );
    // no attachment byte is on disk in the clear
    let probe = &data[1000..1032];
    for f in objects(&dir) {
        assert!(!std::fs::read(f).unwrap().windows(32).any(|w| w == probe));
    }
}

#[test]
fn removing_an_attachment_removes_its_parts() {
    let d = tempdir().unwrap();
    let dir = d.path().join("v");
    let (mut v, _) = new_vault(&dir);
    let n = v.create_note("N", "x", None).unwrap();
    let a = v
        .add_attachment(&n, "a.png", &png(2, 1_500_000))
        .unwrap()
        .id;
    assert_eq!(parts(&dir).len(), 2);
    v.remove_attachment(&a).unwrap();
    assert!(parts(&dir).is_empty());
    // deleting a note forever removes its attachments' parts too
    let b = v.add_attachment(&n, "b.png", &png(3, 100)).unwrap().id;
    assert_eq!(parts(&dir).len(), 1);
    v.trash(&n).unwrap();
    v.delete_forever(&n).unwrap();
    assert!(parts(&dir).is_empty());
    assert!(v.get_attachment(&b).is_err());
}

#[test]
fn parts_sync_with_their_attachment_and_are_removed_everywhere() {
    let d = tempdir().unwrap();
    let cloud = d.path().join("cloud");
    let (mut a, _) = new_vault(&d.path().join("a"));
    let n = a.create_note("N", "x", None).unwrap();
    let data = png(4, 1_200_000);
    let att = a.add_attachment(&n, "p.png", &data).unwrap().id;
    sync_folder(&mut a, &cloud).unwrap();
    assert_eq!(parts(&cloud).len(), 2);
    let mut b = Vault::join(&d.path().join("b"), &cloud, pw()).unwrap();
    sync_folder(&mut b, &cloud).unwrap();
    assert_eq!(b.get_attachment(&att).unwrap().2, data);
    assert_eq!(parts(&d.path().join("b")).len(), 2);
    // a second sync reads no part again and changes nothing
    let r = sync_folder(&mut b, &cloud).unwrap();
    assert!(
        r.pulled.is_empty() && r.pushed.is_empty() && r.errors.is_empty(),
        "{r:?}"
    );
    b.remove_attachment(&att).unwrap();
    sync_folder(&mut b, &cloud).unwrap();
    assert!(parts(&cloud).is_empty(), "parts left in the cloud");
    sync_folder(&mut a, &cloud).unwrap();
    assert!(a.get_attachment(&att).is_err());
    assert!(
        parts(&d.path().join("a")).is_empty(),
        "parts left on the other device"
    );
}

#[test]
fn a_tampered_part_in_the_cloud_is_never_taken() {
    let d = tempdir().unwrap();
    let cloud = d.path().join("cloud");
    let (mut a, _) = new_vault(&d.path().join("a"));
    let n = a.create_note("N", "x", None).unwrap();
    let att = a.add_attachment(&n, "p.png", &png(5, 1000)).unwrap().id;
    sync_folder(&mut a, &cloud).unwrap();
    let p = &parts(&cloud)[0];
    let mut b = std::fs::read(p).unwrap();
    let last = b.len() - 1;
    b[last] ^= 1;
    std::fs::write(p, &b).unwrap();
    let mut other = Vault::join(&d.path().join("b"), &cloud, pw()).unwrap();
    let r = sync_folder(&mut other, &cloud).unwrap();
    assert_eq!(r.errors.len(), 1, "{r:?}");
    assert!(
        parts(&d.path().join("b")).is_empty(),
        "a tampered part was copied"
    );
    assert!(other.get_attachment(&att).is_err());
    // the device that has the real part keeps it and the attachment still opens there
    assert!(a.get_attachment(&att).is_ok());
}

#[test]
fn parts_travel_in_a_bundle() {
    let d = tempdir().unwrap();
    let (mut a, _) = new_vault(&d.path().join("a"));
    let n = a.create_note("N", "x", None).unwrap();
    let data = png(6, 1_100_000);
    let att = a.add_attachment(&n, "p.png", &data).unwrap().id;
    let bundle = d.path().join("v.canb");
    sync_bundle(&mut a, &bundle).unwrap();
    let mut b = ctrlaltnotes_core::join_from_bundle(&d.path().join("b"), &bundle, pw()).unwrap();
    sync_bundle(&mut b, &bundle).unwrap();
    assert_eq!(b.get_attachment(&att).unwrap().2, data);
}

#[test]
fn parts_written_just_before_their_attachment_are_not_removed() {
    let d = tempdir().unwrap();
    let cloud = d.path().join("cloud");
    let (mut a, _) = new_vault(&d.path().join("a"));
    sync_folder(&mut a, &cloud).unwrap();
    let mut b = Vault::join(&d.path().join("b"), &cloud, pw()).unwrap();
    sync_folder(&mut b, &cloud).unwrap();
    let n = a.create_note("N", "x", None).unwrap();
    a.add_attachment(&n, "p.png", &png(7, 1_200_000)).unwrap();
    // as if a had copied the parts to the cloud but not the attachment yet
    for p in parts(&d.path().join("a")) {
        std::fs::copy(&p, cloud.join("objects").join(p.file_name().unwrap())).unwrap();
    }
    sync_folder(&mut b, &cloud).unwrap();
    assert_eq!(
        parts(&cloud).len(),
        2,
        "fresh parts nothing names yet were removed"
    );
}
