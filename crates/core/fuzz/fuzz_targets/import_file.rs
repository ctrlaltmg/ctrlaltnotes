// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! Importing from other apps reads files the user picked: any path and text must parse
//! without a panic, and the result must stay inside the limits the vault enforces.
#![no_main]
use ctrlaltnotes_core::import::{
    parse_file, MAX_IMPORT_DEPTH, MAX_NOTES_PER_FILE, MAX_REFS_PER_NOTE,
};
use ctrlaltnotes_core::vault::{MAX_BODY_BYTES, MAX_NAME_CHARS};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    // the first line is the file path, the rest its contents
    let (path, body) = text.split_once('\n').unwrap_or((&text, ""));
    for p in [
        path.to_string(),
        format!("{path}.md"),
        format!("{path}.json"),
    ] {
        let (notes, _skipped) = parse_file(&p, body);
        assert!(notes.len() <= MAX_NOTES_PER_FILE);
        for n in notes {
            assert!(!n.title.is_empty() && n.title.chars().count() <= MAX_NAME_CHARS);
            assert!(n.body.len() <= MAX_BODY_BYTES);
            assert!(n.folders.len() <= MAX_IMPORT_DEPTH);
            // links to files never climb out of the import
            assert!(n.refs.len() <= MAX_REFS_PER_NOTE);
            for (link, path) in &n.refs {
                assert!(!link.is_empty() && !path.is_empty());
                assert!(
                    path.split('/')
                        .all(|s| !s.is_empty() && s != ".." && s != "."),
                    "{path}"
                );
            }
            for f in &n.folders {
                assert!(!f.is_empty() && f != "." && f != ".." && !f.contains(['/', '\\']));
            }
        }
    }
});
