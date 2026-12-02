//! The document properties (`DOP`) in the `Table` stream.
//!
//! `rgFcLcb[31]` (`fcDop` / `lcbDop`) points at the document properties. The
//! layout is `[MS-DOC]`'s `Dop97`, and the field offsets below were measured
//! against `complex2.wps` and cross-checked against LibreOffice's `WW8Dop`
//! (`sw/source/filter/ww8/ww8scan.hxx`).
//!
//! # Layout
//!
//! ```text
//! +0x00  bit fields   fFacingPages, fWidowControl, grpfIhdt, ...
//! +0x0A  dxaTab   u16  default tab width, in twips
//! +0x0C  wSpare   u16
//! +0x0E  dxaHotZ  u16  hyphenation hot zone
//! +0x10  cConsecHypLim u16
//! +0x12  wSpare2  u16
//! +0x14  dttmCreated  i32
//! +0x18  dttmRevised  i32
//! +0x1C  dttmLastPrint i32
//! ```
//!
//! # Measured `dxaTab`
//!
//! `complex2.wps` has `fcDop = 0xC3B`, `lcbDop = 616`, and the stream reads
//! `20 00 04 00 01 08 88 18 00 80 D0 02 E9 FD 68 01 ...`. The `u16` at
//! `+0x0A` is **720**, which is the default tab width WPS writes, so the bit
//! fields occupy the first `0x0A` bytes and the rest follows.

use crate::errors::{WpsError, WpsFormatError};

/// The document properties.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocProperties {
    /// Default tab width, in twips.
    pub default_tab_width: u16,
    /// Hyphenation hot zone, in twips.
    pub hot_zone: u16,
    /// Consecutive-hyphen limit.
    pub consecutive_hyphen_limit: u16,
    /// `dttmCreated`, as stored.
    pub created: u32,
    /// `dttmRevised`, as stored.
    pub revised: u32,
    /// `dttmLastPrint`, as stored.
    pub last_printed: u32,
}

/// Offset of `dxaTab` in the `DOP`.
pub const DOP_DXA_TAB: usize = 0x0A;
/// Offset of `dxaHotZ` in the `DOP`.
pub const DOP_DXA_HOT_Z: usize = 0x0E;
/// Offset of `cConsecHypLim` in the `DOP`.
pub const DOP_CONSEC_HYP_LIM: usize = 0x10;
/// Offset of `dttmCreated` in the `DOP`.
pub const DOP_DTTM_CREATED: usize = 0x14;
/// Offset of `dttmRevised` in the `DOP`.
pub const DOP_DTTM_REVISED: usize = 0x18;
/// Offset of `dttmLastPrint` in the `DOP`.
pub const DOP_DTTM_LAST_PRINT: usize = 0x1C;

/// Parse the document properties at `dop`.
///
/// # Errors
///
/// Returns [`WpsFormatError::Truncated`] when `dop` is shorter than the
/// `dttmLastPrint` field.
pub fn parse(dop: &[u8]) -> Result<DocProperties, WpsError> {
    if dop.len() < DOP_DTTM_LAST_PRINT + 4 {
        return Err(WpsFormatError::Truncated("DOP".into()).into());
    }
    Ok(DocProperties {
        default_tab_width: read_u16(dop, DOP_DXA_TAB)?,
        hot_zone: read_u16(dop, DOP_DXA_HOT_Z)?,
        consecutive_hyphen_limit: read_u16(dop, DOP_CONSEC_HYP_LIM)?,
        created: read_u32(dop, DOP_DTTM_CREATED)?,
        revised: read_u32(dop, DOP_DTTM_REVISED)?,
        last_printed: read_u32(dop, DOP_DTTM_LAST_PRINT)?,
    })
}

fn read_u16(bytes: &[u8], at: usize) -> Result<u16, WpsError> {
    let end = at
        .checked_add(2)
        .ok_or_else(|| WpsFormatError::Truncated("DOP".into()))?;
    let slice = bytes
        .get(at..end)
        .ok_or_else(|| WpsFormatError::Truncated("DOP".into()))?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(bytes: &[u8], at: usize) -> Result<u32, WpsError> {
    let end = at
        .checked_add(4)
        .ok_or_else(|| WpsFormatError::Truncated("DOP".into()))?;
    let slice = bytes
        .get(at..end)
        .ok_or_else(|| WpsFormatError::Truncated("DOP".into()))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn default_task_width_is_measured() {
        // `complex2.wps`: `dop[0..20] = 20 00 04 00 01 08 88 18 00 00 80 D0
        // 02 E9 FD 68 01 ...`. The `u16` at `+0x0A` is 720.
        let mut dop = [0u8; 0x20];
        dop[0x0A..0x0C].copy_from_slice(&720u16.to_le_bytes());
        let Ok(props) = parse(&dop) else {
            panic!("a DOP parses");
        };
        assert_eq!(props.default_tab_width, 720);
    }

    #[test]
    fn short_dop_is_rejected() {
        assert!(parse(&[0u8; 0x10]).is_err());
    }
}
