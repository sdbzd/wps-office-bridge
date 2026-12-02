//! The `Data` stream: picture data.
//!
//! MS-DOC stores a picture as a `PICF` header followed by the picture bytes.
//! A `.wps` document with inline pictures has a `Data` stream; the text stream
//! carries a `\u{01}` placeholder where the picture sits, and the character
//! run's CHPX holds the `sprmCPicLocation` that points into `Data`.
//!
//! Measured on `rich.wps` (17,920 bytes, one inline picture):
//!
//! ```text
//! Data: 2,115 bytes
//!   43 08 00 00 | 44 00 | 64 00 | ...   ← lcb=0x843, cbHeader=0x44, mf=0x64
//!   picture data at 76, PNG signature at 293
//! ```

use crate::errors::{WpsError, WpsFormatError};

/// Size of a `PICF` header, in bytes.
pub const PICF_HEADER_SIZE: usize = 0x44;

/// Picture format, decided from the file signature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PictureKind {
    /// PNG (`89 50 4E 47`).
    Png,
    /// JPEG (`FF D8 FF`).
    Jpeg,
    /// Windows Metafile (`D7 CD C6 9A`).
    Wmf,
    /// Enhanced Metafile (`01 00 00 00` + `EMF+`).
    Emf,
    /// A bitmap with no recognisable signature.
    Bitmap,
}

/// One picture found in the `Data` stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// Byte offset of the picture in the `Data` stream.
    pub offset: usize,
    /// The picture bytes, starting at the format signature.
    pub bytes: Vec<u8>,
    /// The format the signature identifies.
    pub kind: PictureKind,
    /// Picture width, in twips (`xExt` read as the `mm` unit).
    ///
    /// The `PICF` stores `xExt`/`yExt` in the `mm` mapping mode, which for
    /// every measured sample is `0x64` (twips). A reader that needs the
    /// picture's size for layout multiplies by `hRes`/`vRes` to get the
    /// pixel size; the raw twips are kept so the caller can decide.
    pub width_twips: u16,
    /// Picture height, in twips (`yExt`).
    pub height_twips: u16,
    /// Horizontal resolution, in dots per inch.
    pub h_res: u16,
    /// Vertical resolution, in dots per inch.
    pub v_res: u16,
}

/// A `PICF` header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Picf {
    /// `lcb`: total size of the PICF plus its picture.
    pub lcb: u32,
    /// `cbHeader`: header size, normally `0x44`.
    pub cb_header: u16,
    /// `mf`: the metafile mapping mode.
    pub mf: u16,
    /// Picture width, in the `mm` unit.
    pub x_ext: u16,
    /// Picture height, in the `mm` unit.
    pub y_ext: u16,
    /// Horizontal resolution, in dots per inch.
    pub h_res: u16,
    /// Vertical resolution, in dots per inch.
    pub v_res: u16,
}

impl Picf {
    /// Parse a `PICF` header at the start of `bytes`.
    ///
    /// # Errors
    ///
    /// Returns [`WpsFormatError::Truncated`] when `bytes` is shorter than
    /// [`PICF_HEADER_SIZE`].
    pub fn parse(bytes: &[u8]) -> Result<Self, WpsError> {
        if bytes.len() < PICF_HEADER_SIZE {
            return Err(WpsFormatError::Truncated("PICF".into()).into());
        }
        Ok(Self {
            lcb: u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            cb_header: u16::from_le_bytes([bytes[4], bytes[5]]),
            mf: u16::from_le_bytes([bytes[6], bytes[7]]),
            x_ext: u16::from_le_bytes([bytes[PICF_X_EXT], bytes[PICF_X_EXT + 1]]),
            y_ext: u16::from_le_bytes([bytes[PICF_Y_EXT], bytes[PICF_Y_EXT + 1]]),
            h_res: u16::from_le_bytes([bytes[PICF_H_RES], bytes[PICF_H_RES + 1]]),
            v_res: u16::from_le_bytes([bytes[PICF_V_RES], bytes[PICF_V_RES + 1]]),
        })
    }
}

/// Offset of `xExt` in a `PICF`.
///
/// Measured on `2月26.wps` at the first `PICF`'s own start (`Data+0x1800`),
/// by dumping the `u16` at every even offset of the 0x44-byte header:
///
/// ```text
/// 0x00 0x20C4 (lcb)  0x02 0x1622  0x04 0x44 (cbHeader)  0x06 0x64 (mf)
/// 0x08..0x1a 0
/// 0x1C 8251  0x1E 4640  0x20 1000  0x22 1000
/// ```
///
/// `8251` is the width and `4640` the height in twips, and `1000`/`1000` are
/// the two resolutions. The offsets below are measured from the `PICF`'s own
/// `lcb`, not from the `cbHeader` word: a reader that starts at `cbHeader`
/// sees the same numbers two bytes earlier and reads the height as the
/// width.
pub const PICF_X_EXT: usize = 0x1C;
/// Offset of `yExt` in a `PICF`.
pub const PICF_Y_EXT: usize = 0x1E;
/// Offset of `hRes` in a `PICF`.
pub const PICF_H_RES: usize = 0x20;
/// Offset of `vRes` in a `PICF`.
pub const PICF_V_RES: usize = 0x22;

