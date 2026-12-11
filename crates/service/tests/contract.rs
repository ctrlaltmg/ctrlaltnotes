// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! The command contract stays in step with the dispatcher, the interface, the desktop shell
//! and the API reference, and refuses calls that do not match it.
use ctrlaltnotes_service::contract::{check, find, COMMANDS};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

const LIB: &str = include_str!("../src/lib.rs");
/// The interface's modules (every one that calls the service).
const UI_MODULES: &[&str] = &[
    include_str!("../../../ui/core.js"),
    include_str!("../../../ui/passwords.js"),
    include_str!("../../../ui/screens.js"),
    include_str!("../../../ui/sidebar.js"),
    include_str!("../../../ui/menus.js"),
    include_str!("../../../ui/settings.js"),
    include_str!("../../../ui/editor.js"),
    include_str!("../../../ui/attachments.js"),
    include_str!("../../../ui/extras.js"),
    include_str!("../../../ui/main.js"),
];
const IMPORT_JS: &str = include_str!("../../../ui/import.js");
const API_DOC: &str = include_str!("../../../docs/technical/08-api-reference.md");

fn quoted_after<'a>(s: &'a str, pat: &str) -> Vec<&'a str> {
    s.match_indices(pat)
        .filter_map(|(i, _)| {
            let rest = &s[i + pat.len()..];
            let end = rest.find('"')?;
            Some(&rest[..end])
        })
        .collect()
}

/// The match arms of `dispatch` (plus `sync_now`, handled before it), with the arguments each
/// arm reads.
fn dispatcher() -> BTreeMap<String, BTreeSet<String>> {
    let start = LIB.find("    pub fn dispatch(").unwrap();
    let body = &LIB[start..];
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut cur: Vec<String> = Vec::new();
    for line in body.lines() {
        let t = line.trim_start();
        let indent = line.len() - t.len();
        if indent == 12 && t.starts_with('"') && t.contains("=>") {
            cur = t
                .split("=>")
                .next()
                .unwrap()
                .split('|')
                .map(|x| x.trim().trim_matches('"').to_string())
                .collect();
            for c in &cur {
                out.entry(c.clone()).or_default();
            }
        } else if indent == 4 && t == "}" {
            break;
        }
        for pat in ["(a, \"", "a.get(\"", "flag(\""] {
            for arg in quoted_after(line, pat) {
                for c in &cur {
                    out.get_mut(c).unwrap().insert(arg.to_string());
                }
            }
        }
    }
    out.insert("sync_now".into(), ["auto".to_string()].into());
    out
}

#[test]
fn every_dispatched_command_is_in_the_contract_and_back() {
    let d = dispatcher();
    let have: BTreeSet<&str> = d.keys().map(String::as_str).collect();
    let want: BTreeSet<&str> = COMMANDS.iter().map(|c| c.name).collect();
    assert_eq!(have, want);
}

#[test]
fn every_argument_the_dispatcher_reads_is_declared() {
    for (cmd, args) in dispatcher() {
        let c = find(&cmd).unwrap();
        for a in args {
            assert!(
                c.args.iter().any(|x| x.name == a),
                "{cmd} reads {a}, not in the contract"
            );
        }
    }
}

/// Split at commas that are not inside brackets: `a: f(x, y), b` -> [`a: f(x, y)`, ` b`].
fn top_level_commas(s: &str) -> Vec<&str> {
    let (mut out, mut depth, mut from) = (Vec::new(), 0i32, 0);
    for (i, ch) in s.char_indices() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                out.push(&s[from..i]);
                from = i + 1;
            }
            _ => {}
        }
    }
    out.push(&s[from..]);
    out
}

#[test]
fn every_call_in_the_interface_matches_the_contract() {
    let mut calls = 0;
    let mut sources: Vec<(&str, &str)> = Vec::new();
    for m in UI_MODULES {
        sources.push((m, "A('"));
        sources.push((m, "api('"));
    }
    sources.push((IMPORT_JS, "call('"));
    for (src, f) in sources {
        for (i, _) in src.match_indices(f) {
            let rest = &src[i + f.len()..];
            let name = &rest[..rest.find('\'').unwrap()];
            let c = find(name).unwrap_or_else(|| panic!("the interface calls unknown {name}"));
            calls += 1;
            // literal argument objects: `{ a, b: x, c }` (shorthand and `key:` forms)
            let after = &rest[name.len() + 1..];
            if let Some(obj) = after.strip_prefix(", {") {
                let obj = &obj[..obj.find('}').unwrap()];
                if obj.contains('[') && obj.trim_start().starts_with('[') {
                    continue; // computed key, e.g. set_settings({ [key]: value })
                }
                for part in top_level_commas(obj) {
                    let key = part.split(':').next().unwrap().trim();
                    if key.is_empty() {
                        continue;
                    }
                    assert!(
                        c.args.iter().any(|a| a.name == key),
                        "the interface sends {key} to {name}, not in the contract"
                    );
                }
            }
        }
    }
    assert!(
        calls > 60,
        "found only {calls} calls: the pattern no longer matches"
    );
}

#[test]
fn the_api_reference_lists_every_command() {
    for c in COMMANDS {
        assert!(
            API_DOC.contains(&format!("`{}`", c.name)),
            "{} is missing from 08-api-reference.md",
            c.name
        );
    }
}

fn m(v: Value) -> serde_json::Map<String, Value> {
    v.as_object().unwrap().clone()
}

#[test]
fn calls_that_do_not_match_are_refused() {
    let id = "0123456789abcdef0123456789abcdef";
    assert!(check("get_note", &m(json!({ "id": id }))).is_ok());
    assert!(check("get_note", &m(json!({}))).is_err(), "missing");
    assert!(
        check("get_note", &m(json!({ "id": "x" }))).is_err(),
        "not an id"
    );
    assert!(
        check("get_note", &m(json!({ "id": id, "extra": 1 }))).is_err(),
        "unknown"
    );
    assert!(check("no_such_command", &m(json!({}))).is_err());
    assert!(
        check("create_note", &m(json!({ "parent": null }))).is_ok(),
        "null optional"
    );
    assert!(check("set_note_flags", &m(json!({ "id": id, "pinned": "yes" }))).is_err());
    assert!(check("export_markdown", &m(json!({ "ids": [id, "zz"] }))).is_err());
    assert!(check(
        "import_files",
        &m(json!({ "files": [{ "path": "a", "text": "b", "x": 1 }] }))
    )
    .is_err());
    assert!(check("set_settings", &m(json!({ "auto_lock": "5" }))).is_err());
}
