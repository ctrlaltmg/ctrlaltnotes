// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! Pin / favourite / archive, trash, note history, attachments, note lock, tags, links,
//! graph and import: behaviour and the privacy properties each one promises.
mod common;
use common::*;
use ctrlaltnotes_core::{sync_folder, Vault};
use tempfile::tempdir;

const NOTE_PW: &str = "a separate note passphrase 42";

fn vault() -> (tempfile::TempDir, Vault) {
    let d = tempdir().unwrap();
    let (v, _) = new_vault(&d.path().join("v"));
    (d, v)
}

/// Every object file decrypted is never needed here: we check the raw bytes on disk.
fn disk_contains(dir: &std::path::Path, needle: &[u8]) -> bool {
    objects(dir)
        .iter()
        .chain(std::iter::once(&dir.join("vault.json")))
        .any(|p| {
            std::fs::read(p)
                .unwrap()
                .windows(needle.len())
                .any(|w| w == needle)
        })
}

// ------------------------------------------------------------------ flags
#[test]
fn pinned_first_favourites_listed_archive_hidden_but_searchable() {
    let (_d, mut v) = vault();
    let a = v.create_note("Alpha", "x", None).unwrap();
    let z = v.create_note("Zulu", "x", None).unwrap();
    let m = v.create_note("Mike", "findme", None).unwrap();
    v.set_note_flags(&z, Some(true), Some(true), None).unwrap();
    v.set_note_flags(&m, None, None, Some(true)).unwrap();
    let t = v.list_tree().unwrap();
    let ids: Vec<&str> = t.notes.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(
        ids,
        vec![z.as_str(), a.as_str()],
        "pinned first, archived hidden"
    );
    assert_eq!(t.favorites.len(), 1);
    assert_eq!(t.favorites[0].id, z);
    assert_eq!(v.list_archive().unwrap()[0].id, m);
    let hit = &v.search("findme").unwrap()[0];
    assert!(hit.archived && hit.id == m);
}

#[test]
fn flags_survive_reopen_and_sync() {
    let d = tempdir().unwrap();
    let cloud = d.path().join("cloud");
    let (mut a, _) = new_vault(&d.path().join("a"));
    let n = a.create_note("N", "body", None).unwrap();
    a.set_note_flags(&n, Some(true), Some(true), Some(false))
        .unwrap();
    sync_folder(&mut a, &cloud).unwrap();
    let mut b = Vault::join(&d.path().join("b"), &cloud, pw()).unwrap();
    sync_folder(&mut b, &cloud).unwrap();
    let got = b.get_note(&n).unwrap();
    assert!(got.pinned && got.favorite && !got.archived);
    drop(a);
    let a = Vault::unlock(&d.path().join("a"), Some(pw()), None).unwrap();
    assert!(a.get_note(&n).unwrap().pinned);
}

#[test]
fn old_style_notes_stay_byte_identical_in_format() {
    // a note with no new flags must not gain any new keys (older app versions read it)
    let (d, mut v) = vault();
    let n = v.create_note("Plain", "text", None).unwrap();
    let o = v.objects().get(&n).unwrap().to_value();
    let keys: Vec<&String> = o.as_object().unwrap().keys().collect();
    for k in [
        "pinned", "favorite", "archived", "trashed", "locked", "mime",
    ] {
        assert!(!keys.iter().any(|x| *x == k), "unexpected key {k}");
    }
    drop((d, v));
}

