//! Effective single and double strikethrough for binary Writer runs.

use crate::sprm::{SPRM_CF_DOUBLE_STRIKE, SPRM_CF_STRIKE};
use crate::{BinaryFormatting, WpsError};

/// The two independent stored strikethrough settings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BinaryCharacterStrike {
    /// Single strikethrough. Absence differs from explicitly turning it off.
    pub single: Option<bool>,
    /// Double strikethrough. Absence differs from explicitly turning it off.
    pub double: Option<bool>,
}

impl BinaryFormatting {
    /// Read single and double strikethrough after resolving style toggles.
    ///
    /// This does not decide rendering priority if both settings are enabled.
    ///
    /// # Errors
    /// Returns an error for a malformed or unresolved winning operand.
    pub fn character_strike(&self) -> Result<BinaryCharacterStrike, WpsError> {
        Ok(BinaryCharacterStrike {
            single: self.character_toggle(SPRM_CF_STRIKE)?,
            double: self.character_toggle(SPRM_CF_DOUBLE_STRIKE)?,
        })
    }
}
