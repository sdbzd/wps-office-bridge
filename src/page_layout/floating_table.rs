use crate::float_layout::{EmuRect, PlacedFloat, position};
use crate::{FloatingTablePosition, WpsError};

use super::{FlowCursor, MeasuredTableRow, PositionedTableRow, invalid};

/// The available area and horizontal anchor reference on one physical page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FloatingTableFrame {
    /// Vertical limits for table rows on this page.
    pub available: EmuRect,
    /// Rectangle against which to resolve the stored horizontal anchor.
    pub horizontal_reference: EmuRect,
    pub odd_page: bool,
}

/// A floating table's visible rows and wrapping geometry on one page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PositionedFloatingTable {
    /// Zero-based index into the caller's supplied frames.
    pub page: usize,
    /// Source row and band positions. Section, block and column IDs are zero
    /// for this standalone table plan.
    pub rows: Vec<PositionedTableRow>,
    pub wrap: PlacedFloat,
    /// Stored permission to overlap other floating objects.
    pub allow_overlap: bool,
}

impl FloatingTablePosition {
    /// Paginate a measured floating table through successive page frames.
    /// Rows use the same band, keep and repeated-header rules as inline
    /// tables. A continuation starts at the top of its available frame and
    /// resolves the horizontal anchor against that page's own reference.
    ///
    /// Use the first page's vertical anchor reference, including the
    /// preceding paragraph's bottom for paragraph-relative binary tables.
    /// For an aligned table taller than that page's available area, align
    /// using the available height. Frames with insufficient room for the next
    /// band are skipped. Each fragment supplies its own wrap exclusion.
    ///
    /// # Errors
    /// Returns an error for invalid geometry or measurements, or when the
    /// supplied frames cannot contain the complete table.
    pub fn paginate(
        &self,
        width: i64,
        rows: &[MeasuredTableRow<'_>],
        frames: &[FloatingTableFrame],
        first_vertical_reference: EmuRect,
    ) -> Result<Vec<PositionedFloatingTable>, WpsError> {
        if !rows.is_empty()
            && frames
                .iter()
                .any(|frame| frame.available.top >= frame.available.bottom)
        {
            return Err(invalid("invalid floating table page frame"));
        }
        self.try_paginate(width, rows, frames, first_vertical_reference)?
            .ok_or_else(|| invalid("insufficient page frames for floating table"))
    }

    pub(super) fn try_paginate(
        &self,
        width: i64,
        rows: &[MeasuredTableRow<'_>],
        frames: &[FloatingTableFrame],
        first_vertical_reference: EmuRect,
    ) -> Result<Option<Vec<PositionedFloatingTable>>, WpsError> {
        if rows.is_empty() {
            return Ok(Some(Vec::new()));
        }
        if width <= 0 || first_vertical_reference.top > first_vertical_reference.bottom {
            return Err(invalid("invalid floating table size or anchor"));
        }
        let total = rows
            .iter()
            .map(MeasuredTableRow::height)
            .fold(0, i64::saturating_add);
        let rects = frames
            .iter()
            .enumerate()
            .map(|(index, frame)| {
                self.table_page_frame(index, width, total, frame, first_vertical_reference)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut columns = rects
            .iter()
            .enumerate()
            .filter(|(_, rect)| rect.top < rect.bottom);
        let Some((first_page, &first)) = columns.next() else {
            return Ok(None);
        };
        let mut pages = vec![first_page];
        let mut cursor = FlowCursor {
            floating_table_capacity: rects
                .iter()
                .map(|rect| rect.bottom.saturating_sub(rect.top))
                .max(),
            ..FlowCursor::default()
        };
        open_table_page(&mut cursor, first)?;
        let mut output = Vec::new();
        let mut depleted = false;
        let result = cursor.table(
            0,
            0,
            |cursor| {
                let Some((page, &rect)) = columns.next() else {
                    depleted = true;
                    return Err(invalid("insufficient page frames for floating table"));
                };
                pages.push(page);
                open_table_page(cursor, rect)
            },
            rows,
            &[],
            &mut output,
        );
        if depleted {
            return Ok(None);
        }
        result?;

        for row in &mut output {
            row.page = pages[row.page];
        }
        output
            .chunk_by(|left, right| left.page == right.page)
            .map(|rows| {
                let first = &rows[0];
                let rect = EmuRect {
                    bottom: rows[rows.len() - 1].rect.bottom,
                    ..first.rect
                };
                Ok(PositionedFloatingTable {
                    page: first.page,
                    rows: rows.to_vec(),
                    wrap: self
                        .wrap_at(rect)
                        .ok_or_else(|| invalid("invalid floating table wrap geometry"))?,
                    allow_overlap: self.allow_overlap,
                })
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Some)
    }

    fn table_page_frame(
        &self,
        index: usize,
        width: i64,
        total: i64,
        frame: &FloatingTableFrame,
        first_vertical_reference: EmuRect,
    ) -> Result<EmuRect, WpsError> {
        let available = frame.available;
        let horizontal = frame.horizontal_reference;
        if available.top > available.bottom || horizontal.left > horizontal.right {
            return Err(invalid("invalid floating table page frame"));
        }
        let left = position(
            Some(&self.horizontal),
            horizontal.left..horizontal.right,
            width,
            frame.odd_page,
        )
        .ok_or_else(|| invalid("invalid floating table horizontal anchor"))?;
        let right = left
            .checked_add(width)
            .ok_or_else(|| invalid("floating table width overflow"))?;
        let top = if index == 0 {
            let height = total.min(available.bottom.saturating_sub(available.top));
            position(
                Some(&self.vertical),
                first_vertical_reference.top..first_vertical_reference.bottom,
                height,
                frame.odd_page,
            )
            .ok_or_else(|| invalid("invalid floating table vertical anchor"))?
            .max(available.top)
        } else {
            available.top
        };
        Ok(EmuRect {
            left,
            right,
            top,
            bottom: available.bottom,
        })
    }
}

fn open_table_page(cursor: &mut FlowCursor<'_>, rect: EmuRect) -> Result<(), WpsError> {
    cursor.open_page(0, (0, 0), vec![rect], rect)
}