// ------------------------------------------------------------------ trash
#[test]
fn trash_keeps_content_restores_and_deletes_for_good() {
    let (d, mut v) = vault();
    let f = v.create_folder("Projects", None).unwrap();
    let n = v.create_note("Inside", "secret plan", Some(&f)).unwrap();
    v.trash(&f).unwrap();
    assert!(v.list_tree().unwrap().folders.is_empty());
    assert!(
        v.search("secret").unwrap().is_empty(),
        "trash is not searched"
    );
    let trash = v.list_trash().unwrap();
    assert_eq!(trash.len(), 1, "the note is shown through its folder");
    assert_eq!(trash[0].id, f);
    assert!(v.get_note(&n).unwrap().trashed, "readable for a preview");
    assert!(
        v.update_note(&n, Some("edit"), None).is_err(),
        "not editable in the trash"
    );
    v.restore(&f).unwrap();
    let t = v.list_tree().unwrap();
    assert_eq!(t.folders[0].notes[0].id, n);
    assert_eq!(v.get_note(&n).unwrap().body, "secret plan");
    v.trash(&n).unwrap();
    v.delete_forever(&n).unwrap();
    assert!(v.get_note(&n).is_err());
    assert!(v.list_trash().unwrap().is_empty());
    drop(v);
    assert!(!disk_contains(&d.path().join("v"), b"secret plan"));
}

#[test]
fn restoring_into_a_trashed_folder_goes_to_the_top() {
    let (_d, mut v) = vault();
    let f = v.create_folder("F", None).unwrap();
    let n = v.create_note("N", "", Some(&f)).unwrap();
    v.trash(&n).unwrap();
    v.trash(&f).unwrap();
    assert_eq!(
        v.list_trash().unwrap().len(),
        2,
        "trashed separately = listed separately"
    );
    v.restore(&n).unwrap();
    assert_eq!(v.list_tree().unwrap().notes[0].id, n);
}

#[test]
fn trash_empties_itself_after_30_days() {
    let (_d, mut v) = vault();
    let old = v.create_note("Old", "", None).unwrap();
    let new = v.create_note("New", "", None).unwrap();
    v.trash(&old).unwrap();
    v.age_for_test(31 * 24 * 3600 * 1000);
    v.trash(&new).unwrap();
    assert_eq!(
        v.purge_trash(ctrlaltnotes_core::vault::now_ms()).unwrap(),
        1
    );
    let left: Vec<String> = v.list_trash().unwrap().into_iter().map(|e| e.id).collect();
    assert_eq!(left, vec![new]);
    assert_eq!(v.empty_trash().unwrap(), 1);
}

// ------------------------------------------------------------------ history
#[test]
fn history_keeps_versions_at_most_every_ten_minutes_and_restores() {
    let (_d, mut v) = vault();
    let n = v.create_note("N", "first", None).unwrap();
    v.update_note(&n, Some("second"), None).unwrap();
    v.update_note(&n, Some("third"), None).unwrap();
    let r = v.list_revisions(&n).unwrap();
    assert_eq!(r.len(), 1, "one version per 10 minutes");
    assert_eq!(v.get_revision(&r[0].id).unwrap().1, "first");
    v.age_for_test(11 * 60 * 1000);
    v.update_note(&n, Some("fourth"), None).unwrap();
    let r = v.list_revisions(&n).unwrap();
    assert_eq!(r.len(), 2);
    assert_eq!(v.get_revision(&r[0].id).unwrap().1, "third");
    // restoring keeps the current text as a version too
    v.restore_revision(&r[1].id).unwrap();
    assert_eq!(v.get_note(&n).unwrap().body, "first");
    assert_eq!(
        v.get_revision(&v.list_revisions(&n).unwrap()[0].id)
            .unwrap()
            .1,
        "fourth"
    );
}

#[test]
fn history_is_capped_and_deleted_with_the_note() {
    let (d, mut v) = vault();
    let n = v.create_note("N", "v0", None).unwrap();
    for i in 1..=40 {
        v.age_for_test(11 * 60 * 1000);
        v.update_note(&n, Some(&format!("v{i}")), None).unwrap();
    }
    assert_eq!(v.list_revisions(&n).unwrap().len(), 30);
    v.delete(&n).unwrap();
    assert!(v.list_revisions(&n).unwrap().is_empty());
    drop(v);
    assert!(!disk_contains(&d.path().join("v"), b"v39"));
}

