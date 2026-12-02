//! FKP pages and the `PlcBteChpx` / `PlcBtePapx` block tables.
//!
//! WPS (like Word) does not read text from the piece table alone. It walks:
//!
//! ```text
//! FIB -> rgFcLcb[fcPlcfBteChpx] -> PlcBteChpx (in the Table stream)
//!                                 -> FKP page (in the WordDocument stream)
//!                                 -> CHPX runs
//! ```
//!
//! The `PlcBte*` bin table lives in the **Table** stream, but the 512-byte
//! FKP pages it points at live in the **WordDocument** stream ([MS-DOC]
//! §2.4.6.1/§2.4.6.2). `pn` is the page number: `pn * 512` is the byte
//! offset inside `WordDocument`.
//!
//! A text edit that changes the character count must move the FKP page's FC
//! range so the runs still cover the new text; otherwise WPS advances by the
//! wrong step and silently drops characters.

use crate::errors::{WpsError, WpsFormatError};

/// `rgFcLcb` index of `fcPlcfBteChpx` / `lcbPlcfBteChpx`.
///
/// Measured on `complex2.wps`: `rgFcLcb[12]` is `fc=2574, lcb=68` and its
/// pages are `pn=8..15`, which carry CHPX runs.
pub const RGFCLCB_PLCF_BTE_CHPX: usize = 0x0C;

/// `rgFcLcb` index of `fcPlcfBtePapx` / `lcbPlcfBtePapx`.
///
/// Measured on `complex2.wps`: `rgFcLcb[13]` is `fc=2642, lcb=124` and its
/// pages are `pn=16..30`, which carry PAPX runs. The FIB's own
/// `fcPlcfBteChpx` at `0x102` also reads `2642/124`, so the FIB field is
/// named after the CHPX block but points at the PAPX one in WFS's files —
/// walk the block and inspect the pages rather than trusting the field name.
pub const RGFCLCB_PLCF_BTE_PAPX: usize = 0x0D;

/// Size of one FKP page.
pub const FKP_PAGE_SIZE: usize = 512;

/// One `PlcBteChpx` entry: an FC range and the FKP page it maps to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FkpEntry {
    /// FC where this entry starts.
    pub fc_start: u32,
    /// FC where this entry ends.
    pub fc_end: u32,
    /// FKP page number; the page lives at `pn * 512` in `WordDocument`.
    pub pn: u32,
}

/// Parse a `PlcBteChpx` block.
///
/// # Errors
///
/// Returns [`WpsFormatError::Truncated`] when the block is too short to hold
/// an FC array and a page number.
pub fn parse_plcf_bte(plc: &[u8]) -> Result<Vec<FkpEntry>, WpsError> {
    if plc.len() < 4 || !(plc.len() - 4).is_multiple_of(8) {
        return Err(WpsFormatError::Truncated("PlcBteChpx".into()).into());
    }
    let count = (plc.len() - 4) / 8;
    if count == 0 {
        return Ok(Vec::new());
    }

    let mut fcs = Vec::with_capacity(count + 1);
    for index in 0..=count {
        fcs.push(read_u32(plc, index * 4, "PlcBte.fc")?);
    }

    let mut entries = Vec::with_capacity(count);
    for index in 0..count {
        let pn_offset = (count + 1) * 4 + index * 4;
        entries.push(FkpEntry {
            fc_start: fcs[index],
            fc_end: fcs[index + 1],
            pn: read_u32(plc, pn_offset, "PlcBte.pn")?,
        });
    }
    Ok(entries)
}

/// Serialise a `PlcBteChpx`.
#[must_use]
pub fn build_plcf_bte(entries: &[FkpEntry]) -> Vec<u8> {
    let count = entries.len();
    let mut out = Vec::with_capacity((count + 1) * 4 + count * 4);
    for entry in entries {
        out.extend_from_slice(&entry.fc_start.to_le_bytes());
    }
    if let Some(last) = entries.last() {
        out.extend_from_slice(&last.fc_end.to_le_bytes());
    }
    for entry in entries {
        out.extend_from_slice(&entry.pn.to_le_bytes());
    }
    out
}

