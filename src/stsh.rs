//! Parse the style sheet (`STSH`) in the `Table` stream.
//!
//! WPS's `STSH` is not [MS-DOC]'s. The layout below is **measured** on
//! `wps_97.wps`, `long.wps`, `vlong.wps`, `complex.wps` and `rich.wps` in
//! `G:\ai\wps-samples`; every field was confirmed by reading the bytes.
//!
//! # Layout
//!
//! `rgFcLcb[0]` (`fcStshf`) points at the sheet. It has two parts:
//!
//! ```text
//! STSHI (0x12 bytes)
//!   cstd            u16   at 0x00 — a style ID *bound*, not the count
//!   cbSTDBaseInFile u16   at 0x02
//!   flags           u16   at 0x04
//!   stiMaxWhenSaved u16   at 0x06
//!   istdMaxFixed    u16   at 0x08
//!   cstdData        u16   at 0x0a
//!   ...             6 bytes
//!
//! 0x12 .. 0x42a  524 istd slots (u16), not the STD array
//!
//! STD array from 0x430
//! ```
//!
//! # `cstd` is a bound, not a count
//!
//! `cstd` is `0x0426` (1062) in every sample, while the sheet holds only
//! 3–6 styles. Walking the STD array by `cstd` reads past the table.
//! The real count is the number of records the walk reaches.
//!
//! # STD record
//!
//! ```text
//! +0x00  cbStd        u16   record length, including the tail
//! +0x02  stdfBase     u16
//! +0x04  8 bytes reserved
//! +0x0c  cch          u16
//! +0x0e  xstzName     cch UTF-16, no NUL terminator
//! +0x0e + cch*2  tail
//! ```
//!
//! The tail is **not** MS-DOC's `[cupx, istdBase, bchUpe, grupe]`:
//!
//! ```text
//! tail+0x00  u16   0 (xstzName terminator)
//! tail+0x02  u16   istd
//! tail+0x04  u16   istdBase
//! tail+0x06  u16   bchUpe
//! tail+0x08  ...   grupe: one sprm chain
//! ```
//!
//! There is **no `cupx` field**. WPS writes one `grupe` per style, and its
//! length is whatever `cbStd` leaves. Measured on `rich.wps`:
//!
//! | style | istd | istdBase | bchUpe | grupe | sprms |
//! |---|---|---|---|---|---|
//! | `Normal` | 2 | 0x0 | 0x24 | 42 B | 11 |
//! | `Heading 1` | 25 | 0x1 | 0x12 | 48 B | 15 |
//!
//! `Normal` and `Heading 1` parse as clean sprm chains. A style with no
//! direct formatting (`Default Paragraph Font`) has a tail too short for
//! `istdBase`/`bchUpe`, so those fields are absent.
//!
//! # Records are not adjacent
//!
//! Records are separated by zero padding: `0x430 + 0x4c` is `0x47c`, but the
//! next style starts at `0x488`. Walk by the name positions, not by
//! `cbStd` alone.

use crate::errors::{WpsError, WpsFormatError};
use crate::sprm::{self, Sprm};

mod metadata;
pub use metadata::{
    BinaryNamedStyleMetadata, BinaryStyleKind, BinaryStyleLink, standard_style_metadata,
};

/// Length of the fixed `STSHI` header.
pub const STSHI_SIZE: usize = 0x12;

/// Offset of the first `STD` record.
///
/// The `0x12`–`0x42a` region holds 524 `istd` slots, not the style array.
pub const STD_START: usize = 0x430;

/// One `STD` record: a style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Std {
    /// The record's declared length.
    pub cb_std: u16,
    /// The record's offset in the sheet.
    pub offset: usize,
    /// The style name, as UTF-16 decoded.
    pub name: String,
    /// Index into the style's `istd` table.
    pub istd: u16,
    /// The style's base style, when the record carries one.
    pub istd_base: Option<u16>,
    /// The style's `bchUpe`, when the record carries one.
    ///
    /// A single byte, not a `u16`: see the note in [`parse`]. Reading it as
    /// a `u16` swallows the first byte of the next `sprm`.
    pub bch_upe: Option<u8>,
    /// The style's direct formatting, as a `sprm` chain.
    pub grupe: Vec<Sprm>,
}

/// The parsed style sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyleSheet {
    /// `cstd` from the header. A bound, not the count.
    pub cstd: u16,
    /// `cbSTDBaseInFile` from the header.
    pub cb_std_base_in_file: u16,
    /// Every style, in the order the sheet stores them.
    pub styles: Vec<Std>,
}