#[test]
fn history_syncs_to_other_devices() {
    let d = tempdir().unwrap();
    let cloud = d.path().join("cloud");
    let (mut a, _) = new_vault(&d.path().join("a"));
    let n = a.create_note("N", "old words", None).unwrap();
    a.update_note(&n, Some("new words"), None).unwrap();
    sync_folder(&mut a, &cloud).unwrap();
    let mut b = Vault::join(&d.path().join("b"), &cloud, pw()).unwrap();
    sync_folder(&mut b, &cloud).unwrap();
    let r = b.list_revisions(&n).unwrap();
    assert_eq!(b.get_revision(&r[0].id).unwrap().1, "old words");
    assert!(
        b.list_tree().unwrap().notes.len() == 1,
        "versions never show up as notes"
    );
}

// ------------------------------------------------------------------ attachments
/// A tiny JPEG with an EXIF block containing a fake GPS tag, and a COM comment.
fn jpeg_with_exif() -> Vec<u8> {
    let mut j = vec![0xFF, 0xD8];
    let exif = b"Exif\0\0GPSLatitude=51.5;GPSLongitude=-0.12";
    j.extend_from_slice(&[0xFF, 0xE1]);
    j.extend_from_slice(&((exif.len() + 2) as u16).to_be_bytes());
    j.extend_from_slice(exif);
    let com = b"shot on my phone";
    j.extend_from_slice(&[0xFF, 0xFE]);
    j.extend_from_slice(&((com.len() + 2) as u16).to_be_bytes());
    j.extend_from_slice(com);
    j.extend_from_slice(&[0xFF, 0xDB, 0x00, 0x04, 0x01, 0x02]); // DQT (kept)
    j.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x02, 0x11, 0x22, 0x33, 0xFF, 0xD9]);
    j
}

fn png_with_text() -> Vec<u8> {
    let mut p = b"\x89PNG\r\n\x1a\n".to_vec();
    let chunk = |typ: &[u8], data: &[u8]| {
        let mut c = (data.len() as u32).to_be_bytes().to_vec();
        c.extend_from_slice(typ);
        c.extend_from_slice(data);
        c.extend_from_slice(&[0, 0, 0, 0]); // CRC not checked by the cleaner
        c
    };
    p.extend(chunk(b"IHDR", &[0; 13]));
    p.extend(chunk(b"tEXt", b"Location\0Home address"));
    p.extend(chunk(b"eXIf", b"GPS"));
    p.extend(chunk(b"IDAT", b"pixels"));
    p.extend(chunk(b"IEND", b""));
    p
}

#[test]
fn photo_location_is_removed_before_storing() {
    let (d, mut v) = vault();
    let n = v.create_note("Trip", "", None).unwrap();
    let a = v
        .add_attachment(&n, "photo.png", &jpeg_with_exif())
        .unwrap();
    assert_eq!(
        a.mime, "image/jpeg",
        "type comes from the bytes, not the name"
    );
    let (_, mime, data) = v.get_attachment(&a.id).unwrap();
    assert_eq!(mime, "image/jpeg");
    let s = String::from_utf8_lossy(&data);
    assert!(
        !s.contains("GPS") && !s.contains("phone"),
        "metadata left: {s}"
    );
    assert!(
        data.ends_with(&[0x11, 0x22, 0x33, 0xFF, 0xD9]),
        "image data untouched"
    );
    assert!(data.windows(2).any(|w| w == [0xFF, 0xDB]), "tables kept");

    let p = v.add_attachment(&n, "map", &png_with_text()).unwrap();
    let (_, _, data) = v.get_attachment(&p.id).unwrap();
    let s = String::from_utf8_lossy(&data);
    assert!(!s.contains("Home address") && !s.contains("eXIf") && s.contains("IDAT"));
    drop(v);
    assert!(
        !disk_contains(&d.path().join("v"), b"photo.png"),
        "names are encrypted"
    );
}

#[test]
fn damaged_or_oversized_files_are_refused() {
    let (_d, mut v) = vault();
    let n = v.create_note("N", "", None).unwrap();
    let mut broken = jpeg_with_exif();
    broken.truncate(8);
    assert!(v.add_attachment(&n, "x.jpg", &broken).is_err());
    assert!(v
        .add_attachment(&n, "big.bin", &vec![7u8; 4 * 1024 * 1024 + 1])
        .is_err());
    assert!(v.add_attachment(&n, "empty", b"").is_err());
    let f = v.add_attachment(&n, "doc.bin", b"plain bytes").unwrap();
    assert_eq!(f.mime, "application/octet-stream");
    assert_eq!(v.get_attachment(&f.id).unwrap().2, b"plain bytes");
}

