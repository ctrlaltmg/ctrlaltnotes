// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! Attachments are cleaned of photo metadata before they are stored. Any bytes must be
//! cleaned or refused without a panic; a cleaned file keeps its type, holds none of the
//! removed metadata, and cleaning it again changes nothing.
#![no_main]
use ctrlaltnotes_core::media::{clean, sniff, Kind};
use libfuzzer_sys::fuzz_target;

fn png_chunks(b: &[u8]) -> Vec<[u8; 4]> {
    let mut out = Vec::new();
    let mut i = 8;
    while i + 12 <= b.len() {
        let len = u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]) as usize;
        out.push([b[i + 4], b[i + 5], b[i + 6], b[i + 7]]);
        i = match i.checked_add(12 + len) {
            Some(n) => n,
            None => break,
        };
    }
    out
}

fuzz_target!(|data: &[u8]| {
    if let Ok((kind, out)) = clean(data) {
        assert_eq!(sniff(&out), kind, "cleaning must not change the type");
        let (k2, out2) = clean(&out).expect("a cleaned file must stay valid");
        assert_eq!(
            (k2, &out2),
            (kind, &out),
            "cleaning twice must change nothing"
        );
        if kind == Kind::Png {
            for c in png_chunks(&out) {
                assert!(!matches!(
                    &c,
                    b"eXIf" | b"tEXt" | b"zTXt" | b"iTXt" | b"tIME"
                ));
            }
        }
    }
});
