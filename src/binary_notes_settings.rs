//! Section and legacy document numbering rules for binary Writer notes.

use crate::binary_list_labels::formatted_code;
use crate::container::STREAM_WORD_DOCUMENT;
use crate::list_label::format_number;
use crate::{SectionLayout, WpsDocument, WpsError, WpsFormatError};

mod labels;
pub use labels::BinaryNoteLabel;

/// How a binary note's counter restarts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryNoteRestart {
    Continuous,
    EachSection,
    EachPage,
}

/// Explicit numbering modifiers in a binary section.
/// Missing values leave each setting at its section default.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BinaryNoteNumbering {
    pub restart: Option<BinaryNoteRestart>,
    /// Stored sprmSNFtn or sprmSNEdn value. Continuous numbering adds this
    /// value minus one to the ordinal. A restarting section ignores it.
    pub offset_operand: Option<u16>,
    /// Stored MSONFC number style. Unknown codes are retained.
    pub format_code: Option<u16>,
}

impl BinaryNoteNumbering {
    /// Apply the section's offset to a one-based ordinal. The caller supplies
    /// the ordinal after applying its page or section restart boundary.
    #[must_use]
    pub fn display_number(self, ordinal: i64) -> Option<i64> {
        if ordinal <= 0 {
            return None;
        }
        if self.restart.unwrap_or(BinaryNoteRestart::Continuous) == BinaryNoteRestart::Continuous {
            ordinal.checked_add(i64::from(self.offset_operand.unwrap_or(1)) - 1)
        } else {
            Some(ordinal)
        }
    }
}

/// Explicit footnote and endnote settings in one binary section.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BinaryNoteNumberingSettings {
    pub footnote: BinaryNoteNumbering,
    pub endnote: BinaryNoteNumbering,
}

impl BinaryNoteNumberingSettings {
    /// Format an already counted one-based footnote ordinal in this section.
    #[must_use]
    pub fn footnote_label(self, ordinal: i64) -> Option<String> {
        label(
            self.footnote.format_code.unwrap_or(0),
            self.footnote.display_number(ordinal)?,
        )
    }

    /// Format an already counted one-based endnote ordinal in this section.
    #[must_use]
    pub fn endnote_label(self, ordinal: i64) -> Option<String> {
        label(
            self.endnote.format_code.unwrap_or(2),
            self.endnote.display_number(ordinal)?,
        )
    }
}

/// Document-level numbering for binary files using the legacy DOP fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BinaryLegacyNoteNumbering {
    pub restart: BinaryNoteRestart,
    /// Number assigned to the first note of a run.
    pub start_at: u16,
    /// Extended DOP numbering style, when present.
    pub format_code: Option<u16>,
}

impl BinaryLegacyNoteNumbering {
    /// Format an already counted one-based ordinal within a numbering run.
    #[must_use]
    pub fn label(self, ordinal: i64) -> Option<String> {
        label(self.format_code?, self.display_number(ordinal)?)
    }

    fn display_number(self, ordinal: i64) -> Option<i64> {
        ordinal
            .checked_sub(1)
            .filter(|&offset| offset >= 0)?
            .checked_add(i64::from(self.start_at))
    }
}

/// Footnote and endnote document defaults from a legacy DOP.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BinaryLegacyNoteNumberingSettings {
    pub footnote: BinaryLegacyNoteNumbering,
    pub endnote: BinaryLegacyNoteNumbering,
}

impl SectionLayout {
    /// Read the final stored restart, offset and style modifiers for both types
    /// of notes. Later occurrences of the same modifier take precedence.
    ///
    /// # Errors
    /// Returns an error for invalid restart values, oversized offsets or
    /// truncated operands.
    pub fn note_numbering_settings(&self) -> Result<BinaryNoteNumberingSettings, WpsError> {
        Ok(BinaryNoteNumberingSettings {
            footnote: section_note(self, [0x303C, 0x503F, 0x5040], true)?,
            endnote: section_note(self, [0x303E, 0x5041, 0x5042], false)?,
        })
    }
}