#[test]
fn attachments_sync_and_go_with_their_note() {
    let d = tempdir().unwrap();
    let cloud = d.path().join("cloud");
    let (mut a, _) = new_vault(&d.path().join("a"));
    let n = a.create_note("N", "", None).unwrap();
    let att = a.add_attachment(&n, "pic", &png_with_text()).unwrap();
    sync_folder(&mut a, &cloud).unwrap();
    let mut b = Vault::join(&d.path().join("b"), &cloud, pw()).unwrap();
    sync_folder(&mut b, &cloud).unwrap();
    assert_eq!(b.list_attachments(&n).unwrap().len(), 1);
    assert_eq!(b.list_tree().unwrap().notes.len(), 1);
    b.delete(&n).unwrap();
    assert!(b.get_attachment(&att.id).is_err());
}

// ------------------------------------------------------------------ note lock
#[test]
fn a_locked_note_is_unreadable_until_its_password_is_given() {
    let (d, mut v) = vault();
    let n = v.create_note("Diary", "my deepest secret", None).unwrap();
    v.update_note(&n, Some("my deepest secret, edited"), None)
        .unwrap(); // makes a version
    assert!(!v.list_revisions(&n).unwrap().is_empty());
    assert!(
        v.lock_note(&n, "short").is_err(),
        "the password policy applies"
    );
    v.lock_note(&n, NOTE_PW).unwrap();
    assert!(
        v.list_revisions(&n).unwrap().is_empty(),
        "plaintext versions are deleted"
    );
    let got = v.get_note(&n).unwrap();
    assert!(got.locked && !got.open && got.body.is_empty());
    assert!(v.search("deepest").unwrap().is_empty());
    assert!(v.update_note(&n, Some("overwrite"), None).is_err());
    assert!(v
        .open_locked_note(&n, "wrong password entirely 1")
        .unwrap_err()
        .is_auth());
    v.open_locked_note(&n, NOTE_PW).unwrap();
    assert_eq!(v.get_note(&n).unwrap().body, "my deepest secret, edited");
    v.update_note(&n, Some("changed while open"), None).unwrap();
    assert!(
        v.list_revisions(&n).unwrap().is_empty(),
        "no versions of locked notes"
    );
    v.close_locked_note(&n);
    assert!(v.get_note(&n).unwrap().body.is_empty());
    drop(v);
    let dir = d.path().join("v");
    assert!(!disk_contains(&dir, b"secret") && !disk_contains(&dir, b"changed while"));
    // the vault password alone is not enough
    let mut v = Vault::unlock(&dir, Some(pw()), None).unwrap();
    assert!(v.get_note(&n).unwrap().body.is_empty());
    let exported = v.export_entries(None).unwrap();
    let text = String::from_utf8_lossy(&exported.iter().find(|e| e.0.ends_with(".md")).unwrap().1)
        .to_string();
    assert!(
        text.contains("locked") && !text.contains("changed"),
        "export never has the text"
    );
    v.unlock_note_permanently(&n, NOTE_PW).unwrap();
    assert_eq!(v.get_note(&n).unwrap().body, "changed while open");
}

#[test]
fn locking_the_vault_closes_locked_notes_and_attachments_block_a_lock() {
    let (_d, mut v) = vault();
    let n = v.create_note("N", "text", None).unwrap();
    v.lock_note(&n, NOTE_PW).unwrap();
    v.open_locked_note(&n, NOTE_PW).unwrap();
    v.lock();
    assert!(v.get_note(&n).is_err());
    let (_d2, mut w) = vault();
    let m = w.create_note("M", "", None).unwrap();
    w.add_attachment(&m, "f", b"data").unwrap();
    assert!(
        w.lock_note(&m, NOTE_PW).is_err(),
        "attachments cannot be locked"
    );
}

