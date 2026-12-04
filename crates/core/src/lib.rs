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
pub mod json;
pub mod knowledge;
pub mod media;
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

pub use bundle::{join_from_bundle, sync_bundle};
pub use crypto::{KdfParams, KDF_DEFAULT, KDF_MIN};
pub use error::{Result, VaultError};
pub use sync::{sync_folder, SyncReport};
pub use vault::{FolderNode, NoteData, NoteEntry, Obj, Tree, Vault};
