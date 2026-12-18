// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
use ctrlaltnotes_core::KDF_MIN;
use ctrlaltnotes_service::{ApiError, Service, ServiceConfig, SyncKind, SyncTarget};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;
use tempfile::tempdir;

const PW: &str = "Tangerine Lantern Walrus Quartz 92";

fn cfg(dir: &std::path::Path) -> ServiceConfig {
    let mut c = ServiceConfig::new(dir.join("vault"));
    c.kdf = Some(KDF_MIN);
    c
}

fn call(s: &Service, cmd: &str, a: Value) -> Result<Value, ApiError> {
    s.dispatch(cmd, &a, None)
}

fn setup() -> (tempfile::TempDir, Arc<Service>) {
    let d = tempdir().unwrap();
    let s = Service::new(cfg(d.path()));
    (d, s)
}

#[test]
fn first_run_flow_create_in_ui() {
    let (_d, s) = setup();
    let st = call(&s, "status", json!({})).unwrap();
    assert_eq!(st["exists"], Value::Bool(false));
    let r = call(&s, "create_vault", json!({"password": PW})).unwrap();
    assert!(r["recovery_key"].as_str().unwrap().len() > 40);
    let st = call(&s, "status", json!({})).unwrap();
    assert_eq!(st["exists"], Value::Bool(true));
    assert_eq!(st["unlocked"], Value::Bool(true));
    assert_eq!(
        call(&s, "create_vault", json!({"password": PW}))
            .unwrap_err()
            .wire(),
        "vault already exists"
    );
}

#[test]
fn weak_password_is_rejected_and_nothing_is_created() {
    let (d, s) = setup();
    assert!(call(&s, "create_vault", json!({"password": "short"})).is_err());
    assert!(!d.path().join("vault/vault.json").exists());
}

#[test]
fn everything_but_status_unlock_is_locked_when_locked() {
    let (_d, s) = setup();
    call(&s, "create_vault", json!({"password": PW})).unwrap();
    call(&s, "lock", json!({})).unwrap();
    for (c, a) in [
        ("tree", json!({})),
        ("get_note", json!({"id": "0".repeat(32)})),
        ("create_note", json!({"title": "x"})),
        ("create_folder", json!({"name": "x"})),
        ("update_note", json!({"id": "0".repeat(32), "body": "x"})),
        ("search", json!({"query": "x"})),
        ("delete_item", json!({"id": "0".repeat(32)})),
        (
            "change_password",
            json!({"old": PW, "new": "another long password"}),
        ),
        ("sync_now", json!({})),
    ] {
        let e = call(&s, c, a).unwrap_err();
        assert!(
            matches!(e, ApiError::Locked | ApiError::Bad(_)),
            "{c}: {e:?}"
        );
    }
    assert_eq!(call(&s, "tree", json!({})).unwrap_err(), ApiError::Locked);
}

#[test]
fn note_lifecycle_through_the_api() {
    let (_d, s) = setup();
    call(&s, "create_vault", json!({"password": PW})).unwrap();
    let f = call(&s, "create_folder", json!({"name": "Work"})).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let n = call(
        &s,
        "create_note",
        json!({"title": "Plan", "body": "# hi", "parent": f}),
    )
    .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let note = call(&s, "get_note", json!({"id": n})).unwrap();
    assert_eq!(note["body"], Value::String("# hi".into()));
    call(&s, "update_note", json!({"id": n, "body": "# changed"})).unwrap();
    assert_eq!(
        call(&s, "search", json!({"query": "changed"}))
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        1
    );
    call(&s, "delete_item", json!({"id": n})).unwrap();
    assert!(call(&s, "get_note", json!({"id": n})).is_err());
}

#[test]
fn input_validation_rejects_wrong_types_and_bad_ids() {
    let (_d, s) = setup();
    call(&s, "create_vault", json!({"password": PW})).unwrap();
    assert!(call(&s, "create_note", json!({"title": 5})).is_err());
    assert!(call(&s, "create_note", json!({"parent": "../../x"})).is_err());
    assert!(call(&s, "create_folder", json!({"name": ["a"]})).is_err());
    assert!(s.dispatch("create_note", &json!([1, 2]), None).is_err());
    assert_eq!(
        call(&s, "no_such_command", json!({})).unwrap_err(),
        ApiError::NotFound
    );
}

#[test]
fn unlock_backoff_after_three_failures_and_recovery_after() {
    let (_d, s) = setup();
    let rec = call(&s, "create_vault", json!({"password": PW})).unwrap()["recovery_key"]
        .as_str()
        .unwrap()
        .to_string();
    call(&s, "lock", json!({})).unwrap();
    for _ in 0..3 {
        assert!(call(&s, "unlock", json!({"password": "wrong password here"})).is_err());
    }
    match call(&s, "unlock", json!({"password": PW})).unwrap_err() {
        ApiError::Throttled(n) => assert!((1..=2).contains(&n)),
        e => panic!("expected throttle, got {e:?}"),
    }
    assert!(
        call(&s, "unlock", json!({"recovery": rec})).is_err(),
        "throttle applies to every unlock path"
    );
    std::thread::sleep(Duration::from_millis(2100));
    call(&s, "unlock", json!({"password": PW})).unwrap();
    assert_eq!(
        call(&s, "status", json!({})).unwrap()["unlocked"],
        Value::Bool(true)
    );
}

#[test]
fn wrong_password_error_is_generic() {
    let (_d, s) = setup();
    call(&s, "create_vault", json!({"password": PW})).unwrap();
    call(&s, "lock", json!({})).unwrap();
    assert_eq!(
        call(&s, "unlock", json!({"password": "wrong password here"}))
            .unwrap_err()
            .wire(),
        "could not unlock"
    );
}

#[test]
fn idle_auto_lock_wipes_and_status_polling_does_not_extend_it() {
    let d = tempdir().unwrap();
    let mut c = cfg(d.path());
    c.idle_lock = Duration::from_millis(600);
    let s = Service::new(c);
    call(&s, "create_vault", json!({"password": PW})).unwrap();
    for _ in 0..8 {
        std::thread::sleep(Duration::from_millis(150));
        call(&s, "status", json!({})).unwrap(); // polling must NOT reset the idle timer
    }
    assert_eq!(
        call(&s, "status", json!({})).unwrap()["unlocked"],
        Value::Bool(false)
    );
    assert_eq!(call(&s, "tree", json!({})).unwrap_err(), ApiError::Locked);
}

#[test]
fn auto_lock_setting_overrides_the_host_default_and_never_disables_it() {
    let d = tempdir().unwrap();
    let mut c = cfg(d.path());
    c.idle_lock = Duration::from_millis(400);
    let s = Service::new(c);
    call(&s, "create_vault", json!({"password": PW})).unwrap();
    call(&s, "set_settings", json!({"auto_lock": 0})).unwrap();
    std::thread::sleep(Duration::from_millis(900));
    assert_eq!(
        call(&s, "status", json!({})).unwrap()["unlocked"],
        Value::Bool(true),
        "'never' must keep the vault unlocked past the host default"
    );
    call(&s, "set_settings", json!({"auto_lock": 60})).unwrap();
    std::thread::sleep(Duration::from_millis(900));
    assert_eq!(
        call(&s, "status", json!({})).unwrap()["unlocked"],
        Value::Bool(true),
        "a 60 s setting replaces the 400 ms host default"
    );
}

