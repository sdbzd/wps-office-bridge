//! Reconstruct stored MS-DOC table rows and cell ranges from paragraph marks.

use crate::{BinaryRowPlacement, TableCellAddress, TableRowProperties, WpsDocument, WpsError, sprm};
use std::{collections::BTreeMap, ops::Range};

/// An MS-DOC cell reconstructed from its text markers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryCell {
    /// UTF-16 text range with the final cell mark excluded.
    pub text: Range<u32>,
    /// Position of the terminating cell mark.
    pub mark: u32,
    /// Left and right logical edges in twips when supplied by TDefTable.
    pub edges: Option<(i16, i16)>,
    /// Raw TCGRF flags when supplied by the row.
    pub flags: Option<u16>,
    /// Indices in the table-wide edge grid, when the source provides cell edges.
    pub columns: Option<Range<usize>>,
    pub column_span: usize,
    pub row_span: usize,
    pub merged_into: Option<TableCellAddress>,
}

/// A row with its UTF-16 range, source cells, and original formatting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryRow {
    /// Includes the row terminator.
    pub cp: Range<u32>,
    pub cells: Vec<BinaryCell>,
    pub properties: TableRowProperties,
}

/// A binary table grouped from adjacent rows at the same depth.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryTable {
    pub cp: Range<u32>,
    pub depth: u32,
    pub parent: Option<TableCellAddress>,
    /// Sorted row edges comprising the common logical grid, in twips.
    pub grid_edges: Vec<i16>,
    pub rows: Vec<BinaryRow>,
}

/// Equal directly stored placement evidence over consecutive source rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryRowPlacementRun {
    /// Half-open indices in the original table's `rows`.
    pub rows: Range<usize>,
    pub placement: BinaryRowPlacement,
}

impl BinaryTable {
    /// Group consecutive rows with the same direct placement evidence.
    ///
    /// Differences are observations, not a direction to split the table.
    /// An unresolved or unspecified row can inherit placement. These ranges
    /// preserve row order, the original grid, and all row/cell addresses.
    #[must_use]
    pub fn direct_placement_runs(&self) -> Vec<BinaryRowPlacementRun> {
        let mut runs: Vec<BinaryRowPlacementRun> = Vec::new();
        for (index, row) in self.rows.iter().enumerate() {
            let placement = row.properties.direct_placement();
            if let Some(previous) = runs.last_mut().filter(|p| p.placement == placement) {
                previous.rows.end = index + 1;
            } else {
                runs.push(BinaryRowPlacementRun { rows: index..index + 1, placement });
            }
        }
        runs
    }

    /// Locate a global UTF-16 character position within a source row and cell.
    /// The final cell mark is outside the cell's text range.
    #[must_use]
    pub fn cell_at(&self, cp: u32) -> Option<(usize, usize)> {
        let row = self.rows.partition_point(|row| row.cp.end <= cp);
        let cells = &self.rows.get(row)?.cells;
        let cell = cells.iter().position(|cell| cell.text.contains(&cp))?;
        Some((row, cell))
    }
}

struct Marker {
    at: u32,
    depth: u32,
    cell: bool,
    row: Option<TableRowProperties>,
}

impl WpsDocument {
    /// Read binary table structure across all document stories.
    ///
    /// Cell ranges use the full UTF-16 piece table. Merge geometry is taken from
    /// the initial TC80 definitions when available. The source row modifiers
    /// remain available for clients interpreting later overrides.
    ///
    /// # Errors
    ///
    /// Returns an error if the corresponding PAPX or row definitions are malformed.
    pub fn table_structure(&self) -> Result<Vec<BinaryTable>, WpsError> {
        let units: Vec<_> = self.text.encode_utf16().collect();
        let runs = self.paragraph_runs()?;
        let mut markers = Vec::new();
        let mut run_index = 0;
        let mut prior = None;
        let mut format = (0, false, None);
        for (at, &unit) in units.iter().enumerate() {
            if !matches!(unit, 7 | 13) {
                continue;
            }
            let at = at as u32;
            while runs.get(run_index).is_some_and(|run| run.cp.end <= at) {
                run_index += 1;
            }
            let selected = runs.get(run_index).filter(|run| run.cp.contains(&at));
            if prior != selected.map(|_| run_index) {
                prior = selected.map(|_| run_index);
                format = (0, false, None);
                if let Some(run) = selected {
                    let props = self.paragraph_properties(&run.record)?;
                    let modifiers = sprm::parse(&props)?;
                    let operand = |opcode| {
                        modifiers
                            .iter()
                            .rev()
                            .find(|p| p.opcode == opcode)
                            .map(|p| p.operand.as_slice())
                    };
                    let bit = |opcode| operand(opcode).and_then(|b| b.first()) == Some(&1);
                    let depth = operand(0x6649)
                        .and_then(|b| b.first_chunk::<4>())
                        .copied()
                        .map(u32::from_le_bytes)
                        .unwrap_or(if bit(0x244b) || bit(0x244c) {
                            2
                        } else {
                            u32::from(bit(0x2416))
                        });
                    format = (depth, bit(0x244b), self.table_row_properties(&run.record)?);
                }
            }
            let row = format.2.as_ref().filter(|row| {
                selected.is_some_and(|run| at + 1 == run.cp.end)
                    && ((row.depth == 1 && unit == 7) || (row.depth > 1 && unit == 13))
            });
            let depth = row.map_or(format.0, |row| row.depth);
            let cell = row.is_none()
                && ((unit == 7 && depth == 1) || (unit == 13 && depth > 1 && format.1));
            markers.push(Marker {
                at,
                depth,
                cell,
                row: row.cloned(),
            });
        }
        Ok(group_tables(&markers))
    }
}

