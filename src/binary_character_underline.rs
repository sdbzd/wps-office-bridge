//! Underline style and color stored independently by binary Writer.

use crate::{BinaryColorRef, BinaryFormatting, WpsError, WpsFormatError};

pub(crate) const KIND: u16 = 0x2a3e;
pub(crate) const COLOR: u16 = 0x6877;

/// The stored underline style ([MS-DOC] Kul), without applying any rendering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryUnderlineKind {
    /// Explicitly no underline.
    Cleared,
    /// Single underline.
    Single,
    /// Underline words only.
    WordsOnly,
    /// Double underline.
    Double,
    /// Dotted underline.
    Dotted,
    /// Heavy solid underline.
    Heavy,
    /// Dashed underline.
    Dash,
    /// Alternating dots and dashes.
    DotDash,
    /// Two dots followed by a dash.
    DotDotDash,
    /// Wavy underline.
    Wavy,
    /// Heavy dotted underline.
    DottedHeavy,
    /// Heavy dashed underline.
    DashHeavy,
    /// Heavy dot-dash underline.
    DotDashHeavy,
    /// Heavy dot-dot-dash underline.
    DotDotDashHeavy,
    /// Heavy wavy underline.
    WavyHeavy,
    /// Long-dash underline.
    DashLong,
    /// Double wavy underline.
    WavyDouble,
    /// Heavy long-dash underline.
    DashLongHeavy,
    /// Unrecognized style byte retained as stored.
    Other(u8),
}

/// The independently inherited underline style and color.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BinaryCharacterUnderline {
    /// Absent is distinct from an explicit clearing of the underline.
    pub kind: Option<BinaryUnderlineKind>,
    /// Absent is distinct from automatic, and is not the run's font color.
    pub color: Option<BinaryColorRef>,
}

impl BinaryFormatting {
    /// Read the winning explicit underline style and color without merging them.
    ///
    /// # Errors
    /// Returns an error if a winning nonempty operand has the wrong size.
    pub fn character_underline(&self) -> Result<BinaryCharacterUnderline, WpsError> {
        let last = |opcode| {
            self.character
                .iter()
                .rev()
                .find(|op| op.opcode == opcode && !op.operand.is_empty())
                .map(|op| op.operand.as_slice())
        };
        Ok(BinaryCharacterUnderline {
            kind: last(KIND).map(kind).transpose()?,
            color: last(COLOR).map(color).transpose()?,
        })
    }
}

pub(crate) fn kind(operand: &[u8]) -> Result<BinaryUnderlineKind, WpsError> {
    let [value] = *operand else {
        return Err(invalid("style"));
    };
    Ok(match value {
        0x00 => BinaryUnderlineKind::Cleared,
        0x01 => BinaryUnderlineKind::Single,
        0x02 => BinaryUnderlineKind::WordsOnly,
        0x03 => BinaryUnderlineKind::Double,
        0x04 => BinaryUnderlineKind::Dotted,
        0x06 => BinaryUnderlineKind::Heavy,
        0x07 => BinaryUnderlineKind::Dash,
        0x09 => BinaryUnderlineKind::DotDash,
        0x0a => BinaryUnderlineKind::DotDotDash,
        0x0b => BinaryUnderlineKind::Wavy,
        0x14 => BinaryUnderlineKind::DottedHeavy,
        0x17 => BinaryUnderlineKind::DashHeavy,
        0x19 => BinaryUnderlineKind::DotDashHeavy,
        0x1a => BinaryUnderlineKind::DotDotDashHeavy,
        0x1b => BinaryUnderlineKind::WavyHeavy,
        0x27 => BinaryUnderlineKind::DashLong,
        0x2b => BinaryUnderlineKind::WavyDouble,
        0x37 => BinaryUnderlineKind::DashLongHeavy,
        unknown => BinaryUnderlineKind::Other(unknown),
    })
}

pub(crate) fn color(operand: &[u8]) -> Result<BinaryColorRef, WpsError> {
    let bytes: [u8; 4] = operand.try_into().map_err(|_| invalid("color"))?;
    Ok(BinaryColorRef::from_bytes(bytes))
}

fn invalid(field: &str) -> WpsError {
    WpsFormatError::Inconsistent(format!("invalid binary character underline {field}")).into()
}