#[test]
fn touch_keeps_the_session_alive() {
    let d = tempdir().unwrap();
    let mut c = cfg(d.path());
    c.idle_lock = Duration::from_millis(700);
    let s = Service::new(c);
    call(&s, "create_vault", json!({"password": PW})).unwrap();
    for _ in 0..6 {
        std::thread::sleep(Duration::from_millis(200));
        call(&s, "touch", json!({})).unwrap();
    }
    assert_eq!(
        call(&s, "status", json!({})).unwrap()["unlocked"],
        Value::Bool(true)
    );
}

#[test]
fn change_password_flow() {
    let (_d, s) = setup();
    call(&s, "create_vault", json!({"password": PW})).unwrap();
    assert!(call(
        &s,
        "change_password",
        json!({"old": "nope nope nope nope", "new": "second long password"})
    )
    .is_err());
    let r = call(
        &s,
        "change_password",
        json!({"old": PW, "new": "second long password"}),
    )
    .unwrap();
    assert!(r["recovery_key"].as_str().unwrap().len() > 40);
    call(&s, "lock", json!({})).unwrap();
    assert!(call(&s, "unlock", json!({"password": PW})).is_err());
    call(&s, "unlock", json!({"password": "second long password"})).unwrap();
}

#[test]
fn rotate_key_flow() {
    let (_d, s) = setup();
    call(&s, "create_vault", json!({"password": PW})).unwrap();
    let n = call(&s, "create_note", json!({"title": "Keep", "body": "me"})).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(call(&s, "rotate_key", json!({"password": "nope nope nope nope"})).is_err());
    let r = call(&s, "rotate_key", json!({"password": PW})).unwrap();
    let rec = r["recovery_key"].as_str().unwrap().to_string();
    assert!(rec.len() > 40);
    call(&s, "lock", json!({})).unwrap();
    call(&s, "unlock", json!({"recovery": rec})).unwrap();
    assert_eq!(
        call(&s, "get_note", json!({"id": n})).unwrap()["body"],
        "me"
    );
}

#[test]
fn paths_only_come_from_the_host_never_from_the_ui() {
    let (d, s) = setup();
    call(&s, "create_vault", json!({"password": PW})).unwrap();
    // a hostile page smuggling a path in the JSON is ignored: no host_path => refused
    assert!(call(
        &s,
        "export_markdown",
        json!({"path": d.path().join("x").to_str().unwrap()})
    )
    .is_err());
    assert!(call(
        &s,
        "set_sync",
        json!({"kind": "folder", "path": d.path().to_str().unwrap()})
    )
    .is_err());
    assert!(!d.path().join("x").exists());
}

#[test]
fn sync_folder_via_host_path_and_persisted_settings() {
    let d = tempdir().unwrap();
    let mut c = cfg(d.path());
    c.settings_path = Some(d.path().join("settings.json"));
    c.can_pick_paths = true;
    let s = Service::new(c);
    call(&s, "create_vault", json!({"password": PW})).unwrap();
    call(&s, "create_note", json!({"title": "a", "body": "b"})).unwrap();
    let cloud = d.path().join("cloud");
    std::fs::create_dir_all(&cloud).unwrap();
    s.dispatch("set_sync", &json!({"kind": "folder"}), Some(&cloud))
        .unwrap();
    let r = call(&s, "sync_now", json!({})).unwrap();
    assert_eq!(r["pushed"].as_i64(), Some(1));
    assert_eq!(
        r["rolled_back"].as_i64(),
        Some(0),
        "the app is told about older copies"
    );
    // settings survive a restart
    let mut c2 = cfg(d.path());
    c2.settings_path = Some(d.path().join("settings.json"));
    let s2 = Service::new(c2);
    let st = call(&s2, "status", json!({})).unwrap();
    assert_eq!(st["sync"], Value::String("folder".into()));
    // the sync target may not live inside the local vault
    let inside = d.path().join("vault").join("objects");
    assert!(s
        .dispatch("set_sync", &json!({"kind": "folder"}), Some(&inside))
        .is_err());
    call(&s, "clear_sync", json!({})).unwrap();
    assert_eq!(call(&s, "status", json!({})).unwrap()["sync"], Value::Null);
}

