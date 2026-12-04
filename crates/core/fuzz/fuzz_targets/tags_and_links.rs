// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! #tags and [[links]] are read from every note to build the tag list, backlinks and the
//! graph: any text must be indexed without a panic and within the stated limits.
#![no_main]
use ctrlaltnotes_core::knowledge::{links, tags, MAX_LINK_CHARS, MAX_TAG_CHARS};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|s: &str| {
    for t in tags(s) {
        let n = t.chars().count();
        assert!(n >= 1 && n <= MAX_TAG_CHARS, "tag length {n}");
        assert!(t.chars().any(|c| c.is_alphabetic()));
        assert!(t.chars().all(|c| c.is_alphanumeric() || "_-/".contains(c)));
    }
    for l in links(s) {
        assert!(!l.is_empty() && l.chars().count() <= MAX_LINK_CHARS);
        assert!(!l.contains(['\n', '[', ']']) && l == l.trim());
    }
});
