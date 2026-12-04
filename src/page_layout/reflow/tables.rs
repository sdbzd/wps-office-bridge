use std::{collections::BTreeMap, num::NonZeroUsize};

use crate::{BinaryFloatingAnchor, FloatingTablePosition, WpsError, float_layout::EmuRect};

use super::{
    BinaryFloatHost, FixedPageFloat, FloatReflowPass, FloatReflowStop, HostIndex,
    MeasuredFloatPass, PageSection, PlannedPage, invalid, iterate, place_pass, validate_anchors,
};
use crate::page_layout::{FloatingTableFrame, MeasuredTableRow, PositionedFloatingTable};

/// Native table anchor properties and the measured table rows.
pub struct AnchoredFloatingTable<'a> {
    pub position: &'a FloatingTablePosition,
    pub width: i64,
    pub rows: &'a [MeasuredTableRow<'a>],
}

/// One measurement pass for shape and table reflow.
pub struct MeasuredTableReflowPass {
    pub floats: MeasuredFloatPass,
    /// Host lines in the same order as the floating table inputs.
    pub table_hosts: Vec<Option<BinaryFloatHost>>,
}

/// Placement of a floating table in the current pagination pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FloatingTablePlacement {
    MissingHost,
    /// The table had a host, but its rows could not be placed in the frames.
    Unplaced {
        page: usize,
    },
    /// Fragment and row page indices are positions in [`FloatReflowPass::body`].
    Placed(Vec<PositionedFloatingTable>),
}

/// Shape, table and body layout from the same reflow pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableReflowPass {
    pub floats: FloatReflowPass,
    pub tables: Vec<FloatingTablePlacement>,
}

/// The last complete reflow snapshot and its termination reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryTableReflow {
    pub layout: TableReflowPass,
    pub stop: FloatReflowStop,
    pub passes: usize,
}