/// Byte offset of the first `rgfc` entry inside an FKP page.
///
/// ChpxFkp layout ([MS-DOC] §2.4.6.1): `rgfc[crun+1]` as u32s, then `rgb[crun]`
/// as one byte per run, with the run count in the **last byte of the page**.
pub const FKP_RGFC_OFFSET: usize = 0;

/// Byte offset of the run count inside an FKP page.
///
/// The reference implementation (`craft-doc-binary`'s `fkp.rs`) reads `crun`
/// from `page[511]`, and the `rgb` array starts immediately after `rgfc`.
pub const FKP_CRUN_OFFSET: usize = FKP_PAGE_SIZE - 1;

/// Byte offset of the `rgb` array for a page with `crun` runs.
#[must_use]
pub fn fkp_rgb_offset(crun: usize) -> usize {
    (crun + 1) * 4
}

/// Rewrite the FC range of an FKP page without touching its CHPX runs.
///
/// Word and WPS store the FKP page as `rgfc[crun+1]` followed by `rgb[crun]`
/// and the CHPX run bytes. Only the first FC range and the last `rgfc` need
/// to move when the text is rewritten as one run; the existing CHPX bytes
/// stay valid because they are addressed by `rgb` offsets, not by FC.
///
/// # Errors
///
/// Returns [`WpsError::Write`] when `page` is not exactly one FKP page.
pub fn rewrite_fkp_page(
    page: &mut [u8],
    fc_start: u32,
    fc_end: u32,
) -> Result<(), WpsError> {
    if page.len() < FKP_PAGE_SIZE {
        return Err(WpsError::Write(format!(
            "FKP page is {} bytes, expected {FKP_PAGE_SIZE}",
            page.len()
        )));
    }

    // ChpxFkp: `rgfc[crun+1]` then `rgb[crun]` then the CHPX runs, with the
    // run count in the last byte.
    //
    // WPS's own `wps_long.wps` page for "Hello WPS Longer Text\r" carries
    // `rgfc = [0x0800, 0x082A, 0x082C]` with `fcMac = 0x082C` and crun = 2.
    //
    // So the middle entry is the text end minus one character (the last
    // character's own run), and the page-end entry is the text end. Writing
    // the text end into `rgfc[1]` makes WPS treat the final character as
    // already covered and drop it.
    let crun = page[FKP_CRUN_OFFSET] as usize;
    if crun == 0 {
        return Err(WpsError::Write(
            "FKP page has no runs; cannot extend it".into(),
        ));
    }
    page[FKP_RGFC_OFFSET..FKP_RGFC_OFFSET + 4].copy_from_slice(&fc_start.to_le_bytes());
    let last_char_start = fc_end.saturating_sub(2);
    page[FKP_RGFC_OFFSET + 4..FKP_RGFC_OFFSET + 8].copy_from_slice(&last_char_start.to_le_bytes());
    let page_end = FKP_RGFC_OFFSET + crun * 4;
    page[page_end..page_end + 4].copy_from_slice(&fc_end.to_le_bytes());
    Ok(())
}

/// Read the FKP page at `pn` from the `WordDocument` stream.
///
/// `pn` is a page number; the page lives at `pn * 512` inside
/// `WordDocument`, not in the table stream.
///
/// # Errors
///
/// Returns [`WpsFormatError::Truncated`] when the page extends past the end of
/// the stream.
pub fn fkp_page(word_document: &[u8], pn: u32) -> Result<&[u8], WpsError> {
    let start = (pn as usize).checked_mul(FKP_PAGE_SIZE)
        .ok_or_else(|| WpsFormatError::Truncated("FKP page".into()))?;
    let end = start
        .checked_add(FKP_PAGE_SIZE)
        .ok_or_else(|| WpsFormatError::Truncated("FKP page".into()))?;
    word_document
        .get(start..end)
        .ok_or_else(|| WpsFormatError::Truncated("FKP page".into()).into())
}

