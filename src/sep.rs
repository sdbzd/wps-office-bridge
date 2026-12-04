//! MS-DOC section properties: PlcfSed lives in the table stream and points
//! to SEPX records in WordDocument. The PLC boundaries count UTF-16 units.

use std::ops::Range;

use crate::errors::{WpsError, WpsFormatError};

/// One section: a character range and the SED's `fcSepx`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    /// UTF-16 character position where the section starts.
    pub fc_start: u32,
    /// Exclusive UTF-16 character position where the section ends.
    pub fc_end: u32,
    /// `fcSepx` —the offset of the section's `SEPX` in the `WordDocument`
    /// stream, or `0xFFFF_FFFF` when the section has none.
    pub fc_sepx: u32,
    /// The section's `cbSepx`, when the `SEPX` is readable.
    pub cb_sepx: u16,
    /// The section's sprm chain, when the `SEPX` is readable.
    pub sprms: Vec<u8>,
}

/// The parsed section table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sections {
    /// Every section, in the order the table stores them.
    pub sections: Vec<Section>,
}

/// `SED` size, in bytes.
pub const SED_SIZE: usize = 12;

/// Parse the section table at `plc`, reading the `SEPX` chains out of
/// `word_document`.
///
/// # Errors
///
/// Returns an error for a malformed section table. An unreadable SEPX leaves
/// the properties empty for compatibility with the low-level inspection API.
pub fn parse_sections(plc: &[u8], word_document: &[u8]) -> Result<Sections, WpsError> {
    let mut sections = Vec::new();
    for (cp, fc_sepx) in section_offsets(plc)? {
        let (cb_sepx, sprms) = read_sepx(word_document, fc_sepx);
        sections.push(Section {
            fc_start: cp.start,
            fc_end: cp.end,
            fc_sepx,
            cb_sepx,
            sprms,
        });
    }
    Ok(Sections { sections })
}

pub(crate) fn section_offsets(plc: &[u8]) -> Result<Vec<(Range<u32>, u32)>, WpsError> {
    let Some(entries) = plc
        .len()
        .checked_sub(4)
        .filter(|len| len.is_multiple_of(4 + SED_SIZE))
    else {
        return Err(WpsFormatError::Truncated("PlcfSed".into()).into());
    };
    let (cps, seds) = plc.split_at((entries / (4 + SED_SIZE) + 1) * 4);
    seds.as_chunks::<SED_SIZE>().0.iter()
        .enumerate()
        .map(|(index, sed)| {
            let start = read_u32(cps, index * 4, "PlcfSed CP")?;
            let end = read_u32(cps, (index + 1) * 4, "PlcfSed CP")?;
            if end < start {
                return Err(WpsFormatError::Inconsistent("invalid section CP range".into()).into());
            }
            Ok((start..end, read_u32(sed, 2, "SED.fcSepx")?))
        })
        .collect()
}

/// Read the `SEPX` at `fc` from the `WordDocument` stream.
///
/// The low-level reader retains the offset even when the payload is absent.
fn read_sepx(word_document: &[u8], fc: u32) -> (u16, Vec<u8>) {
    let Some(tail) = word_document.get(fc as usize..) else {
        return (0, Vec::new());
    };
    let Some(&length) = tail.first_chunk::<2>() else {
        return (0, Vec::new());
    };
    let len = u16::from_le_bytes(length);
    tail.get(2..2 + len as usize)
        .map_or_else(|| (0, Vec::new()), |payload| (len, payload.to_vec()))
}

fn read_u32(bytes: &[u8], at: usize, field: &str) -> Result<u32, WpsError> {
    let end = at
        .checked_add(4)
        .ok_or_else(|| WpsFormatError::Truncated(field.to_string()))?;
    let slice = bytes
        .get(at..end)
        .ok_or_else(|| WpsFormatError::Truncated(field.to_string()))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn one_section_is_lcb_20() {
        // `complex2.wps`: `plc = 00000000 45030000 0000003e 00000000 ffffffff`.
        let plc = [
            0x00, 0x00, 0x00, 0x00, 0x45, 0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x3e, 0x00, 0x00,
            0x00, 0x00, 0xff, 0xff, 0xff, 0xff,
        ];
        let Ok(sections) = parse_sections(&plc, &[0u8; 64]) else {
            panic!("a table parses");
        };
        assert_eq!(sections.sections.len(), 1);
        let section = &sections.sections[0];
        assert_eq!(section.fc_start, 0);
        assert_eq!(section.fc_end, 0x345);
        assert_eq!(section.fc_sepx, 0x3E00);
    }

    #[test]
    fn empty_fc_sepx_is_reported() {
        let mut plc = [0u8; 20];
        // The SED starts at byte 8, and fcSepx is at byte 2 within the SED.
        plc[4..8].copy_from_slice(&0x10u32.to_le_bytes());
        plc[10..14].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        let Ok(sections) = parse_sections(&plc, &[0u8; 64]) else {
            panic!("a table parses");
        };
        assert_eq!(sections.sections[0].fc_sepx, 0xFFFF_FFFF);
        assert!(sections.sections[0].sprms.is_empty());
    }
}
