//! Stored text color in binary Writer character property layers.

use crate::{
    BinaryColorRef, BinaryFormatting, Sprm, WpsError, WpsFormatError,
    sprm::{SPRM_CCV, SPRM_CF_CV, indexed_color},
};

impl BinaryFormatting {
    /// Read the last stored text color. Distinguishes explicit automatic color
    /// from no property, and does not confuse highlighting with text color.
    ///
    /// # Errors
    /// Returns an error for a malformed winning color operand.
    pub fn character_color(&self) -> Result<Option<BinaryColorRef>, WpsError> {
        self.character
            .iter()
            .rev()
            .find(|op| matches!(op.opcode, SPRM_CF_CV | SPRM_CCV) && !op.operand.is_empty())
            .map(decode_character_color)
            .transpose()
    }
}

pub(crate) fn decode_character_color(op: &Sprm) -> Result<BinaryColorRef, WpsError> {
    match (op.opcode, op.operand.as_slice()) {
        (SPRM_CF_CV, [0]) => Ok(BinaryColorRef::Automatic),
        (SPRM_CF_CV, [index]) => indexed_color(*index)
            .map(|rgb| BinaryColorRef::Rgb([rgb.r, rgb.g, rgb.b]))
            .ok_or_else(invalid),
        (SPRM_CCV, [r, g, b, flags]) => Ok(BinaryColorRef::from_bytes([*r, *g, *b, *flags])),
        _ => Err(invalid()),
    }
}

fn invalid() -> WpsError {
    WpsFormatError::Inconsistent("invalid binary text color".into()).into()
}