impl WpsDocument {
    /// Read document-level note numbering from the legacy DOP.
    ///
    /// These fields apply to binary versions up to Word 2000 (nFib <= 0x00D9).
    /// Later versions use section modifiers. Returns None when there is no
    /// DOP or the file version uses sections.
    ///
    /// # Errors
    /// Returns an error for truncated numbering fields or invalid restart codes.
    pub fn read_binary_legacy_note_numbering(
        &self,
    ) -> Result<Option<BinaryLegacyNoteNumberingSettings>, WpsError> {
        let Some(dop) = self.table_block(31)? else {
            return Ok(None);
        };
        let word = self.container.require(STREAM_WORD_DOCUMENT)?;
        let extension_at = self.fib.rg_fc_lcb_offset + usize::from(self.fib.cb_rg_fc_lcb) * 8;
        if effective_version(word, extension_at, self.fib.n_fib)? > 0x00D9 {
            return Ok(None);
        }
        legacy_numbering(dop).map(Some)
    }
}

fn section_note(
    section: &SectionLayout,
    [restart_opcode, offset_opcode, format_opcode]: [u16; 3],
    allow_page: bool,
) -> Result<BinaryNoteNumbering, WpsError> {
    let read = |opcode| {
        section
            .modifiers
            .iter()
            .rev()
            .find(|sprm| sprm.opcode == opcode)
            .map(|sprm| match sprm.operand.as_slice() {
                [value] if opcode == restart_opcode => Ok(u16::from(*value)),
                [lo, hi] if opcode != restart_opcode => Ok(u16::from_le_bytes([*lo, *hi])),
                _ => Err(invalid("invalid section note numbering operand")),
            })
            .transpose()
    };
    let restart = read(restart_opcode)?
        .map(|value| restart_rule(value, allow_page))
        .transpose()?;
    let offset_operand = read(offset_opcode)?;
    if offset_operand.is_some_and(|value| value > 0x3FFF) {
        return Err(invalid("section note numbering offset exceeds 16383"));
    }
    Ok(BinaryNoteNumbering {
        restart,
        offset_operand,
        format_code: read(format_opcode)?,
    })
}

fn effective_version(word: &[u8], extension_at: usize, base: u16) -> Result<u16, WpsError> {
    if read_word(word, extension_at, "Fib.cswNew")? == 0 {
        Ok(base)
    } else {
        read_word(word, extension_at + 2, "FibRgCswNew.nFibNew")
    }
}

fn legacy_numbering(dop: &[u8]) -> Result<BinaryLegacyNoteNumberingSettings, WpsError> {
    fn decode(
        dop: &[u8],
        rule_offset: usize,
        format_offset: usize,
    ) -> Result<BinaryLegacyNoteNumbering, WpsError> {
        let bits = read_word(dop, rule_offset, "DopBase note numbering")?;
        let format_code = dop
            .get(format_offset..)
            .and_then(<[u8]>::first_chunk::<2>)
            .map(|bytes| u16::from_le_bytes(*bytes));
        Ok(BinaryLegacyNoteNumbering {
            restart: restart_rule(bits & 3, true)?,
            start_at: bits >> 2,
            format_code,
        })
    }
    Ok(BinaryLegacyNoteNumberingSettings {
        footnote: decode(dop, 2, 492)?,
        endnote: decode(dop, 52, 494)?,
    })
}

fn restart_rule(value: u16, allow_page: bool) -> Result<BinaryNoteRestart, WpsError> {
    match value {
        0 => Ok(BinaryNoteRestart::Continuous),
        1 => Ok(BinaryNoteRestart::EachSection),
        2 if allow_page => Ok(BinaryNoteRestart::EachPage),
        _ => Err(invalid("invalid note numbering restart code")),
    }
}