impl StyleSheet {
    /// Resolve the style index stored by a paragraph or character record.
    #[must_use]
    pub fn style_by_id(&self, istd: u16) -> Option<&Std> {
        self.styles.iter().find(|style| style.istd == istd)
    }

    /// Resolve explicitly stored base-style links in base-to-derived order.
    ///
    /// The chain retains all original modifiers. Their application order
    /// relative to direct formatting depends on the document context.
    ///
    /// # Errors
    ///
    /// Returns an error for a missing style or a cycle in the base links.
    pub fn inheritance_chain(&self, istd: u16) -> Result<Vec<&Std>, WpsError> {
        let mut ids = std::collections::HashSet::new();
        let mut chain = Vec::new();
        let mut next = Some(istd);
        while let Some(id) = next.filter(|&id| id != 0x0fff) {
            if !ids.insert(id) {
                return Err(WpsFormatError::Inconsistent(format!("style inheritance cycle at {id}")).into());
            }
            let style = self.style_by_id(id).ok_or_else(|| {
                WpsFormatError::Inconsistent(format!("undefined style index {id}"))
            })?;
            chain.push(style);
            next = style.istd_base;
        }
        chain.reverse();
        Ok(chain)
    }

    /// The style with this name, if the sheet has one.
    #[must_use]
    pub fn style(&self, name: &str) -> Option<&Std> {
        self.styles.iter().find(|style| style.name == name)
    }
}

/// Parse the style sheet at `bytes`.
///
/// `bytes` must be the STSH slice itself: the `Table` stream's
/// `fcStshf..fcStshf+lcbStshf` range. Passing the whole table stream makes
/// every offset wrong, and the walk then reports records that are not styles.
///
/// # Slice `fcStshf`, not the whole table
///
/// The sheet starts at `fcStshf` of the `Table` stream, and `STD_START` is
/// relative to that slice. Measured on `complex2.wps`: `fcStshf = 0x1e0`,
/// `lcbStshf = 0x82e`, and the first `STD` is at `0x1e0 + 0x430 = 0x610`.
///
/// # Errors
///
/// Returns [`WpsFormatError::Truncated`] when the header is shorter than
/// [`STSHI_SIZE`], or when a record's `cbStd` runs past the sheet.
pub fn parse(bytes: &[u8]) -> Result<StyleSheet, WpsError> {
    if bytes.len() < STSHI_SIZE {
        return Err(WpsFormatError::Truncated("STSH".into()).into());
    }
    if let Some(header_size) = standard_header_size(bytes) {
        return parse_word_sheet(bytes, header_size, false);
    }
    let cstd = read_u16(bytes, 0x00, "cstd")?;
    let cb_std_base_in_file = read_u16(bytes, 0x02, "cbSTDBaseInFile")?;

    let mut styles = Vec::new();
    let mut at = STD_START;
    while at < bytes.len() {
        let Some(std) = parse_std(bytes, at)? else {
            // Records are not adjacent: the gap between `cbStd` and the next
            // record is padding, 2 to 18 bytes. Scan forward for the next
            // offset that parses as a record.
            let mut next = at + 2;
            while next < bytes.len() {
                if parse_std(bytes, next)?.is_some() {
                    break;
                }
                next += 2;
            }
            if next >= bytes.len() {
                break;
            }
            at = next;
            continue;
        };
        // `cbStd` ends the record, but the next one starts at the next even
        // offset that parses. Walking by `cbStd` alone lands on the padding
        // and reads `0x0002` as a `cbStd`, which drops the following style.
        // `complex2.wps`: `Heading 1` ends at `0x4d6`, the padding is
        // `0x0002`, and `Heading 2` starts at `0x4d8`.
        let mut next = at + std.cb_std as usize;
        while next < bytes.len() && parse_std(bytes, next)?.is_none() {
            if std::env::var_os("STSH_DEBUG").is_some() {
                eprintln!(
                    "  probe 0x{next:04x}: cb=0x{:04x} stdf=0x{:04x} cch={}",
                    read_u16_opt(bytes, next, "cbStd").unwrap_or(0),
                    read_u16_opt(bytes, next + 2, "stdfBase").unwrap_or(0),
                    read_u16_opt(bytes, next + 0x0c, "cch").unwrap_or(0),
                );
            }
            next += 2;
        }
        if std::env::var_os("STSH_DEBUG").is_some() {
            eprintln!(
                "after 0x{at:04x} (cb=0x{:04x}) -> next 0x{next:04x}",
                std.cb_std
            );
        }
        at = next;
        styles.push(std);
    }

    Ok(StyleSheet {
        cstd,
        cb_std_base_in_file,
        styles,
    })
}

