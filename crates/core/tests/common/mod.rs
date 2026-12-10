// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
#![allow(dead_code)]
use ctrlaltnotes_core::{KdfParams, Vault, KDF_MIN};
use std::path::{Path, PathBuf};

/// The vault password for tests: random for each test run, the same for every call within it.
pub fn pw() -> &'static str {
    static PW: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    PW.get_or_init(fresh_password)
}
pub const FAST: KdfParams = KDF_MIN;

/// A new, random password for password-change tests (never a fixed value in the code).
pub fn fresh_password() -> String {
    format!(
        "test password {}",
        hex::encode(ctrlaltnotes_core::crypto::random_bytes::<12>())
    )
}

pub fn new_vault(dir: &Path) -> (Vault, String) {
    Vault::create(dir, pw(), Some(FAST)).expect("create")
}

pub fn objects(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir.join("objects"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "can"))
        .collect();
    v.sort();
    v
}

/// Deterministic xorshift PRNG for reproducible fuzz-style tests.
pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}