fn read_word(bytes: &[u8], offset: usize, field: &str) -> Result<u16, WpsError> {
    bytes
        .get(offset..)
        .and_then(<[u8]>::first_chunk::<2>)
        .map(|bytes| u16::from_le_bytes(*bytes))
        .ok_or_else(|| WpsFormatError::Truncated(field.into()).into())
}

fn label(code: u16, number: i64) -> Option<String> {
    format_number(formatted_code(u8::try_from(code).ok()?)?, number)
}

fn invalid(message: &str) -> WpsError {
    WpsFormatError::Inconsistent(message.into()).into()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::Sprm;

    fn section(ops: &[(u16, &[u8])]) -> SectionLayout {
        SectionLayout {
            cp: 100..200,
            sepx_offset: Some(0),
            modifiers: ops
                .iter()
                .map(|(opcode, operand)| Sprm {
                    opcode: *opcode,
                    operand: operand.to_vec(),
                })
                .collect(),
        }
    }

    #[test]
    fn section_offsets_and_formats_follow_counter_policy() {
        let continuous = section(&[
            (0x503F, &[1, 0]),
            (0x503F, &[6, 0]),
            (0x5040, &[1, 0]),
            (0x5041, &[4, 0]),
        ])
        .note_numbering_settings()
        .unwrap();
        assert_eq!(continuous.footnote.offset_operand, Some(6));
        assert_eq!(continuous.footnote_label(2).as_deref(), Some("VII"));
        assert_eq!(continuous.endnote_label(1).as_deref(), Some("iv"));
        let restarted = section(&[
            (0x303C, &[2]),
            (0x303E, &[1]),
            (0x503F, &[12, 0]),
            (0x5041, &[9, 0]),
        ])
        .note_numbering_settings()
        .unwrap();
        assert_eq!(
            restarted.footnote.restart,
            Some(BinaryNoteRestart::EachPage)
        );
        assert_eq!(
            restarted.endnote.restart,
            Some(BinaryNoteRestart::EachSection)
        );
        assert_eq!(restarted.footnote_label(2).as_deref(), Some("2"));
        assert_eq!(restarted.endnote_label(2).as_deref(), Some("ii"));
        assert!(
            section(&[(0x303E, &[2])])
                .note_numbering_settings()
                .is_err()
        );
        assert!(
            section(&[(0x5041, &[0, 0x40])])
                .note_numbering_settings()
                .is_err()
        );
        assert!(
            section(&[(0x5040, &[1])])
                .note_numbering_settings()
                .is_err()
        );
        let unknown = section(&[(0x5040, &[1, 1])])
            .note_numbering_settings()
            .unwrap();
        assert_eq!(unknown.footnote.format_code, Some(257));
        assert_eq!(unknown.footnote_label(2), None);
    }

    #[test]
    fn legacy_fields_use_packed_restarts_and_full_width_format_codes() {
        let mut dop = [0; 500];
        dop[2..4].copy_from_slice(&(7u16 << 2 | 2).to_le_bytes());
        dop[52..54].copy_from_slice(&(5u16 << 2 | 1).to_le_bytes());
        dop[492..494].copy_from_slice(&0x25u16.to_le_bytes());
        dop[494..496].copy_from_slice(&2u16.to_le_bytes());
        let settings = legacy_numbering(&dop).unwrap();
        assert_eq!(settings.footnote.restart, BinaryNoteRestart::EachPage);
        assert_eq!(settings.footnote.start_at, 7);
        assert_eq!(settings.footnote.label(2).as_deref(), Some("八"));
        assert_eq!(settings.endnote.restart, BinaryNoteRestart::EachSection);
        assert_eq!(settings.endnote.label(2).as_deref(), Some("vi"));
        assert_eq!(
            legacy_numbering(&dop[..84]).unwrap().endnote.format_code,
            None
        );
        assert!(legacy_numbering(&dop[..53]).is_err());
        assert_eq!(effective_version(&[0, 0], 0, 0xC1).unwrap(), 0xC1);
        assert_eq!(effective_version(&[2, 0, 1, 1], 0, 0xC1).unwrap(), 0x101);
    }
}