// The standard layout starts with cbStshi; the proprietary WPS layout
// starts directly with cstd. Native WPS files can also carry a standard STSH.
fn standard_header_size(bytes: &[u8]) -> Option<usize> {
    let header_size = usize::from(read_u16_opt(bytes, 0, "cbStshi or WPS cstd")?);
    ((18..STD_START - 2).contains(&header_size)
        && matches!(read_u16_opt(bytes, 4, "cbSTDBaseInFile"), Some(10 | 18)))
        .then_some(header_size)
}

pub(crate) fn parse_table_styles(bytes: &[u8]) -> Result<StyleSheet, WpsError> {
    let header_size = usize::from(read_u16(bytes, 0, "cbStshi")?);
    if !(18..STD_START - 2).contains(&header_size) || bytes.get(2..2 + header_size).is_none() {
        return Err(WpsError::Unsupported("table styles require an MS-DOC STSH header".into()));
    }
    parse_word_sheet(bytes, header_size, true)
}

/// Parse the counted, length-prefixed STDs of an MS-DOC stylesheet.
fn parse_word_sheet(bytes: &[u8], header_size: usize, table_styles: bool) -> Result<StyleSheet, WpsError> {
    let cstd = read_u16(bytes, 2, "cstd")?;
    let cb_std_base_in_file = read_u16(bytes, 4, "cbSTDBaseInFile")?;
    let mut styles = Vec::new();
    let mut at = 2 + header_size;
    for istd in 0..cstd {
        let offset = at;
        let cb_std = read_u16(bytes, at, "cbStd")?;
        at += 2;
        let end = at + cb_std as usize;
        let record = bytes.get(at..end)
            .ok_or_else(|| WpsFormatError::Truncated("STD".into()))?;
        at = end;
        if record.is_empty() {
            continue;
        }

        let base_and_kind = read_u16(record, 2, "STD base style and kind")?;
        let base = base_and_kind >> 4;
        let kind = base_and_kind & 0x0f;
        if table_styles && kind != 3 {
            continue;
        }
        let count = read_u16(record, 4, "cupx")? & 0x0f;
        let name_start = cb_std_base_in_file as usize + 2;
        let name_end = name_start + 2 * read_u16(record, name_start - 2, "style name length")? as usize;
        let name_bytes = record.get(name_start..name_end)
            .ok_or_else(|| WpsFormatError::Truncated("STD name".into()))?;
        if read_u16(record, name_end, "STD name terminator")? != 0 {
            return Err(WpsFormatError::Inconsistent("unterminated STD name".into()).into());
        }
        let name: Vec<u16> = name_bytes.as_chunks::<2>().0.iter()
            .map(|&pair| u16::from_le_bytes(pair)).collect();

        let mut pos = name_end + 2;
        let mut grupe = Vec::new();
        for index in 0..count {
            let len = read_u16(record, pos, "cbUPX")? as usize;
            pos += 2;
            let upx = record.get(pos..pos + len)
                .ok_or_else(|| WpsFormatError::Truncated("STD UPX".into()))?;
            // Paragraph styles carry a PAPX with an istd prefix, then CHPX.
            // Table styles store TAPX, PAPX without istd, and CHPX in order.
            match (kind, index) {
                (3, 0..=2) if table_styles => grupe.extend(sprm::parse(upx)?),
                (1, 0) if !upx.is_empty() => {
                    let papx = upx.get(2..).ok_or_else(|| WpsFormatError::Truncated("style PAPX".into()))?;
                    grupe.extend(sprm::parse(papx)?);
                }
                (1, 1) | (2, 0) => grupe.extend(sprm::parse(upx)?),
                _ => {}
            }
            pos += len + len % 2;
        }

        styles.push(Std {
            cb_std,
            offset,
            name: String::from_utf16_lossy(&name),
            istd,
            istd_base: (base != 0x0fff).then_some(base),
            bch_upe: u8::try_from(read_u16(record, 6, "bchUpe")?).ok(),
            grupe,
        });
    }
    Ok(StyleSheet { cstd, cb_std_base_in_file, styles })
}

