//! Stored borders from binary Writer paragraphs.

use crate::{BinaryFormatting, BinaryParagraphBorderStyle, Sprm, WpsError, WpsFormatError};

/// Position of a border in the paragraph's writing direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum BinaryParagraphBorderSide {
    Top,
    /// Logical left (start), not necessarily the physical left edge.
    Left,
    Bottom,
    /// Logical right (end), not necessarily the physical right edge.
    Right,
    Between,
    /// Stored bar compatibility field; not a visible border in MS-DOC.
    Bar,
}

/// A legacy packed border or a full modern border.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryParagraphBorder {
    /// Four-byte Brc80, preserved without interpreting palette or direction.
    Legacy(u32),
    /// Eight-byte Brc with a full color, line type, spacing, and effects.
    Modern(BinaryParagraphBorderStyle),
}

/// Stored border properties. An absent property is not an explicit no-line border.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BinaryParagraphBorders {
    pub top: Option<BinaryParagraphBorder>,
    pub left: Option<BinaryParagraphBorder>,
    pub bottom: Option<BinaryParagraphBorder>,
    pub right: Option<BinaryParagraphBorder>,
    pub between: Option<BinaryParagraphBorder>,
    pub bar: Option<BinaryParagraphBorder>,
}

impl BinaryFormatting {
    /// Read stored paragraph borders in property order. This does not compute
    /// whether neighboring paragraphs share borders or how borders are drawn.
    ///
    /// # Errors
    /// Returns an error if a winning nonempty border operand is malformed.
    pub fn paragraph_borders(&self) -> Result<BinaryParagraphBorders, WpsError> {
        let mut winners = [None; 6];
        for property in &self.paragraph {
            if !property.operand.is_empty()
                && let Some(side) = border_side(property.opcode)
            {
                winners[side as usize] = Some(property);
            }
        }
        let [top, left, bottom, right, between, bar] = winners;
        let decode = |property: Option<&Sprm>| property.map(decode_border).transpose();
        Ok(BinaryParagraphBorders {
            top: decode(top)?,
            left: decode(left)?,
            bottom: decode(bottom)?,
            right: decode(right)?,
            between: decode(between)?,
            bar: decode(bar)?,
        })
    }
}

pub(crate) const fn border_side(opcode: u16) -> Option<BinaryParagraphBorderSide> {
    use BinaryParagraphBorderSide::{Bar, Between, Bottom, Left, Right, Top};
    Some(match opcode {
        0x6424 | 0xc64e => Top,
        0x6425 | 0xc64f => Left,
        0x6426 | 0xc650 => Bottom,
        0x6427 | 0xc651 => Right,
        0x6428 | 0xc652 => Between,
        0x6629 | 0xc653 => Bar,
        _ => return None,
    })
}

pub(crate) fn decode_border(property: &Sprm) -> Result<BinaryParagraphBorder, WpsError> {
    match (property.opcode, property.operand.as_slice()) {
        (0xc64e..=0xc653, [8, bytes @ ..]) => {
            let bytes: &[u8; 8] = bytes.try_into().map_err(|_| invalid())?;
            Ok(BinaryParagraphBorder::Modern(crate::binary_table_borders::border(bytes, false)))
        }
        (0x6424..=0x6428 | 0x6629, [a, b, c, d]) => {
            Ok(BinaryParagraphBorder::Legacy(u32::from_le_bytes([*a, *b, *c, *d])))
        }
        _ => Err(invalid()),
    }
}

fn invalid() -> WpsError {
    WpsFormatError::Inconsistent("invalid binary paragraph border".into()).into()
}
