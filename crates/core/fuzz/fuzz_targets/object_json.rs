// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! Every decrypted object is validated field by field (notes with their flags and note lock,
//! folders, saved versions, attachments). Any JSON must be accepted or refused without a
//! panic, and an accepted object must read back identically after it is written again.
#![no_main]
use libfuzzer_sys::fuzz_target;

const TYPES: [u8; 5] = [b'N', b'F', b'R', b'A', b'S'];

fuzz_target!(|data: &[u8]| {
    if let Some((&t, json)) = data.split_first() {
        let _ = ctrlaltnotes_core::fuzzing::object_json(TYPES[t as usize % TYPES.len()], json);
    }
});
