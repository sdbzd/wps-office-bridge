//! Stored character emphasis marks, without language-specific rendering.

use crate::{BinaryFormatting, WpsError, WpsFormatError, style_cascade::EffectiveRun};

const BINARY_KIND: u16 = 0x2a34; // MS-DOC sprmCKcd

/// The document's requested emphasis mark, not a positioned glyph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EmphasisMark {
    /// An explicit reset: no emphasis mark.
    Cleared,
    /// Solid dot, with placement depending on the document language.
    Dot,
    /// Comma mark.
    Comma,
    /// Hollow circle.
    Circle,
    /// Solid dot explicitly below the character.
    UnderDot,
    /// Unrecognized binary operand.
    OtherBinary(u8),
    /// Unrecognized OOXML attribute value.
    OtherOoxml(String),
}

impl BinaryFormatting {
    /// Read the last stored emphasis modifier in the composed character list.
    ///
    /// An absent modifier differs from an explicit clearing. This accessor
    /// does not choose glyphs, determine placement, or measure the text.
    ///
    /// # Errors
    /// Returns an error when the winning modifier does not contain one byte.
    pub fn character_emphasis(&self) -> Result<Option<EmphasisMark>, WpsError> {
        let Some(op) = self.character.iter().rev().find(|op| op.opcode == BINARY_KIND) else {
            return Ok(None);
        };
        let [byte] = op.operand.as_slice() else {
            return Err(WpsFormatError::Inconsistent("invalid binary emphasis operand".into()).into());
        };
        Ok(Some(match byte {
            0 => EmphasisMark::Cleared,
            1 => EmphasisMark::Dot,
            2 => EmphasisMark::Comma,
            3 => EmphasisMark::Circle,
            4 => EmphasisMark::UnderDot,
            value => EmphasisMark::OtherBinary(*value),
        }))
    }
}

impl EffectiveRun {
    /// Read the emphasis value that won OOXML run-formatting precedence.
    ///
    /// # Errors
    /// Returns an error if the property exists without a WordprocessingML value.
    pub fn character_emphasis(&self) -> Result<Option<EmphasisMark>, WpsError> {
        let Some(property) = self.properties.get("em") else {
            return Ok(None);
        };
        Ok(Some(match property.attribute("val").ok_or_else(|| {
            WpsFormatError::Inconsistent("OOXML emphasis has no WordprocessingML value".into())
        })? {
            "none" => EmphasisMark::Cleared,
            "dot" => EmphasisMark::Dot,
            "comma" => EmphasisMark::Comma,
            "circle" => EmphasisMark::Circle,
            "underDot" => EmphasisMark::UnderDot,
            value => EmphasisMark::OtherOoxml(value.to_owned()),
        }))
    }
}
