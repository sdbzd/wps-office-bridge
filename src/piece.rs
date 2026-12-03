//! CLX (piece table) construction and parsing.
//!
//! The CLX lives in the table stream at `fcClx`/`lcbClx` and is a sequence of
//! blocks:
//!
//! ```text
//! clxt = 0x01  Prc   cbGrpprl (u16)  grpprl
//! clxt = 0x02  Pcdt  lcb (u32)       PlcPcd
//! ```
//!
//! `PlcPcd` is `(cp[n+1] u32) followed by (pcd[n] 8 bytes)`. A `Pcd` carries
//! `fc` whose bit 30 means "compressed" (1 byte per character, Cp1252) and
//! whose bits 0..29 are the byte offset. A compressed piece stores the offset
//! divided by two.

use crate::errors::{WpsError, WpsFormatError};

/// Marks a `Prc` block.
pub const CLXT_PRC: u8 = 0x01;
/// Marks a `Pcdt` block.
pub const CLXT_PCDT: u8 = 0x02;

/// Bit 30 of `Pcd.fc`: the piece is stored as one byte per character.
pub const FC_COMPRESSED: u32 = 0x4000_0000;
/// Mask of the real byte offset in `Pcd.fc`.
pub const FC_OFFSET_MASK: u32 = 0x3FFF_FFFF;

/// One entry of a piece table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Piece {
    /// Character position of the first character.
    pub cp_start: u32,
    /// Character position of the last char plus one.
    pub cp_end: u32,
    /// Byte offset into `WordDocument`.
    pub fc: u32,
    /// True when the piece is one byte per character.
    pub compressed: bool,
}

impl Piece {
    /// Number of characters in this piece.
    #[must_use]
    pub fn char_len(&self) -> u32 {
        self.cp_end.saturating_sub(self.cp_start)
    }

    /// Number of bytes in this piece.
    #[must_use]
    pub fn byte_len(&self) -> usize {
        let chars = self.char_len() as usize;
        if self.compressed { chars } else { chars * 2 }
    }

    /// Byte offset of the piece inside `WordDocument`.
    #[must_use]
    pub fn byte_offset(&self) -> usize {
        if self.compressed {
            (self.fc / 2) as usize
        } else {
            self.fc as usize
        }
    }
}

/// A parsed CLX: the pieces plus any `Prc` blocks that came before them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Clx {
    /// `Prc` blocks, in their original order.
    pub prcs: Vec<Vec<u8>>,
    /// The pieces, in CP order.
    pub pieces: Vec<Piece>,
}

impl Clx {
    /// Parse a CLX slice.
    ///
    /// # Errors
    ///
    /// Returns [`WpsError::Format`] when a `Prc` or `Pcdt` block is truncated
    /// or the piece table is malformed.
    pub fn parse(clx: &[u8]) -> Result<Self, WpsError> {
        let mut parsed = Self::default();
        if let Some(plc) = locate_plc(clx, |prc| parsed.prcs.push(prc.to_vec()))? {
            parsed.pieces = parse_plc_pcd(plc)?;
        }
        Ok(parsed)
    }

    /// Total character count covered by the pieces.
    #[must_use]
    pub fn total_chars(&self) -> u32 {
        self.pieces.last().map_or(0, |p| p.cp_end)
    }

    /// Serialise back to a CLX.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for prc in &self.prcs {
            out.push(CLXT_PRC);
            out.extend_from_slice(&(prc.len() as u16).to_le_bytes());
            out.extend_from_slice(prc);
        }
        out.push(CLXT_PCDT);
        let plc = build_plc_pcd(&self.pieces);
        out.extend_from_slice(&(plc.len() as u32).to_le_bytes());
        out.extend_from_slice(&plc);
        out
    }
}