/// Iterate binary WPS floating tables and shapes with the main-story pagination.
///
/// The caller binds each floating table to its preceding paragraph. A
/// paragraph-relative table uses that paragraph fragment's bottom as its
/// vertical origin. The table uses native anchor settings on its first page
/// and is repaginated against page frames when the host changes page.
/// Rows can continue beyond the last text page. Table fragments avoid fixed
/// objects and earlier tables in input order, and then serve as obstacles to
/// floating shapes. To remeasure body text, use `floats.page_objects`.
///
/// The callback repaginates body blocks and returns the current host lines.
/// Supply floating rows only through `tables`.
///
/// # Errors
/// Returns an error for invalid measurements, host counts or page reference
/// geometry, or an error from the measurement callback.
pub fn reflow_binary_tables(
    sections: &[&PageSection],
    anchors: &[&BinaryFloatingAnchor],
    tables: &[AnchoredFloatingTable<'_>],
    initial: MeasuredTableReflowPass,
    max_passes: NonZeroUsize,
    mut remeasure: impl FnMut(&TableReflowPass) -> Result<MeasuredTableReflowPass, WpsError>,
) -> Result<BinaryTableReflow, WpsError> {
    validate_anchors(anchors)?;
    let band_counts = tables
        .iter()
        .map(|table| {
            if table.width <= 0
                || table.rows.is_empty()
                || table
                    .rows
                    .iter()
                    .any(|row| row.bands.is_empty() || row.bands.iter().any(|&height| height <= 0))
            {
                return Err(invalid("invalid measured floating table"));
            }
            table.rows.iter().try_fold(0usize, |count, row| {
                count
                    .checked_add(row.bands.len())
                    .ok_or_else(|| invalid("too many floating table bands"))
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let layout = layout_pass(sections, anchors, tables, &band_counts, initial)?;
    let idle = anchors.is_empty()
        && tables.is_empty()
        && layout.floats.page_objects.iter().all(Vec::is_empty);
    let (layout, stop, passes) = iterate(layout, idle, max_passes, |layout| {
        layout_pass(sections, anchors, tables, &band_counts, remeasure(layout)?)
    })?;
    Ok(BinaryTableReflow {
        layout,
        stop,
        passes,
    })
}

type Obstacles = BTreeMap<usize, Vec<(EmuRect, bool)>>;

fn layout_pass(
    sections: &[&PageSection],
    anchors: &[&BinaryFloatingAnchor],
    tables: &[AnchoredFloatingTable<'_>],
    band_counts: &[usize],
    input: MeasuredTableReflowPass,
) -> Result<TableReflowPass, WpsError> {
    let MeasuredTableReflowPass {
        mut floats,
        table_hosts,
    } = input;
    if table_hosts.len() != tables.len() {
        return Err(invalid(
            "reflow host count does not match the floating tables",
        ));
    }
    let pages = &floats.body.pages;
    let locations = HostIndex::new(pages, &table_hosts);
    let mut obstacles = Obstacles::new();
    for fixed in &floats.fixed {
        if fixed.page >= pages.len() {
            return Err(invalid("invalid fixed float page"));
        }
        obstacles
            .entry(fixed.page)
            .or_default()
            .push((fixed.placed.object, fixed.allow_overlap));
    }
    let mut positioned = Vec::with_capacity(tables.len());
    for ((table, host), &bands) in tables.iter().zip(table_hosts).zip(band_counts) {
        let Some((page, line, paragraph)) = host.and_then(|host| locations.locate(host)) else {
            positioned.push(FloatingTablePlacement::MissingHost);
            continue;
        };
        let frames = TableFrames {
            pages,
            sections,
            page,
            section: line.section,
            column: line.column,
        };
        let placement = frames.place(table, paragraph, bands, &obstacles)?;
        if let FloatingTablePlacement::Placed(fragments) = &placement {
            for fragment in fragments {
                obstacles
                    .entry(fragment.page)
                    .or_default()
                    .push((fragment.wrap.object, fragment.allow_overlap));
                floats.fixed.push(FixedPageFloat {
                    page: fragment.page,
                    placed: fragment.wrap.clone(),
                    allow_overlap: fragment.allow_overlap,
                });
            }
        }
        positioned.push(placement);
    }
    if let Some(last_needed) = obstacles.keys().next_back().copied() {
        while floats.body.pages.len() <= last_needed {
            let previous = &floats.body.pages[floats.body.pages.len() - 1];
            floats.body.pages.push(PlannedPage {
                section: previous.section,
                number: previous.number.saturating_add(1),
                width: previous.width,
                height: previous.height,
                lines: Vec::new(),
            });
        }
    }
    Ok(TableReflowPass {
        floats: place_pass(sections, anchors, floats)?,
        tables: positioned,
    })
}

struct TableFrames<'a> {
    pages: &'a [PlannedPage],
    sections: &'a [&'a PageSection],
    page: usize,
    section: usize,
    column: usize,
}

impl TableFrames<'_> {
    fn place(
        &self,
        table: &AnchoredFloatingTable<'_>,
        paragraph: EmuRect,
        bands: usize,
        obstacles: &Obstacles,
    ) -> Result<FloatingTablePlacement, WpsError> {
        let (page, body, _) = self.geometry(self.page)?;
        let vertical = match table.position.vertical.relative_from.as_str() {
            "paragraph" => EmuRect {
                top: paragraph.bottom,
                ..paragraph
            },
            "margin" => body,
            "page" => page,
            _ => return Err(invalid("unsupported floating table vertical reference")),
        };
        let unplaced = FloatingTablePlacement::Unplaced { page: self.page };
        // At most one continuation page per measured band is needed after
        // the document and all earlier table fragments have ended.
        let last_existing = obstacles
            .keys()
            .next_back()
            .copied()
            .unwrap_or(self.page)
            .max(self.pages.len() - 1);
        let end = last_existing
            .checked_add(bands)
            .ok_or_else(|| invalid("floating table page index overflow"))?;
        let mut frames = (self.page..=end)
            .map(|page_index| {
                let (page, body, column) = self.geometry(page_index)?;
                let horizontal_reference = match table.position.horizontal.relative_from.as_str() {
                    "column" => column,
                    "margin" => body,
                    "page" => page,
                    _ => return Err(invalid("unsupported floating table horizontal reference")),
                };
                Ok(FloatingTableFrame {
                    available: body,
                    horizontal_reference,
                    odd_page: page_index.is_multiple_of(2),
                })
            })
            .collect::<Result<Vec<_>, WpsError>>()?;
        loop {
            let Some(mut fragments) =
                table
                    .position
                    .try_paginate(table.width, table.rows, &frames, vertical)?
            else {
                return Ok(unplaced);
            };
            let mut collided = false;
            for fragment in &mut fragments {
                let frame = &mut frames[fragment.page].available;
                fragment.page += self.page;
                for row in &mut fragment.rows {
                    row.page = fragment.page;
                }
                let object = fragment.wrap.object;
                let Some(fixed) = obstacles.get(&fragment.page) else {
                    continue;
                };
                for &(rect, allows_overlap) in fixed {
                    if !(allows_overlap && fragment.allow_overlap)
                        && rect.left < object.right
                        && object.left < rect.right
                        && rect.top < object.bottom
                        && object.top < rect.bottom
                    {
                        frame.top = frame.top.max(rect.bottom.min(frame.bottom));
                        collided = true;
                    }
                }
            }
            if !collided {
                return Ok(FloatingTablePlacement::Placed(fragments));
            }
        }
    }

    fn geometry(&self, page_index: usize) -> Result<(EmuRect, EmuRect, EmuRect), WpsError> {
        let planned = &self.pages[page_index.min(self.pages.len() - 1)];
        if planned.width <= 0 || planned.height <= 0 {
            return Err(invalid("invalid physical page for floating table reflow"));
        }
        let section = if page_index == self.page {
            self.section
        } else {
            planned.section
        };
        let setup = self
            .sections
            .get(section)
            .ok_or_else(|| invalid("invalid floating table section"))?;
        let odd = page_index.is_multiple_of(2);
        let page = EmuRect {
            left: 0,
            top: 0,
            right: planned.width,
            bottom: planned.height,
        };
        let body = setup.body_rectangle(odd)?;
        let columns = setup.column_rectangles(odd)?;
        Ok((page, body, columns[self.column.min(columns.len() - 1)]))
    }
}
