//! Shading stored in binary Writer character modifiers.

use crate::binary_shading::decode_modern_shading;
use crate::{BinaryFormatting, BinaryShading, Sprm, WpsError, WpsFormatError};

pub(crate) const LEGACY_SHADING: u16 = 0x4866;
pub(crate) const MODERN_SHADING: u16 = 0xca71;

/// Character shading as stored, independent of font color, highlighting and paragraph shading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryCharacterShading {
    /// Packed two-byte legacy Shd80 (indexed colors and pattern).
    Legacy(u16),
    /// Full RGB/automatic colors and a sixteen-bit pattern.
    Modern(BinaryShading),
}

impl BinaryFormatting {
    /// Read the winning nonempty shading property in resolved character order.
    ///
    /// Automatic colors are kept as stored, not composited or rendered. An
    /// explicit shading record is distinct from an absent record.
    ///
    /// # Errors
    /// Returns an error if the winning nonempty shading operand is malformed.
    pub fn character_shading(&self) -> Result<Option<BinaryCharacterShading>, WpsError> {
        self.character
            .iter()
            .rev()
            .find(|op| matches!(op.opcode, LEGACY_SHADING | MODERN_SHADING) && !op.operand.is_empty())
            .map(decode_shading)
            .transpose()
    }
}

pub(crate) fn decode_shading(op: &Sprm) -> Result<BinaryCharacterShading, WpsError> {
    if op.opcode == MODERN_SHADING {
        return decode_modern_shading(&op.operand)
            .map(BinaryCharacterShading::Modern)
            .ok_or_else(invalid_shading);
    }
    match (op.opcode, op.operand.as_slice()) {
        (LEGACY_SHADING, [lo, hi]) => {
            Ok(BinaryCharacterShading::Legacy(u16::from_le_bytes([*lo, *hi])))
        }
        _ => Err(invalid_shading()),
    }
}

fn invalid_shading() -> WpsError {
    WpsFormatError::Inconsistent("invalid binary character shading".into()).into()
}