/// Read the original property modifier word of a PCD without rebuilding CLX.
pub(crate) fn prm_at(clx: &[u8], piece: usize) -> Result<u16, WpsError> {
    let plc = locate_plc(clx, |_| {})?.ok_or_else(|| WpsFormatError::Truncated("Pcdt".into()))?;
    if plc.len() < 4 || !(plc.len() - 4).is_multiple_of(12) {
        return Err(WpsFormatError::Inconsistent("invalid PlcPcd length".into()).into());
    }
    let count = (plc.len() - 4) / 12;
    if piece >= count {
        return Err(WpsFormatError::Inconsistent("PCD index outside CLX".into()).into());
    }
    read_u16(plc, (count + 1) * 4 + piece * 8 + 6, "Pcd.Prm")
}

fn locate_plc(clx: &[u8], mut prc: impl FnMut(&[u8])) -> Result<Option<&[u8]>, WpsError> {
    let mut rest = clx;
    while let Some(&tag) = rest.first() {
        let (start, length, label) = match tag {
            CLXT_PRC => (3usize, read_u16(rest, 1, "Prc.cbGrpprl")? as usize, "Prc"),
            CLXT_PCDT => (5, read_u32(rest, 1, "Pcdt.lcb")? as usize, "Pcdt"),
            other => {
                return Err(WpsFormatError::Inconsistent(format!(
                    "unknown clxt {other:#04X} at offset {}",
                    clx.len() - rest.len()
                ))
                .into());
            }
        };
        let end = start
            .checked_add(length)
            .ok_or_else(|| WpsFormatError::Truncated(label.into()))?;
        let payload = rest
            .get(start..end)
            .ok_or_else(|| WpsFormatError::Truncated(label.into()))?;
        if tag == CLXT_PCDT {
            return Ok(Some(payload));
        }
        prc(payload);
        rest = &rest[end..];
    }
    Ok(None)
}

fn parse_plc_pcd(plc: &[u8]) -> Result<Vec<Piece>, WpsError> {
    if plc.len() < 4 {
        return Err(WpsFormatError::Truncated("PlcPcd".into()).into());
    }
    let count = (plc.len() - 4) / 12;
    if count == 0 {
        return Ok(Vec::new());
    }

    let mut cps = Vec::with_capacity(count + 1);
    for index in 0..=count {
        cps.push(read_u32(plc, index * 4, "PlcPcd.cp")?);
    }

    let mut pieces = Vec::with_capacity(count);
    for index in 0..count {
        let pcd_offset = (count + 1) * 4 + index * 8;
        let fc_raw = read_u32(plc, pcd_offset + 2, "PlcPcd.fc")?;
        pieces.push(Piece {
            cp_start: cps[index],
            cp_end: cps[index + 1],
            fc: fc_raw & FC_OFFSET_MASK,
            compressed: (fc_raw & FC_COMPRESSED) != 0,
        });
    }
    Ok(pieces)
}

fn build_plc_pcd(pieces: &[Piece]) -> Vec<u8> {
    let count = pieces.len();
    let mut out = Vec::with_capacity((count + 1) * 4 + count * 8);

    for piece in pieces {
        out.extend_from_slice(&piece.cp_start.to_le_bytes());
    }
    if let Some(last) = pieces.last() {
        out.extend_from_slice(&last.cp_end.to_le_bytes());
    }

    for piece in pieces {
        // Pcd: 2 bytes of flags, 4 bytes fc, 2 bytes prm.
        out.extend_from_slice(&0u16.to_le_bytes());
        let fc = piece.fc | if piece.compressed { FC_COMPRESSED } else { 0 };
        out.extend_from_slice(&fc.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
    }

    out
}

fn read_u16(bytes: &[u8], offset: usize, field: &str) -> Result<u16, WpsError> {
    let end = offset
        .checked_add(2)
        .ok_or_else(|| WpsFormatError::Truncated(field.to_string()))?;
    let slice = bytes
        .get(offset..end)
        .ok_or_else(|| WpsFormatError::Truncated(field.to_string()))?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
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
