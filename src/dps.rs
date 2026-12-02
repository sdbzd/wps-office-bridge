//! Read and write WPS Presentation (`.dps`) documents.
//!
//! `.dps` is **not one container**. WPS writes it two ways, and the reader
//! must look at the magic before assuming either:
//!
//! | magic | container | main payload |
//! |---|---|---|
//! | `D0CF11E0A1B11AE1` | OLE2 | `PowerPoint Document` stream (MS-PPT) |
//! | `504B0304` | ZIP | `ppt/presentation.xml` (OOXML) |
//!
//! Measured on `newfile.dps` (53,248 bytes, OLE2) and `rich.dps`
//! (34,465 bytes, ZIP). `SaveAs(..., 0)` writes OOXML for `.dps` even when
//! the extension is `.dps`, so the two are not interchangeable.
//!
//! # ZIP layout
//!
//! `rich.dps` has 53 entries; the central directory starts at 30,516 and is
//! 3,927 bytes. The first entry is a directory (`ppt/`), then the
//! `ppt/presentation.xml` and its parts.
//!
//! # L3
//!
//! The OLE2 form is handled exactly like `.et`: the `PowerPoint Document`
//! stream is a record stream, and an in-place write replaces only the bytes
//! of the edited record. The ZIP form is rebuilt from its entries, which is
//! L2: the compressed bytes change, so the file is not byte-identical.

use std::path::Path;

use crate::container::{self, Stream};
use crate::errors::{WpsError, WpsFormatError};

/// OLE2 magic.
pub const OLE2_MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
/// ZIP local-file-header magic.
pub const ZIP_MAGIC: [u8; 4] = [0x50, 0x4B, 0x03, 0x04];

/// Name of the main stream in an OLE2 `.dps`.
pub const STREAM_POWERPOINT: &str = "PowerPoint Document";

/// Which container a `.dps` file uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// OLE2 with a `PowerPoint Document` stream.
    Ole2,
    /// ZIP/OOXML.
    Zip,
}

/// The container a byte buffer uses, from its magic.
///
/// # Errors
///
/// Returns [`WpsError::Unsupported`] when the buffer is neither OLE2
/// nor ZIP.
pub fn detect_container(bytes: &[u8]) -> Result<Kind, WpsError> {
    if bytes.starts_with(&OLE2_MAGIC) {
        return Ok(Kind::Ole2);
    }
    if bytes.starts_with(&ZIP_MAGIC) {
        return Ok(Kind::Zip);
    }
    Err(WpsError::Unsupported("not an OLE2 or ZIP container".into()))
}

/// A `.dps` presentation.
///
/// The OLE2 form keeps every stream, so its L3 write is byte-exact; the ZIP
/// form keeps every entry, so its L2 write reproduces the document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Presentation {
    /// The OLE2 form.
    Ole2(container::Container),
    /// The ZIP form.
    Zip(Zip),
}

/// One entry of a ZIP archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZipEntry {
    /// The entry's path inside the archive.
    pub name: String,
    /// The entry's uncompressed bytes.
    pub bytes: Vec<u8>,
    /// Whether the entry is a directory.
    pub directory: bool,
}

/// A ZIP archive, kept as its entries.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Zip {
    /// Every entry, in archive order.
    pub entries: Vec<ZipEntry>,
}