#[test]
fn locked_notes_stay_locked_in_sync_and_conflict_copies() {
    let d = tempdir().unwrap();
    let cloud = d.path().join("cloud");
    let (mut a, _) = new_vault(&d.path().join("a"));
    let n = a.create_note("N", "base", None).unwrap();
    a.lock_note(&n, NOTE_PW).unwrap();
    sync_folder(&mut a, &cloud).unwrap();
    let mut b = Vault::join(&d.path().join("b"), &cloud, pw()).unwrap();
    sync_folder(&mut b, &cloud).unwrap();
    a.open_locked_note(&n, NOTE_PW).unwrap();
    b.open_locked_note(&n, NOTE_PW).unwrap();
    a.update_note(&n, Some("from a"), None).unwrap();
    b.update_note(&n, Some("from b"), None).unwrap();
    sync_folder(&mut a, &cloud).unwrap();
    let r = sync_folder(&mut b, &cloud).unwrap();
    assert_eq!(r.conflicts.len(), 1);
    let copy = &r.conflicts[0];
    let c = b.get_note(copy).unwrap();
    assert!(c.locked && c.body.is_empty(), "the copy is locked too");
    b.open_locked_note(copy, NOTE_PW).unwrap();
    let bodies = [b.get_note(&n).unwrap().body, b.get_note(copy).unwrap().body];
    assert!(bodies.contains(&"from a".to_string()) && bodies.contains(&"from b".to_string()));
}

#[test]
fn a_pin_on_one_device_and_an_edit_on_another_make_no_conflict_copy() {
    let d = tempdir().unwrap();
    let cloud = d.path().join("cloud");
    let (mut a, _) = new_vault(&d.path().join("a"));
    let n = a.create_note("N", "base", None).unwrap();
    sync_folder(&mut a, &cloud).unwrap();
    let mut b = Vault::join(&d.path().join("b"), &cloud, pw()).unwrap();
    sync_folder(&mut b, &cloud).unwrap();
    // the pin happens AFTER the edit, so the pinned side has the newer clock
    b.update_note(&n, Some("edited"), None).unwrap();
    a.set_note_flags(&n, Some(true), None, None).unwrap();
    sync_folder(&mut a, &cloud).unwrap();
    let r = sync_folder(&mut b, &cloud).unwrap();
    assert!(r.conflicts.is_empty());
    sync_folder(&mut a, &cloud).unwrap();
    for v in [&a, &b] {
        let got = v.get_note(&n).unwrap();
        assert_eq!(got.body, "edited", "the edit is never lost");
        assert!(got.pinned, "and the pin is kept");
        assert_eq!(v.list_tree().unwrap().notes.len(), 1);
    }
}

#[test]
fn a_move_on_one_device_and_an_edit_on_another_are_both_kept() {
    let d = tempdir().unwrap();
    let cloud = d.path().join("cloud");
    let (mut a, _) = new_vault(&d.path().join("a"));
    let f = a.create_folder("F", None).unwrap();
    let n = a.create_note("N", "base", None).unwrap();
    sync_folder(&mut a, &cloud).unwrap();
    let mut b = Vault::join(&d.path().join("b"), &cloud, pw()).unwrap();
    sync_folder(&mut b, &cloud).unwrap();
    a.update_note(&n, Some("edited on a"), None).unwrap();
    b.move_item(&n, Some(&f)).unwrap();
    b.trash(&f).unwrap();
    b.restore(&f).unwrap();
    sync_folder(&mut b, &cloud).unwrap();
    let r = sync_folder(&mut a, &cloud).unwrap();
    assert!(r.conflicts.is_empty());
    sync_folder(&mut b, &cloud).unwrap();
    for v in [&a, &b] {
        let got = v.get_note(&n).unwrap();
        assert_eq!(
            (got.body.as_str(), got.parent.as_deref()),
            ("edited on a", Some(f.as_str()))
        );
    }
}

