//! Text advance, horizontal glyph scale and kerning threshold stored in Writer.

use crate::{BinaryFormatting, WpsError, WpsFormatError};

pub(crate) const TRACKING: u16 = 0x8840;
pub(crate) const SCALE: u16 = 0x4852;
pub(crate) const KERNING: u16 = 0x484b;

/// Independent spacing rules stored for a run of text.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BinaryCharacterSpacing {
    /// Extra advance in twips. Negative values remove space.
    pub tracking_twips: Option<i16>,
    /// Stored horizontal scale percentage (100 means no scaling).
    pub scale_percent: Option<u16>,
    /// Start kerning at this font size in half-points; 0 disables kerning.
    pub kerning_min_half_points: Option<u16>,
}

impl BinaryFormatting {
    /// Read the explicit tracking, scale and kerning threshold independently.
    /// An absent property is not an explicit reset. This does not shape text.
    ///
    /// # Errors
    /// Returns an error if a winning nonempty operand is malformed.
    pub fn character_spacing(&self) -> Result<BinaryCharacterSpacing, WpsError> {
        let last = |opcode| {
            self.character.iter().rev()
                .find(|op| op.opcode == opcode && !op.operand.is_empty())
                .map(|op| op.operand.as_slice())
        };
        Ok(BinaryCharacterSpacing {
            tracking_twips: last(TRACKING).map(tracking).transpose()?,
            scale_percent: last(SCALE).map(scale).transpose()?,
            kerning_min_half_points: last(KERNING).map(kerning).transpose()?,
        })
    }
}

pub(crate) fn tracking(operand: &[u8]) -> Result<i16, WpsError> {
    let bytes: [u8; 2] = operand.try_into().map_err(|_| invalid("tracking"))?;
    let twips = i16::from_le_bytes(bytes);
    if !(-31680..=31680).contains(&twips) {
        return Err(invalid("tracking"));
    }
    Ok(twips)
}

pub(crate) fn scale(operand: &[u8]) -> Result<u16, WpsError> {
    unsigned_field(operand, 1, 600, "scale")
}

pub(crate) fn kerning(operand: &[u8]) -> Result<u16, WpsError> {
    unsigned_field(operand, 0, 3276, "kerning threshold")
}

fn unsigned_field(operand: &[u8], min: u16, max: u16, field: &str) -> Result<u16, WpsError> {
    let bytes: [u8; 2] = operand.try_into().map_err(|_| invalid(field))?;
    let value = u16::from_le_bytes(bytes);
    if !(min..=max).contains(&value) {
        return Err(invalid(field));
    }
    Ok(value)
}

fn invalid(field: &str) -> WpsError {
    WpsFormatError::Inconsistent(format!("invalid binary character {field}")).into()
}