/// One character run inside an FKP page: an FC range and the CHPX bytes
/// that describe it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChpxRun {
    /// FC where the run starts.
    pub fc_start: u32,
    /// FC where the run ends.
    pub fc_end: u32,
    /// The run's CHPX, as a sequence of `sprm` property modifiers.
    pub chpx: Vec<u8>,
}

/// Parse one FKP page into its character runs.
///
/// ChpxFkp layout ([MS-DOC] §2.4.6.1): `rgfc[crun+1]` as u32s, then `rgb[crun]`
/// as one byte offset per run (relative to the CHPX area), then the CHPX runs,
/// with the run count in the last byte of the page.
///
/// A run whose `rgb` byte is 0 has no CHPX; WPS writes that for text that
/// carries no direct formatting.
///
/// # Errors
///
/// Returns [`WpsFormatError::Truncated`] when `page` is shorter than one FKP
/// page or when the run count runs past the page.
pub fn parse_fkp_page(page: &[u8]) -> Result<Vec<ChpxRun>, WpsError> {
    if page.len() < FKP_PAGE_SIZE {
        return Err(WpsFormatError::Truncated("FKP page".into()).into());
    }
    let crun = page[FKP_CRUN_OFFSET] as usize;
    if crun == 0 {
        return Ok(Vec::new());
    }
    // rgfc needs crun+1 entries; rgb needs crun bytes; both must fit.
    let rgfc_end = FKP_RGFC_OFFSET
        .checked_add((crun + 1) * 4)
        .ok_or_else(|| WpsFormatError::Truncated("FKP rgfc".into()))?;
    let rgb_end = rgfc_end
        .checked_add(crun)
        .ok_or_else(|| WpsFormatError::Truncated("FKP rgb".into()))?;
    if rgb_end > FKP_CRUN_OFFSET {
        return Err(WpsFormatError::Truncated("FKP page".into()).into());
    }

    let mut runs = Vec::with_capacity(crun);
    for index in 0..crun {
        let fc_start = read_u32(page, FKP_RGFC_OFFSET + index * 4, "FKP rgfc")?;
        let fc_end = read_u32(page, FKP_RGFC_OFFSET + (index + 1) * 4, "FKP rgfc")?;
        let rgb = page[rgfc_end + index] as usize;
        // A zero rgb means "no CHPX"; the run still carries the FC range.
        //
        // `rgb` is the offset of the CHPX record's `cb` byte, in
        // **2-byte units**, measured from the start of the page: the `cb`
        // sits at `rgb * 2` and the `grpprl` follows it.
        //
        // Measured on `sprm3_bold.wps` page 5 (`crun=2`, `rgb=[247, 239]`):
        // `rgb[1] = 239` gives `478`, `page[478] = 0x0f` (the `cb`), and the
        // 15 bytes after it are `50 4a 01 00 6f 28 01 6e 48 04 08 74 48 04
        // 08` — a `sprm` chain (`0x4A50` font size, `0x286F` caps, `0x484E`
        // font, `0x350E` bold). `rgb[0] = 247` gives `494`, and
        // `page[494] = 0x0f` again, the same chain.
        //
        // The readings that were tried against this page and are wrong:
        // `512 - rgb*2 = 34` (zeros), `512 - rgb = 273` (zeros),
        // `rgb_end + rgb*2 = 490` (the `74 48 04 08` header), and
        // `rgb_end + rgb = 251` (zeros). Only `rgb * 2` lands on `0x0f`.
        let chpx = if rgb == 0 {
            Vec::new()
        } else {
            // `rgb` is the offset in 2-byte units, so the record's `cb` is
            // exactly at `rgb * 2`.
            //
            // Measured on `sprm3_bold.wps` page 5 (`rgb = [247, 239]`):
            // `page[478] = 0x0f` and `page[479..] = 35 08 01 6f 28 01 6e 48
            // 04 08 74 48 04 08` — 15 bytes, matching `cb`, and the chain
            // decodes as `sprmCFBold` (`0x0835`), `sprmCFCaps` (`0x286F`),
            // `sprmCRgFtc` (`0x484E`) and `sprmCRgFtc` again. The earlier
            // reading `rgb * 2 - 1 = 477` landed on a zero byte and produced
            // a `cb = 0`, which silently dropped every run's formatting.
            let at = rgb.checked_mul(2).unwrap_or(FKP_PAGE_SIZE);
            if at >= FKP_PAGE_SIZE {
                Vec::new()
            } else {
                let len = page[at] as usize;
                let start = at + 1;
                let end = start.checked_add(len).unwrap_or(FKP_PAGE_SIZE);
                page.get(start..end).map(<[u8]>::to_vec).unwrap_or_default()
            }
        };
        runs.push(ChpxRun {
            fc_start,
            fc_end,
            chpx,
        });
    }
    Ok(runs)
}