#[test]
fn two_edits_of_the_text_still_keep_both_versions() {
    let d = tempdir().unwrap();
    let cloud = d.path().join("cloud");
    let (mut a, _) = new_vault(&d.path().join("a"));
    let n = a.create_note("N", "base", None).unwrap();
    sync_folder(&mut a, &cloud).unwrap();
    let mut b = Vault::join(&d.path().join("b"), &cloud, pw()).unwrap();
    sync_folder(&mut b, &cloud).unwrap();
    a.update_note(&n, Some("from a"), None).unwrap();
    a.set_note_flags(&n, None, Some(true), None).unwrap();
    b.update_note(&n, Some("from b"), None).unwrap();
    sync_folder(&mut a, &cloud).unwrap();
    let r = sync_folder(&mut b, &cloud).unwrap();
    assert_eq!(r.conflicts.len(), 1);
    assert!(
        b.get_note(&n).unwrap().favorite,
        "the flag from a survives too"
    );
}

// ------------------------------------------------------------------ tags, links, graph
#[test]
fn tags_links_backlinks_and_graph() {
    let (_d, mut v) = vault();
    let a = v
        .create_note(
            "Alpha",
            "Start #work #Ideas\nsee [[Beta]] and [[gamma|G]]",
            None,
        )
        .unwrap();
    let b = v
        .create_note("Beta", "#work/meetings back to [[alpha]]", None)
        .unwrap();
    let g = v
        .create_note("Gamma", "`#notatag` [[Missing]]", None)
        .unwrap();
    let s = v.create_note("Secret", "#private [[Alpha]]", None).unwrap();
    v.lock_note(&s, NOTE_PW).unwrap();
    let tags = v.tags().unwrap();
    let names: Vec<&str> = tags.iter().map(|t| t.0.as_str()).collect();
    assert_eq!(names, vec!["Ideas", "work", "work/meetings"]);
    assert!(
        !names.contains(&"private"),
        "locked notes are never indexed"
    );
    let work: Vec<String> = v
        .notes_with_tag("work")
        .unwrap()
        .into_iter()
        .map(|n| n.id)
        .collect();
    assert_eq!(
        work,
        vec![a.clone(), b.clone()],
        "a parent tag includes its children"
    );
    assert_eq!(v.resolve_link("ALPHA").unwrap(), Some(a.clone()));
    assert_eq!(v.resolve_link("Missing").unwrap(), None);
    let back: Vec<String> = v.backlinks(&a).unwrap().into_iter().map(|n| n.id).collect();
    assert_eq!(
        back,
        vec![b.clone()],
        "the locked note's link is not counted"
    );
    let gr = v.graph().unwrap();
    assert_eq!(gr.nodes.len(), 4);
    assert_eq!(gr.edges.len(), 3);
    assert!(gr.edges.contains(&(a.clone(), g.clone())));
    let alpha = gr.nodes.iter().find(|n| n.0 == a).unwrap();
    assert_eq!(alpha.2, 3);
}

