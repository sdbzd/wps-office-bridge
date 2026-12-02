//! The font table (`SttbfFfn`): a font index to a font name.
//!
//! A CHPX's `sprmCRgFtc` carries a font index, not a name. The index is
//! resolved through the `SttbfFfn` table, which the FIB names at
//! `rgFcLcb[0x0F]` (`fcSttbfFfn` / `lcbSttbfFfn`).
//!
//! Layout, measured on `sprm4_font.wps` (a document whose only run is set in
//! Arial):
//!
//! ```text
//! 0Table 0x561: 04 00 00 00 | 37 24 90 01 00 00 02 0f ...
//!                count=4      first FFN, cbFfn=0x37
//! 0Table 0x589: 43 00 61 00 6c 00 69 00 62 00 72 00 69 00 00 00  "Calibri"
//! ```
//!
//! Each FFN is `cbFfn` bytes: a 0x28-byte fixed header followed by the name
//! as UTF-16LE, NUL-terminated. The next entry starts at `cbFfn + 1` bytes
//! after the previous one, and the name is *inside* the `cbFfn` count.
//!
//! Measured on `sprm5_font_arial.wps` (count=4, entries at 0x565, 0x59D,
//! 0x5CB, 0x611): `[0]` has `cbFfn=0x37` and the next entry's `cbFfn` byte is
//! at 0x59D = 0x565 + 0x37 + 1. The four names are `Calibri`, an empty slot,
//! `Times New Roman` and `Arial`.

use crate::errors::{WpsError, WpsFormatError};

/// Byte offset of the name inside an FFN.
///
/// Measured: `Calibri` begins at `0x561 + 4 + 0x28`.
pub const FFN_NAME_OFFSET: usize = 0x28;

/// One font in the table.
///
/// `weight` is the FFN's `wWeight`. WPS writes 0 for a font that leaves the
/// weight to the font itself (measured: `Calibri` in `sprm4_font.wps` has
/// `wWeight = 0`), so 0 means "not specified" rather than "no weight".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Font {
    /// The font's index, as a CHPX's `sprmCRgFtc` refers to it.
    pub index: usize,
    /// The font name.
    pub name: String,
    /// The weight (`wWeight`); 0 means the font does not specify one.
    pub weight: u16,
    /// `true` when the font is a TrueType font.
    pub truetype: bool,
}

/// Parse the `SttbfFfn` table.
///
/// # Errors
///
/// Returns [`WpsFormatError::Truncated`] when the table is shorter than its
/// own count.
pub fn parse(table: &[u8]) -> Result<Vec<Font>, WpsError> {
    if table.len() < 4 {
        return Err(WpsFormatError::Truncated("SttbfFfn".into()).into());
    }
    let count = u32::from_le_bytes([table[0], table[1], table[2], table[3]]) as usize;
    let mut out = Vec::with_capacity(count);
    let mut at = 4usize;
    for index in 0..count {
        let Some(&cb) = table.get(at) else {
            break;
        };
        let cb = cb as usize;
        if cb == 0 || at + cb > table.len() {
            break;
        }
        let entry = &table[at..at + cb];
        let weight = entry
            .get(4..6)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .unwrap_or(400);
        let truetype = entry.get(2).copied().unwrap_or(0) != 0;
        let name = read_name(entry);
        out.push(Font {
            index,
            name,
            weight,
            truetype,
        });
        // `cbFfn` is the entry size, its own byte included; the next entry
        // starts one byte after it.
        at += cb + 1;
    }
    Ok(out)
}

/// Read the UTF-16LE name at [`FFN_NAME_OFFSET`] up to the NUL.
fn read_name(entry: &[u8]) -> String {
    let Some(body) = entry.get(FFN_NAME_OFFSET..) else {
        return String::new();
    };
    let mut units = Vec::new();
    for pair in body.as_chunks::<2>().0 {
        let unit = u16::from_le_bytes([pair[0], pair[1]]);
        if unit == 0 {
            break;
        }
        units.push(unit);
    }
    // A font name is not necessarily ASCII: a Chinese document names its
    // fonts `宋体`, `黑体`, `微软雅黑`. `from_utf16` rejects a lone
    // surrogate and returns nothing, which would lose the name, so the
    // lossy form is used instead.
    String::from_utf16_lossy(&units)
}

/// The font name at `index`, or `None` when the table has no such entry.
#[must_use]
pub fn name_at(fonts: &[Font], index: usize) -> Option<&str> {
    fonts.get(index).map(|font| font.name.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_measured_calibri() {
        // The first FFN of `sprm4_font.wps`: count=4, cbFfn=0x37, "Calibri".
        let mut entry = vec![0u8; 0x37];
        entry[0] = 0x37;
        entry[2] = 1;
        entry[4..6].copy_from_slice(&400u16.to_le_bytes());
        for (i, c) in "Calibri".encode_utf16().enumerate() {
            entry[FFN_NAME_OFFSET + i * 2..FFN_NAME_OFFSET + i * 2 + 2]
                .copy_from_slice(&c.to_le_bytes());
        }
        let mut table = vec![4u8, 0, 0, 0];
        table.extend_from_slice(&entry);
        let fonts = parse(&table);
        assert!(fonts.is_ok());
        if let Ok(fonts) = fonts {
            assert_eq!(fonts.len(), 1);
            assert_eq!(fonts[0].name, "Calibri");
            assert_eq!(fonts[0].weight, 400);
            assert!(fonts[0].truetype);
        }
    }

    #[test]
    fn truncated_table_is_rejected() {
        assert!(parse(&[0, 0]).is_err());
    }

    #[test]
    fn name_at_is_bounded() {
        let fonts = vec![Font {
            index: 0,
            name: "Arial".into(),
            weight: 400,
            truetype: true,
        }];
        assert_eq!(name_at(&fonts, 0), Some("Arial"));
        assert_eq!(name_at(&fonts, 1), None);
    }
}
