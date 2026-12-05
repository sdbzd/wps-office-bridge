//! Stored shading properties from binary Writer paragraphs.

use crate::{BinaryFormatting, BinaryShading, Sprm, WpsError, WpsFormatError};

pub(crate) const LEGACY_SHADING: u16 = 0x442d;
pub(crate) const MODERN_SHADING: u16 = 0xc64d;

/// Paragraph shading with its original representation and color precision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryParagraphShading {
    /// Packed two-byte legacy Shd80 (indexed colors and pattern).
    Legacy(u16),
    /// Full RGB/automatic colors and a sixteen-bit pattern.
    Modern(BinaryShading),
}

impl BinaryFormatting {
    /// Read the winning explicit shading property in resolved paragraph order.
    ///
    /// An absent or omitted operand does not invent a color. Rendering, including
    /// resolving automatic colors and compositing the background, is separate.
    ///
    /// # Errors
    /// Returns an error if the winning nonempty shading operand is malformed.
    pub fn paragraph_shading(&self) -> Result<Option<BinaryParagraphShading>, WpsError> {
        self.paragraph
            .iter()
            .rev()
            .find(|op| matches!(op.opcode, LEGACY_SHADING | MODERN_SHADING) && !op.operand.is_empty())
            .map(decode_shading)
            .transpose()
    }
}

pub(crate) fn decode_shading(op: &Sprm) -> Result<BinaryParagraphShading, WpsError> {
    if op.opcode == MODERN_SHADING {
        return crate::binary_shading::decode_modern_shading(&op.operand)
            .map(BinaryParagraphShading::Modern)
            .ok_or_else(invalid_shading);
    }
    match (op.opcode, op.operand.as_slice()) {
        (LEGACY_SHADING, [lo, hi]) => Ok(BinaryParagraphShading::Legacy(u16::from_le_bytes([*lo, *hi]))),
        _ => Err(invalid_shading()),
    }
}

fn invalid_shading() -> WpsError {
    WpsFormatError::Inconsistent("invalid binary paragraph shading".into()).into()
}
