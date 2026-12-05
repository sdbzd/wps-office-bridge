//! Named-style layers and direct formatting in a binary Writer document.

use std::collections::HashSet;

use crate::{
    BinaryCellStyle, BinaryParagraphAlignment, FormatRun, Formatting, PapxRun, Sprm, StyleSheet,
    WpsDocument, WpsError, WpsFormatError, sprm,
};
use crate::binary_paragraph_alignment::alignment_operand;

/// Stored MS-DOC paragraph and character layers at one UTF-16 position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryFormatting {
    /// Effective paragraph style from direct modifiers or PAPX.
    pub paragraph_style: u16,
    /// Explicit character style from the CHPX or CLX modifiers.
    pub character_style: Option<u16>,
    /// Paragraph modifiers in precedence order, including unknown operands.
    pub paragraph: Vec<Sprm>,
    /// Character modifiers in precedence order with regular toggles resolved.
    pub character: Vec<Sprm>,
}

impl BinaryFormatting {
    pub(crate) fn character_toggle(&self, opcode: u16) -> Result<Option<bool>, WpsError> {
        self.character
            .iter()
            .rev()
            .find(|op| op.opcode == opcode && !op.operand.is_empty())
            .map(|op| {
                sprm::absolute_toggle(&op.operand).ok_or_else(|| {
                    WpsFormatError::Inconsistent(format!(
                        "invalid or unresolved binary character toggle {opcode:#06x}"
                    ))
                    .into()
                })
            })
            .transpose()
    }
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

    /// Read the effective stored paragraph alignment without applying text direction or rendering.
    ///
    /// # Errors
    /// Returns an error for malformed formatting, an invalid alignment, or an out-of-range CP.
    pub fn resolve_paragraph_alignment_at(
        &self,
        cp: u32,
    ) -> Result<Option<BinaryParagraphAlignment>, WpsError> {
        self.formatting()?.resolve_paragraph_alignment_at(self, cp)
    }
}

