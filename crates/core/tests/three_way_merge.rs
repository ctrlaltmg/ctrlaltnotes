// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! Two devices edit the same note: edits in different places are combined; edits in the same
//! place still keep both versions (conflict copy). The text both last agreed on is kept per
//! device in `bases/`, sealed, never synced, and only used if it matches the sealed state.
mod common;
use common::*;
use ctrlaltnotes_core::{sync_folder, Vault};
use std::path::PathBuf;
use tempfile::tempdir;

const BODY: &str = "# Plan\n\nfirst line\nsecond line\nthird line\nfourth line\nfifth line\n";

fn two() -> (tempfile::TempDir, Vault, Vault, PathBuf, String) {
    let d = tempdir().unwrap();
    let cloud = d.path().join("cloud");
    let (mut a, _) = new_vault(&d.path().join("a"));
    let id = a.create_note("Plan", BODY, None).unwrap();
    sync_folder(&mut a, &cloud).unwrap();
    let mut b = Vault::join(&d.path().join("b"), &cloud, pw()).unwrap();
    sync_folder(&mut b, &cloud).unwrap();
    sync_folder(&mut a, &cloud).unwrap();
    (d, a, b, cloud, id)
}

fn notes(v: &Vault) -> usize {
    v.list_tree().unwrap().notes.len()
}

#[test]
fn edits_in_different_places_are_combined_on_both_devices() {
    let (_d, mut a, mut b, cloud, id) = two();
    a.update_note(
        &id,
        Some(&BODY.replace("first line", "first line, edited on A")),
        None,
    )
    .unwrap();
    b.update_note(
        &id,
        Some(&BODY.replace("fifth line", "fifth line, edited on B")),
        None,
    )
    .unwrap();
    sync_folder(&mut a, &cloud).unwrap();
    let rep = sync_folder(&mut b, &cloud).unwrap();
    assert_eq!(rep.merged, vec![id.clone()], "{rep:?}");
    assert!(rep.conflicts.is_empty(), "no conflict copy: {rep:?}");
    sync_folder(&mut a, &cloud).unwrap();
    let want = BODY
        .replace("first line", "first line, edited on A")
        .replace("fifth line", "fifth line, edited on B");
    assert_eq!(a.get_note(&id).unwrap().body, want);
    assert_eq!(b.get_note(&id).unwrap().body, want);
    assert_eq!((notes(&a), notes(&b)), (1, 1));
}

#[test]
fn title_on_one_device_and_text_on_the_other_are_combined() {
    let (_d, mut a, mut b, cloud, id) = two();
    a.update_note(&id, None, Some("Plan for June")).unwrap();
    b.update_note(&id, Some(&format!("{BODY}sixth line\n")), None)
        .unwrap();
    sync_folder(&mut a, &cloud).unwrap();
    let rep = sync_folder(&mut b, &cloud).unwrap();
    assert!(rep.conflicts.is_empty(), "{rep:?}");
    sync_folder(&mut a, &cloud).unwrap();
    for v in [&a, &b] {
        let n = v.get_note(&id).unwrap();
        assert_eq!(n.title, "Plan for June");
        assert!(n.body.ends_with("sixth line\n"));
    }
}

#[test]
fn edits_of_the_same_line_still_keep_both_versions() {
    let (_d, mut a, mut b, cloud, id) = two();
    a.update_note(&id, Some(&BODY.replace("third line", "third: A")), None)
        .unwrap();
    b.update_note(&id, Some(&BODY.replace("third line", "third: B")), None)
        .unwrap();
    sync_folder(&mut a, &cloud).unwrap();
    let rep = sync_folder(&mut b, &cloud).unwrap();
    assert!(rep.merged.is_empty());
    assert_eq!(rep.conflicts.len(), 1, "{rep:?}");
    sync_folder(&mut a, &cloud).unwrap();
    let bodies: Vec<String> = a
        .list_tree()
        .unwrap()
        .notes
        .iter()
        .map(|n| a.get_note(&n.id).unwrap().body)
        .collect();
    assert!(bodies.iter().any(|b| b.contains("third: A")));
    assert!(bodies.iter().any(|b| b.contains("third: B")));
}

#[test]
fn bases_stay_on_the_device_and_are_sealed() {
    let (d, _a, _b, cloud, id) = two();
    let base = d.path().join("b").join("bases").join(format!("{id}.can"));
    let raw = std::fs::read(&base).unwrap();
    assert!(
        !String::from_utf8_lossy(&raw).contains("second line"),
        "sealed"
    );
    assert!(!cloud.join("bases").exists(), "never in the sync folder");
}

#[test]
fn a_base_that_does_not_match_the_sealed_state_is_not_used() {
    let (d, mut a, mut b, cloud, id) = two();
    // B's base is replaced by the base of another note (a valid sealed file, wrong text)
    let other = b
        .create_note("Other", "completely\ndifferent\n", None)
        .unwrap();
    sync_folder(&mut b, &cloud).unwrap();
    let bases = d.path().join("b").join("bases");
    std::fs::copy(
        bases.join(format!("{other}.can")),
        bases.join(format!("{id}.can")),
    )
    .unwrap();
    a.update_note(&id, Some(&BODY.replace("first line", "A")), None)
        .unwrap();
    b.update_note(&id, Some(&BODY.replace("fifth line", "B")), None)
        .unwrap();
    sync_folder(&mut a, &cloud).unwrap();
    let rep = sync_folder(&mut b, &cloud).unwrap();
    assert!(rep.merged.is_empty(), "a swapped base must not be trusted");
    assert_eq!(rep.conflicts.len(), 1);
    // an old base of the same note (restored from a backup) is refused the same way
    let (d2, mut a2, mut b2, cloud2, id2) = two();
    let p = d2.path().join("b").join("bases").join(format!("{id2}.can"));
    let old = std::fs::read(&p).unwrap();
    a2.update_note(&id2, Some("agreed\n"), None).unwrap();
    sync_folder(&mut a2, &cloud2).unwrap();
    sync_folder(&mut b2, &cloud2).unwrap();
    std::fs::write(&p, old).unwrap();
    a2.update_note(&id2, Some("agreed\nA\n"), None).unwrap();
    b2.update_note(&id2, Some("B\nagreed\n"), None).unwrap();
    sync_folder(&mut a2, &cloud2).unwrap();
    let rep = sync_folder(&mut b2, &cloud2).unwrap();
    assert!(rep.merged.is_empty() && rep.conflicts.len() == 1, "{rep:?}");
}

#[test]
fn locked_notes_are_never_merged_and_keep_no_base() {
    let (d, mut a, mut b, cloud, id) = two();
    a.lock_note(&id, "note password for this test").unwrap();
    sync_folder(&mut a, &cloud).unwrap();
    sync_folder(&mut b, &cloud).unwrap();
    for dev in ["a", "b"] {
        assert!(
            !d.path()
                .join(dev)
                .join("bases")
                .join(format!("{id}.can"))
                .exists(),
            "{dev}: a locked note's text must not sit in a base file"
        );
    }
}

#[test]
fn replacing_the_key_drops_the_bases_and_the_next_sync_writes_new_ones() {
    let (d, mut a, _b, cloud, id) = two();
    let bases = d.path().join("a").join("bases");
    assert!(bases.join(format!("{id}.can")).exists());
    a.rotate_master_key(pw(), None).unwrap();
    assert!(!bases.exists());
    sync_folder(&mut a, &cloud).unwrap();
    assert!(bases.join(format!("{id}.can")).exists());
}
