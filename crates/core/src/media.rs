// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! Attachments: type detection from the bytes (never from the name the page sends) and
//! removal of the metadata that photos carry (camera, date, **GPS location**).
//!
//! * JPEG: drops APP1 (EXIF, XMP), APP2-APP15 except APP14 (Adobe colour), APP13 (IPTC) and
//!   COM segments. Image data is copied untouched.
//! * PNG: drops eXIf, tEXt, zTXt, iTXt and tIME chunks.
//! * WebP: drops EXIF and XMP chunks and clears their flags in VP8X.
//! * GIF and other files are stored as they are (GIF has no location metadata).
//!
//! Malformed images are refused rather than stored half-cleaned.

use crate::error::{Result, VaultError};

/// Largest attachment accepted (before encryption). Keeps every sealed object under the 8 MiB
/// file cap after base64 and padding.
pub const MAX_ATTACHMENT_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Png,
    Jpeg,
    Gif,
    Webp,
    Pdf,
    Other,
}

impl Kind {
    pub fn mime(self) -> &'static str {
        match self {
            Kind::Png => "image/png",
            Kind::Jpeg => "image/jpeg",
            Kind::Gif => "image/gif",
            Kind::Webp => "image/webp",
            Kind::Pdf => "application/pdf",
            Kind::Other => "application/octet-stream",
        }
    }
    pub fn is_image(self) -> bool {
        matches!(self, Kind::Png | Kind::Jpeg | Kind::Gif | Kind::Webp)
    }
}

/// Detect the file type from its first bytes.
pub fn sniff(b: &[u8]) -> Kind {
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        Kind::Png
    } else if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Kind::Jpeg
    } else if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") {
        Kind::Gif
    } else if b.len() >= 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        Kind::Webp
    } else if b.starts_with(b"%PDF-") {
        Kind::Pdf
    } else {
        Kind::Other
    }
}

fn bad_image() -> VaultError {
    VaultError::other("this image file is damaged and was not attached")
}

/// Detect the type and return a copy with location and camera metadata removed.
pub fn clean(b: &[u8]) -> Result<(Kind, Vec<u8>)> {
    if b.len() > MAX_ATTACHMENT_BYTES {
        return Err(VaultError::other("attachments can be at most 4 MB"));
    }
    let k = sniff(b);
    let out = match k {
        Kind::Jpeg => strip_jpeg(b)?,
        Kind::Png => strip_png(b)?,
        Kind::Webp => strip_webp(b)?,
        _ => b.to_vec(),
    };
    Ok((k, out))
}

fn strip_jpeg(b: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(b.len());
    out.extend_from_slice(&b[..2]); // SOI
    let mut i = 2;
    loop {
        // fill bytes (0xFF padding) are allowed before a marker
        while i < b.len() && b[i] == 0xFF && i + 1 < b.len() && b[i + 1] == 0xFF {
            i += 1;
        }
        if i + 2 > b.len() || b[i] != 0xFF {
            return Err(bad_image());
        }
        let marker = b[i + 1];
        match marker {
            0xD9 => {
                out.extend_from_slice(&b[i..i + 2]); // EOI without image data
                return Ok(out);
            }
            0x01 | 0xD0..=0xD7 => {
                // standalone markers
                out.extend_from_slice(&b[i..i + 2]);
                i += 2;
                continue;
            }
            _ => {}
        }
        if i + 4 > b.len() {
            return Err(bad_image());
        }
        let len = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
        if len < 2 || i + 2 + len > b.len() {
            return Err(bad_image());
        }
        let seg = &b[i..i + 2 + len];
        let drop = matches!(marker, 0xE1..=0xED | 0xEF | 0xFE); // APP1-APP13, APP15, COM
        if !drop {
            out.extend_from_slice(seg);
        }
        i += 2 + len;
        if marker == 0xDA {
            // start of scan: the rest is entropy-coded image data (and any later segments,
            // which carry no metadata in practice); copy it unchanged
            out.extend_from_slice(&b[i..]);
            return Ok(out);
        }
    }
}

fn strip_png(b: &[u8]) -> Result<Vec<u8>> {
    let mut out = b[..8].to_vec();
    let mut i = 8;
    let mut saw_end = false;
    while i < b.len() {
        if i + 12 > b.len() {
            return Err(bad_image());
        }
        let len = u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]) as usize;
        if len > b.len() || i + 12 + len > b.len() {
            return Err(bad_image());
        }
        let typ = &b[i + 4..i + 8];
        let chunk = &b[i..i + 12 + len];
        let drop = matches!(typ, b"eXIf" | b"tEXt" | b"zTXt" | b"iTXt" | b"tIME");
        if !drop {
            out.extend_from_slice(chunk);
        }
        i += 12 + len;
        if typ == b"IEND" {
            saw_end = true;
            break;
        }
    }
    if !saw_end {
        return Err(bad_image());
    }
    Ok(out)
}

fn strip_webp(b: &[u8]) -> Result<Vec<u8>> {
    let riff_len = u32::from_le_bytes([b[4], b[5], b[6], b[7]]) as usize;
    if riff_len < 4 || riff_len + 8 > b.len() {
        return Err(bad_image());
    }
    let body = &b[12..8 + riff_len];
    let mut chunks = Vec::new();
    let mut i = 0;
    while i < body.len() {
        if i + 8 > body.len() {
            return Err(bad_image());
        }
        let id = &body[i..i + 4];
        let len = u32::from_le_bytes([body[i + 4], body[i + 5], body[i + 6], body[i + 7]]) as usize;
        let padded = len + (len & 1);
        if len > body.len() || i + 8 + padded > body.len() {
            return Err(bad_image());
        }
        if id != b"EXIF" && id != b"XMP " {
            let mut c = body[i..i + 8 + padded].to_vec();
            if id == b"VP8X" && c.len() > 8 {
                c[8] &= !0x0C; // clear the EXIF (0x08) and XMP (0x04) flags
            }
            chunks.extend_from_slice(&c);
        }
        i += 8 + padded;
    }
    let mut out = Vec::with_capacity(12 + chunks.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&((4 + chunks.len()) as u32).to_le_bytes());
    out.extend_from_slice(b"WEBP");
    out.extend_from_slice(&chunks);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffing_ignores_names() {
        assert_eq!(sniff(b"%PDF-1.7"), Kind::Pdf);
        assert_eq!(sniff(b"hello"), Kind::Other);
        assert_eq!(sniff(b"GIF89a...."), Kind::Gif);
    }
}