#[test]
fn join_vault_from_cloud_folder_and_bundle() {
    let d = tempdir().unwrap();
    let a = Service::new({
        let mut c = ServiceConfig::new(d.path().join("a"));
        c.kdf = Some(KDF_MIN);
        c.can_pick_paths = true;
        c
    });
    call(&a, "create_vault", json!({"password": PW})).unwrap();
    call(&a, "create_note", json!({"title": "shared", "body": "x"})).unwrap();
    let cloud = d.path().join("cloud");
    a.dispatch("set_sync", &json!({"kind": "folder"}), Some(&cloud))
        .unwrap_err(); // dir must exist
    std::fs::create_dir_all(&cloud).unwrap();
    a.dispatch("set_sync", &json!({"kind": "folder"}), Some(&cloud))
        .unwrap();
    call(&a, "sync_now", json!({})).unwrap();

    let b = Service::new(ServiceConfig::new(d.path().join("b")));
    assert!(b
        .dispatch(
            "join_vault",
            &json!({"kind": "folder", "password": "wrong password here"}),
            Some(&cloud)
        )
        .is_err());
    b.dispatch(
        "join_vault",
        &json!({"kind": "folder", "password": PW}),
        Some(&cloud),
    )
    .unwrap();
    assert_eq!(
        call(&b, "search", json!({"query": "shared"}))
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // bundle
    let bundle = d.path().join("notes.canb");
    a.dispatch("set_sync", &json!({"kind": "bundle"}), Some(&bundle))
        .unwrap();
    call(&a, "sync_now", json!({})).unwrap();
    let c = Service::new(ServiceConfig::new(d.path().join("c")));
    c.dispatch(
        "join_vault",
        &json!({"kind": "bundle", "password": PW}),
        Some(&bundle),
    )
    .unwrap();
    assert_eq!(
        call(&c, "search", json!({"query": "shared"}))
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn fixed_sync_override_cannot_be_changed_by_the_ui() {
    let d = tempdir().unwrap();
    let cloud = d.path().join("cloud");
    std::fs::create_dir_all(&cloud).unwrap();
    let mut c = cfg(d.path());
    c.sync_override = Some(SyncTarget {
        kind: SyncKind::Folder,
        path: cloud.clone(),
    });
    c.can_pick_paths = true;
    let s = Service::new(c);
    call(&s, "create_vault", json!({"password": PW})).unwrap();
    assert!(s
        .dispatch("set_sync", &json!({"kind": "folder"}), Some(d.path()))
        .is_err());
    assert!(call(&s, "clear_sync", json!({})).is_err());
    call(&s, "sync_now", json!({})).unwrap();
}

#[test]
fn export_markdown_with_host_path() {
    let (d, s) = setup();
    call(&s, "create_vault", json!({"password": PW})).unwrap();
    call(&s, "create_note", json!({"title": "n", "body": "hello"})).unwrap();
    let out = d.path().join("export");
    let r = s
        .dispatch("export_markdown", &json!({}), Some(&out))
        .unwrap();
    assert_eq!(r["count"].as_i64(), Some(1));
}

#[test]
fn error_wire_strings() {
    assert_eq!(ApiError::Locked.wire(), "locked");
    assert_eq!(ApiError::Throttled(7).wire(), "throttled:7");
    assert_eq!(ApiError::Cancelled.wire(), "cancelled");
}

#[test]
fn new_passwords_must_meet_the_policy_but_old_ones_still_unlock() {
    let (_d, s) = setup();
    for weak in [
        "short",
        "correct horse battery staple",
        "passwordpassword",
        "Aa1!Aa1!Aa1!",
    ] {
        assert!(
            call(&s, "create_vault", json!({"password": weak})).is_err(),
            "{weak}"
        );
    }
    call(&s, "create_vault", json!({"password": PW})).unwrap();
    assert!(call(
        &s,
        "change_password",
        json!({"old": PW, "new": "qwertyuiopasdfghjkl"})
    )
    .is_err());
    call(
        &s,
        "change_password",
        json!({"old": PW, "new": "Basalt Marmot Cobalt Ferry 41"}),
    )
    .unwrap();
}

#[test]
fn settings_default_persist_and_validate() {
    let d = tempdir().unwrap();
    let mut c = cfg(d.path());
    c.settings_path = Some(d.path().join("s.json"));
    let s = Service::new(c);
    let st = call(&s, "status", json!({})).unwrap();
    assert_eq!(
        st["settings"]["auto_sync"],
        Value::Bool(true),
        "auto-sync defaults to on"
    );
    assert_eq!(st["settings"]["live_preview"], Value::Bool(true));
    assert_eq!(st["settings"]["toolbar"], Value::Bool(true));
    assert_eq!(
        st["settings"]["daily_note"],
        Value::Bool(true),
        "the daily note is on by default"
    );
    assert_eq!(
        st["settings"]["auto_lock"].as_i64(),
        Some(300),
        "default auto-lock is 5 minutes"
    );
    assert_eq!(
        st["settings"]["start_note"],
        json!("blank"),
        "the app opens on a blank page by default"
    );
    call(&s, "create_vault", json!({"password": PW})).unwrap();
    call(
        &s,
        "set_settings",
        json!({"auto_sync": false, "live_preview": false, "sync_interval": 120, "start_note": "last", "auto_lock": 600, "daily_note": false}),
    )
    .unwrap();
    for bad in [
        json!({"auto_sync": "yes"}),
        json!({"sync_interval": 1}),
        json!({"sync_interval": 99999}),
        json!({"unknown": true}),
        json!({"toolbar": 1}),
        json!({"daily_note": "no"}),
        json!({"daily_note": 0}),
        json!({"start_note": "first"}),
        json!({"start_note": true}),
        json!({"auto_lock": 30}),
        json!({"auto_lock": 7201}),
        json!({"auto_lock": -1}),
        json!({"auto_lock": "5"}),
    ] {
        assert!(call(&s, "set_settings", bad).is_err());
    }
    let mut c2 = cfg(d.path());
    c2.settings_path = Some(d.path().join("s.json"));
    let s2 = Service::new(c2);
    let st = call(&s2, "status", json!({})).unwrap();
    assert_eq!(st["settings"]["auto_sync"], Value::Bool(false));
    assert_eq!(st["settings"]["live_preview"], Value::Bool(false));
    assert_eq!(st["settings"]["sync_interval"].as_i64(), Some(120));
    assert_eq!(st["settings"]["start_note"], json!("last"));
    assert_eq!(st["settings"]["daily_note"], Value::Bool(false));
    assert_eq!(st["settings"]["auto_lock"].as_i64(), Some(600));
    assert_eq!(
        st["idle_lock"].as_i64(),
        Some(600),
        "status reports the effective auto-lock"
    );
    // settings cannot be changed while locked
    call(&s, "lock", json!({})).unwrap();
    assert_eq!(
        call(&s, "set_settings", json!({"toolbar": false})).unwrap_err(),
        ApiError::Locked
    );
}

#[test]
fn quick_unlock_end_to_end() {
    use ctrlaltnotes_core::crypto::b64e;
    let (_d, s) = setup();
    call(&s, "create_vault", json!({"password": PW})).unwrap();
    call(&s, "create_note", json!({"title": "t", "body": "b"})).unwrap();
    assert_eq!(
        call(&s, "quick_info", json!({})).unwrap()["enrolled"],
        Value::Bool(false)
    );
    let secret = b64e(&[5u8; 32]);
    let args = |pw: &str| json!({"password": pw, "secret": secret.clone(), "cred_id": b64e(&[1u8; 20]), "salt": b64e(&[2u8; 32]), "rp_id": "localhost", "label": "YubiKey"});
    assert!(
        call(&s, "quick_enroll", args("wrong wrong wrong wrong")).is_err(),
        "enrolling requires the password"
    );
    call(&s, "quick_enroll", args(PW)).unwrap();
    let info = call(&s, "quick_info", json!({})).unwrap();
    assert_eq!(info["enrolled"], Value::Bool(true));
    assert_eq!(info["rp_id"], Value::String("localhost".into()));
    assert!(
        !info
            .as_object()
            .unwrap()
            .iter()
            .any(|(k, _)| k == "secret" || k == "wrap"),
        "quick_info must not leak key material"
    );
    assert_eq!(
        call(&s, "status", json!({})).unwrap()["quick"],
        Value::Bool(true)
    );
    call(&s, "lock", json!({})).unwrap();
    assert!(call(&s, "unlock_quick", json!({"secret": b64e(&[6u8; 32])})).is_err());
    call(&s, "unlock_quick", json!({"secret": secret})).unwrap();
    assert_eq!(
        call(&s, "search", json!({"query": "t"}))
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        1
    );
    call(&s, "quick_remove", json!({})).unwrap();
    call(&s, "lock", json!({})).unwrap();
    assert!(call(&s, "unlock_quick", json!({"secret": b64e(&[5u8; 32])})).is_err());
}

#[test]
fn quick_unlock_failures_are_throttled_like_passwords() {
    use ctrlaltnotes_core::crypto::b64e;
    let (_d, s) = setup();
    call(&s, "create_vault", json!({"password": PW})).unwrap();
    let secret = b64e(&[5u8; 32]);
    call(&s, "quick_enroll", json!({"password": PW, "secret": secret, "cred_id": b64e(&[1u8; 20]), "salt": b64e(&[2u8; 32]), "rp_id": "localhost", "label": "k"})).unwrap();
    call(&s, "lock", json!({})).unwrap();
    for _ in 0..3 {
        assert!(call(&s, "unlock_quick", json!({"secret": b64e(&[9u8; 32])})).is_err());
    }
    assert!(matches!(
        call(&s, "unlock_quick", json!({"secret": secret})).unwrap_err(),
        ApiError::Throttled(_)
    ));
}

#[test]
fn selective_export_through_the_api() {
    let (d, s) = setup();
    call(&s, "create_vault", json!({"password": PW})).unwrap();
    let f = call(&s, "create_folder", json!({"name": "Keep"})).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    call(
        &s,
        "create_note",
        json!({"title": "in", "body": "x", "parent": f}),
    )
    .unwrap();
    call(&s, "create_note", json!({"title": "out", "body": "y"})).unwrap();
    let out = d.path().join("exp");
    let r = s
        .dispatch("export_markdown", &json!({"ids": [f]}), Some(&out))
        .unwrap();
    assert_eq!(r["count"].as_i64(), Some(1));
    assert!(out.join("Keep/in.md").exists() && !out.join("out.md").exists());
    for bad in [
        json!({"ids": Vec::<serde_json::Value>::new()}),
        json!({"ids": ["../../x"]}),
        json!({"ids": "all"}),
        json!({"ids": [5]}),
    ] {
        assert!(s
            .dispatch("export_markdown", &bad, Some(&d.path().join("e2")))
            .is_err());
    }
}

// ------------------------------------------------------------ pentest regressions
#[test]
fn change_password_and_quick_enroll_cannot_be_used_as_password_oracles() {
    let (_d, s) = setup();
    call(&s, "create_vault", json!({"password": PW})).unwrap();
    let new = "Marble Orchard Cinder Violet 41";
    for _ in 0..3 {
        let e = call(
            &s,
            "change_password",
            json!({"old": "wrong wrong wrong wrong", "new": new}),
        )
        .unwrap_err();
        assert!(!matches!(e, ApiError::Throttled(_)));
    }
    // even the RIGHT old password is refused while throttled
    match call(&s, "change_password", json!({"old": PW, "new": new})) {
        Err(ApiError::Throttled(_)) => {}
        other => panic!("expected throttle, got {other:?}"),
    }
    let enroll = json!({"password": PW, "secret": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        "cred_id": "AAAA", "salt": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA", "rp_id": "localhost"});
    match call(&s, "quick_enroll", enroll) {
        Err(ApiError::Throttled(_)) => {}
        other => panic!("expected throttle, got {other:?}"),
    }
}

#[test]
fn stored_sync_target_inside_vault_dir_is_ignored() {
    let d = tempdir().unwrap();
    let vault = d.path().join("vault");
    std::fs::create_dir_all(vault.join("objects")).unwrap();
    let settings = d.path().join("settings.json");
    let evil = vault.join("objects");
    std::fs::write(
        &settings,
        format!(
            "{{\"sync_kind\":\"folder\",\"sync_path\":\"{}\"}}",
            evil.to_str().unwrap()
        ),
    )
    .unwrap();
    let mut c = cfg(d.path());
    c.settings_path = Some(settings);
    let s = Service::new(c);
    let st = call(&s, "status", json!({})).unwrap();
    assert_eq!(
        st["sync"],
        Value::Null,
        "tampered settings target was accepted: {:?}",
        st["sync"]
    );
}

// ------------------------------------------------------------ web export download
#[test]
fn export_download_returns_one_md_or_a_valid_zip() {
    let (_d, s) = setup();
    call(&s, "create_vault", json!({"password": PW})).unwrap();
    let f = call(&s, "create_folder", json!({"name": "Work"})).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let n1 = call(
        &s,
        "create_note",
        json!({"title": "Plan", "body": "# plan", "parent": f}),
    )
    .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let n2 = call(&s, "create_note", json!({"title": "Solo", "body": "alone"})).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    // nothing selected is an error
    let none: Vec<Value> = Vec::new();
    assert!(call(&s, "export_download", json!({"ids": none})).is_err());
    // one root note -> the raw markdown file
    let r = call(&s, "export_download", json!({"ids": [n2.as_str()]})).unwrap();
    assert_eq!(r["name"], json!("Solo.md"));
    assert_eq!(r["mime"], json!("text/markdown"));
    // a folder -> zip with folder entry + file; check the structure by hand
    let r = call(
        &s,
        "export_download",
        json!({"ids": [f.clone(), n2.clone()]}),
    )
    .unwrap();
    assert!(r["name"]
        .as_str()
        .unwrap()
        .starts_with("ctrlaltnotes-export-"));
    assert_eq!(r["count"], json!(2));
    let bytes = ctrlaltnotes_core::crypto::b64d(r["data"].as_str().unwrap()).unwrap();
    assert_eq!(&bytes[..4], &[0x50, 0x4b, 3, 4]);
    let eocd = bytes.len() - 22;
    assert_eq!(&bytes[eocd..eocd + 4], &[0x50, 0x4b, 5, 6]);
    assert_eq!(u16::from_le_bytes([bytes[eocd + 10], bytes[eocd + 11]]), 3); // Work/, Work/Plan.md, Solo.md
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("Work/Plan.md") && text.contains("# plan") && text.contains("Solo.md"));
    // ids must be 32 hex characters
    assert!(call(&s, "export_download", json!({"ids": ["../../etc"]})).is_err());
    // locked vault refuses
    call(&s, "lock", json!({})).unwrap();
    assert!(call(&s, "export_download", json!({"ids": [n1]})).is_err());
}

// ------------------------------------------------------------ theme + vault folder switching

fn desktop_cfg(d: &std::path::Path) -> ServiceConfig {
    let mut c = cfg(d);
    c.can_pick_paths = true;
    c.settings_path = Some(d.join("settings.json"));
    c.app_state_path = Some(d.join("app.json"));
    c
}

fn pick(s: &Service, cmd: &str, p: &std::path::Path) -> Result<Value, ApiError> {
    s.dispatch(cmd, &json!({}), Some(p))
}

#[test]
fn theme_defaults_to_dark_persists_and_is_validated() {
    let d = tempdir().unwrap();
    let s = Service::new(desktop_cfg(d.path()));
    assert_eq!(call(&s, "status", json!({})).unwrap()["theme"], "dark");
    // allowed while locked (it is not secret), validated strictly
    assert!(call(&s, "set_theme", json!({"theme": "neon"})).is_err());
    assert!(call(&s, "set_theme", json!({"theme": 1})).is_err());
    call(&s, "set_theme", json!({"theme": "light"})).unwrap();
    drop(s);
    let s2 = Service::new(desktop_cfg(d.path()));
    assert_eq!(call(&s2, "status", json!({})).unwrap()["theme"], "light");
    call(&s2, "set_theme", json!({"theme": "system"})).unwrap();
    assert_eq!(call(&s2, "status", json!({})).unwrap()["theme"], "system");
}

#[test]
fn language_defaults_to_system_persists_and_is_validated() {
    let d = tempdir().unwrap();
    let s = Service::new(desktop_cfg(d.path()));
    assert_eq!(call(&s, "status", json!({})).unwrap()["language"], "system");
    assert!(call(&s, "set_language", json!({"language": "xx"})).is_err());
    assert!(call(&s, "set_language", json!({"language": "../pt"})).is_err());
    assert!(call(&s, "set_language", json!({"language": 1})).is_err());
    call(&s, "set_language", json!({"language": "pt"})).unwrap();
    drop(s);
    let s2 = Service::new(desktop_cfg(d.path()));
    assert_eq!(call(&s2, "status", json!({})).unwrap()["language"], "pt");
    // a hand-edited app file with an unknown code falls back to the system language
    std::fs::write(
        d.path().join("app.json"),
        r#"{"theme":"dark","language":"<script>"}"#,
    )
    .unwrap();
    let s3 = Service::new(desktop_cfg(d.path()));
    assert_eq!(
        call(&s3, "status", json!({})).unwrap()["language"],
        "system"
    );
}

#[test]
fn open_vault_folder_needs_a_host_picker() {
    let d = tempdir().unwrap();
    let s = Service::new(cfg(d.path())); // web-like host: cannot pick paths
    let other = d.path().join("other");
    std::fs::create_dir(&other).unwrap();
    assert!(pick(&s, "open_vault_folder", &other).is_err());
    assert!(call(&s, "use_default_vault", json!({})).is_err());
    let s = Service::new(desktop_cfg(d.path()));
    // the path never comes from the JSON arguments
    let r = s.dispatch(
        "open_vault_folder",
        &json!({"path": other.to_str().unwrap()}),
        None,
    );
    assert!(r.is_err());
}

#[test]
fn open_vault_folder_accepts_only_empty_folders_or_vaults() {
    let d = tempdir().unwrap();
    let s = Service::new(desktop_cfg(d.path()));
    let busy = d.path().join("busy");
    std::fs::create_dir(&busy).unwrap();
    std::fs::write(busy.join("taxes.pdf"), b"x").unwrap();
    assert!(pick(&s, "open_vault_folder", &busy).is_err());
    assert!(!busy.join("vault.json").exists());
    let file = d.path().join("plain-file");
    std::fs::write(&file, b"x").unwrap();
    assert!(pick(&s, "open_vault_folder", &file).is_err());
    assert!(pick(
        &s,
        "open_vault_folder",
        std::path::Path::new("relative/dir")
    )
    .is_err());
    #[cfg(unix)]
    {
        let real = d.path().join("real");
        std::fs::create_dir(&real).unwrap();
        let link = d.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(pick(&s, "open_vault_folder", &link).is_err());
    }
    // hidden files (e.g. .DS_Store) do not count as content
    let fresh = d.path().join("fresh");
    std::fs::create_dir(&fresh).unwrap();
    std::fs::write(fresh.join(".DS_Store"), b"x").unwrap();
    pick(&s, "open_vault_folder", &fresh).unwrap();
    let st = call(&s, "status", json!({})).unwrap();
    assert_eq!(st["exists"], false);
    assert_eq!(st["vault_custom"], true);
    assert_eq!(st["vault_label"], "fresh");
}

#[test]
fn switching_vaults_keeps_each_vault_separate_and_remembers_the_choice() {
    let d = tempdir().unwrap();
    let s = Service::new(desktop_cfg(d.path()));
    call(&s, "create_vault", json!({"password": PW})).unwrap();
    call(&s, "set_settings", json!({"toolbar": false})).unwrap();
    let cloud = d.path().join("cloud");
    std::fs::create_dir(&cloud).unwrap();
    s.dispatch("set_sync", &json!({"kind": "folder"}), Some(&cloud))
        .unwrap();
    call(&s, "create_note", json!({"title": "in default"})).unwrap();

    // refused while a vault is open
    let work = d.path().join("work");
    std::fs::create_dir(&work).unwrap();
    assert!(pick(&s, "open_vault_folder", &work).is_err());
    call(&s, "lock", json!({})).unwrap();
    // the sync target of the current vault is not a working vault
    assert!(pick(&s, "open_vault_folder", &cloud).is_err());

    pick(&s, "open_vault_folder", &work).unwrap();
    let st = call(&s, "status", json!({})).unwrap();
    assert_eq!(st["exists"], false);
    assert_eq!(
        st["sync"],
        Value::Null,
        "sync target must not leak into another vault"
    );
    assert_eq!(st["settings"]["toolbar"], true, "preferences are per vault");
    call(&s, "create_vault", json!({"password": PW})).unwrap();
    assert!(work.join("vault.json").exists());
    let tree = call(&s, "tree", json!({})).unwrap();
    assert!(!tree.to_string().contains("in default"));
    call(&s, "lock", json!({})).unwrap();
    drop(s);

    // remembered across restarts
    let s = Service::new(desktop_cfg(d.path()));
    let st = call(&s, "status", json!({})).unwrap();
    assert_eq!(st["vault_custom"], true);
    assert_eq!(st["exists"], true);

    // back to the default vault: its own sync target and preferences come back
    call(&s, "use_default_vault", json!({})).unwrap();
    let st = call(&s, "status", json!({})).unwrap();
    assert_eq!(st["vault_custom"], false);
    assert_eq!(st["sync"], "folder");
    assert_eq!(st["settings"]["toolbar"], false);
    call(&s, "unlock", json!({"password": PW})).unwrap();
    assert!(call(&s, "tree", json!({}))
        .unwrap()
        .to_string()
        .contains("in default"));
}

#[test]
fn switching_vaults_does_not_reset_the_unlock_throttle() {
    let d = tempdir().unwrap();
    let s = Service::new(desktop_cfg(d.path()));
    call(&s, "create_vault", json!({"password": PW})).unwrap();
    call(&s, "lock", json!({})).unwrap();
    for _ in 0..3 {
        let _ = call(&s, "unlock", json!({"password": "wrong wrong wrong wrong"}));
    }
    let empty = d.path().join("empty");
    std::fs::create_dir(&empty).unwrap();
    pick(&s, "open_vault_folder", &empty).unwrap();
    call(&s, "use_default_vault", json!({})).unwrap();
    assert!(matches!(
        call(&s, "unlock", json!({"password": PW})),
        Err(ApiError::Throttled(_))
    ));
}

#[test]
fn tampered_app_state_falls_back_to_the_default_vault() {
    let d = tempdir().unwrap();
    let busy = d.path().join("busy");
    std::fs::create_dir(&busy).unwrap();
    std::fs::write(busy.join("secret.txt"), b"x").unwrap();
    std::fs::write(
        d.path().join("app.json"),
        format!(
            "{{\"theme\":\"<script>\",\"vault_dir\":{}}}",
            serde_json::to_string(busy.to_str().unwrap()).unwrap()
        ),
    )
    .unwrap();
    let s = Service::new(desktop_cfg(d.path()));
    let st = call(&s, "status", json!({})).unwrap();
    assert_eq!(st["vault_custom"], false);
    assert_eq!(st["theme"], "dark");
    call(&s, "create_vault", json!({"password": PW})).unwrap();
    assert!(!busy.join("vault.json").exists());
}

// ------------------------------------------------------------------ roadmap features
fn unlocked() -> (tempfile::TempDir, Arc<Service>) {
    let (d, s) = setup();
    call(&s, "create_vault", json!({"password": PW})).unwrap();
    (d, s)
}

fn new_note(s: &Service, title: &str, body: &str) -> String {
    call(s, "create_note", json!({"title": title, "body": body})).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn new_commands_are_locked_when_the_vault_is_locked() {
    let (_d, s) = unlocked();
    call(&s, "lock", json!({})).unwrap();
    let id = "0".repeat(32);
    for (c, a) in [
        ("set_note_flags", json!({"id": id, "pinned": true})),
        ("archive", json!({})),
        ("trash_item", json!({"id": id})),
        ("trash", json!({})),
        ("empty_trash", json!({})),
        ("revisions", json!({"id": id})),
        (
            "add_attachment",
            json!({"note": id, "name": "x", "data": "AA"}),
        ),
        ("get_attachment", json!({"id": id})),
        ("lock_note", json!({"id": id, "password": PW})),
        ("open_note", json!({"id": id, "password": PW})),
        ("tags", json!({})),
        ("graph", json!({})),
        ("backlinks", json!({"id": id})),
        ("import_files", json!({"files": []})),
    ] {
        assert_eq!(call(&s, c, a).unwrap_err(), ApiError::Locked, "{c}");
    }
}

#[test]
fn new_commands_validate_their_input() {
    let (_d, s) = unlocked();
    for (c, a) in [
        ("set_note_flags", json!({"id": "../x", "pinned": true})),
        (
            "set_note_flags",
            json!({"id": "0".repeat(32), "pinned": "yes"}),
        ),
        ("trash_item", json!({"id": 5})),
        ("get_attachment", json!({"id": "zz"})),
        (
            "add_attachment",
            json!({"note": "0".repeat(32), "name": "x", "data": "!!!"}),
        ),
        ("import_files", json!({"files": "not a list"})),
        ("import_files", json!({"files": [{"path": 1, "text": "x"}]})),
    ] {
        assert!(matches!(call(&s, c, a), Err(ApiError::Bad(_))), "{c}");
    }
}

#[test]
fn flags_trash_history_and_tree_through_the_api() {
    let (_d, s) = unlocked();
    let a = new_note(&s, "Alpha", "one #tag [[Beta]]");
    let b = new_note(&s, "Beta", "two");
    call(
        &s,
        "set_note_flags",
        json!({"id": a, "pinned": true, "favorite": true}),
    )
    .unwrap();
    let t = call(&s, "tree", json!({})).unwrap();
    assert_eq!(t["notes"][0]["id"], json!(a));
    assert_eq!(t["notes"][0]["pinned"], json!(true));
    assert_eq!(t["favorites"][0]["id"], json!(a));
    call(
        &s,
        "update_note",
        json!({"id": a, "body": "changed #tag [[Beta]]"}),
    )
    .unwrap();
    let revs = call(&s, "revisions", json!({"id": a})).unwrap();
    let rev = revs[0]["id"].as_str().unwrap().to_string();
    assert_eq!(
        call(&s, "get_revision", json!({"id": rev})).unwrap()["body"],
        json!("one #tag [[Beta]]")
    );
    assert_eq!(
        call(&s, "tags", json!({})).unwrap()[0],
        json!({"tag": "tag", "count": 1})
    );
    assert_eq!(
        call(&s, "backlinks", json!({"id": b})).unwrap()[0]["id"],
        json!(a)
    );
    assert_eq!(
        call(&s, "resolve_link", json!({"title": "beta"})).unwrap()["id"],
        json!(b)
    );
    assert_eq!(
        call(&s, "graph", json!({})).unwrap()["edges"],
        json!([[a, b]])
    );
    call(&s, "trash_item", json!({"id": b})).unwrap();
    assert_eq!(call(&s, "trash", json!({})).unwrap()[0]["id"], json!(b));
    call(&s, "restore_item", json!({"id": b})).unwrap();
    call(&s, "trash_item", json!({"id": b})).unwrap();
    assert_eq!(
        call(&s, "empty_trash", json!({})).unwrap()["count"],
        json!(1)
    );
    call(&s, "set_note_flags", json!({"id": a, "archived": true})).unwrap();
    assert_eq!(call(&s, "archive", json!({})).unwrap()[0]["id"], json!(a));
}

#[test]
fn attachments_through_the_api_never_keep_photo_metadata() {
    use ctrlaltnotes_core::crypto::{b64d, b64e};
    let (_d, s) = unlocked();
    let n = new_note(&s, "N", "");
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    for (t, d) in [
        (&b"IHDR"[..], &[0u8; 13][..]),
        (b"tEXt", b"GPS 51.5"),
        (b"IEND", b""),
    ] {
        png.extend((d.len() as u32).to_be_bytes());
        png.extend(t);
        png.extend(d);
        png.extend([0u8; 4]);
    }
    let r = call(
        &s,
        "add_attachment",
        json!({"note": n, "name": "pic.png", "data": b64e(&png)}),
    )
    .unwrap();
    assert_eq!(r["mime"], json!("image/png"));
    let got = call(&s, "get_attachment", json!({"id": r["id"]})).unwrap();
    let bytes = b64d(got["data"].as_str().unwrap()).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("GPS"));
    assert_eq!(
        call(&s, "attachments", json!({"note": n}))
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        1
    );
    call(&s, "remove_attachment", json!({"id": r["id"]})).unwrap();
    assert!(call(&s, "get_attachment", json!({"id": r["id"]})).is_err());
}

#[test]
fn note_passwords_are_throttled_separately_from_the_vault() {
    let (_d, s) = unlocked();
    let n = new_note(&s, "Private", "hidden text");
    const NPW: &str = "Another Separate Note Passphrase 7";
    assert!(call(&s, "lock_note", json!({"id": n, "password": "weak"})).is_err());
    call(&s, "lock_note", json!({"id": n, "password": NPW})).unwrap();
    let got = call(&s, "get_note", json!({"id": n})).unwrap();
    assert_eq!(
        (got["locked"].clone(), got["body"].clone()),
        (json!(true), json!(""))
    );
    for _ in 0..3 {
        assert!(call(
            &s,
            "open_note",
            json!({"id": n, "password": "Wrong Guess Passphrase 123"})
        )
        .is_err());
    }
    // throttled now: even the right note password is refused for a moment
    assert!(matches!(
        call(&s, "open_note", json!({"id": n, "password": NPW})),
        Err(ApiError::Throttled(_))
    ));
    // ...but the vault itself is not affected
    call(&s, "lock", json!({})).unwrap();
    call(&s, "unlock", json!({"password": PW})).unwrap();
    std::thread::sleep(Duration::from_millis(1100));
    call(&s, "open_note", json!({"id": n, "password": NPW})).unwrap();
    assert_eq!(
        call(&s, "get_note", json!({"id": n})).unwrap()["body"],
        json!("hidden text")
    );
    call(&s, "close_note", json!({"id": n})).unwrap();
    assert_eq!(
        call(&s, "get_note", json!({"id": n})).unwrap()["body"],
        json!("")
    );
    call(&s, "remove_note_lock", json!({"id": n, "password": NPW})).unwrap();
    assert_eq!(
        call(&s, "get_note", json!({"id": n})).unwrap()["locked"],
        json!(false)
    );
}

#[test]
fn import_through_the_api() {
    let (_d, s) = unlocked();
    let r = call(
        &s,
        "import_files",
        json!({"folder": "From Obsidian", "files": [
            {"path": "vault/Ideas/one.md", "text": "first #idea"},
            {"path": "vault/two.md", "text": "second"},
            {"path": "vault/.obsidian/workspace.json", "text": "{\"main\":{}}"}
        ]}),
    )
    .unwrap();
    assert_eq!(
        (r["notes"].clone(), r["skipped"].clone()),
        (json!(2), json!(1))
    );
    let t = call(&s, "tree", json!({})).unwrap();
    assert_eq!(t["folders"][0]["name"], json!("From Obsidian"));
    assert_eq!(
        call(&s, "tag_notes", json!({"tag": "idea"})).unwrap()[0]["title"],
        json!("one")
    );
}

#[test]
fn export_download_with_attachments_is_a_zip_counting_notes() {
    use ctrlaltnotes_core::crypto::b64e;
    let (_d, s) = unlocked();
    let n = new_note(&s, "Pics", "");
    let r = call(
        &s,
        "add_attachment",
        json!({"note": n, "name": "a.bin", "data": b64e(b"xyz")}),
    )
    .unwrap();
    call(
        &s,
        "update_note",
        json!({"id": n, "body": format!("[a](attachment:{})", r["id"].as_str().unwrap())}),
    )
    .unwrap();
    let d = call(&s, "export_download", json!({"ids": [n]})).unwrap();
    assert_eq!(
        d["mime"],
        json!("application/zip"),
        "a note with files is zipped"
    );
    assert_eq!(d["count"], json!(1));
}

// ------------------------------------------------------------------ events and sleep
fn listen(s: &Service) -> Arc<std::sync::Mutex<Vec<(String, Value)>>> {
    let got = Arc::new(std::sync::Mutex::new(Vec::new()));
    let g = got.clone();
    s.set_event_sink(Some(Box::new(move |name: &str, data: Value| {
        g.lock().unwrap().push((name.to_string(), data));
    })));
    got
}

#[test]
fn the_idle_lock_counts_time_the_device_spent_asleep() {
    // macOS and iOS stop the monotonic clock during sleep: a laptop closed for an hour must
    // still wake up locked
    let (_d, s) = unlocked();
    let got = listen(&s);
    s.pretend_slept(Duration::from_secs(3600));
    s.tick();
    assert_eq!(call(&s, "tree", json!({})).unwrap_err(), ApiError::Locked);
    assert_eq!(
        got.lock().unwrap().as_slice(),
        &[("locked".to_string(), json!({"reason": "idle"}))]
    );
}

#[test]
fn a_short_sleep_or_a_clock_set_back_does_not_lock() {
    let (_d, s) = unlocked();
    s.pretend_slept(Duration::from_secs(30));
    s.tick();
    assert!(call(&s, "tree", json!({})).is_ok());
}

#[test]
fn coming_back_to_the_front_locks_first_then_tells_the_ui() {
    let (_d, s) = unlocked();
    let got = listen(&s);
    s.app_backgrounded();
    s.pretend_slept(Duration::from_secs(3600));
    s.app_foregrounded();
    let names: Vec<String> = got.lock().unwrap().iter().map(|(n, _)| n.clone()).collect();
    assert_eq!(names, ["background", "locked", "foreground"]);
    assert_eq!(call(&s, "tree", json!({})).unwrap_err(), ApiError::Locked);
}

#[test]
fn events_carry_no_note_content_and_a_user_lock_sends_none() {
    let (_d, s) = unlocked();
    new_note(&s, "Secret title", "secret body");
    let got = listen(&s);
    call(&s, "lock", json!({})).unwrap();
    assert!(got.lock().unwrap().is_empty(), "the UI that locked knows");
    call(&s, "unlock", json!({"password": PW})).unwrap();
    s.lock_now();
    s.app_backgrounded();
    s.app_foregrounded();
    let all = format!("{:?}", got.lock().unwrap());
    assert!(!all.contains("Secret") && !all.contains("secret"), "{all}");
    s.set_event_sink(None);
    s.app_backgrounded();
    assert_eq!(got.lock().unwrap().len(), 3, "no listener, no events");
}

// ------------------------------------------------------------ phones: lock when leaving the app

fn phone() -> (tempfile::TempDir, Arc<Service>) {
    let d = tempdir().unwrap();
    let mut c = desktop_cfg(d.path());
    c.can_pick_paths = false;
    c.mobile = true;
    let s = Service::new(c);
    call(&s, "create_vault", json!({"password": PW})).unwrap();
    (d, s)
}

fn names(got: &Arc<std::sync::Mutex<Vec<(String, Value)>>>) -> Vec<String> {
    got.lock().unwrap().iter().map(|(n, _)| n.clone()).collect()
}

#[test]
fn a_phone_locks_by_default_when_the_app_leaves_the_screen() {
    let (_d, s) = phone();
    let st = call(&s, "status", json!({})).unwrap();
    assert_eq!(st["settings"]["leave_lock"], json!(0), "at once on a phone");
    let got = listen(&s);
    s.app_backgrounded();
    s.app_foregrounded();
    assert_eq!(names(&got), ["background", "locked", "foreground"]);
    assert_eq!(got.lock().unwrap()[1].1, json!({"reason": "away"}));
    assert_eq!(call(&s, "tree", json!({})).unwrap_err(), ApiError::Locked);
}

#[test]
fn leaving_gives_the_page_a_moment_to_save_then_locks_while_away() {
    let (_d, s) = phone();
    let got = listen(&s);
    s.app_backgrounded();
    s.tick();
    assert!(call(&s, "status", json!({})).unwrap()["unlocked"] == json!(true));
    s.pretend_away(Duration::from_secs(10));
    s.tick();
    assert_eq!(names(&got), ["background", "locked"]);
    assert_eq!(call(&s, "tree", json!({})).unwrap_err(), ApiError::Locked);
}

#[test]
fn a_computer_does_not_lock_on_leaving_unless_asked() {
    let (_d, s) = unlocked();
    let st = call(&s, "status", json!({})).unwrap();
    assert_eq!(st["settings"]["leave_lock"], json!(-1), "off on a computer");
    s.app_backgrounded();
    s.pretend_away(Duration::from_secs(3600));
    s.app_foregrounded();
    assert!(call(&s, "tree", json!({})).is_ok());
}

#[test]
fn the_leave_lock_setting_is_checked_kept_and_honoured() {
    let (d, s) = phone();
    for bad in [45, -2, 7200] {
        assert!(
            call(&s, "set_settings", json!({"leave_lock": bad})).is_err(),
            "{bad}"
        );
    }
    call(&s, "set_settings", json!({"leave_lock": 60})).unwrap();
    s.app_backgrounded();
    s.pretend_away(Duration::from_secs(30));
    s.app_foregrounded();
    assert!(call(&s, "tree", json!({})).is_ok(), "back within a minute");
    s.app_backgrounded();
    s.pretend_away(Duration::from_secs(90));
    s.app_foregrounded();
    assert_eq!(call(&s, "tree", json!({})).unwrap_err(), ApiError::Locked);
    // kept across a restart
    drop(s);
    let mut c = desktop_cfg(d.path());
    c.mobile = true;
    let s = Service::new(c);
    call(&s, "unlock", json!({"password": PW})).unwrap();
    let st = call(&s, "status", json!({})).unwrap();
    assert_eq!(st["settings"]["leave_lock"], json!(60));
    call(&s, "set_settings", json!({"leave_lock": -1})).unwrap();
    s.app_backgrounded();
    s.pretend_away(Duration::from_secs(3600));
    s.app_foregrounded();
    assert!(call(&s, "tree", json!({})).is_ok(), "off");
}

#[test]
fn the_apps_own_picker_or_face_id_prompt_is_not_leaving() {
    let (_d, s) = phone();
    call(&s, "system_sheet", json!({"open": true})).unwrap();
    s.app_backgrounded();
    s.pretend_away(Duration::from_secs(120));
    s.tick();
    s.app_foregrounded();
    assert!(
        call(&s, "tree", json!({})).is_ok(),
        "choosing a file is not leaving"
    );
    // coming back closed the sheet: the next trip counts
    s.app_backgrounded();
    s.app_foregrounded();
    assert_eq!(call(&s, "tree", json!({})).unwrap_err(), ApiError::Locked);
    // and a "picker" left open for a long time still locks
    call(&s, "unlock", json!({"password": PW})).unwrap();
    call(&s, "system_sheet", json!({})).unwrap();
    s.app_backgrounded();
    s.pretend_away(Duration::from_secs(3600));
    s.app_foregrounded();
    assert_eq!(call(&s, "tree", json!({})).unwrap_err(), ApiError::Locked);
}

#[test]
fn unlocking_during_a_trip_away_does_not_lock_again_on_return() {
    // iOS: the Face ID sheet makes the app "resign active" while the vault is being unlocked
    let (_d, s) = phone();
    call(&s, "lock", json!({})).unwrap();
    s.app_backgrounded();
    call(&s, "unlock", json!({"password": PW})).unwrap();
    s.app_foregrounded();
    assert!(call(&s, "tree", json!({})).is_ok());
}

// ------------------------------------------------------------ phones: the private copy moves

#[test]
fn repoint_bundle_follows_a_moved_app_container() {
    let d = tempdir().unwrap();
    let mut c = desktop_cfg(d.path());
    c.can_pick_paths = false; // a phone: paths come from the app shell only
    let s = Service::new(c);
    call(&s, "create_vault", json!({"password": PW})).unwrap();
    let old = d.path().join("old-container/copy.canb");
    std::fs::create_dir_all(old.parent().unwrap()).unwrap();
    s.dispatch("set_sync", &json!({"kind": "bundle"}), Some(&old))
        .unwrap();
    call(&s, "sync_now", json!({})).unwrap();
    // reinstall: the container (and the copy in it) is somewhere else now
    let new = d.path().join("new-container/copy.canb");
    std::fs::create_dir_all(new.parent().unwrap()).unwrap();
    std::fs::rename(&old, &new).unwrap();
    std::fs::remove_dir_all(old.parent().unwrap()).unwrap();
    assert!(
        call(&s, "sync_now", json!({})).is_err(),
        "the old path is gone"
    );
    s.repoint_bundle(&new).unwrap();
    call(&s, "sync_now", json!({})).unwrap();
    // saved, so it survives a restart
    let saved = std::fs::read_to_string(d.path().join("settings.json")).unwrap();
    assert!(saved.contains("new-container") && !saved.contains("old-container"));
    // a folder target is never changed by it
    let cloud = d.path().join("cloud");
    std::fs::create_dir_all(&cloud).unwrap();
    s.dispatch("set_sync", &json!({"kind": "folder"}), Some(&cloud))
        .unwrap();
    s.repoint_bundle(&new).unwrap();
    assert_eq!(call(&s, "status", json!({})).unwrap()["sync"], "folder");
    assert!(!std::fs::read_to_string(d.path().join("settings.json"))
        .unwrap()
        .contains("new-container"));
}

// ------------------------------------------------------------------ drawings
/// A drawing block as the interface writes it (ui/ink.js): two strokes, one with pressure.
/// "FChkCgoU" is x 10, y 20, pressure 50, then +5, +5, +10; "AgIEBA" is x 1, y 1, then +2, +2.
const DRAWING: &str = "```drawing\nv1 1000 600 0a1b2c3d\nk 6 p FChkCgoU\nb 3 - AgIEBA\n```";

#[test]
fn drawings_are_stored_in_the_note_kept_in_versions_and_not_searched() {
    let (d, s) = unlocked();
    let body = format!("Shopping list\n\n{DRAWING}\n\nmilk");
    let n = new_note(&s, "Sketch", &body);
    // stored exactly as drawn, encrypted with the note: nothing in clear on disk
    assert_eq!(
        call(&s, "get_note", json!({"id": n})).unwrap()["body"],
        json!(body)
    );
    for e in std::fs::read_dir(d.path().join("vault")).unwrap().flatten() {
        if e.path().is_file() {
            let raw = std::fs::read(e.path()).unwrap();
            assert!(!raw.windows(8).any(|w| w == b"FChkCgoU"), "{:?}", e.path());
        }
    }
    // a changed drawing keeps the earlier one in the note's history
    let changed = body.replace("b 3 - AgIEBA", "r 12 - AgIEBA");
    call(&s, "update_note", json!({"id": n, "body": changed})).unwrap();
    let revs = call(&s, "revisions", json!({"id": n})).unwrap();
    let rev = revs[0]["id"].as_str().unwrap().to_string();
    assert_eq!(
        call(&s, "get_revision", json!({"id": rev})).unwrap()["body"],
        json!(body)
    );
    // search finds the words, not the strokes' encoded points
    let hits = |q: &str| {
        call(&s, "search", json!({"query": q}))
            .unwrap()
            .as_array()
            .unwrap()
            .len()
    };
    assert_eq!(hits("milk"), 1);
    assert_eq!(hits("FChkCgoU"), 0);
    assert_eq!(hits("0a1b2c3d"), 0);
}

#[test]
fn export_turns_drawings_into_svg_files_and_image_links() {
    let (d, s) = unlocked();
    new_note(&s, "Sketch", &format!("Before\n\n{DRAWING}\n\nAfter\n"));
    let out = d.path().join("export");
    s.dispatch("export_markdown", &json!({}), Some(&out))
        .unwrap();
    let md = std::fs::read_to_string(out.join("Sketch.md")).unwrap();
    assert_eq!(
        md, "Before\n\n![Drawing](Sketch%20files/Drawing%201.svg)\n\nAfter\n",
        "Obsidian and other apps open the link"
    );
    let svg = std::fs::read_to_string(out.join("Sketch files/Drawing 1.svg")).unwrap();
    assert!(svg.contains("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1000 600\""));
    assert_eq!(svg.matches("<path ").count(), 2);
    assert!(
        svg.contains("k 6 p FChkCgoU"),
        "the strokes are kept in the file's metadata"
    );
    // the web version's download is a zip with the same files
    let n = call(&s, "tree", json!({})).unwrap()["notes"][0]["id"].clone();
    let r = call(&s, "export_download", json!({"ids": [n]})).unwrap();
    assert_eq!(r["mime"], json!("application/zip"));
}

#[test]
fn handwriting_recognition_is_refused_where_the_device_cannot_do_it() {
    let (_d, s) = unlocked();
    assert_eq!(
        call(&s, "status", json!({})).unwrap()["ink_text"],
        json!(false)
    );
    let e = call(
        &s,
        "recognize_ink",
        json!({"image": "iVBORw0KGgo=", "lang": "en"}),
    )
    .unwrap_err();
    assert_eq!(
        e.wire(),
        "handwriting recognition is not available on this device"
    );
    // the contract still checks the call first
    assert_eq!(
        call(&s, "recognize_ink", json!({})).unwrap_err().wire(),
        "recognize_ink: image is required"
    );
    assert_eq!(
        call(&s, "recognize_ink", json!({"image": 5}))
            .unwrap_err()
            .wire(),
        "recognize_ink: image must be string"
    );
}
