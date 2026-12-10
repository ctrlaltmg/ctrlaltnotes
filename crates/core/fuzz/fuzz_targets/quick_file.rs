// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! quick.json lives in the local vault folder, but is still parsed as untrusted: any bytes must
//! be refused cleanly, never panic.
#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = ctrlaltnotes_core::fuzzing::quick_file(data);
});
