// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! CtrlAltNotes core: end-to-end encrypted Markdown vault (format v1).
//!
//! * `crypto`  – Argon2id, HKDF-SHA256, ChaCha20-Poly1305, sealed object files
//! * `vault`   – folders / notes, unlock / lock, recovery key, password change, export
//! * `sync`    – hybrid-logical-clock merge against a folder mirrored by any cloud client
//! * `bundle`  – single-file sync target (for clouds/pickers that handle one file at a time)
//!
#![forbid(unsafe_code)]

pub mod bundle;
pub mod crypto;
pub mod error;
pub mod fsutil;
pub mod import;
pub mod ink;
pub mod json;
pub mod knowledge;
pub mod media;
pub mod merge;
pub mod policy;
pub mod quick;
pub mod sync;
pub mod vault;
pub mod zip;

/// Entry points for the fuzz targets in `crates/core/fuzz`. Only built with the `fuzzing`
/// feature, which the apps never enable.
#[cfg(feature = "fuzzing")]
#[doc(hidden)]
pub mod fuzzing {
    use std::path::Path;

    /// Bundle reader (bundle files come from untrusted cloud storage).
    pub fn bundle_unpack(blob: &[u8], dest: &Path) -> crate::Result<()> {
        crate::bundle::unpack(blob, dest)
    }

    /// Length-prefix padding check run on every decrypted object.
    pub fn unpad(padded: &[u8]) -> crate::Result<&[u8]> {
        crate::crypto::unpad(padded)
    }

    /// Security-key slot file (`quick.json`): any bytes are refused cleanly or give a slot
    /// whose fields passed validation.
    pub fn quick_file(raw: &[u8]) -> bool {
        match crate::quick::parse(raw) {
            Ok((meta, vault_id, _)) => {
                assert!(meta.validate().is_ok() && crate::crypto::is_hex32(&vault_id));
                true
            }
            Err(_) => false,
        }
    }

    /// ZIP export writer: entries cut from the input. Whatever it accepts must be a ZIP whose
    /// local headers, central directory and end record agree with the entries given.
    pub fn zip_export(input: &[u8]) {
        let u16at = |b: &[u8], i: usize| u16::from_le_bytes([b[i], b[i + 1]]) as usize;
        let u32at =
            |b: &[u8], i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]) as usize;
        let (when, mut rest) = match input.split_first() {
            Some((w, r)) => (i64::from(*w) * 40_000_000, r),
            None => return,
        };
        let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
        while let Some((&nl, r)) = rest.split_first() {
            if entries.len() >= 64 {
                break;
            }
            let nl = usize::from(nl).min(r.len());
            let name = String::from_utf8_lossy(&r[..nl]).into_owned();
            let r = &r[nl..];
            let dl = r
                .first()
                .map_or(0, |b| usize::from(*b) * 4)
                .min(r.len().saturating_sub(1));
            let data = r.get(1..1 + dl).unwrap_or(&[]).to_vec();
            rest = r.get(1 + dl..).unwrap_or(&[]);
            entries.push((name, data));
        }
        let Ok(z) = crate::zip::build(&entries, when) else {
            return;
        };
        let end = z.len() - 22;
        assert_eq!(&z[end..end + 4], b"PK\x05\x06");
        assert_eq!(u16at(&z, end + 10), entries.len());
        let (cd_len, cd_off) = (u32at(&z, end + 12), u32at(&z, end + 16));
        assert_eq!(cd_off + cd_len, end);
        let (mut p, mut c) = (0usize, cd_off);
        for (name, data) in &entries {
            assert_eq!(&z[p..p + 4], b"PK\x03\x04");
            assert_eq!(u32at(&z, p + 18), data.len());
            let nl = u16at(&z, p + 26);
            assert_eq!(&z[p + 30..p + 30 + nl], name.as_bytes());
            assert_eq!(&z[p + 30 + nl..p + 30 + nl + data.len()], &data[..]);
            assert_eq!(&z[c..c + 4], b"PK\x01\x02");
            assert_eq!(
                u32at(&z, c + 42),
                p,
                "central entry points at its local header"
            );
            assert_eq!(&z[c + 46..c + 46 + nl], name.as_bytes());
            p += 30 + nl + data.len();
            c += 46 + nl;
        }
        assert_eq!(p, cd_off);
        assert_eq!(c, end);
    }

    /// Validation of a decrypted object (notes, folders, saved versions, attachments). On
    /// success the object must serialise and read back to exactly the same value.
    pub fn object_json(typ: u8, json: &[u8]) -> bool {
        const ID: &str = "0123456789abcdef0123456789abcdef";
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(json) else {
            return false;
        };
        match crate::vault::Obj::from_value_for_fuzzing(&v, typ, ID) {
            Ok(o) => {
                let again = crate::vault::Obj::from_value_for_fuzzing(&o.to_value(), typ, ID);
                assert_eq!(again.as_ref(), Ok(&o), "object does not round-trip");
                true
            }
            Err(_) => false,
        }
    }
}

pub use bundle::{bundle_plan, join_from_bundle, sync_bundle, BundleSync};
pub use crypto::{KdfParams, KDF_DEFAULT, KDF_MIN};
pub use error::{Result, VaultError};
pub use sync::{
    apply_sync, plan_sync, scan_remote, sync_folder, RemoteScan, SyncPlan, SyncReport,
    TOMBSTONE_KEEP_MS,
};
pub use vault::{FolderNode, NoteData, NoteEntry, Obj, Tree, Vault};
