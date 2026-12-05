//! Stored shading properties from binary Writer paragraphs.

use crate::{BinaryColorRef, BinaryFormatting, Sprm, WpsError, WpsFormatError};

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

/// The modern Shd operand as stored, before resolving automatic colors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BinaryShading {
    /// Foreground color used by the pattern.
    pub foreground: BinaryColorRef,
    /// Background color.
    pub background: BinaryColorRef,
    /// Original pattern index: 0 is clear; 0xffff is nil.
    pub pattern: u16,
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
    Ok(match (op.opcode, op.operand.as_slice()) {
        (LEGACY_SHADING, [lo, hi]) => BinaryParagraphShading::Legacy(u16::from_le_bytes([*lo, *hi])),
        // [MS-DOC] SHDOperand has a one-byte length followed by a 10-byte Shd.
        (MODERN_SHADING, [10, r1, g1, b1, auto1, r2, g2, b2, auto2, lo, hi]) => {
            BinaryParagraphShading::Modern(BinaryShading {
                foreground: BinaryColorRef::from_bytes([*r1, *g1, *b1, *auto1]),
                background: BinaryColorRef::from_bytes([*r2, *g2, *b2, *auto2]),
                pattern: u16::from_le_bytes([*lo, *hi]),
            })
        }
        _ => {
            return Err(WpsFormatError::Inconsistent("invalid binary paragraph shading".into()).into());
        }
    })
}
