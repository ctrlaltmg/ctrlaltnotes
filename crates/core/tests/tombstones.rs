// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! Deletion records ("tombstones") are kept 180 days so every device sees a deletion, then
//! removed here and from the sync folder. A device away longer than that does not bring a
//! deleted note back to life: what it still has unchanged goes to its trash instead.
mod common;
use common::*;
use ctrlaltnotes_core::{sync_folder, Vault, TOMBSTONE_KEEP_MS};
use std::path::{Path, PathBuf};
use tempfile::tempdir;

const DAY: i64 = 24 * 60 * 60 * 1000;

fn two() -> (tempfile::TempDir, Vault, Vault, PathBuf, String) {
    let d = tempdir().unwrap();
    let cloud = d.path().join("cloud");
    let (mut a, _) = new_vault(&d.path().join("a"));
    a.create_note("Keep", "stays", None).unwrap();
    let id = a.create_note("Gone", "to be deleted", None).unwrap();
    sync_folder(&mut a, &cloud).unwrap();
    let mut b = Vault::join(&d.path().join("b"), &cloud, pw()).unwrap();
    sync_folder(&mut b, &cloud).unwrap();
    (d, a, b, cloud, id)
}

fn delete(v: &mut Vault, id: &str) {
    v.trash(id).unwrap();
    v.delete_forever(id).unwrap();
}

fn has(dir: &Path, id: &str) -> bool {
    objects(dir).iter().any(|p| p.file_stem().unwrap() == id)
}

fn titles(v: &Vault) -> Vec<String> {
    let mut t: Vec<String> = v
        .list_tree()
        .unwrap()
        .notes
        .into_iter()
        .map(|n| n.title)
        .collect();
    t.sort();
    t
}

#[test]
fn records_are_kept_for_the_window_then_removed_on_both_sides() {
    let (d, mut a, mut b, cloud, id) = two();
    delete(&mut a, &id);
    sync_folder(&mut a, &cloud).unwrap();
    sync_folder(&mut b, &cloud).unwrap();
    assert!(
        has(&cloud, &id) && has(&d.path().join("b"), &id),
        "the record is kept"
    );
    a.pretend_time_passed_for_sync(TOMBSTONE_KEEP_MS - DAY);
    assert_eq!(sync_folder(&mut a, &cloud).unwrap().purged, 0, "not yet");

    a.pretend_time_passed_for_sync(TOMBSTONE_KEEP_MS + DAY);
    a.force_full_sync_check();
    let rep = sync_folder(&mut a, &cloud).unwrap();
    assert_eq!(rep.purged, 1, "{rep:?}");
    assert!(!has(&cloud, &id) && !has(&d.path().join("a"), &id));
    // the other device drops its own copy of the record and does not push it back
    b.pretend_time_passed_for_sync(TOMBSTONE_KEEP_MS + DAY);
    b.force_full_sync_check();
    let rep = sync_folder(&mut b, &cloud).unwrap();
    assert_eq!(rep.purged, 1, "{rep:?}");
    assert!(rep.pushed.is_empty(), "{rep:?}");
    assert!(!has(&cloud, &id) && !has(&d.path().join("b"), &id));
    assert_eq!(titles(&a), vec!["Keep"]);
    assert_eq!(titles(&b), vec!["Keep"]);
}

#[test]
fn nothing_is_removed_while_a_file_in_the_folder_cannot_be_read() {
    let (_d, mut a, _b, cloud, id) = two();
    delete(&mut a, &id);
    sync_folder(&mut a, &cloud).unwrap();
    std::fs::write(
        cloud
            .join("objects")
            .join("0123456789abcdef0123456789abcdef.can"),
        b"CAN1Nnot a real object, could be a newer copy of anything",
    )
    .unwrap();
    a.pretend_time_passed_for_sync(TOMBSTONE_KEEP_MS + DAY);
    a.force_full_sync_check();
    let rep = sync_folder(&mut a, &cloud).unwrap();
    assert!(!rep.errors.is_empty());
    assert_eq!(rep.purged, 0);
    assert!(has(&cloud, &id), "kept until every file can be read");
}

#[test]
fn a_device_away_longer_than_the_window_puts_what_was_deleted_in_its_trash() {
    let (_d, mut a, mut b, cloud, id) = two();
    delete(&mut a, &id);
    sync_folder(&mut a, &cloud).unwrap();
    a.pretend_time_passed_for_sync(TOMBSTONE_KEEP_MS + DAY);
    a.force_full_sync_check();
    assert_eq!(sync_folder(&mut a, &cloud).unwrap().purged, 1);
    // b never saw the deletion and comes back after the window
    b.pretend_time_passed_for_sync(TOMBSTONE_KEEP_MS + DAY);
    let rep = sync_folder(&mut b, &cloud).unwrap();
    assert_eq!(rep.trashed_missing, vec![id.clone()], "{rep:?}");
    assert_eq!(titles(&b), vec!["Keep"], "not back in the notes");
    assert!(
        b.list_trash().unwrap().iter().any(|e| e.id == id),
        "recoverable from the trash"
    );
    sync_folder(&mut a, &cloud).unwrap();
    assert_eq!(
        titles(&a),
        vec!["Keep"],
        "and not alive on the other device either"
    );
    assert!(a.list_trash().unwrap().iter().any(|e| e.id == id));
}

#[test]
fn an_edit_made_while_away_is_kept_as_a_note() {
    let (_d, mut a, mut b, cloud, id) = two();
    delete(&mut a, &id);
    sync_folder(&mut a, &cloud).unwrap();
    a.pretend_time_passed_for_sync(TOMBSTONE_KEEP_MS + DAY);
    a.force_full_sync_check();
    sync_folder(&mut a, &cloud).unwrap();
    b.update_note(&id, Some("edited while offline"), None)
        .unwrap();
    b.pretend_time_passed_for_sync(TOMBSTONE_KEEP_MS + DAY);
    let rep = sync_folder(&mut b, &cloud).unwrap();
    assert!(
        rep.trashed_missing.is_empty(),
        "an edit beats a deletion: {rep:?}"
    );
    sync_folder(&mut a, &cloud).unwrap();
    assert_eq!(titles(&a), vec!["Gone", "Keep"]);
}

#[test]
fn within_the_window_a_file_the_cloud_lost_is_restored() {
    let (_d, mut a, mut b, cloud, id) = two();
    std::fs::remove_file(cloud.join("objects").join(format!("{id}.can"))).unwrap();
    b.pretend_time_passed_for_sync(TOMBSTONE_KEEP_MS - DAY);
    let rep = sync_folder(&mut b, &cloud).unwrap();
    assert!(
        rep.pushed.contains(&id) && rep.trashed_missing.is_empty(),
        "{rep:?}"
    );
    sync_folder(&mut a, &cloud).unwrap();
    assert_eq!(titles(&a), vec!["Gone", "Keep"]);
}