fn group_tables(markers: &[Marker]) -> Vec<BinaryTable> {
    let mut tables: Vec<BinaryTable> = Vec::new();
    let mut last = BTreeMap::<u32, usize>::new();
    for (index, marker) in markers.iter().enumerate() {
        let Some(properties) = &marker.row else {
            continue;
        };
        let depth = properties.depth;
        let start = markers[..index]
            .iter()
            .rposition(|m| m.depth < depth || (m.depth == depth && m.row.is_some()));
        let mut cp = start.map_or(0, |i| markers[i].at + 1);
        let row_start = cp;
        let mut cells = Vec::new();
        for cell in markers[start.map_or(0, |i| i + 1)..index]
            .iter()
            .filter(|m| m.depth == depth && m.cell)
        {
            let source_index = cells.len();
            let edges = properties
                .column_boundaries
                .as_ref()
                .and_then(|edges| Some((*edges.get(source_index)?, *edges.get(source_index + 1)?)));
            cells.push(BinaryCell {
                text: cp..cell.at,
                mark: cell.at,
                edges,
                flags: tcgrf(properties, source_index),
                columns: None,
                column_span: 1,
                row_span: 1,
                merged_into: None,
            });
            cp = cell.at + 1;
        }
        let row = BinaryRow {
            cp: row_start..marker.at + 1,
            cells,
            properties: properties.clone(),
        };
        if let Some(&idx) = last
            .get(&depth)
            .filter(|&&idx| tables[idx].cp.end == row_start)
        {
            tables[idx].cp.end = row.cp.end;
            tables[idx].rows.push(row);
        } else {
            last.insert(depth, tables.len());
            tables.push(BinaryTable {
                cp: row.cp.clone(),
                depth,
                parent: None,
                grid_edges: Vec::new(),
                rows: vec![row],
            });
        }
    }
    // Inner rows end first, so sort by source order before producing references.
    tables.sort_by_key(|table| (table.cp.start, table.depth));
    for index in 0..tables.len() {
        assign_grid(&mut tables[index]);
        resolve_merges(&mut tables[index], index);
        if tables[index].depth > 1 {
            let depth = tables[index].depth - 1;
            let range = tables[index].cp.clone();
            tables[index].parent = tables
                .iter()
                .enumerate()
                .filter(|(_, t)| {
                    t.depth == depth && t.cp.start <= range.start && range.end <= t.cp.end
                })
                .find_map(|(table, t)| {
                    t.rows.iter().enumerate().find_map(|(row, r)| {
                        r.cells
                            .iter()
                            .enumerate()
                            .find(|(_, c)| c.text.start <= range.start && range.end <= c.mark)
                            .map(|(cell, _)| TableCellAddress { table, row, cell })
                    })
                });
        }
    }
    tables
}

fn assign_grid(table: &mut BinaryTable) {
    table.grid_edges = table
        .rows
        .iter()
        .filter_map(|row| row.properties.column_boundaries.as_deref())
        .flatten()
        .copied()
        .collect();
    table.grid_edges.sort_unstable();
    table.grid_edges.dedup();
    for cell in table.rows.iter_mut().flat_map(|row| &mut row.cells) {
        if let Some((left, right)) = cell.edges
            && let (Ok(start), Ok(end)) = (
                table.grid_edges.binary_search(&left),
                table.grid_edges.binary_search(&right),
            )
        {
            cell.columns = Some(start..end);
            cell.column_span = (end - start).max(1);
        }
    }
}