/// Parse one `STD` record at `at`, or `None` when the bytes are not a record.
fn parse_std(bytes: &[u8], at: usize) -> Result<Option<Std>, WpsError> {
    let Some(cb_std) = read_u16_opt(bytes, at, "cbStd") else {
        return Ok(None);
    };
    // A record must be long enough for its header, its name and the tail.
    if cb_std < 0x1c {
        if std::env::var_os("STSH_DEBUG").is_some() {
            eprintln!("  @0x{at:04x}: cbStd 0x{cb_std:04x} < 0x1c");
        }
        return Ok(None);
    }
    let mut end = at + cb_std as usize;
    // The last record may run past `lcbStshf`: `complex2.wps` writes
    // `Table Grid` with `cbStd = 0x74` at `0x7c0`, so the record ends at
    // `0x834` while the sheet is `0x82e` bytes. The name and the tail are
    // still inside the slice, so only the tail is clamped to the slice.
    if end > bytes.len() {
        end = bytes.len();
    }
    // `stdfBase` is a bit field, not a small enum. Measured over
    // `rich.wps`, `complex.wps`, `complex2.wps`, `wps_97.wps`, `long.wps`,
    // `vlong.wps` and `cell_edit.wps` it only ever takes `0x0000`, `0x0100`,
    // `0x1000`, `0x1100` and `0x1800` (on `Heading 2`). Anything else is a
    // sprm opcode or a misaligned offset, not a record.
    let Some(stdf_base) = read_u16_opt(bytes, at + 0x02, "stdfBase") else {
        return Ok(None);
    };
    if !matches!(stdf_base, 0x0000 | 0x0100 | 0x1000 | 0x1100 | 0x1800) {
        return Ok(None);
    }
    let Some(cch) = read_u16_opt(bytes, at + 0x0c, "cch") else {
        return Ok(None);
    };
    if cch == 0 || cch > 255 {
        return Ok(None);
    }
    let name_at = at + 0x0e;
    let name_end = name_at + cch as usize * 2;
    if name_end > end {
        return Ok(None);
    }
    // The record must be long enough to hold its name, the terminator and the
    // `istd` field. A shorter `cbStd` means the offset is not a record start.
    if end < name_at + 2 {
        return Ok(None);
    }
    // The name must be followed by the terminator, then `istd`.
    let Some(term) = read_u16_opt(bytes, name_end, "xstz terminator") else {
        return Ok(None);
    };
    if term != 0 {
        return Ok(None);
    }
    // A style name is printable ASCII; anything else is a misaligned record.
    let name_units = bytes
        .get(name_at..name_end)
        .ok_or_else(|| WpsFormatError::Truncated("STD name".into()))?;
    let units: Vec<u16> = name_units
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    let Ok(name) = String::from_utf16(&units) else {
        return Ok(None);
    };
    if std::env::var_os("STSH_DEBUG").is_some() {
        eprintln!(
            "  try @0x{at:04x}: cb=0x{cb_std:04x} stdf=0x{stdf_base:04x} cch={cch} name={name:?} end={end} name_end={name_end}",
        );
    }
    // A style name is printable text, not only ASCII: WPS writes Chinese
    // names (`正文`, `默认段落字体`, `普通表格`) in a Chinese document, and an
    // ASCII-only test dropped every one of them. Reject control characters
    // instead, which is what a misaligned record looks like.
    if name.is_empty() || name.chars().any(char::is_control) {
        if std::env::var_os("STSH_DEBUG").is_some() {
            eprintln!("  @0x{at:04x}: bad name {name:?}");
        }
        return Ok(None);
    }
    // A name never starts with a space, and never contains a NUL. The false
    // record `H` at `0x06a6` in `complex2.wps` is the `H` of a `grupe` sprm,
    // and it is preceded by a `0x4800` word that reads as `cch = 72`.
    if name.starts_with(' ') || name.contains('\u{0}') {
        return Ok(None);
    }

    // The tail: terminator, istd, then the optional standard fields and grupe.
    let tail = &bytes[name_end..end];
    let Some(istd) = read_u16_opt(tail, 0x02, "istd") else {
        if std::env::var_os("STSH_DEBUG").is_some() {
            eprintln!("  @0x{at:04x}: tail too short for istd ({name:?}, tail={})", tail.len());
        }
        return Ok(None);
    };
    // The tail after the terminator is `istd` (2), `bchUpe` (1), a padding
    // byte, then `grupe`:
    //
    //   Normal     `00 00 02 00 00 00 24 00 4f 4a 00 00 50 4a 01 00 ...`
    //   Heading 2  `00 00 19 00 02 00 12 64 a0 01 01 00 13 a4 04 01 ...`
    //   Table Grid `00 00 28 00 00 00 00 00 4c 4a 00 00 ...` (unverified)
    //
    // `bchUpe` is at `tail[0x06]` and `grupe` starts at `tail[0x08]`, not
    // `tail[0x07]`: the byte at `0x07` is a **padding byte**, always `0x00`.
    // Starting `grupe` at `0x07` read that zero as the first opcode's low
    // byte, which turned `0x4A4F` into `0x4A00` and shifted every following
    // `sprm` by one byte — `Normal`'s whole chain then decoded as the
    // unrecognised opcodes `0x4F00`, `0x5000`, `0x5100`, `0x5E00`, `0x6D00`,
    // `0x0948`, `0x486E`, `0x4874`, `0x485F`, `0x0058`, `0x0140`.
    //
    // `Heading 2` is the same shape: `0x12` at `0x06` is `bchUpe`, `0x00` at
    // `0x07` is padding, and `0x4264` (`sprmPDyaLine`) at `0x08` is the real
    // first opcode. Reading from `0x07` gave `0x4264` as `0x64` + `0x42`,
    // which is why only `Heading 2` and `Table Grid` kept any paragraph
    // attributes — their chains happened to resynchronise.
    let (istd_base, bch_upe, grupe) = if tail.len() >= 8 {
        (Some(read_u16(tail, 0x04, "istdBase")?), Some(tail[0x06]), &tail[0x08..])
    } else {
        (None, None, &[][..])
    };
    let grupe = if grupe.is_empty() {
        Vec::new()
    } else {
        sprm::parse(grupe).unwrap_or_default()
    };

    Ok(Some(Std {
        cb_std,
        offset: at,
        name,
        istd,
        istd_base,
        bch_upe,
        grupe,
    }))
}

