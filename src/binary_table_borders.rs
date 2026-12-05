//! Direct modern MS-DOC table borders stored in native Writer files.

use crate::{BinaryRow, TableRowProperties, WpsError, WpsFormatError};

/// Color source of a binary border.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryBorderColor {
    Automatic,
    /// Red, green, and blue, in that order.
    Rgb([u8; 3]),
    /// An unrecognized stored COLORREF, preserved instead of guessing.
    Other(u32),
}

/// A stored binary border or a cell override explicitly suppressing it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryTableBorder {
    /// Explicit suppression by a cell border override.
    Nil,
    /// Stored modern Brc. A line type of zero specifies no visible line.
    Specified {
        color: BinaryBorderColor,
        line_type: u8,
        /// Eighths of a point for ordinary lines, points for art borders.
        raw_width: u8,
        spacing_points: u8,
        shadow: bool,
        frame: bool,
    },
}

/// Six stored modern defaults for this row, before resolving conflicts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BinaryRowBorders {
    pub top: BinaryTableBorder,
    pub left: BinaryTableBorder,
    pub bottom: BinaryTableBorder,
    pub right: BinaryTableBorder,
    pub inside_horizontal: BinaryTableBorder,
    pub inside_vertical: BinaryTableBorder,
}

/// Direct modern overrides for one cell. `None` means no direct override.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BinaryCellBorderOverrides {
    pub top: Option<BinaryTableBorder>,
    pub left: Option<BinaryTableBorder>,
    pub bottom: Option<BinaryTableBorder>,
    pub right: Option<BinaryTableBorder>,
    pub diagonal_down: Option<BinaryTableBorder>,
    pub diagonal_up: Option<BinaryTableBorder>,
}

impl TableRowProperties {
    /// Read the last direct modern row-border operand (sprmTTableBorders).
    ///
    /// Returns `None` if that modern record is absent. Legacy borders, named
    /// styles and per-cell overrides are not folded into this value.
    ///
    /// # Errors
    /// Returns an error for a malformed modern row border.
    pub fn direct_modern_borders(&self) -> Result<Option<BinaryRowBorders>, WpsError> {
        self.modifiers
            .iter()
            .rev()
            .find(|entry| entry.opcode == 0xd613)
            .map(|entry| parse_row_borders(&entry.operand))
            .transpose()
    }
}

impl BinaryRow {
    /// Read direct modern cell overrides (sprmTSetBrc), applying them in
    /// source order. Does not compute a border shared with another cell.
    /// The index is zero-based in the stored row.
    ///
    /// # Errors
    /// Returns an error for an invalid address or malformed operand.
    pub fn direct_modern_cell_border_overrides(
        &self,
        cell: usize,
    ) -> Result<BinaryCellBorderOverrides, WpsError> {
        if cell >= self.cells.len() {
            return Err(invalid("cell index is outside the table row"));
        }
        let mut result = BinaryCellBorderOverrides::default();
        for entry in self.properties.modifiers.iter().filter(|entry| entry.opcode == 0xd62f) {
            result.apply(&entry.operand, cell, self.cells.len())?;
        }
        Ok(result)
    }
}

fn parse_row_borders(operand: &[u8]) -> Result<BinaryRowBorders, WpsError> {
    let [48, borders @ ..] = operand else {
        return Err(invalid("invalid modern row-border length marker"));
    };
    let ([top, left, bottom, right, horizontal, vertical], []) = borders.as_chunks::<8>() else {
        return Err(invalid("invalid modern row-border size"));
    };
    Ok(BinaryRowBorders {
        top: border(top, false),
        left: border(left, false),
        bottom: border(bottom, false),
        right: border(right, false),
        inside_horizontal: border(horizontal, false),
        inside_vertical: border(vertical, false),
    })
}

impl BinaryCellBorderOverrides {
    fn apply(&mut self, operand: &[u8], cell: usize, count: usize) -> Result<(), WpsError> {
        let [11, first, limit, sides, data @ ..] = operand else {
            return Err(invalid("invalid modern cell-border marker"));
        };
        let data: &[u8; 8] = data.try_into().map_err(|_| invalid("invalid modern cell-border size"))?;
        let range = usize::from(*first)..usize::from(*limit);
        if range.is_empty() || range.end > count || sides & !0x3f != 0 {
            return Err(invalid("invalid modern cell-border range or edges"));
        }
        if range.contains(&cell) {
            let value = Some(border(data, true));
            for (mask, edge) in [1, 2, 4, 8, 16, 32].into_iter().zip([
                &mut self.top,
                &mut self.left,
                &mut self.bottom,
                &mut self.right,
                &mut self.diagonal_down,
                &mut self.diagonal_up,
            ]) {
                if sides & mask != 0 {
                    *edge = value;
                }
            }
        }
        Ok(())
    }
}

fn border(bytes: &[u8; 8], allow_nil: bool) -> BinaryTableBorder {
    let [r, g, b, flags, width, line_type, spacing_and_effects, reserved] = *bytes;
    if allow_nil && [width, line_type, spacing_and_effects, reserved] == [255; 4] {
        return BinaryTableBorder::Nil;
    }
    let color = match flags {
        0 => BinaryBorderColor::Rgb([r, g, b]),
        255 => BinaryBorderColor::Automatic,
        _ => BinaryBorderColor::Other(u32::from_le_bytes([r, g, b, flags])),
    };
    BinaryTableBorder::Specified {
        color,
        line_type,
        raw_width: width,
        spacing_points: spacing_and_effects & 0x1f,
        shadow: spacing_and_effects & 0x20 != 0,
        frame: spacing_and_effects & 0x40 != 0,
    }
}

fn invalid(message: &str) -> WpsError {
    WpsFormatError::Inconsistent(message.into()).into()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn direct_border_order_effects_and_cells_are_kept_distinct() {
        let mut operand = vec![48];
        for width in 2..=7 {
            operand.extend([1, 2, 3, 0, width, 1, 0x63, 255]);
        }
        let row = parse_row_borders(&operand).unwrap();
        for (edge, width) in [row.top, row.left, row.bottom, row.right,
            row.inside_horizontal, row.inside_vertical].iter().zip(2..=7) {
            assert_eq!(*edge, BinaryTableBorder::Specified {
                color: BinaryBorderColor::Rgb([1, 2, 3]),
                line_type: 1, raw_width: width, spacing_points: 3, shadow: true, frame: true,
            });
        }
        assert!(parse_row_borders(&operand[..48]).is_err());

        let mut cell = BinaryCellBorderOverrides::default();
        let nil = [11, 1, 2, 0x30, 1, 2, 3, 0, 255, 255, 255, 255];
        cell.apply(&nil, 0, 2).unwrap();
        assert_eq!(cell, BinaryCellBorderOverrides::default());
        cell.apply(&nil, 1, 2).unwrap();
        assert_eq!(cell.diagonal_down, Some(BinaryTableBorder::Nil));
        assert_eq!(cell.diagonal_up, Some(BinaryTableBorder::Nil));

        let no_line = [11, 1, 2, 0x20, 1, 2, 3, 0, 0, 0, 0, 0];
        cell.apply(&no_line, 1, 2).unwrap();
        assert_eq!(cell.diagonal_down, Some(BinaryTableBorder::Nil));
        assert_eq!(cell.diagonal_up, Some(BinaryTableBorder::Specified {
            color: BinaryBorderColor::Rgb([1, 2, 3]),
            line_type: 0, raw_width: 0, spacing_points: 0, shadow: false, frame: false,
        }));
        assert!(cell.apply(&no_line, 0, 1).is_err());
    }
}
