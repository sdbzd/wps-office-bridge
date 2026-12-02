//! Sub-document tables: bookmarks, footnotes, annotations and text boxes.
//!
//! Every one of these is a `Plcf` (an `rgcp` array followed by a table of
//! per-entry records), and the FIB names each one in `rgFcLcb`. Measured on
//! `complex2.wps`:
//!
//! | index | field | `fc` | `lcb` | contents |
//! |---|---|---|---|---|
//! | 2 | `fcPlcffndRef` | `0x103A` | 10 | `cpn=701`, `n=837` |
//! | 3 | `fcPlcffndTxt` | `0x1044` | 12 | `cps=0, 53, 56` |
//! | 4 | `fcPlcfandRef` | `0x1058` | 38 | `cps=0x25, 0x345, 0x10068` + `ANNO` |
//! | 5 | `fcPlcfandTxt` | `0x1090` | 12 | `cps=0, 18, 21` |
//! | 21 | `fcSttbfbkmk` | `0x1124` | 28 | `cData=1`, `MyBookmark` |
//! | 22 | `fcPlcfbkf` | `0x1140` | 12 | `cps=771, 837` |
//! | 23 | `fcPlcfbkl` | `0x114C` | 8 | `cps=771, 837` |
//! | 42 | `fcPlcffldTxbx` | `0x10AE` | 12 | `cps=37, 722` |
//! | 43 | `fcPlcffldHdrTxbx` | `0x10BA` | 8 | `cps=37, 722` |

use crate::errors::{WpsError, WpsFormatError};

/// A bookmark: its name and its start/end CP.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bookmark {
    /// The bookmark's name.
    pub name: String,
    /// The CP where the bookmark starts.
    pub cp_start: u32,
    /// The CP where the bookmark ends.
    pub cp_end: u32,
}

/// Parse a bookmark name table (`Sttbfbkmk`).
///
/// The table is `0xFFFF` (u16) + `cData` (u16) + `cbExtra` (u16) + one
/// `cch` (u16) + UTF-16 name per entry.
///
/// # Errors
///
/// Returns [`WpsFormatError::Truncated`] when the table is shorter than its
/// own header.
pub fn parse_bookmark_names(table: &[u8]) -> Result<Vec<String>, WpsError> {
    if table.len() < 6 {
        return Err(WpsFormatError::Truncated("Sttbfbkmk".into()).into());
    }
    let count = read_u16(table, 2)? as usize;
    let mut names = Vec::with_capacity(count);
    let mut at = 6usize;
    for _ in 0..count {
        let Some(cch) = read_u16_opt(table, at) else {
            break;
        };
        let cch = cch as usize;
        let start = at + 2;
        let end = start + cch * 2;
        let Some(bytes) = table.get(start..end) else {
            break;
        };
        let units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        names.push(String::from_utf16_lossy(&units));
        at = end;
    }
    Ok(names)
}

/// Read a `Plcf`'s CP array.
///
/// The array is `n+1` u32 values, where `n = (lcb - 4) / 4` for a table with
/// no per-entry records (the bookmark and footnote text tables).
///
/// # Errors
///
/// Returns [`WpsFormatError::Truncated`] when `plc` is shorter than one CP.
pub fn read_cps(plc: &[u8]) -> Result<Vec<u32>, WpsError> {
    if plc.len() < 4 {
        return Err(WpsFormatError::Truncated("Plcf".into()).into());
    }
    let count = (plc.len() - 4) / 4 + 1;
    let mut out = Vec::with_capacity(count);
    for index in 0..count {
        let at = index * 4;
        let Some(v) = read_u32_opt(plc, at) else {
            break;
        };
        out.push(v);
    }
    Ok(out)
}

/// Pair a bookmark name table with its start/end ranges.
///
/// # Errors
///
/// Returns the errors documented by [`parse_bookmark_names`] and [`read_cps`].
pub fn parse_bookmarks(names: &[u8], starts: &[u8], ends: &[u8]) -> Result<Vec<Bookmark>, WpsError> {
    let names = parse_bookmark_names(names)?;
    let start_cps = read_cps(starts)?;
    let end_cps = read_cps(ends)?;
    let mut out = Vec::with_capacity(names.len());
    for (index, name) in names.into_iter().enumerate() {
        let cp_start = start_cps.get(index).copied().unwrap_or(0);
        let cp_end = end_cps.get(index).copied().unwrap_or(0);
        out.push(Bookmark {
            name,
            cp_start,
            cp_end,
        });
    }
    Ok(out)
}

fn read_u16_opt(bytes: &[u8], at: usize) -> Option<u16> {
    bytes.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]))
}

fn read_u32_opt(bytes: &[u8], at: usize) -> Option<u32> {
    bytes
        .get(at..at + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn read_u16(bytes: &[u8], at: usize) -> Result<u16, WpsError> {
    read_u16_opt(bytes, at)
        .ok_or_else(|| WpsFormatError::Truncated("Sttbfbkmk".into()).into())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn bookmark_name_is_measured() {
        // `complex2.wps`: `Sttbfbkmk` is `FF FF 01 00 00 00 0A 00` followed by
        // "MyBookmark" in UTF-16.
        let mut table = vec![0xFF, 0xFF, 1, 0, 0, 0, 10, 0];
        for unit in "MyBookmark".encode_utf16() {
            table.extend_from_slice(&unit.to_le_bytes());
        }
        let Ok(names) = parse_bookmark_names(&table) else {
            panic!("a name table parses");
        };
        assert_eq!(names.len(), 1);
        assert_eq!(names[0], "MyBookmark");
    }

    #[test]
    fn bookmark_cps_are_measured() {
        // `PlcfBkf` and `PlcfBkl` both carry `771, 837`.
        let mut plc = Vec::new();
        plc.extend_from_slice(&771u32.to_le_bytes());
        plc.extend_from_slice(&837u32.to_le_bytes());
        let Ok(cps) = read_cps(&plc) else {
            panic!("a CP array parses");
        };
        assert_eq!(cps, vec![771, 837]);
    }

    #[test]
    fn footnote_text_cps_are_measured() {
        // `PlcffndTxt` carries `0, 53, 56`.
        let mut plc = Vec::new();
        for cp in [0u32, 53, 56] {
            plc.extend_from_slice(&cp.to_le_bytes());
        }
        let Ok(cps) = read_cps(&plc) else {
            panic!("a CP array parses");
        };
        assert_eq!(cps, vec![0, 53, 56]);
    }

    #[test]
    fn short_table_is_rejected() {
        assert!(parse_bookmark_names(&[0, 0]).is_err());
        assert!(read_cps(&[0]).is_err());
    }
}