/// Decide a picture's format from its first bytes.
#[must_use]
pub fn picture_kind(data: &[u8]) -> PictureKind {
    if data.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
        PictureKind::Png
    } else if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        PictureKind::Jpeg
    } else if data.starts_with(&[0xD7, 0xCD, 0xC6, 0x9A]) {
        PictureKind::Wmf
    } else if data.starts_with(&[0x01, 0x00, 0x00, 0x00]) {
        PictureKind::Emf
    } else {
        PictureKind::Bitmap
    }
}

/// Read the pictures out of a `Data` stream.
///
/// The `Data` stream holds one `PICF` per picture, back to back. Each `PICF`
/// declares its own `lcb`, so the walk is `offset += lcb` and stops when the
/// declared length no longer fits.
///
/// # Errors
///
/// Returns [`WpsFormatError::Truncated`] when the first `PICF` is shorter than
/// the header.
pub fn pictures(data: &[u8]) -> Result<Vec<Picture>, WpsError> {
    let mut out = Vec::new();
    let mut offset = 0usize;
    while offset + PICF_HEADER_SIZE <= data.len() {
        let picf = Picf::parse(&data[offset..])?;
        let lcb = picf.lcb as usize;
        if lcb < PICF_HEADER_SIZE || offset + lcb > data.len() {
            break;
        }
        // The picture proper starts after the header. Between the header and
        // the picture there is a shape block (a metafile or a drawing
        // descriptor), so the picture is found by its signature rather than
        // assumed to start at the header's end.
        let body = &data[offset + PICF_HEADER_SIZE..offset + lcb];
        let sig = find_signature(body).unwrap_or(0);
        let picture = &body[sig..];
        out.push(Picture {
            offset: offset + PICF_HEADER_SIZE + sig,
            bytes: picture.to_vec(),
            kind: picture_kind(picture),
            width_twips: picf.x_ext,
            height_twips: picf.y_ext,
            h_res: picf.h_res,
            v_res: picf.v_res,
        });
        offset += lcb;
    }
    Ok(out)
}

/// Offset of the first picture signature in `body`, or `None`.
///
/// The signatures are checked in full, not byte by byte: a single `0x89` or
/// `0xFF` occurs all over a shape block, and matching one of those alone
/// placed the picture inside the block instead of at its start.
fn find_signature(body: &[u8]) -> Option<usize> {
    const PNG: [u8; 4] = [0x89, 0x50, 0x4E, 0x47];
    const JPEG: [u8; 3] = [0xFF, 0xD8, 0xFF];
    const WMF: [u8; 4] = [0xD7, 0xCD, 0xC6, 0x9A];
    body.windows(PNG.len()).position(|w| w == PNG)
        .or_else(|| body.windows(JPEG.len()).position(|w| w == JPEG))
        .or_else(|| body.windows(WMF.len()).position(|w| w == WMF))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_is_recognised() {
        assert_eq!(picture_kind(&[0x89, 0x50, 0x4E, 0x47, 0x0D]), PictureKind::Png);
    }

    #[test]
    fn jpeg_is_recognised() {
        assert_eq!(picture_kind(&[0xFF, 0xD8, 0xFF, 0xE0]), PictureKind::Jpeg);
    }

    #[test]
    fn unknown_starts_as_bitmap() {
        assert_eq!(picture_kind(&[0x42, 0x4D]), PictureKind::Bitmap);
    }

    #[test]
    fn picf_parses_the_measured_header() {
        let mut bytes = vec![0u8; PICF_HEADER_SIZE];
        bytes[0..4].copy_from_slice(&0x843u32.to_le_bytes());
        bytes[4..6].copy_from_slice(&0x44u16.to_le_bytes());
        bytes[6..8].copy_from_slice(&0x64u16.to_le_bytes());
        let picf = Picf::parse(&bytes);
        assert!(picf.is_ok());
        if let Ok(picf) = picf {
            assert_eq!(picf.lcb, 0x843);
            assert_eq!(picf.cb_header, 0x44);
            assert_eq!(picf.mf, 0x64);
        }
    }

    #[test]
    fn truncated_picf_is_rejected() {
        assert!(Picf::parse(&[0u8; 4]).is_err());
    }
}
