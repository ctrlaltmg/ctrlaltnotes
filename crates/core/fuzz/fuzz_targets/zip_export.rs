// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! The ZIP export writer: names and contents come from notes, so any of them must give a
//! well-formed archive (or a clean error), never a panic or a mismatched directory.
#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    ctrlaltnotes_core::fuzzing::zip_export(data);
});
