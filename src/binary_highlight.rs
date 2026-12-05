//! Text highlighting stored in binary Writer character modifiers.

use crate::{BinaryFormatting, WpsError, WpsFormatError, sprm::{indexed_color, win32::Color}};

pub(crate) const HIGHLIGHT: u16 = 0x2a0c;

/// Stored text highlighting, separate from font color and shading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryHighlight {
    /// Explicitly turn off highlighting inherited from a style.
    Cleared,
    /// Highlight with a color from the binary document palette.
    Color(Color),
}

impl BinaryFormatting {
    /// Read the last applicable stored highlight modifier.
    ///
    /// A missing or omitted modifier is not an explicit clear. This does not
    /// change font color, background shading, or glyph layout.
    ///
    /// # Errors
    /// Returns an error for an invalid winning highlight operand.
    pub fn character_highlight(&self) -> Result<Option<BinaryHighlight>, WpsError> {
        self.character
            .iter()
            .rev()
            .find(|op| op.opcode == HIGHLIGHT && !op.operand.is_empty())
            .map(|op| decode_highlight(&op.operand))
            .transpose()
    }
}

pub(crate) fn decode_highlight(bytes: &[u8]) -> Result<BinaryHighlight, WpsError> {
    match bytes {
        [0] => Ok(BinaryHighlight::Cleared),
        [index] => indexed_color(*index)
            .map(BinaryHighlight::Color)
            .ok_or_else(invalid),
        _ => Err(invalid()),
    }
}

fn invalid() -> WpsError {
    WpsFormatError::Inconsistent("invalid binary character highlight".into()).into()
}
