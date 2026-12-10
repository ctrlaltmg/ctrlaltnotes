// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! Vaults written by every released version must keep opening, unchanged, with today's code.
//!
//! `tests/fixtures/vaults/<release>/` was written by that release's own `ctrlaltnotes-core`
//! (built from its git tag, see `tests/fixtures/vaults/README.md`). `manifest.json` says what the
//! vault holds and the throwaway passwords it was made with. Never regenerate an existing
//! release's folder: add one for each new release instead.
use ctrlaltnotes_core::Vault;
use serde_json::Value;
use std::path::{Path, PathBuf};
use tempfile::tempdir;

fn fixtures() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/vaults");
    let mut v: Vec<PathBuf> = std::fs::read_dir(root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.join("manifest.json").exists())
        .collect();
    v.sort();
    v
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let t = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &t);
        } else {
            std::fs::copy(e.path(), &t).unwrap();
        }
    }
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str()
        .unwrap_or_else(|| panic!("manifest field {k}"))
}

/// Open a fresh copy of the fixture (the originals stay byte-for-byte as the release wrote them).
fn open(fx: &Path, m: &Value) -> (tempfile::TempDir, PathBuf, Vault) {
    let d = tempdir().unwrap();
    let dir = d.path().join("vault");
    copy_dir(&fx.join("vault"), &dir);
    let v = Vault::unlock(&dir, Some(s(m, "password")), None)
        .unwrap_or_else(|e| panic!("{}: password unlock failed: {e:?}", s(m, "release")));
    (d, dir, v)
}

#[test]
fn every_release_has_a_fixture() {
    let have: Vec<String> = fixtures()
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    for r in ["0.1.0-alpha.1", "0.1.0-alpha.2", "0.1.0-alpha.3"] {
        assert!(have.iter().any(|h| h == r), "missing fixture for {r}");
    }
}

#[test]
fn old_vaults_open_with_password_and_recovery_key() {
    for fx in fixtures() {
        let m: Value =
            serde_json::from_slice(&std::fs::read(fx.join("manifest.json")).unwrap()).unwrap();
        let rel = s(&m, "release");
        let (_d, dir, v) = open(&fx, &m);
        for n in m["notes"].as_array().unwrap() {
            let got = v
                .get_note(s(n, "id"))
                .unwrap_or_else(|e| panic!("{rel}: {e:?}"));
            assert_eq!(got.title, s(n, "title"), "{rel}");
            assert_eq!(got.body, s(n, "body"), "{rel}");
            assert_eq!(got.parent.as_deref(), n["parent"].as_str(), "{rel}");
        }
        assert!(
            v.get_note(s(&m, "deleted")).is_err(),
            "{rel}: a deleted note came back"
        );
        let tree = v.list_tree().unwrap();
        let names: Vec<&str> = tree.folders.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, vec!["Projects"], "{rel}");
        assert_eq!(tree.folders[0].folders[0].name, "Ideas · 2026", "{rel}");
        drop(v);
        let r = Vault::unlock(&dir, None, Some(s(&m, "recovery_key")));
        assert!(r.is_ok(), "{rel}: recovery key no longer opens the vault");
    }
}

#[test]
fn old_vault_features_survive() {
    for fx in fixtures() {
        let m: Value =
            serde_json::from_slice(&std::fs::read(fx.join("manifest.json")).unwrap()).unwrap();
        let x = &m["extra"];
        if x.as_object().is_none_or(|o| o.is_empty()) {
            continue; // 0.1.0-alpha.1 had none of these features
        }
        let rel = s(&m, "release");
        let (_d, _dir, mut v) = open(&fx, &m);
        let pf = v.get_note(s(x, "pinned_favorite")).unwrap();
        assert!(pf.pinned && pf.favorite, "{rel}: flags lost");
        let a = &x["attachment"];
        let (_, mime, bytes) = v.get_attachment(s(a, "id")).unwrap();
        assert_eq!(mime, "image/png", "{rel}");
        let want: Vec<u8> = a["bytes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b.as_u64().unwrap() as u8)
            .collect();
        assert_eq!(bytes, want, "{rel}: attachment bytes changed");
        let welcome = s(a, "note");
        assert_eq!(
            v.list_revisions(welcome).unwrap().len() as u64,
            x["revisions_of_welcome"].as_u64().unwrap(),
            "{rel}: saved versions lost"
        );
        let l = &x["locked"];
        let ln = v.get_note(s(l, "id")).unwrap();
        assert!(
            ln.locked && ln.body.is_empty(),
            "{rel}: locked note readable without its password"
        );
        v.open_locked_note(s(l, "id"), s(l, "password")).unwrap();
        assert_eq!(v.get_note(s(l, "id")).unwrap().body, s(l, "body"), "{rel}");
        assert!(v.get_note(s(x, "archived")).unwrap().archived, "{rel}");
        assert!(
            v.list_trash()
                .unwrap()
                .iter()
                .any(|t| t.id == s(x, "trashed")),
            "{rel}: trash lost"
        );
    }
}

/// Editing an old vault with today's code, then reopening it, must work and keep everything.
#[test]
fn old_vaults_can_be_edited_and_reopened() {
    for fx in fixtures() {
        let m: Value =
            serde_json::from_slice(&std::fs::read(fx.join("manifest.json")).unwrap()).unwrap();
        let rel = s(&m, "release");
        let (_d, dir, mut v) = open(&fx, &m);
        let first = &m["notes"][0];
        v.update_note(s(first, "id"), Some("edited today"), None)
            .unwrap();
        let new = v.create_note("New today", "fresh", None).unwrap();
        drop(v);
        let v = Vault::unlock(&dir, Some(s(&m, "password")), None).unwrap();
        assert_eq!(
            v.get_note(s(first, "id")).unwrap().body,
            "edited today",
            "{rel}"
        );
        assert_eq!(v.get_note(&new).unwrap().body, "fresh", "{rel}");
        assert_eq!(
            v.get_note(s(&m["notes"][1], "id")).unwrap().body,
            s(&m["notes"][1], "body"),
            "{rel}"
        );
    }
}
