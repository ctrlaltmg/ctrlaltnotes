// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! Three-way merge of note text (what sync does when two devices edited the same note). Any
//! text must be handled without a panic, and the result must not depend on which device is
//! "a": merge3(base, a, b) == merge3(base, b, a). One side unchanged gives the other side.
//! A merge must keep each side's whole text where the other did not change anything.
#![no_main]
use ctrlaltnotes_core::merge::merge3;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let s = String::from_utf8_lossy(data);
    let mut parts = s.splitn(3, '\u{0}');
    let (base, a, b) = (
        parts.next().unwrap_or(""),
        parts.next().unwrap_or(""),
        parts.next().unwrap_or(""),
    );
    let m = merge3(base, a, b);
    assert_eq!(m, merge3(base, b, a), "the result depends on the order");
    assert_eq!(merge3(base, base, b).as_deref(), Some(b));
    assert_eq!(merge3(base, a, base).as_deref(), Some(a));
    assert_eq!(merge3(base, a, a).as_deref(), Some(a));
    if let Some(m) = m {
        // merging the result again with either side changes nothing
        assert_eq!(merge3(a, a, &m).as_deref(), Some(m.as_str()));
        assert_eq!(merge3(b, &m, b).as_deref(), Some(m.as_str()));
    }
});