impl Zip {
    /// The entry at `name`, if present.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&ZipEntry> {
        self.entries.iter().find(|e| e.name == name)
    }

    /// The entry's bytes, if present.
    #[must_use]
    pub fn bytes(&self, name: &str) -> Option<&[u8]> {
        self.get(name).map(|e| e.bytes.as_slice())
    }

    /// Rebuild the archive, compressing each entry with DEFLATE.
    ///
    /// The ZIP form of `.dps` has no in-place writer: each entry is a
    /// DEFLATE stream, so changing one byte changes the whole entry's
    /// compressed bytes. Rebuilding is therefore the only way to write it,
    /// and it is L2 rather than L3 — the file is a valid document, but not
    /// byte-identical to the original.
    ///
    /// A directory entry is stored, never deflated: its payload is empty and
    /// a deflate stream of nothing is larger than the empty entry.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for entry in &self.entries {
            append_zip_entry(
                &mut out,
                &mut central,
                &entry.name,
                &entry.bytes,
                entry.directory,
            );
        }
        let central_offset = out.len() as u32;
        let central_size = central.len() as u32;
        out.extend_from_slice(&central);
        // End of central directory.
        out.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(self.entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(self.entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&central_size.to_le_bytes());
        out.extend_from_slice(&central_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }
}