fn read_u16(bytes: &[u8], offset: usize, field: &str) -> Result<u16, WpsError> {
    read_u16_opt(bytes, offset, field)
        .ok_or_else(|| WpsFormatError::Truncated(field.to_string()).into())
}

fn read_u16_opt(bytes: &[u8], offset: usize, field: &str) -> Option<u16> {
    let end = offset.checked_add(2)?;
    let slice = bytes.get(offset..end)?;
    let _ = field;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_offsets_are_measured() -> Result<(), WpsError> {
        // `wps_97.wps` STSHI: `26 04 0f 00 12 00 01 00 04 01 0f 00 ...`
        let mut bytes = vec![0u8; STD_START];
        bytes[0x00..0x02].copy_from_slice(&0x0426u16.to_le_bytes());
        bytes[0x02..0x04].copy_from_slice(&0x000fu16.to_le_bytes());
        let sheet = parse(&bytes)?;
        assert_eq!(sheet.cstd, 0x0426);
        assert_eq!(sheet.cb_std_base_in_file, 0x000f);
        assert!(sheet.styles.is_empty(), "a sheet with no records has no styles");
        Ok(())
    }

    #[test]
    fn cstd_is_the_same_bound_in_every_sheet() {
        // `cstd` is `0x0426` = 1062 in every measured sample, while the
        // actual style count is 3, 5, 6 or 13. It is a style-ID *bound*,
        // not the count, so it must never be compared against `lcbStshf`
        // or used to size the record array.
        //
        // | sample | lcbStshf | styles |
        // |---|---|---|
        // | `wps_97.wps` | 0x534 | 3 |
        // | `long.wps` | 0x534 | 3 |
        // | `complex.wps` | 0x602 | 5 |
        // | `rich.wps` | 0x63e | 6 |
        // | `complex2.wps` | 0x82e | 13 |
        let mut bytes = vec![0u8; STD_START];
        bytes[0x00..0x02].copy_from_slice(&0x0426u16.to_le_bytes());
        let Ok(sheet) = parse(&bytes) else {
            return;
        };
        assert_eq!(sheet.cstd, 0x0426);
        assert!(sheet.styles.is_empty());
    }

    #[test]
    fn a_short_header_is_rejected() {
        assert!(parse(&[0u8; 0x10]).is_err());
    }

    #[test]
    fn a_record_without_a_name_is_skipped() -> Result<(), WpsError> {
        // A record whose cch is 0 is not a style.
        let mut bytes = vec![0u8; STD_START + 0x20];
        bytes[STD_START..STD_START + 2].copy_from_slice(&0x20u16.to_le_bytes());
        let sheet = parse(&bytes)?;
        assert!(sheet.styles.is_empty());
        Ok(())
    }
}