// ------------------------------------------------------------------ import
#[test]
fn import_keeps_folders_titles_and_tags_from_other_apps() {
    let (_d, mut v) = vault();
    let simplenote = r#"{"activeNotes":[{"content":"Shopping\nmilk","tags":["home"]}],"trashedNotes":[{"content":"gone"}]}"#;
    let standard = r#"{"items":[{"content_type":"Note","content":{"title":"SN","text":"from SN"}},{"content_type":"Tag","content":{"title":"t"}},{"content_type":"Note","deleted":true}]}"#;
    let keep = r#"{"title":"Keep","textContent":"","listContent":[{"text":"eggs","isChecked":true}],"labels":[{"name":"food"}]}"#;
    let files = vec![
        (
            "Vault/Work/plan.md".to_string(),
            "---\ntitle: The plan\ntags: [q1]\n---\nDo it".to_string(),
        ),
        ("Vault/Work/Sub/deep.md".to_string(), "deep".to_string()),
        (
            "Bear/Note.textbundle/text.md".to_string(),
            "bundle".to_string(),
        ),
        ("notes.json".to_string(), simplenote.to_string()),
        ("backup.txt".to_string(), standard.to_string()),
        ("Keep/keep.json".to_string(), keep.to_string()),
        ("photo.jpg".to_string(), "not text".to_string()),
    ];
    let r = v.import_files("Imported", None, &files).unwrap();
    assert_eq!(r.notes, 6);
    assert_eq!(r.skipped, 1);
    let t = v.list_tree().unwrap();
    assert_eq!(t.folders.len(), 1);
    let root = &t.folders[0];
    assert_eq!(root.name, "Imported");
    let titles = |hits: Vec<ctrlaltnotes_core::NoteEntry>| {
        hits.into_iter().map(|n| n.title).collect::<Vec<_>>()
    };
    assert_eq!(titles(v.search("Do it").unwrap()), vec!["The plan"]);
    assert_eq!(titles(v.notes_with_tag("q1").unwrap()), vec!["The plan"]);
    assert_eq!(titles(v.notes_with_tag("home").unwrap()), vec!["Shopping"]);
    assert_eq!(titles(v.notes_with_tag("food").unwrap()), vec!["Keep"]);
    assert_eq!(titles(v.search("bundle").unwrap()), vec!["Note"]);
    assert!(
        v.search("gone").unwrap().is_empty(),
        "trashed notes are not imported"
    );
    let keep_id = v.search("eggs").unwrap()[0].id.clone();
    assert!(v.get_note(&keep_id).unwrap().body.contains("- [x] eggs"));
}

#[test]
fn an_import_with_nothing_usable_creates_nothing() {
    let (_d, mut v) = vault();
    let r = v
        .import_files("Imported", None, &[("x.png".into(), "".into())])
        .unwrap();
    assert_eq!((r.notes, r.folders, r.skipped), (0, 0, 1));
    assert!(v.list_tree().unwrap().folders.is_empty());
}

#[test]
fn an_import_in_batches_fills_one_folder_without_duplicates() {
    let (_d, mut v) = vault();
    let r1 = v
        .import_files("Imported", None, &[("Work/a.md".into(), "a".into())])
        .unwrap();
    let root = r1.folder_id.unwrap();
    let r2 = v
        .import_files("ignored", Some(&root), &[("Work/b.md".into(), "b".into())])
        .unwrap();
    assert_eq!(
        (r1.folders, r2.folders),
        (2, 0),
        "the second batch reuses Imported/Work"
    );
    let t = v.list_tree().unwrap();
    assert_eq!(t.folders.len(), 1);
    assert_eq!(t.folders[0].folders.len(), 1);
    assert_eq!(t.folders[0].folders[0].notes.len(), 2);
    assert!(v
        .import_files("x", Some(&"0".repeat(32)), &[("a.md".into(), "a".into())])
        .is_err());
}

// ------------------------------------------------------------------ export with attachments
#[test]
fn export_takes_attachments_along_and_rewrites_their_links() {
    let (d, mut v) = vault();
    let n = v.create_note("Trip", "", None).unwrap();
    let img = v
        .add_attachment(&n, "my photo.jpg", &jpeg_with_exif())
        .unwrap();
    let doc = v.add_attachment(&n, "notes", b"plain").unwrap();
    v.update_note(
        &n,
        Some(&format!(
            "![me](attachment:{}) [file](attachment:{})",
            img.id, doc.id
        )),
        None,
    )
    .unwrap();
    v.create_note("Trip files", "a note whose name is taken", None)
        .unwrap();

    // web download (zip entries)
    let e = v.export_entries(None).unwrap();
    let names: Vec<&str> = e.iter().map(|x| x.0.as_str()).collect();
    let folder = names
        .iter()
        .find(|n| n.starts_with("Trip files") && n.ends_with('/'))
        .unwrap()
        .to_string();
    assert!(
        names.contains(&format!("{folder}my photo.jpg").as_str()),
        "{names:?}"
    );
    assert!(
        names.contains(&format!("{folder}notes").as_str()),
        "{names:?}"
    );
    let md = String::from_utf8(e.iter().find(|x| x.0 == "Trip.md").unwrap().1.clone()).unwrap();
    let link = folder.trim_end_matches('/').replace(' ', "%20");
    assert_eq!(
        md,
        format!("![me]({link}/my%20photo.jpg) [file]({link}/notes)")
    );
    let photo = &e.iter().find(|x| x.0.ends_with("my photo.jpg")).unwrap().1;
    assert!(
        !String::from_utf8_lossy(photo).contains("GPS"),
        "exported photos are the cleaned copy"
    );

    // desktop export (files on disk)
    let out = d.path().join("out");
    assert_eq!(
        v.export_selected(&out, None).unwrap(),
        2,
        "counts notes, not files"
    );
    let on_disk = out.join(folder.trim_end_matches('/'));
    assert_eq!(std::fs::read(on_disk.join("notes")).unwrap(), b"plain");
    assert!(on_disk.join("my photo.jpg").is_file());
    assert_eq!(std::fs::read_to_string(out.join("Trip.md")).unwrap(), md);
    assert!(
        out.join("Trip files.md").is_file(),
        "the other note keeps its name"
    );
}

