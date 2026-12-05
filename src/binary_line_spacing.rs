//! Stored line-spacing rules for binary Writer paragraphs.

use crate::{BinaryFormatting, WpsError, WpsFormatError};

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
        let [lo, hi, flag_lo, flag_hi] = property.operand.as_slice() else {
            return Err(invalid());
        };
        let value = i16::from_le_bytes([*lo, *hi]);
        let flag = u16::from_le_bytes([*flag_lo, *flag_hi]);
        if !(-31680..=31680).contains(&value) || flag > 1 {
            return Err(invalid());
        }
        Ok(Some(if value < 0 {
            BinaryLineSpacing::Exact(value.unsigned_abs())
        } else if flag == 0 {
            BinaryLineSpacing::AtLeast(value.unsigned_abs())
        } else {
            BinaryLineSpacing::Multiple(value.unsigned_abs())
        }))
    }
}

fn invalid() -> WpsError {
    WpsFormatError::Inconsistent("invalid binary paragraph line spacing".into()).into()
}