impl Formatting {
    /// Apply the document's paragraph style chain, explicit character style
    /// and direct PAPX/CHPX followed by the appropriate CLX piece modifiers.
    /// Relative character toggles use their current
    /// named-style baseline. Other relative and proprietary operands remain
    /// in precedence order for the consumer.
    ///
    /// Use a formatting snapshot from the supplied document. List instances
    /// can be queried through [`WpsDocument::read_numbering`]. Inside a table
    /// use [`Self::resolve_at_with_table_style`] to include its selected layer.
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
        self.resolve_layers(document, cp, None, None)
    }

    /// Resolve formatting starting with the style of the containing table cell.
    /// Supply a cell style selected from the same document.
    ///
    /// # Errors
    /// Returns the same errors as [`Self::resolve_at`].
    pub fn resolve_at_with_table_style(
        &self,
        document: &WpsDocument,
        cp: u32,
        cell: &BinaryCellStyle,
    ) -> Result<BinaryFormatting, WpsError> {
        self.resolve_layers(document, cp, Some(cell), None)
    }

    /// Read paragraph alignment from this snapshot, retaining style, PAPX and
    /// piece-modifier boundaries when resolving old and new alignment codes.
    ///
    /// # Errors
    /// Returns an error for malformed formatting, an invalid alignment, or an out-of-range CP.
    pub fn resolve_paragraph_alignment_at(
        &self,
        document: &WpsDocument,
        cp: u32,
    ) -> Result<Option<BinaryParagraphAlignment>, WpsError> {
        let mut operand = None;
        self.resolve_layers(document, cp, None, Some(&mut operand))?;
        operand.as_ref().map(BinaryParagraphAlignment::decode).transpose()
    }

    fn resolve_layers(
        &self,
        document: &WpsDocument,
        cp: u32,
        cell: Option<&BinaryCellStyle>,
        mut alignment: Option<&mut Option<Sprm>>,
    ) -> Result<BinaryFormatting, WpsError> {
        if cp >= document.clx.total_chars() {
            return Err(WpsFormatError::Inconsistent("CP outside the piece table".into()).into());
        }
        let (paragraph_run, paragraph_cp) = paragraph_anchor(self, document, cp);
        let character_run = self
            .characters
            .get(self.characters.partition_point(|run| run.cp.end <= cp))
            .filter(|r| r.cp.contains(&cp));
        let papx = paragraph_run
            .map(|r| document.paragraph_properties(&r.record))
            .transpose()?
            .unwrap_or_default();
        let mut paragraph_direct = sprm::parse(&papx)?;
        let paragraph_piece = document.piece_modifiers(paragraph_cp)?;
        let alignment_requested = alignment.is_some();
        let direct_alignment = if alignment_requested {
            alignment_operand(&paragraph_piece)
                .or_else(|| alignment_operand(&paragraph_direct))
                .cloned()
        } else {
            None
        };
        paragraph_direct.extend(paragraph_piece.into_iter().filter(|op| group(op) == 1));
        let mut character_direct = character_run
            .map(|r| sprm::parse(&r.record.chpx))
            .transpose()?
            .unwrap_or_default();
        character_direct.extend(
            document
                .piece_modifiers(cp)?
                .into_iter()
                .filter(|op| group(op) == 2),
        );
        let paragraph_style = selected_style(&paragraph_direct, 0x4600)
            .or_else(|| paragraph_run.map(|r| r.record.istd))
            .unwrap_or(0);
        let character_style = selected_style(&character_direct, 0x4a30);
        let mut record_alignment = |candidate: Option<&Sprm>| {
            if let (Some(target), Some(candidate)) = (alignment.as_deref_mut(), candidate) {
                *target = Some(candidate.clone());
            }
        };
        let mut paragraph = Vec::new();
        let mut character = Vec::new();
        if let Some(cell) = cell {
            if alignment_requested {
                record_alignment(alignment_operand(&cell.paragraph));
            }
            paragraph.extend_from_slice(&cell.paragraph);
            append_character(&mut character, &cell.character);
        }
        if let Some(sheet) = &self.styles {
            for style in layers(sheet, paragraph_style)? {
                if alignment_requested {
                    record_alignment(alignment_operand(&style.grupe));
                }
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
        if let (Some(target), Some(direct)) = (alignment, direct_alignment) {
            *target = Some(direct);
        }
        append_character(&mut character, &character_direct);
        Ok(BinaryFormatting {
            paragraph_style,
            character_style,
            paragraph,
            character,
        })
    }
}

// PAPX is sourced from the paragraph's mark. A projected run can end at a
// piece boundary before reaching its physical FKP boundary.
fn paragraph_anchor<'a>(
    formatting: &'a Formatting,
    document: &WpsDocument,
    cp: u32,
) -> (Option<&'a FormatRun<PapxRun>>, u32) {
    let find = |position| {
        formatting
            .paragraphs
            .get(
                formatting
                    .paragraphs
                    .partition_point(|run| run.cp.end <= position),
            )
            .filter(|run| run.cp.contains(&position))
    };
    let first = find(cp);
    let mut current = first;
    while let Some(run) = current {
        let last = run.cp.end - 1;
        let index = document
            .clx
            .pieces
            .partition_point(|piece| piece.cp_end <= last);
        let Some(piece) = document.clx.pieces.get(index) else {
            break;
        };
        let width = if piece.compressed { 1 } else { 2 };
        let physical_end =
            piece.byte_offset() as u64 + u64::from(run.cp.end - piece.cp_start) * width;
        if physical_end >= u64::from(run.record.fc_end) || run.cp.end >= document.clx.total_chars()
        {
            return (Some(run), last);
        }
        current = find(run.cp.end);
        if current.is_none() {
            return (Some(run), last);
        }
    }
    (first, cp)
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
        // MS-DOC defines double strike as a ToggleOperand despite its spra of 1.
        if (modifier.opcode >> 13 == 0 || modifier.opcode == sprm::SPRM_CF_DOUBLE_STRIKE)
            && matches!(modifier.operand.as_slice(), [0x80 | 0x81])
        {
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

#[cfg(test)]
mod tests {
    use super::append_character;
    use crate::{BinaryCharacterStrike, BinaryCharacterVisibility, BinaryFormatting, Sprm};

    #[test]
    fn relative_single_and_double_strike_use_their_own_inherited_values() {
        let op = |opcode, value| Sprm { opcode, operand: vec![value] };
        let mut formatting = BinaryFormatting {
            paragraph_style: 0,
            character_style: None,
            paragraph: vec![],
            character: vec![],
        };
        append_character(&mut formatting.character, &[op(0x0837, 1), op(0x2a53, 0)]);
        append_character(&mut formatting.character, &[op(0x0837, 0x80), op(0x2a53, 0x81), op(0x286f, 0x81)]);
        assert_eq!(
            formatting.character_strike().ok(),
            Some(BinaryCharacterStrike { single: Some(true), double: Some(true) })
        );
        assert_eq!(formatting.character.last().map(|op| op.operand.as_slice()), Some(&[0x81][..]));
        append_character(&mut formatting.character, &[op(0x0837, 0x81), op(0x2a53, 0x80)]);
        assert_eq!(
            formatting.character_strike().ok(),
            Some(BinaryCharacterStrike { single: Some(false), double: Some(true) })
        );
    }

    #[test]
    fn relative_visibility_uses_each_inherited_value() {
        let op = |opcode, value| Sprm { opcode, operand: vec![value] };
        let mut formatting = BinaryFormatting {
            paragraph_style: 0,
            character_style: None,
            paragraph: vec![],
            character: vec![],
        };
        append_character(&mut formatting.character, &[op(0x083a, 0), op(0x083b, 1), op(0x083c, 1)]);
        append_character(&mut formatting.character, &[op(0x083a, 0x80), op(0x083b, 0x81), op(0x083c, 0x80)]);
        assert_eq!(
            formatting.character_visibility().ok(),
            Some(BinaryCharacterVisibility {
                all_caps: Some(false),
                small_caps: Some(false),
                hidden: Some(true),
            }),
        );
    }
}
