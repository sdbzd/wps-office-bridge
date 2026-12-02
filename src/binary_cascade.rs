//! Named-style layers and direct formatting in a binary Writer document.

use std::collections::HashSet;

use crate::{Formatting, Sprm, StyleSheet, WpsDocument, WpsError, WpsFormatError, sprm};

/// Stored MS-DOC paragraph and character layers at one UTF-16 position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryFormatting {
    /// Paragraph style referenced by the PAPX.
    pub paragraph_style: u16,
    /// Character style referenced by the direct CHPX, when present.
    pub character_style: Option<u16>,
    /// Paragraph modifiers in precedence order, including unknown operands.
    pub paragraph: Vec<Sprm>,
    /// Character modifiers in precedence order with regular toggles resolved.
    pub character: Vec<Sprm>,
}

impl WpsDocument {
    /// Resolve the named-style and direct property layers at a UTF-16 CP.
    ///
    /// For repeated lookups, use [`Formatting::resolve_at`] with a single
    /// call to [`Self::formatting`].
    ///
    /// # Errors
    ///
    /// Returns an error for an out-of-range CP or malformed formatting.
    pub fn resolve_formatting_at(&self, cp: u32) -> Result<BinaryFormatting, WpsError> {
        self.formatting()?.resolve_at(self, cp)
    }
}

impl Formatting {
    /// Apply the document's paragraph style chain, explicit character style
    /// and direct PAPX/CHPX. Relative character toggles use their current
    /// named-style baseline. Other relative and proprietary operands remain
    /// in precedence order for the consumer.
    ///
    /// Use a formatting snapshot from the supplied document. Binary table
    /// style conditions, list instances and CLX piece modifiers require
    /// additional evaluation.
    ///
    /// # Errors
    ///
    /// Returns an error for an out-of-range CP, unreadable formatting
    /// payloads, or a cyclic named-style chain.
    pub fn resolve_at(
        &self,
        document: &WpsDocument,
        cp: u32,
    ) -> Result<BinaryFormatting, WpsError> {
        if cp >= document.clx.total_chars() {
            return Err(WpsFormatError::Inconsistent("CP outside the piece table".into()).into());
        }
        let paragraph_run = self
            .paragraphs
            .get(self.paragraphs.partition_point(|run| run.cp.end <= cp))
            .filter(|r| r.cp.contains(&cp));
        let character_run = self
            .characters
            .get(self.characters.partition_point(|run| run.cp.end <= cp))
            .filter(|r| r.cp.contains(&cp));
        let papx = paragraph_run
            .map(|r| document.paragraph_properties(&r.record))
            .transpose()?
            .unwrap_or_default();
        let paragraph_direct = sprm::parse(&papx)?;
        let character_direct = character_run
            .map(|r| sprm::parse(&r.record.chpx))
            .transpose()?
            .unwrap_or_default();
        let paragraph_style = selected_style(&paragraph_direct, 0x4600)
            .or_else(|| paragraph_run.map(|r| r.record.istd))
            .unwrap_or(0);
        let character_style = selected_style(&character_direct, 0x4a30);
        let mut paragraph = Vec::new();
        let mut character = Vec::new();
        if let Some(sheet) = &self.styles {
            for style in layers(sheet, paragraph_style)? {
                paragraph.extend(style.grupe.iter().filter(|op| group(op) == 1).cloned());
                append_character(&mut character, &style.grupe);
            }
            if let Some(id) = character_style {
                for style in layers(sheet, id)? {
                    append_character(&mut character, &style.grupe);
                }
            }
        }
        paragraph.extend(
            paragraph_direct
                .into_iter()
                .filter(|op| group(op) == 1 && op.opcode != 0x4600),
        );
        append_character(&mut character, &character_direct);
        Ok(BinaryFormatting {
            paragraph_style,
            character_style,
            paragraph,
            character,
        })
    }
}

fn selected_style(ops: &[Sprm], opcode: u16) -> Option<u16> {
    ops.iter()
        .rev()
        .filter(|op| op.opcode == opcode)
        .find_map(|op| {
            op.operand
                .first_chunk::<2>()
                .copied()
                .map(u16::from_le_bytes)
        })
        .map(|v| v & 0x0fff)
}

fn layers(sheet: &StyleSheet, id: u16) -> Result<Vec<&crate::Std>, WpsError> {
    let mut chain = Vec::new();
    let mut seen = HashSet::new();
    let mut next = Some(id);
    while let Some(style) = next
        .filter(|&id| id != 0x0fff)
        .and_then(|id| sheet.style_by_id(id))
    {
        if !seen.insert(style.istd) {
            return Err(
                WpsFormatError::Inconsistent("cyclic binary style inheritance".into()).into(),
            );
        }
        chain.push(style);
        next = style.istd_base;
    }
    chain.reverse();
    Ok(chain)
}

fn append_character(target: &mut Vec<Sprm>, layer: &[Sprm]) {
    let from = target.len();
    for modifier in layer
        .iter()
        .filter(|op| group(op) == 2 && op.opcode != 0x4a30)
    {
        let mut modifier = modifier.clone();
        if modifier.opcode >> 13 == 0 && matches!(modifier.operand.as_slice(), [0x80 | 0x81]) {
            let inherited = target[..from]
                .iter()
                .rev()
                .find(|op| op.opcode == modifier.opcode)
                .and_then(|op| op.operand.first())
                == Some(&1);
            modifier.operand[0] = u8::from(inherited ^ (modifier.operand[0] == 0x81));
        }
        target.push(modifier);
    }
}

fn group(op: &Sprm) -> u16 {
    (op.opcode >> 10) & 7
}