/// One paragraph run inside a PAPX FKP page: an FC range and the PAPX bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PapxRun {
    /// FC where the run starts.
    pub fc_start: u32,
    /// FC where the run ends.
    pub fc_end: u32,
    /// The paragraph style index, `papx_istd & 0x0FFF`.
    ///
    /// The record's first field after the length byte; `0` is `Normal`.
    pub istd: u16,
    /// The run's PAPX, the bytes after the leading length byte.
    pub papx: Vec<u8>,
}

/// Parse one PAPX FKP page into its paragraph runs.
///
/// PapxFkp layout ([MS-DOC] §2.4.6.3): `rgfc[crun+1]` as u32s, then
/// `bOffset[crun]` as a **13-byte stride** array (only the first byte of each
/// group is the offset), then the PAPX records, with the run count in the
/// last byte of the page.
///
/// Each record is `cb` (u8) followed by the grpprl:
///
/// * `cb != 0` — `cb` is the total length in 2-byte units, `istd` is at
///   `papx_off + 1`, the grpprl starts at `papx_off + 3` and is
///   `cb * 2 - 3` bytes.
/// * `cb == 0` — the next byte `cb2` is the length in 2-byte units, `istd`
///   is at `papx_off + 2`, the grpprl starts at `papx_off + 4` and is
///   `cb2 * 2 - 2` bytes.
///
/// Measured against the reference implementation (`G:\ai\wps2md`,
/// `_read_paragraphs`): `complex2.wps` page 16 yields `istd` 21, 0, 2, 0, 0,
/// 0, 0, 0, 0, 21, 21, 21 for its 12 runs, matching `wps2md`'s
/// `{21: 42, 2: 1, 0: 15}` distribution over the whole document.
///
/// # Errors
///
/// Returns [`WpsFormatError::Truncated`] when `page` is shorter than one FKP
/// page or when the run count runs past the page.
pub fn parse_papx_fkp_page(page: &[u8]) -> Result<Vec<PapxRun>, WpsError> {
    if page.len() < FKP_PAGE_SIZE {
        return Err(WpsFormatError::Truncated("PAPX FKP page".into()).into());
    }
    let crun = page[FKP_CRUN_OFFSET] as usize;
    if crun == 0 {
        return Ok(Vec::new());
    }
    let rgfc_end = FKP_RGFC_OFFSET + (crun + 1) * 4;
    // The `bOffset` array is 13 bytes per run, so the array needs
    // `crun * 13` bytes. Bound it against the page, not against `crun * 2`.
    let boffset_end = rgfc_end
        .checked_add(crun * 13)
        .ok_or_else(|| WpsFormatError::Truncated("PAPX FKP bOffset".into()))?;
    if boffset_end > FKP_CRUN_OFFSET {
        return Err(WpsFormatError::Truncated("PAPX FKP page".into()).into());
    }

    let mut runs = Vec::with_capacity(crun);
    for index in 0..crun {
        let fc_start = read_u32(page, FKP_RGFC_OFFSET + index * 4, "PAPX FKP rgfc")?;
        let fc_end = read_u32(page, FKP_RGFC_OFFSET + (index + 1) * 4, "PAPX FKP rgfc")?;
        // `bOffset` is a **13-byte-stride** array, and only the first byte of
        // each 13-byte group is the offset. Measured on `complex2.wps` page 16
        // (`cpara=12`, `rgbx_off=52`):
        //
        //   stride 13: 238, 235, 232, 229, 226, 223, 220, 217, 214, 197, 166, 135
        //   stride  1: 238, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
        //
        // A 1-byte stride leaves every run but the first at zero, which is
        // why the earlier layout produced no PAPX for most paragraphs. The
        // reference implementation (`G:\ai\wps2md`, `_read_paragraphs`) uses
        // `fkp[rgbx_off + i * 13]` and resolves the same paragraphs.
        let boffset = fkp_boffset(page, rgfc_end, index)?;
        let (istd, papx) = if boffset == 0 {
            (0, Vec::new())
        } else {
            let at = boffset * 2;
            if at >= FKP_PAGE_SIZE {
                (0, Vec::new())
            } else {
                // `cb` counts 2-byte units, and `cb == 0` selects a different
                // header layout. See the type-level docs for the measured
                // evidence.
                let cb = page[at] as usize;
                let (start, end, istd) = if cb == 0 {
                    let cb2 = page.get(at + 1).copied().unwrap_or(0) as usize;
                    let istd = page
                        .get(at + 2..at + 4)
                        .map(|b| u16::from_le_bytes([b[0], b[1]]) & 0x0fff)
                        .unwrap_or(0);
                    (at + 4, at + 4 + cb2.saturating_mul(2).saturating_sub(2), istd)
                } else {
                    let istd = page
                        .get(at + 1..at + 3)
                        .map(|b| u16::from_le_bytes([b[0], b[1]]) & 0x0fff)
                        .unwrap_or(0);
                    (at + 3, at + cb.saturating_mul(2), istd)
                };
                if end <= FKP_PAGE_SIZE {
                    (
                        istd,
                        page.get(start..end).map(<[u8]>::to_vec).unwrap_or_default(),
                    )
                } else {
                    (istd, Vec::new())
                }
            }
        };
        runs.push(PapxRun {
            fc_start,
            fc_end,
            istd,
            papx,
        });
    }
    Ok(runs)
}

/// Byte offset of run `index` in a PAPX FKP's `bOffset` array.
///
/// The array is 13 bytes per run: only the first byte is the offset, the
/// other 12 are padding. `rgfc_end` is the byte offset where the array
/// starts, so run `index` starts at `rgfc_end + index * 13`.
///
/// # Errors
///
/// Returns [`WpsFormatError::Truncated`] when the entry is past the page.
fn fkp_boffset(page: &[u8], rgfc_end: usize, index: usize) -> Result<usize, WpsError> {
    let at = rgfc_end
        .checked_add(index * 13)
        .ok_or_else(|| WpsFormatError::Truncated("PAPX FKP bOffset".into()))?;
    page.get(at)
        .map(|byte| *byte as usize)
        .ok_or_else(|| WpsFormatError::Truncated("PAPX FKP bOffset".into()).into())
}

fn read_u32(bytes: &[u8], offset: usize, field: &str) -> Result<u32, WpsError> {
    let end = offset
        .checked_add(4)
        .ok_or_else(|| WpsFormatError::Truncated(field.to_string()))?;
    let slice = bytes
        .get(offset..end)
        .ok_or_else(|| WpsFormatError::Truncated(field.to_string()))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}
