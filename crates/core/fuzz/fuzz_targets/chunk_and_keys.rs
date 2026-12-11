// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! Format v2: an attachment part and the sealed list of earlier master keys. Any bytes must
//! be refused without a panic; anything sealed must open again to exactly what went in.
#![no_main]
use ctrlaltnotes_core::crypto::Zeroizing;
use ctrlaltnotes_core::crypto::{
    open_chunk, open_prev_keys, seal_chunk, seal_prev_keys, MAX_PREV_KEYS,
};
use libfuzzer_sys::fuzz_target;

const KEY: [u8; 32] = [7; 32];
const ID: &str = "00112233445566778899aabbccddeeff";

fuzz_target!(|data: &[u8]| {
    // hostile bytes
    let _ = open_chunk(&KEY, ID, data);
    let _ = open_prev_keys(&KEY, data, b"aad");
    // round trips
    if let Ok(sealed) = seal_chunk(&KEY, ID, data) {
        assert_eq!(
            &open_chunk(&KEY, ID, &sealed).expect("a sealed part must open")[..],
            data
        );
        assert!(open_chunk(&KEY, "ffeeddccbbaa99887766554433221100", &sealed).is_err());
    }
    let keys: Vec<Zeroizing<[u8; 32]>> = data
        .chunks_exact(32)
        .take(MAX_PREV_KEYS)
        .map(|c| {
            let mut k = Zeroizing::new([0u8; 32]);
            k.copy_from_slice(c);
            k
        })
        .collect();
    let sealed = seal_prev_keys(&KEY, &keys, b"aad").expect("seal");
    let back = open_prev_keys(&KEY, &sealed, b"aad").expect("open");
    assert_eq!(back.len(), keys.len());
    assert!(back.iter().zip(&keys).all(|(a, b)| a[..] == b[..]));
    assert!(open_prev_keys(&KEY, &sealed, b"other").is_err());
});