fn tcgrf(props: &TableRowProperties, column: usize) -> Option<u16> {
    let table = props.modifiers.iter().rev().find(|p| p.opcode == 0xd608)?;
    let cols = *table.operand.get(2)? as usize;
    if column >= cols {
        return None;
    }
    let start = 3 + (cols + 1) * 2 + 20 * column;
    table
        .operand
        .get(start..start + 20)?
        .first_chunk::<2>()
        .copied()
        .map(u16::from_le_bytes)
}

fn resolve_merges(table: &mut BinaryTable, index: usize) {
    let mut previous = BTreeMap::<(i16, i16), TableCellAddress>::new();
    for row in 0..table.rows.len() {
        let mut next = BTreeMap::new();
        let mut horizontal: Option<usize> = None;
        for cell in 0..table.rows[row].cells.len() {
            let at = TableCellAddress {
                table: index,
                row,
                cell,
            };
            let flags = table.rows[row].cells[cell].flags.unwrap_or(0);
            let mut horizontal_origin = None;
            match flags & 3 {
                1 => {
                    if let Some(anchor) = horizontal {
                        let cells = &mut table.rows[row].cells;
                        cells[anchor].column_span =
                            match (&cells[anchor].columns, &cells[cell].columns) {
                                (Some(first), Some(last)) => (last.end - first.start).max(1),
                                _ => cell - anchor + 1,
                            };
                        horizontal_origin = Some(TableCellAddress { cell: anchor, ..at });
                    }
                }
                2 | 3 => horizontal = Some(cell),
                _ => horizontal = None,
            }
            let mut anchor = horizontal_origin;
            if let Some(edges) = table.rows[row].cells[cell].edges {
                match (flags >> 5) & 3 {
                    1 => {
                        if let Some(&above) = previous.get(&edges) {
                            let origin = table.rows[above.row].cells[above.cell]
                                .merged_into
                                .unwrap_or(above);
                            table.rows[origin.row].cells[origin.cell].row_span =
                                row - origin.row + 1;
                            anchor = Some(origin);
                            next.insert(edges, above);
                        }
                    }
                    3 => {
                        next.insert(edges, at);
                    }
                    _ => {}
                }
            }
            table.rows[row].cells[cell].merged_into = anchor;
        }
        previous = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Sprm;

    fn row(at: u32, depth: u32, edges: &[i16], flags: &[u16]) -> Marker {
        let mut tc = vec![0, 0, flags.len() as u8];
        tc.extend(edges.iter().flat_map(|edge| edge.to_le_bytes()));
        for flags in flags {
            tc.extend(flags.to_le_bytes());
            tc.extend([0; 18]);
        }
        Marker {
            at,
            depth,
            cell: false,
            row: Some(TableRowProperties {
                depth,
                column_boundaries: Some(edges.to_vec()),
                repeat_header: None,
                cannot_split: None,
                height: None,
                modifiers: vec![Sprm {
                    opcode: 0xd608,
                    operand: tc,
                }],
            }),
        }
    }

    fn mark(at: u32, depth: u32, cell: bool) -> Marker {
        Marker {
            at,
            depth,
            cell,
            row: None,
        }
    }

    #[test]
    fn wide_binary_cells_and_nested_rows_keep_their_common_grid() {
        let markers = [
            mark(5, 0, false),
            mark(10, 1, true),
            row(11, 1, &[0, 200], &[3 << 5]),
            mark(12, 1, true),
            row(13, 1, &[0, 200], &[1 << 5]),
            mark(18, 1, false),
            mark(22, 2, true),
            row(23, 2, &[0, 100], &[0]),
            mark(24, 1, true),
            mark(28, 1, true),
            row(29, 1, &[0, 100, 200], &[0, 0]),
        ];
        let tables = group_tables(&markers);
        assert_eq!(tables.len(), 2);
        let origin = TableCellAddress {
            table: 0,
            row: 0,
            cell: 0,
        };
        assert_eq!(tables[0].grid_edges, [0, 100, 200]);
        assert_eq!(tables[0].rows[0].cells[0].text, 6..10);
        assert_eq!(tables[0].rows[0].cells[0].columns, Some(0..2));
        assert_eq!(tables[0].rows[0].cells[0].row_span, 2);
        assert_eq!(tables[0].rows[1].cells[0].merged_into, Some(origin));
        assert_eq!(
            tables[1].parent,
            Some(TableCellAddress {
                table: 0,
                row: 2,
                cell: 0
            })
        );
        assert_eq!(tables[1].rows[0].cells[0].text, 19..22);
    }
}
