//! Explicit script position and baseline shifts in binary Writer text.

use crate::{BinaryFormatting, WpsError, WpsFormatError, sprm::SPRM_CI_ISS};

pub(crate) const BASELINE: u16 = 0x4845;

/// Stored normal, super-, or subscript mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryScriptPosition {
    Normal,
    Superscript,
    Subscript,
}

/// Independently stored text script and baseline settings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BinaryCharacterPosition {
    /// None means no explicit script modifier, not an explicit reset.
    pub script: Option<BinaryScriptPosition>,
    /// Positive values raise text, negative values lower it, in half-points.
    pub baseline_half_points: Option<i16>,
}

impl BinaryFormatting {
    /// Read the stored script and baseline independently, without synthesizing
    /// the rendering offset for typographic superscript or subscript.
    ///
    /// # Errors
    /// Returns an error if a winning nonempty operand is malformed.
    pub fn character_position(&self) -> Result<BinaryCharacterPosition, WpsError> {
        let last = |opcode| {
            self.character.iter().rev()
                .find(|op| op.opcode == opcode && !op.operand.is_empty())
                .map(|op| op.operand.as_slice())
        };
        Ok(BinaryCharacterPosition {
            script: last(SPRM_CI_ISS).map(script_position).transpose()?,
            baseline_half_points: last(BASELINE).map(baseline).transpose()?,
        })
    }
}

pub(crate) fn script_position(operand: &[u8]) -> Result<BinaryScriptPosition, WpsError> {
    match operand {
        [0] => Ok(BinaryScriptPosition::Normal),
        [1] => Ok(BinaryScriptPosition::Superscript),
        [2] => Ok(BinaryScriptPosition::Subscript),
        _ => Err(WpsFormatError::Inconsistent("invalid binary script position".into()).into()),
    }
}

pub(crate) fn baseline(operand: &[u8]) -> Result<i16, WpsError> {
    if let [lo, hi] = operand {
        let shift = i16::from_le_bytes([*lo, *hi]);
        if (-3168..=3168).contains(&shift) {
            return Ok(shift);
        }
    }
    Err(WpsFormatError::Inconsistent("invalid binary baseline shift".into()).into())
}
