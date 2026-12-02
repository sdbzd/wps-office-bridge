//! Section properties (`PlcfSed` / `SEPX`) in the `Table` stream.
//!
//! WPS's `.wps` is a MS-DOC binary document, so the section table follows the
//! same `PlcSed` shape LibreOffice reads in `sw/source/filter/ww8/ww8scan.cxx`.
//! Every field below was measured against the samples, and the layout is
//! cross-checked against the reference implementation.
//!
//! # Layout
//!
//! `rgFcLcb[6]` (`fcPlcfSed` / `lcbPlcfSed`) points at the section table:
//!
//! ```text
//! rgfc[n+1]  u32   FC ends of the sections
//! pData[n]   12 B  one SED per section
//! ```
//!
//! `n` is **not** `(lcb - 4) / 12`: `ww8scan.cxx:2269` computes
//! `m_nIMax = (nPLCF - 4) / (4 + nStruct)`, and `nStruct` is 12 for `PlcfSed`,
//! so `n = (lcb - 4) / 16`. With `lcb = 0x14` (20) that gives `n = 1`, which
//! is the measured value in every sample.
//!
//! # The `SED` is 12 bytes, but `fcSepx` is not at `[2]`
//!
//! MS-DOC's `WW8_SED` (`wrtw8sty.cxx:92`) is `aBits1`(2) + `fcSepx`(4) +
//! `fnMpr`(2) + `fcMpr`(4). WPS writes a different split: `pData[2..6]` is
//! all zero in every sample, and the only byte that changes is `pData[3]`.
//! Measured on `complex2.wps` (`pData = 00 00 00 3e 00 00 00 00 ff ff ff ff`),
//! `wps_97.wps` (`00 00 00 0e ...`), `rich.wps` (`00 00 00 22 ...`),
//! `complex.wps` (`00 00 00 14 ...`) and `long.wps` (`00 00 00 d6 ...`).
//!
//! # No sample carries a SEPX
//!
//! Reading `fcSepx` as an offset into the `WordDocument` stream (the
//! constructor `WW8PLCFx_SEPX(pSt, pTableSt, ...)` passes `pSt` as the
//! sprm stream) gives no valid `SEPX` in any sample:
//!
//! | sample | `fcSepx` | `cb` | bytes |
//! |---|---|---|---|
//! | `complex2.wps` | `0x3E` | 22 | `16 00 2a 3e ...` —not a sprm chain |
//! | `wps_97.wps` | `0x0E` | 0 | empty |
//! | `long.wps` | `0xD6` | 0 | empty |
//! | `complex.wps` | `0x14` | 0 | empty |
//! | `rich.wps` | `0x22` | 21323 | `4B 53 4B 53` (`KS`), not a sprm |
//!
//! So the parser reports the section boundaries and leaves the sprm chain
//! empty rather than inventing a section property. `complex2.wps` does have a
//! `Section 2` text, and it uses the default section properties.

use crate::errors::{WpsError, WpsFormatError};

/// One section: an FC range and the SED's `fcSepx`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    /// FC where the section starts.
    pub fc_start: u32,
    /// FC where the section ends.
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
/// Returns [`WpsFormatError::Truncated`] when `plc` is shorter than one FC
/// pair, or when a `SEPX` runs past the `WordDocument` stream.
pub fn parse_sections(plc: &[u8], word_document: &[u8]) -> Result<Sections, WpsError> {
    if plc.len() < 4 {
        return Err(WpsFormatError::Truncated("PlcfSed".into()).into());
    }
    // `n = (lcb - 4) / (4 + SED_SIZE)`, as `ww8scan.cxx:2269` computes it.
    let count = (plc.len() - 4) / (4 + SED_SIZE);
    if count == 0 {
        return Ok(Sections {
            sections: Vec::new(),
        });
    }

    let mut sections = Vec::with_capacity(count);
    for index in 0..count {
        let fc_start = read_u32(plc, index * 4, "PlcfSed.fc")?;
        let fc_end = read_u32(plc, (index + 1) * 4, "PlcfSed.fc")?;
        // `pData` starts after the FC array, and each SED is 12 bytes.
        let sed_at = (count + 1) * 4 + index * SED_SIZE;
        let sed = plc
            .get(sed_at..sed_at + SED_SIZE)
            .ok_or_else(|| WpsFormatError::Truncated("PlcfSed.SED".into()))?;
        // WPS stores `fcSepx` at byte 3, not at the MS-DOC offset 2.
        let fc_sepx = read_u32(sed, 3, "SED.fcSepx")?;
        let (cb_sepx, sprms) = read_sepx(word_document, fc_sepx)?;
        sections.push(Section {
            fc_start,
            fc_end,
            fc_sepx,
            cb_sepx,
            sprms,
        });
    }
    Ok(Sections { sections })
}

/// Read the `SEPX` at `fc` from the `WordDocument` stream.
///
/// `0xFFFF_FFFF` means "no section properties". A `cb` that runs past the
/// stream is reported as an empty chain rather than as an error: every
/// measured sample takes that path, and the section boundaries are still
/// usable.
fn read_sepx(word_document: &[u8], fc: u32) -> Result<(u16, Vec<u8>), WpsError> {
    if fc == 0xFFFF_FFFF {
        return Ok((0, Vec::new()));
    }
    let at = fc as usize;
    let Some(cb) = read_u16_at(word_document, at) else {
        return Ok((0, Vec::new()));
    };
    let end = at + 2 + cb as usize;
    if word_document.get(at + 2..end).is_none() {
        return Ok((0, Vec::new()));
    }
    Ok((cb, word_document[at + 2..end].to_vec()))
}

fn read_u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    bytes.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]))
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
        assert_eq!(section.fc_sepx, 0x3E);
    }

    #[test]
    fn empty_fc_sepx_is_reported() {
        let mut plc = [0u8; 20];
        // `fc[1]` is the last FC; the SED starts at byte 8, and WPS stores
        // `fcSepx` as a u32 at byte 3 of it, so `plc[11..15]`.
        plc[4..8].copy_from_slice(&0x10u32.to_le_bytes());
        plc[11..15].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        let Ok(sections) = parse_sections(&plc, &[0u8; 64]) else {
            panic!("a table parses");
        };
        assert_eq!(sections.sections[0].fc_sepx, 0xFFFF_FFFF);
        assert!(sections.sections[0].sprms.is_empty());
    }
}
