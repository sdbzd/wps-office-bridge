//! Effective all-capitals, small-capitals, and hidden-text properties.

use crate::sprm::{SPRM_CF_CAPS97, SPRM_CF_SMALL_CAPS, SPRM_CF_VANISH};
use crate::{BinaryFormatting, WpsError, WpsFormatError};

/// Visibility and casing settings for a binary Writer character run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BinaryCharacterVisibility {
    /// Display letters in capitals without changing the underlying text.
    pub all_caps: Option<bool>,
    /// Display letters as small capitals without changing the underlying text.
    pub small_caps: Option<bool>,
    /// Mark the run as hidden rather than deleting its text.
    pub hidden: Option<bool>,
}

impl BinaryFormatting {
    /// Read these three independent settings after style-toggle resolution.
    ///
    /// A missing setting differs from an explicit false value. This method
    /// does not transform text or choose which content should be printed.
    ///
    /// # Errors
    /// Returns an error for a malformed or unresolved winning operand.
    pub fn character_visibility(&self) -> Result<BinaryCharacterVisibility, WpsError> {
        let read = |opcode| -> Result<Option<bool>, WpsError> {
            self.character
                .iter()
                .rev()
                .find(|op| op.opcode == opcode && !op.operand.is_empty())
                .map(|op| {
                    absolute_toggle(&op.operand).ok_or_else(|| {
                        WpsFormatError::Inconsistent(format!(
                            "invalid or unresolved binary character toggle {opcode:#06x}"
                        ))
                        .into()
                    })
                })
                .transpose()
        };
        Ok(BinaryCharacterVisibility {
            all_caps: read(SPRM_CF_CAPS97)?,
            small_caps: read(SPRM_CF_SMALL_CAPS)?,
            hidden: read(SPRM_CF_VANISH)?,
        })
    }
}

/// Return only absolute values. Relative toggles require the style cascade.
pub(crate) fn absolute_toggle(operand: &[u8]) -> Option<bool> {
    match operand {
        [0] => Some(false),
        [1] => Some(true),
        _ => None,
    }
}
