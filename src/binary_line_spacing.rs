//! Stored line-spacing rules for binary Writer paragraphs.

use crate::{BinaryFormatting, WpsDocument, WpsError, WpsFormatError};

const LINE_SPACING: u16 = 0x6412;

/// Effective binary paragraph line-spacing rule, before font and grid layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryLineSpacing {
    /// Fixed line spacing in twips, even when text needs more room.
    Exact(u16),
    /// At least this many twips, or more if single spacing needs it.
    AtLeast(u16),
    /// Exact stored multiplier numerator; 240 represents single spacing.
    Multiple(u16),
}

impl BinaryFormatting {
    /// Read the last applicable stored line-spacing rule from the paragraph layers.
    ///
    /// An omitted operand does not override an inherited setting. A missing
    /// setting returns `None`, not an invented default. This method decodes
    /// [MS-DOC LSPD](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-doc/fcdd2b79-9d47-4e0c-b1fd-705aeab88e41)
    /// without measuring text or applying document grid and pagination rules.
    ///
    /// # Errors
    /// Returns an error if the winning nonempty operand has an invalid length,
    /// spacing value, or multiplier flag.
    pub fn line_spacing(&self) -> Result<Option<BinaryLineSpacing>, WpsError> {
        let Some(property) = self
            .paragraph
            .iter()
            .rev()
            .find(|op| op.opcode == LINE_SPACING && !op.operand.is_empty())
        else {
            return Ok(None);
        };
        decode(&property.operand).map(|(rule, _)| Some(rule))
    }
}

impl WpsDocument {
    pub(crate) fn replace_line_spacing(
        &mut self,
        cp: u32,
        spacing: BinaryLineSpacing,
    ) -> Result<(), WpsError> {
        encode(spacing, 0)?;
        if cp >= self.fib.ccp_text {
            return Err(WpsError::Write(
                "line-spacing CP is outside the main story".into(),
            ));
        }
        let units = crate::doc::resolve_units(
            self.container
                .require(crate::container::STREAM_WORD_DOCUMENT)?,
            &self.clx,
        )?;
        if units.get(cp as usize) != Some(&13) {
            return Err(WpsError::Write(
                "line-spacing CP must select a paragraph mark".into(),
            ));
        }
        self.edit_direct_papx(cp, |document, run, modifiers| {
            let piece = document
                .clx
                .pieces
                .iter()
                .find(|piece| (piece.cp_start..piece.cp_end).contains(&cp))
                .ok_or_else(|| {
                    WpsError::Write("line-spacing CP is outside the piece table".into())
                })?;
            let width = if piece.compressed { 1 } else { 2 };
            let mark_end =
                piece.byte_offset() as u64 + (u64::from(cp - piece.cp_start) + 1) * width;
            if mark_end != u64::from(run.fc_end) {
                return Err(WpsError::Write(
                    "paragraph mark does not end its physical PAPX run".into(),
                ));
            }
            let formatting = document.formatting()?;
            let same_run = formatting
                .paragraphs
                .iter()
                .filter(|projected| &projected.record == run);
            if !same_run
                .clone()
                .any(|projected| projected.cp.end.checked_sub(1) == Some(cp))
            {
                return Err(WpsError::Write(
                    "paragraph mark does not end its projected PAPX run".into(),
                ));
            }
            let mut marks = same_run
                .flat_map(|projected| projected.cp.clone())
                .filter(|&position| matches!(units.get(position as usize), Some(7 | 13)));
            if marks.next() != Some(cp) || marks.next().is_some() {
                return Err(WpsError::Write(
                    "line-spacing PAPX is shared across paragraphs".into(),
                ));
            }
            if document
                .piece_modifiers(cp)?
                .iter()
                .any(|op| op.opcode == LINE_SPACING)
            {
                return Err(WpsError::Write(
                    "line spacing has a piece-level override".into(),
                ));
            }
            let mut direct = modifiers
                .iter()
                .enumerate()
                .filter(|(_, op)| op.opcode == LINE_SPACING);
            let (index, op) = direct.next().ok_or_else(|| {
                WpsError::Write("paragraph has no directly stored line spacing".into())
            })?;
            if direct.next().is_some() {
                return Err(WpsError::Write(
                    "paragraph has repeated line-spacing modifiers".into(),
                ));
            }
            let (before, flag) = decode(&op.operand)?;
            if formatting.resolve_at(document, cp)?.line_spacing()? != Some(before) {
                return Err(WpsError::Write(
                    "direct line spacing is not effective at the mark".into(),
                ));
            }
            if before == spacing {
                return Ok(Vec::new());
            }
            Ok(vec![(index, encode(spacing, flag)?.to_vec())])
        })
    }
}

fn decode(operand: &[u8]) -> Result<(BinaryLineSpacing, u16), WpsError> {
    let [lo, hi, flag_lo, flag_hi] = operand else {
        return Err(invalid());
    };
    let value = i16::from_le_bytes([*lo, *hi]);
    let flag = u16::from_le_bytes([*flag_lo, *flag_hi]);
    if !(-31680..=31680).contains(&value) || flag > 1 {
        return Err(invalid());
    }
    let rule = if value < 0 {
        BinaryLineSpacing::Exact(value.unsigned_abs())
    } else if flag == 0 {
        BinaryLineSpacing::AtLeast(value.unsigned_abs())
    } else {
        BinaryLineSpacing::Multiple(value.unsigned_abs())
    };
    Ok((rule, flag))
}

fn encode(spacing: BinaryLineSpacing, previous_flag: u16) -> Result<[u8; 4], WpsError> {
    let (value, flag) = match spacing {
        // A negative value is exact regardless of either legal multiplier flag.
        BinaryLineSpacing::Exact(value @ 1..=31680) => (-(value as i16), previous_flag),
        BinaryLineSpacing::AtLeast(value @ 0..=31680) => (value as i16, 0),
        BinaryLineSpacing::Multiple(value @ 0..=31680) => (value as i16, 1),
        _ => {
            return Err(WpsError::Write(
                "line-spacing value is outside the binary range".into(),
            ));
        }
    };
    let [lo, hi] = value.to_le_bytes();
    let [flag_lo, flag_hi] = flag.to_le_bytes();
    Ok([lo, hi, flag_lo, flag_hi])
}

fn invalid() -> WpsError {
    WpsFormatError::Inconsistent("invalid binary paragraph line spacing".into()).into()
}
