use std::{collections::BTreeMap, ops::Range};

use crate::{BinaryTable, WpsError};

use super::{PlannedBlockFlow, invalid};

/// The visible portion of a binary vertically merged cell on one page and column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PositionedVerticalMerge {
    /// Source row and cell of the merge origin.
    pub origin: (usize, usize),
    pub page: usize,
    pub column: usize,
    pub top: i64,
    pub bottom: i64,
    /// Indices into [`PlannedBlockFlow::table_rows`], including split rows.
    pub row_fragments: Range<usize>,
    /// The fragment belongs to a repeated header, with separate paint bounds.
    pub repeated: bool,
    /// The same source cell starts in an earlier layout fragment.
    pub continues_from_previous: bool,
    /// The same source cell has content bounds in a later fragment.
    pub continues_on_next: bool,
}

impl BinaryTable {
    /// Project the source table's vertical merges onto rows produced by block
    /// pagination, including fragments separated by column and page breaks.
    /// Pass the section and block indices used to paginate this table.
    ///
    /// Horizontal cell edges and the allocation of cell text to measured
    /// bands come from the caller's table measurement.
    ///
    /// # Errors
    /// Returns an error if the selected plan rows or stored merge references
    /// are outside this table.
    pub fn position_vertical_merges(
        &self,
        plan: &PlannedBlockFlow,
        section: usize,
        block: usize,
    ) -> Result<Vec<PositionedVerticalMerge>, WpsError> {
        let mut output: Vec<PositionedVerticalMerge> = Vec::new();
        let mut last = BTreeMap::<_, usize>::new();
        for (index, row) in plan.table_rows.iter().enumerate() {
            if (row.section, row.block) != (section, block) {
                continue;
            }
            let source = self
                .rows
                .get(row.row)
                .ok_or_else(|| invalid("invalid positioned table row"))?;
            for (cell_index, cell) in source.cells.iter().enumerate() {
                let origin = cell
                    .merged_into
                    .map_or((row.row, cell_index), |at| (at.row, at.cell));
                let anchor = self
                    .rows
                    .get(origin.0)
                    .and_then(|row| row.cells.get(origin.1))
                    .ok_or_else(|| invalid("invalid binary merge origin"))?;
                if anchor.row_span < 2 {
                    continue;
                }
                if row.row < origin.0 || row.row - origin.0 >= anchor.row_span {
                    return Err(invalid("binary merge outside its source row span"));
                }
                let key = (origin, row.repeated);
                let previous = last.get(&key).map(|&previous| &mut output[previous]);
                let continues_from_previous = previous.is_some() && !row.repeated;
                if let Some(previous) = previous {
                    // Horizontal continuation cells can name the same origin.
                    if previous.row_fragments.contains(&index) {
                        continue;
                    }
                    if (
                        previous.page,
                        previous.column,
                        previous.bottom,
                        previous.row_fragments.end,
                    ) == (row.page, row.column, row.rect.top, index)
                    {
                        previous.bottom = row.rect.bottom;
                        previous.row_fragments.end = index + 1;
                        continue;
                    }
                    previous.continues_on_next = !row.repeated;
                }
                last.insert(key, output.len());
                output.push(PositionedVerticalMerge {
                    origin,
                    page: row.page,
                    column: row.column,
                    top: row.rect.top,
                    bottom: row.rect.bottom,
                    row_fragments: index..index + 1,
                    repeated: row.repeated,
                    continues_from_previous,
                    continues_on_next: false,
                });
            }
        }
        Ok(output)
    }
}
