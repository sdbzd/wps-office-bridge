//! Property modifiers stored in the binary Writer piece table.

use crate::{Sprm, WpsDocument, WpsError, WpsFormatError, piece, sprm};

const CLX_BLOCK: usize = 0x21;

impl WpsDocument {
    /// Read the packed PCD property word affecting the piece that contains CP.
    ///
    /// # Errors
    ///
    /// Returns an error for an out-of-range CP or a malformed piece table.
    pub fn piece_modifier_word(&self, cp: u32) -> Result<u16, WpsError> {
        let index = self.clx.pieces.partition_point(|piece| piece.cp_end <= cp);
        self.clx
            .pieces
            .get(index)
            .filter(|piece| piece.cp_start <= cp)
            .ok_or_else(|| WpsFormatError::Inconsistent("CP outside the piece table".into()))?;
        let bytes = self
            .table_block(CLX_BLOCK)?
            .ok_or_else(|| WpsFormatError::Truncated("CLX".into()))?;
        piece::prm_at(bytes, index)
    }

    /// Decode the current piece's Prm0 or Prm1 modifiers, in source order.
    ///
    /// # Errors
    ///
    /// Returns an error for an out-of-range CP, invalid PRC index, malformed
    /// operands or an unrecognized short modifier. Use
    /// [`Self::piece_modifier_word`] to inspect unsupported values.
    pub fn piece_modifiers(&self, cp: u32) -> Result<Vec<Sprm>, WpsError> {
        let word = self.piece_modifier_word(cp)?;
        if word == 0 {
            return Ok(Vec::new());
        }
        if word & 1 != 0 {
            let index = (word >> 1) as usize;
            let bytes = self.clx.prcs.get(index).ok_or_else(|| {
                WpsFormatError::Inconsistent(format!("Prm1 references absent Prc {index}"))
            })?;
            return sprm::parse(bytes);
        }
        let id = ((word >> 1) & 0x7f) as u8;
        let opcode = short_opcode(id)
            .ok_or_else(|| WpsError::Unsupported(format!("Prm0 isprm {id:#04x}")))?;
        Ok(vec![Sprm {
            opcode,
            operand: vec![(word >> 8) as u8],
        }])
    }
}

// [MS-DOC] Prm0 specifies a sparse table, independently of normal SPRM widths.
fn short_opcode(id: u8) -> Option<u16> {
    Some(match id {
        0x00 => 0x2879,
        0x04 => 0x2602,
        0x05 => 0x2461,
        0x07 => 0x2405,
        0x08 => 0x2406,
        0x09 => 0x2407,
        0x0c => 0x260a,
        0x0d => 0x2470,
        0x0e => 0x240c,
        0x0f => 0x2471,
        0x18 => 0x2416,
        0x19 => 0x2417,
        0x1d => 0x261b,
        0x25 => 0x2423,
        0x2c => 0x242a,
        0x32 => 0x2430,
        0x33 => 0x2431,
        0x35 => 0x2433,
        0x36 => 0x2434,
        0x37 => 0x2435,
        0x38 => 0x2436,
        0x39 => 0x2437,
        0x3a => 0x2438,
        0x41 => 0x0800,
        0x42 => 0x0801,
        0x43 => 0x0802,
        0x47 => 0x0806,
        0x4b => 0x080a,
        0x4d => 0x2a0c,
        0x4e => 0x0858,
        0x4f => 0x2859,
        0x50 => 0x0811,
        0x51 => 0x0818,
        0x53 => 0x2a33,
        0x55 => 0x0835,
        0x56 => 0x0836,
        0x57 => 0x0837,
        0x58 => 0x0838,
        0x59 => 0x0839,
        0x5a => 0x083a,
        0x5b => 0x083b,
        0x5c => 0x083c,
        0x5e => 0x2a3e,
        0x62 => 0x2a42,
        0x68 => 0x2a48,
        0x73 => 0x2a53,
        0x74 => 0x0854,
        0x75 => 0x0855,
        0x76 => 0x0856,
        0x78 => 0x2640,
        0x7b => 0x2a90,
        0x7c => 0x2a86,
        0x7e => 0x2443,
        _ => return None,
    })
}
