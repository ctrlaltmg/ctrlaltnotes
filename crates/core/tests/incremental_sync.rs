// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! Sync reads only the files in the sync folder that changed since the last sync, and still
//! picks up every change, refuses every tampered file (at the latest at the daily full check)
//! and never trusts a file it did not read.
mod common;
use common::*;
use ctrlaltnotes_core::{sync_bundle, sync_folder, Vault};
use std::path::Path;
use std::time::{Duration, SystemTime};
use tempfile::tempdir;

/// Make every file in the folder look `secs` old, as if time had passed since it was written.
fn age(dir: &Path, secs: u64) {
    let t = SystemTime::now() - Duration::from_secs(secs);
    for e in std::fs::read_dir(dir.join("objects")).unwrap() {
        let f = std::fs::File::options()
            .write(true)
            .open(e.unwrap().path())
            .unwrap();
        f.set_modified(t).unwrap();
    }
}

fn two() -> (tempfile::TempDir, Vault, Vault, std::path::PathBuf) {
    let d = tempdir().unwrap();
    let cloud = d.path().join("cloud");
    let (mut a, _) = new_vault(&d.path().join("a"));
    for i in 0..20 {
        a.create_note(&format!("n{i}"), "text", None).unwrap();
    }
    sync_folder(&mut a, &cloud).unwrap();
    let mut b = Vault::join(&d.path().join("b"), &cloud, pw()).unwrap();
    sync_folder(&mut b, &cloud).unwrap();
    (d, a, b, cloud)
}

#[test]
fn unchanged_files_are_not_read_again() {
    let (_d, mut a, _b, cloud) = two();
    age(&cloud, 60);
    let first = sync_folder(&mut a, &cloud).unwrap();
    assert_eq!(
        first.unchanged, 0,
        "files written by the last sync were too fresh to trust"
    );
    let second = sync_folder(&mut a, &cloud).unwrap();
    assert_eq!(second.unchanged, 20, "{second:?}");
    assert!(second.pulled.is_empty() && second.pushed.is_empty());
}

#[test]
fn changes_from_another_device_are_still_pulled() {
    let (_d, mut a, mut b, cloud) = two();
    age(&cloud, 60);
    sync_folder(&mut a, &cloud).unwrap();
    sync_folder(&mut b, &cloud).unwrap();
    let id = b.list_tree().unwrap().notes[0].id.clone();
    // same padded size as before, so only the time tells the file changed
    b.update_note(&id, Some("txet"), None).unwrap();
    sync_folder(&mut b, &cloud).unwrap();
    age(&cloud, 30); // even if the new file also looks old
    let r = sync_folder(&mut a, &cloud).unwrap();
    assert!(r.pulled.contains(&id), "{r:?}");
    assert_eq!(a.get_note(&id).unwrap().body, "txet");
}

#[test]
fn local_edits_are_still_pushed_and_merged() {
    let (_d, mut a, mut b, cloud) = two();
    age(&cloud, 60);
    sync_folder(&mut a, &cloud).unwrap();
    sync_folder(&mut b, &cloud).unwrap();
    let id = a.list_tree().unwrap().notes[0].id.clone();
    a.update_note(&id, Some("from a"), None).unwrap();
    let r = sync_folder(&mut a, &cloud).unwrap();
    assert!(r.pushed.contains(&id));
    sync_folder(&mut b, &cloud).unwrap();
    assert_eq!(b.get_note(&id).unwrap().body, "from a");
}

#[test]
fn a_file_removed_from_the_sync_folder_is_written_again() {
    let (_d, mut a, _b, cloud) = two();
    age(&cloud, 60);
    sync_folder(&mut a, &cloud).unwrap();
    sync_folder(&mut a, &cloud).unwrap();
    let id = a.list_tree().unwrap().notes[0].id.clone();
    std::fs::remove_file(cloud.join("objects").join(format!("{id}.can"))).unwrap();
    let r = sync_folder(&mut a, &cloud).unwrap();
    assert!(r.pushed.contains(&id));
}

#[test]
fn a_tampered_file_that_keeps_its_size_and_time_is_found_by_the_full_check() {
    let (_d, mut a, _b, cloud) = two();
    age(&cloud, 60);
    sync_folder(&mut a, &cloud).unwrap();
    sync_folder(&mut a, &cloud).unwrap();
    let id = a.list_tree().unwrap().notes[0].id.clone();
    let p = cloud.join("objects").join(format!("{id}.can"));
    let t = std::fs::metadata(&p).unwrap().modified().unwrap();
    let mut bytes = std::fs::read(&p).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    std::fs::write(&p, &bytes).unwrap();
    std::fs::File::options()
        .write(true)
        .open(&p)
        .unwrap()
        .set_modified(t)
        .unwrap();
    // not read, so not trusted either: the local note is untouched
    let r = sync_folder(&mut a, &cloud).unwrap();
    assert!(r.errors.is_empty() && r.pulled.is_empty());
    assert_eq!(a.get_note(&id).unwrap().body, "text");
    a.force_full_sync_check();
    let r = sync_folder(&mut a, &cloud).unwrap();
    assert_eq!(r.errors, vec![format!("{id}.can")], "{r:?}");
    assert_eq!(a.get_note(&id).unwrap().body, "text");
}

#[test]
fn another_sync_folder_starts_with_a_full_read() {
    let (d, mut a, _b, cloud) = two();
    age(&cloud, 60);
    sync_folder(&mut a, &cloud).unwrap();
    let other = d.path().join("cloud2");
    sync_folder(&mut a, &other).unwrap();
    age(&other, 60);
    let r = sync_folder(&mut a, &cloud).unwrap();
    assert_eq!(r.unchanged, 0, "the cache of the other folder was used");
}

#[test]
fn the_cache_survives_lock_and_unlock() {
    let (d, mut a, _b, cloud) = two();
    age(&cloud, 60);
    sync_folder(&mut a, &cloud).unwrap();
    drop(a);
    let mut a = Vault::unlock(&d.path().join("a"), Some(pw()), None).unwrap();
    assert_eq!(sync_folder(&mut a, &cloud).unwrap().unchanged, 20);
}

#[test]
fn a_bundle_sync_leaves_the_folder_cache_alone() {
    let (d, mut a, _b, cloud) = two();
    age(&cloud, 60);
    sync_folder(&mut a, &cloud).unwrap();
    let bundle = d.path().join("vault.canb");
    sync_bundle(&mut a, &bundle).unwrap();
    sync_bundle(&mut a, &bundle).unwrap();
    assert_eq!(sync_folder(&mut a, &cloud).unwrap().unchanged, 20);
}
