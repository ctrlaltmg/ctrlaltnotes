// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
// Writes a sample vault with the ctrlaltnotes-core of ONE released version, plus a manifest of
// what it holds. Usage: fixturegen <out-dir> <release-name>
use ctrlaltnotes_core::{Vault, KDF_MIN};
use serde_json::{json, Value};
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let out = Path::new(&a[1]);
    let release = &a[2];
    let pw = format!("fixture vault password for {release}");
    let vault_dir = out.join("vault");
    let (mut v, recovery) = Vault::create(&vault_dir, &pw, Some(KDF_MIN)).expect("create");
    let mut notes: Vec<Value> = Vec::new();

    let folder = v.create_folder("Projects", None).unwrap();
    let sub = v.create_folder("Ideas · 2026", Some(&folder)).unwrap();
    let body1 = "# Welcome\n\nUnicode: café, 日本語, emoji 🎉\n\n- [ ] task\n- [x] done\n\n```chart\na: 1, 2\n```\n";
    let n1 = v
        .create_note("Welcome", "first draft", Some(&folder))
        .unwrap();
    v.update_note(&n1, Some(body1), None).unwrap();
    notes.push(json!({"id": n1, "title": "Welcome", "body": body1, "parent": folder}));
    let n2 = v
        .create_note("Root note", "In no folder. #tag [[Welcome]]", None)
        .unwrap();
    notes.push(json!({"id": n2, "title": "Root note", "body": "In no folder. #tag [[Welcome]]", "parent": null}));
    let n3 = v.create_note("Nested", "deep", Some(&sub)).unwrap();
    notes.push(json!({"id": n3, "title": "Nested", "body": "deep", "parent": sub}));
    let gone = v
        .create_note("Deleted", "should not come back", None)
        .unwrap();
    v.delete(&gone).unwrap();

    #[allow(unused_mut)]
    let mut extra = json!({});
    #[cfg(feature = "v2")]
    {
        v.set_note_flags(&n2, Some(true), Some(true), None).unwrap();
        let png: [u8; 67] = [
            0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
            0x00, 0x1f, 0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0a, 0x49, 0x44, 0x41, 0x54, 0x78,
            0x9c, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00,
            0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
        ];
        let att = v.add_attachment(&n1, "pixel.png", &png).unwrap();
        let locked = v
            .create_note("Locked", "behind a second password", None)
            .unwrap();
        let npw = format!("fixture note password for {release}");
        v.lock_note(&locked, &npw).unwrap();
        let archived = v.create_note("Archived", "kept aside", None).unwrap();
        v.set_note_flags(&archived, None, None, Some(true)).unwrap();
        let trashed = v.create_note("Trashed", "in the trash", None).unwrap();
        v.trash(&trashed).unwrap();
        let revs = v.list_revisions(&n1).unwrap();
        extra = json!({
            "pinned_favorite": n2,
            "attachment": {"id": att.id, "note": n1, "bytes": png.to_vec()},
            "locked": {"id": locked, "title": "Locked", "body": "behind a second password", "password": npw},
            "archived": archived,
            "trashed": trashed,
            "revisions_of_welcome": revs.len(),
        });
    }
    v.lock();
    let manifest = json!({
        "release": release,
        "password": pw,
        "recovery_key": recovery,
        "folders": {"Projects": folder, "Ideas · 2026": sub},
        "notes": notes,
        "deleted": gone,
        "extra": extra,
    });
    std::fs::write(
        out.join("manifest.json"),
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();
}
