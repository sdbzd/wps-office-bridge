//! Shared binary Writer shading operand.

use crate::BinaryColorRef;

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

/// [MS-DOC] SHDOperand: a one-byte length followed by a ten-byte Shd.
pub(crate) fn decode_modern_shading(operand: &[u8]) -> Option<BinaryShading> {
    let [10, r1, g1, b1, auto1, r2, g2, b2, auto2, lo, hi] = *operand else {
        return None;
    };
    Some(BinaryShading {
        foreground: BinaryColorRef::from_bytes([r1, g1, b1, auto1]),
        background: BinaryColorRef::from_bytes([r2, g2, b2, auto2]),
        pattern: u16::from_le_bytes([lo, hi]),
    })
}
