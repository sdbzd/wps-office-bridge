//! Named and conditional table styles from the standard MS-DOC style sheet.

use crate::table_conditions::{
    Conditions, EVEN_COL, EVEN_ROW, FIRST_COL, FIRST_ROW, LAST_COL, LAST_ROW, ODD_COL, ODD_ROW,
    STYLE_ORDER,
};
use crate::{BinaryTable, Sprm, StyleSheet, WpsDocument, WpsError, WpsFormatError, sprm};

/// Table styles read from standard MS-DOC STSH records.
#[derive(Debug, Clone)]
pub struct BinaryTableStyleSheet(StyleSheet);

/// Table and text formatting selected for a binary document cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryCellStyle {
    /// Style actually selected for the cell.
    pub style_id: u16,
    /// Table style modifiers followed by direct row table modifiers.
    pub table: Vec<Sprm>,
    /// Paragraph modifiers contributed by the table style.
    pub paragraph: Vec<Sprm>,
    /// Character modifiers contributed by the table style.
    pub character: Vec<Sprm>,
}

impl WpsDocument {
    /// Read named binary table styles and their property layers.
    ///
    /// # Errors
    /// Returns an error for malformed style data or a proprietary STSH header.
    pub fn read_binary_table_styles(&self) -> Result<Option<BinaryTableStyleSheet>, WpsError> {
        self.table_block(1)?
            .map(|raw| crate::stsh::parse_table_styles(raw).map(BinaryTableStyleSheet))
            .transpose()
    }
}

impl BinaryTableStyleSheet {
    /// Compose the table style selected for a cell from a table obtained with
    /// `table_structure`. Applies table look and band sizes using source
    /// grid coordinates, followed by the row's directly stored table SPRMs.
    ///
    /// The returned paragraph and character arrays are the table-style layer.
    /// Apply them before named paragraph and character styles.
    ///
    /// # Errors
    /// Returns an error for an invalid address or malformed style chain.
    pub fn resolve_cell(
        &self,
        table: &BinaryTable,
        row_index: usize,
        cell_index: usize,
    ) -> Result<Option<BinaryCellStyle>, WpsError> {
        let row = table
            .rows
            .get(row_index)
            .ok_or_else(|| invalid("invalid table row index"))?;
        let cell = row
            .cells
            .get(cell_index)
            .ok_or_else(|| invalid("invalid table cell index"))?;
        let direct = &row.properties.modifiers;
        let first = &table.rows[0].properties.modifiers;
        let modifier = |opcode| last(direct, opcode).or_else(|| last(first, opcode));
        let selected = modifier(0x563a)
            .and_then(|op| op.operand.first_chunk::<2>())
            .map(|bytes| u16::from_le_bytes(*bytes))
            .filter(|&id| self.0.style_by_id(id).is_some())
            .unwrap_or(0x000b);
        if self.0.style_by_id(selected).is_none() {
            return Ok(None);
        }
        let chain = self.0.inheritance_chain(selected)?;
        let look = modifier(0x740a)
            .and_then(|op| op.operand.get(2..4))
            .and_then(<[u8]>::first_chunk::<2>)
            .map_or(0x0600, |raw| u16::from_le_bytes(*raw));
        let band_size = |opcode| {
            modifier(opcode)
                .or_else(|| {
                    chain
                        .iter()
                        .rev()
                        .find_map(|style| last(&style.grupe, opcode))
                })
                .and_then(|op| op.operand.first().copied())
                .filter(|&size| size != 0)
                .map_or(1, usize::from)
        };
        let (start, end, columns) = if let (Some(range), Some(columns)) = (
            &cell.columns,
            table.grid_edges.len().checked_sub(1).filter(|&n| n != 0),
        ) {
            (range.start, range.end, columns)
        } else {
            (cell_index, cell_index + 1, row.cells.len())
        };
        let mut conditions = Conditions::default();
        apply_axis(
            &mut conditions,
            look,
            row_index..row_index + 1,
            table.rows.len(),
            band_size(0x3488),
            AXES[0],
        );
        apply_axis(
            &mut conditions,
            look,
            start..end,
            columns,
            band_size(0x3489),
            AXES[1],
        );

        let mut result = BinaryCellStyle {
            style_id: selected,
            table: Vec::new(),
            paragraph: Vec::new(),
            character: Vec::new(),
        };
        let mut conditional = Vec::new();
        for style in chain {
            for op in &style.grupe {
                if matches!(op.opcode, 0xd66a | 0xc666 | 0xca85) {
                    let [length, low, high, body @ ..] = op.operand.as_slice() else {
                        return Err(invalid("truncated table style condition"));
                    };
                    if usize::from(*length) + 1 != op.operand.len() {
                        return Err(invalid("invalid table style condition size"));
                    }
                    conditional.push((u16::from_le_bytes([*low, *high]), body));
                } else {
                    result.append(op.clone());
                }
            }
        }
        for (_, flag) in STYLE_ORDER {
            if conditions.active(flag) {
                for (_, body) in conditional.iter().filter(|(mask, _)| *mask == flag) {
                    for op in sprm::parse(body)? {
                        result.append(op);
                    }
                }
            }
        }
        result.table.extend(
            direct
                .iter()
                .filter(|op| group(op) == 5 && op.opcode != 0x563a)
                .cloned(),
        );
        Ok(Some(result))
    }
}

impl BinaryCellStyle {
    fn append(&mut self, op: Sprm) {
        match group(&op) {
            1 => self.paragraph.push(op),
            2 => self.character.push(op),
            5 => self.table.push(op),
            _ => {}
        }
    }
}

#[derive(Clone, Copy)]
struct Axis {
    look_first: u16,
    look_last: u16,
    no_bands: u16,
    first: u16,
    last: u16,
    odd: u16,
    even: u16,
}

const AXES: [Axis; 2] = [
    Axis {
        look_first: 0x20,
        look_last: 0x40,
        no_bands: 0x200,
        first: FIRST_ROW,
        last: LAST_ROW,
        odd: ODD_ROW,
        even: EVEN_ROW,
    },
    Axis {
        look_first: 0x80,
        look_last: 0x100,
        no_bands: 0x400,
        first: FIRST_COL,
        last: LAST_COL,
        odd: ODD_COL,
        even: EVEN_COL,
    },
];

fn apply_axis(
    conditions: &mut Conditions,
    look: u16,
    range: std::ops::Range<usize>,
    limit: usize,
    band_size: usize,
    axis: Axis,
) {
    let has_first = look & axis.look_first != 0;
    let first = has_first && range.start == 0;
    let last = look & axis.look_last != 0 && range.end == limit;
    conditions.position(axis.first, first);
    conditions.position(axis.last, last);
    if look & axis.no_bands == 0 && !first && !last {
        let band = range.start.saturating_sub(usize::from(has_first)) / band_size;
        conditions.position(
            if band.is_multiple_of(2) {
                axis.odd
            } else {
                axis.even
            },
            true,
        );
    }
}

fn last(ops: &[Sprm], opcode: u16) -> Option<&Sprm> {
    ops.iter().rev().find(|op| op.opcode == opcode)
}

fn group(op: &Sprm) -> u16 {
    (op.opcode >> 10) & 7
}

fn invalid(what: &str) -> WpsError {
    WpsFormatError::Inconsistent(what.into()).into()
}