/// Append an entry using the crate's classic ZIP encoding.
pub(crate) fn append_zip_entry(
    out: &mut Vec<u8>,
    central: &mut Vec<u8>,
    name: &str,
    bytes: &[u8],
    directory: bool,
) {
    let name = name.as_bytes();
    let crc = crc32(bytes);
    let uncompressed = bytes.len() as u32;
    let (method, payload) = if directory || bytes.is_empty() {
        (0u16, std::borrow::Cow::Borrowed(bytes))
    } else {
        let deflated = miniz_oxide::deflate::compress_to_vec(bytes, 6);
        // Stored is smaller when the data does not compress; keep
        // whichever is shorter so the archive stays small.
        if deflated.len() < bytes.len() {
            (8u16, std::borrow::Cow::Owned(deflated))
        } else {
            (0u16, std::borrow::Cow::Borrowed(bytes))
        }
    };
    let compressed = payload.len() as u32;
    let offset = out.len() as u32;
    // Local file header, no extra field.
    out.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
    out.extend_from_slice(&20u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // flags
    out.extend_from_slice(&method.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // time
    out.extend_from_slice(&0u16.to_le_bytes()); // date
    out.extend_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&compressed.to_le_bytes());
    out.extend_from_slice(&uncompressed.to_le_bytes());
    out.extend_from_slice(&(name.len() as u16).to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(name);
    out.extend_from_slice(&payload);

    // Central directory entry.
    central.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
    central.extend_from_slice(&20u16.to_le_bytes());
    central.extend_from_slice(&20u16.to_le_bytes());
    central.extend_from_slice(&0u16.to_le_bytes()); // flags
    central.extend_from_slice(&method.to_le_bytes());
    central.extend_from_slice(&0u16.to_le_bytes()); // time
    central.extend_from_slice(&0u16.to_le_bytes()); // date
    central.extend_from_slice(&crc.to_le_bytes());
    central.extend_from_slice(&compressed.to_le_bytes());
    central.extend_from_slice(&uncompressed.to_le_bytes());
    central.extend_from_slice(&(name.len() as u16).to_le_bytes());
    central.extend_from_slice(&0u16.to_le_bytes());
    central.extend_from_slice(&0u16.to_le_bytes());
    central.extend_from_slice(&0u16.to_le_bytes());
    central.extend_from_slice(&0u16.to_le_bytes());
    central.extend_from_slice(&0u32.to_le_bytes());
    central.extend_from_slice(&offset.to_le_bytes());
    central.extend_from_slice(name);
}

/// CRC-32 (the ZIP polynomial), for the rebuilt archive's headers.
pub(crate) fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in bytes {
        crc ^= byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

impl Presentation {
    /// Open a `.dps` from a path.
    ///
    /// # Errors
    ///
    /// Returns [`WpsError::Io`] when the file cannot be read, and
    /// [`WpsError::Unsupported`] when the container is neither form.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, WpsError> {
        Self::from_bytes(&std::fs::read(path)?)
    }

    /// Read a `.dps` from an in-memory buffer.
    ///
    /// # Errors
    ///
    /// See [`Presentation::open`].
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, WpsError> {
        match detect_container(bytes)? {
            Kind::Ole2 => Ok(Self::Ole2(container::Container::from_bytes(bytes)?)),
            Kind::Zip => Ok(Self::Zip(Zip::from_bytes(bytes)?)),
        }
    }

    /// Which container this presentation uses.
    #[must_use]
    pub fn container(&self) -> Kind {
        match self {
            Self::Ole2(_) => Kind::Ole2,
            Self::Zip(_) => Kind::Zip,
        }
    }

    /// The OLE2 container, when this is the OLE2 form.
    #[must_use]
    pub fn ole2(&self) -> Option<&container::Container> {
        match self {
            Self::Ole2(container) => Some(container),
            Self::Zip(_) => None,
        }
    }

    /// The ZIP archive, when this is the ZIP form.
    #[must_use]
    pub fn zip(&self) -> Option<&Zip> {
        match self {
            Self::Zip(zip) => Some(zip),
            Self::Ole2(_) => None,
        }
    }

    /// The `PowerPoint Document` stream, when this is the OLE2 form.
    #[must_use]
    pub fn stream(&self, name: &str) -> Option<&Stream> {
        match self {
            Self::Ole2(container) => container.get(name),
            Self::Zip(_) => None,
        }
    }

    /// Write the OLE2 form in place, preserving every byte outside the
    /// edited streams.
    ///
    /// # Errors
    ///
    /// Returns [`WpsError::Write`] for the ZIP form, which has no in-place
    /// writer, and the container's own errors otherwise.
    pub fn write_in_place(&self, path: impl AsRef<Path>) -> Result<(), WpsError> {
        match self {
            Self::Ole2(container) => container.write_in_place(path),
            Self::Zip(_) => Err(WpsError::Write(
                "the ZIP form has no in-place writer; rebuild it instead".into(),
            )),
        }
    }
}

impl Zip {
    /// Read a ZIP archive's entries.
    ///
    /// Only stored (`method 0`) and deflated (`method 8`) entries are
    /// decompressed; anything else is rejected as unsupported rather than
    /// silently dropped.
    ///
    /// # Errors
    ///
    /// Returns [`WpsError::Unsupported`] when the central directory is
    /// missing or an entry uses an unsupported method.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, WpsError> {
        Self::read_entries(bytes, |_| true)
    }

    /// Index all entry names while loading just the selected payloads.
    pub(crate) fn read_entries(
        bytes: &[u8],
        load: impl Fn(&str) -> bool,
    ) -> Result<Self, WpsError> {
        let eocd = find_eocd(bytes)
            .ok_or_else(|| WpsError::Unsupported("no ZIP end of central directory".into()))?;
        let count = read_u16(bytes, eocd + 10)? as usize;
        let dir_offset = read_u32(bytes, eocd + 16)? as usize;
        let mut entries = Vec::with_capacity(count);
        let mut at = dir_offset;
        for _ in 0..count {
            if read_u32(bytes, at)? != 0x0201_4B50 {
                return Err(WpsError::Unsupported("bad ZIP central directory".into()));
            }
            let method = read_u16(bytes, at + 10)?;
            let compressed = read_u32(bytes, at + 20)? as usize;
            let uncompressed = read_u32(bytes, at + 24)? as usize;
            let name_len = read_u16(bytes, at + 28)? as usize;
            let extra_len = read_u16(bytes, at + 30)? as usize;
            let comment_len = read_u16(bytes, at + 32)? as usize;
            let local_offset = read_u32(bytes, at + 42)? as usize;
            let name = String::from_utf8_lossy(
                bytes
                    .get(at + 46..at + 46 + name_len)
                    .ok_or_else(|| WpsFormatError::Truncated("ZIP name".into()))?,
            )
            .to_string();
            let directory = name.ends_with('/');
            let bytes_out = if load(&name) {
                let flags = read_u16(bytes, at + 8)?;
                if flags & 1 != 0 {
                    return Err(WpsError::Encrypted(name));
                }
                let payload = local_payload(bytes, local_offset, compressed)?;
                match method {
                    0 if payload.len() == uncompressed => payload.to_vec(),
                    0 => return Err(WpsFormatError::Truncated(name).into()),
                    8 => inflate(payload, uncompressed)?,
                    other => {
                        return Err(WpsError::Unsupported(format!(
                            "ZIP compression method {other}"
                        )));
                    }
                }
            } else {
                Vec::new()
            };
            entries.push(ZipEntry {
                name,
                bytes: bytes_out,
                directory,
            });
            at += 46 + name_len + extra_len + comment_len;
        }
        Ok(Self { entries })
    }
}

/// Find the end-of-central-directory record.
pub(crate) fn find_eocd(bytes: &[u8]) -> Option<usize> {
    let magic = [0x50, 0x4B, 0x05, 0x06];
    let from = bytes.len().saturating_sub(0xFFFF + 22);
    (from..=bytes.len().saturating_sub(4)).rev().find(|&at| {
        bytes.get(at..at + 4) == Some(&magic[..])
            && read_u16(bytes, at + 20).is_ok_and(|len| at + 22 + len as usize == bytes.len())
    })
}

/// The compressed payload of a local file entry.
fn local_payload(bytes: &[u8], local_offset: usize, compressed: usize) -> Result<&[u8], WpsError> {
    if read_u32(bytes, local_offset)? != 0x0403_4B50 {
        return Err(WpsError::Unsupported("bad ZIP local header".into()));
    }
    let name_len = read_u16(bytes, local_offset + 26)? as usize;
    let extra_len = read_u16(bytes, local_offset + 28)? as usize;
    let start = local_offset + 30 + name_len + extra_len;
    let end = start
        .checked_add(compressed)
        .ok_or_else(|| WpsFormatError::Truncated("ZIP payload".into()))?;
    bytes
        .get(start..end)
        .ok_or_else(|| WpsFormatError::Truncated("ZIP payload".into()).into())
}

/// Inflate a raw DEFLATE stream.
///
/// `expected` is the central directory's uncompressed size; the output must
/// match it exactly, so a truncated or corrupt stream is reported rather
/// than silently accepted.
pub(crate) fn inflate(payload: &[u8], expected: usize) -> Result<Vec<u8>, WpsError> {
    let out = miniz_oxide::inflate::decompress_to_vec_with_limit(payload, expected)
        .map_err(|e| WpsError::Unsupported(format!("ZIP deflate: {e:?}")))?;
    if out.len() != expected {
        return Err(WpsError::Unsupported(format!(
            "ZIP deflate produced {} bytes, expected {expected}",
            out.len()
        )));
    }
    Ok(out)
}

pub(crate) fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, WpsError> {
    let end = offset
        .checked_add(2)
        .ok_or_else(|| WpsFormatError::Truncated("ZIP".into()))?;
    let slice = bytes
        .get(offset..end)
        .ok_or_else(|| WpsFormatError::Truncated("ZIP".into()))?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

pub(crate) fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, WpsError> {
    let end = offset
        .checked_add(4)
        .ok_or_else(|| WpsFormatError::Truncated("ZIP".into()))?;
    let slice = bytes
        .get(offset..end)
        .ok_or_else(|| WpsFormatError::Truncated("ZIP".into()))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ole2_magic_is_detected() -> Result<(), WpsError> {
        assert_eq!(detect_container(&OLE2_MAGIC)?, Kind::Ole2);
        Ok(())
    }

    #[test]
    fn zip_magic_is_detected() -> Result<(), WpsError> {
        assert_eq!(detect_container(&ZIP_MAGIC)?, Kind::Zip);
        Ok(())
    }

    #[test]
    fn anything_else_is_unsupported() {
        assert!(detect_container(b"PK\x01\x02").is_err());
        assert!(detect_container(b"not a container").is_err());
    }

    #[test]
    fn a_zip_without_eocd_is_rejected() {
        assert!(Zip::from_bytes(&ZIP_MAGIC).is_err());
    }
}