#[test]
fn a_second_export_into_the_same_folder_never_overwrites() {
    let (d, mut v) = vault();
    let n = v.create_note("N", "", None).unwrap();
    v.add_attachment(&n, "a.bin", b"one").unwrap();
    let out = d.path().join("out");
    v.export_selected(&out, None).unwrap();
    v.export_selected(&out, None).unwrap();
    assert_eq!(
        std::fs::read(out.join("N files").join("a.bin")).unwrap(),
        b"one"
    );
    assert!(out.join("N (2).md").is_file() && out.join("N (2) files").join("a.bin").is_file());
}

#[test]
fn imported_notes_get_their_images_as_attachments() {
    let (d, mut v) = vault();
    let files = vec![(
        "Vault/Trip.md".to_string(),
        "![beach](img/beach.png \"t\")\n![[map.png|300]]\n[plan](<docs/plan.pdf>)\n[[Other]]"
            .to_string(),
    )];
    let r = v.import_files("Imported", None, &files).unwrap();
    assert_eq!(r.refs.len(), 1);
    let (note, refs) = &r.refs[0];
    let paths: Vec<&str> = refs.iter().map(|x| x.1.as_str()).collect();
    assert_eq!(
        paths,
        vec!["Vault/img/beach.png", "*/map.png", "Vault/docs/plan.pdf"]
    );
    let a = v
        .attach_imported(note, &[refs[0].0.clone()], "beach.png", &png_with_text())
        .unwrap();
    let b = v
        .attach_imported(note, &[refs[1].0.clone()], "map.png", &png_with_text())
        .unwrap();
    let c = v
        .attach_imported(note, &[refs[2].0.clone()], "plan.pdf", b"%PDF-1.7 x")
        .unwrap();
    let body = v.get_note(note).unwrap().body;
    assert_eq!(
        body,
        format!(
            "![beach](attachment:{} \"t\")\n![map.png](attachment:{})\n[plan](attachment:{})\n[[Other]]",
            a.id, b.id, c.id
        )
    );
    assert_eq!(c.mime, "application/pdf");
    let (_, _, img) = v.get_attachment(&a.id).unwrap();
    assert!(
        !String::from_utf8_lossy(&img).contains("Home address"),
        "metadata removed"
    );
    assert!(
        v.list_revisions(note).unwrap().is_empty(),
        "rewriting links makes no version"
    );
    drop(v);
    assert!(!disk_contains(&d.path().join("v"), b"beach"));
}

#[test]
fn two_trash_actions_in_the_same_millisecond_stay_apart() {
    // a fast machine trashes many items within one millisecond; each action is its own entry,
    // and restoring one never brings back another
    let (_d, mut v) = vault();
    let ids: Vec<String> = (0..20)
        .map(|i| v.create_note(&format!("N{i}"), "", None).unwrap())
        .collect();
    for i in &ids {
        v.trash(i).unwrap();
    }
    assert_eq!(v.list_trash().unwrap().len(), 20);
    v.restore(&ids[0]).unwrap();
    assert_eq!(v.list_trash().unwrap().len(), 19);
    assert_eq!(v.list_tree().unwrap().notes.len(), 1);
}
