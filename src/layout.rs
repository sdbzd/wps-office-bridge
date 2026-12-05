//! Section records with the standard MS-DOC SED layout.

use std::ops::Range;

use crate::container::STREAM_WORD_DOCUMENT;
use crate::{Sprm, WpsDocument, WpsError, WpsFormatError, sprm};

mod document_grid;
pub use document_grid::{BinaryDocumentGrid, BinaryGridMode};
mod page_borders;
pub use page_borders::{
    BinaryPageBorder, BinaryPageBorderDepth, BinaryPageBorderOffset, BinaryPageBorderPlacement,
    BinaryPageBorderScope, BinaryPageBorders,
};

/// A section of the main story and its stored layout modifiers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SectionLayout {
    /// Section boundaries in UTF-16 character positions.
    pub cp: Range<u32>,
    /// Offset of the length-prefixed SEPX in WordDocument, if present.
    pub sepx_offset: Option<u32>,
    /// Layout modifiers in source order, including unrecognized opcodes.
    pub modifiers: Vec<Sprm>,
}

impl WpsDocument {
    /// Read section properties from the standard PlcfSed and SEPX records.
    ///
    /// # Errors
    ///
    /// Returns an error for truncated, conflicting, or nonstandard records.
    pub fn layout_sections(&self) -> Result<Vec<SectionLayout>, WpsError> {
        let Some(plc) = self.table_block(6)? else {
            return Ok(Vec::new());
        };
        let offsets = crate::sep::section_offsets(plc)?;
        let word = self.container.require(STREAM_WORD_DOCUMENT)?;
        let mut sections = Vec::with_capacity(offsets.len());
        let count = offsets.len();
        let main_end = self.fib.ccp_text;
        for (index, (mut cp, offset)) in offsets.into_iter().enumerate() {
            if index + 1 == count && cp.end >= main_end {
                // PlcfSed permits the final sentinel to include other stories.
                cp.end = main_end;
            }
            if cp.start > cp.end || cp.end > main_end {
                return Err(WpsFormatError::Inconsistent("invalid section CP range".into()).into());
            }
            let (sepx_offset, modifiers) = if offset == u32::MAX {
                (None, Vec::new())
            } else {
                let range = self.sepx_payload(word, offset)?;
                let modifiers = sprm::parse(&word[range.clone()])?;
                if modifiers.iter().any(|entry| (entry.opcode >> 10) & 7 != 4)
                    || modifiers
                        .iter()
                        .map(|entry| 2 + entry.operand.len())
                        .sum::<usize>()
                        != range.len()
                {
                    return Err(WpsError::Unsupported(
                        "nonstandard section modifiers".into(),
                    ));
                }
                (Some(offset), modifiers)
            };
            sections.push(SectionLayout {
                cp,
                sepx_offset,
                modifiers,
            });
        }
        Ok(sections)
    }

    pub(crate) fn replace_section_operand(
        &mut self,
        index: usize,
        opcode: u16,
        operand: &[u8],
    ) -> Result<(), WpsError> {
        let sections = self.layout_sections()?;
        let section = sections
            .get(index)
            .ok_or_else(|| WpsError::Write(format!("unknown section {index}")))?;
        let offset = section
            .sepx_offset
            .ok_or_else(|| WpsError::Write("section uses default properties".into()))?;
        let word = self.container.require(STREAM_WORD_DOCUMENT)?;
        let payload = self.sepx_payload(word, offset)?;
        for (other_index, other) in sections.iter().enumerate() {
            if other_index != index
                && let Some(other_offset) = other.sepx_offset
            {
                let other_payload = self.sepx_payload(word, other_offset)?;
                if other_payload.start - 2 < payload.end && payload.start - 2 < other_payload.end {
                    return Err(WpsError::Write(
                        "overlapping section property records".into(),
                    ));
                }
            }
        }
        // Length and opcode are fixed so all following properties retain their offsets.
        let width = crate::sprm_table::operand_size(opcode)
            .filter(|&width| width == operand.len())
            .ok_or_else(|| {
                WpsError::Write("section operand requires its original fixed width".into())
            })?;
        let mut at = payload.start;
        let mut found = None;
        for modifier in &section.modifiers {
            if modifier.opcode == opcode
                && (modifier.operand.len() != width || found.replace(at + 2).is_some())
            {
                return Err(WpsError::Write(
                    "section modifier is incomplete or repeated".into(),
                ));
            }
            at += 2 + modifier.operand.len();
        }
        let at = found
            .ok_or_else(|| WpsError::Write(format!("section modifier {opcode:#06x} is absent")))?;
        let mut updated = word.to_vec();
        updated[at..at + width].copy_from_slice(operand);
        self.container.set(STREAM_WORD_DOCUMENT, updated);
        Ok(())
    }

    fn sepx_payload(&self, word: &[u8], fc: u32) -> Result<Range<usize>, WpsError> {
        let at = fc as usize;
        let fib_end = self.fib.rg_fc_lcb_offset + 8 * self.fib.cb_rg_fc_lcb as usize + 2;
        let bytes = word
            .get(at..)
            .filter(|_| at >= fib_end)
            .ok_or_else(|| WpsError::Unsupported("nonstandard SEPX offset".into()))?;
        let len = u16::from_le_bytes(
            *bytes
                .first_chunk::<2>()
                .ok_or_else(|| WpsFormatError::Truncated("SEPX length".into()))?,
        ) as usize;
        if bytes.len() < len + 2 {
            return Err(WpsFormatError::Truncated("SEPX".into()).into());
        }
        let end = at + 2 + len;
        for piece in &self.clx.pieces {
            let start = piece.byte_offset() as u64;
            let width = if piece.compressed { 1 } else { 2 };
            let text_end = start + u64::from(piece.char_len()) * width;
            if start < end as u64 && (at as u64) < text_end {
                return Err(WpsFormatError::Inconsistent("SEPX overlaps text".into()).into());
            }
        }
        for index in [
            crate::fkp::RGFCLCB_PLCF_BTE_CHPX,
            crate::fkp::RGFCLCB_PLCF_BTE_PAPX,
        ] {
            if let Some(block) = self.table_block(index)? {
                for entry in crate::fkp::parse_plcf_bte(block)? {
                    let page_size = crate::fkp::FKP_PAGE_SIZE as u64;
                    let start = u64::from(entry.pn) * page_size;
                    if start < end as u64 && (at as u64) < start + page_size {
                        return Err(WpsFormatError::Inconsistent(
                            "SEPX overlaps a formatting page".into(),
                        )
                        .into());
                    }
                }
            }
        }
        Ok(at + 2..end)
    }
}
