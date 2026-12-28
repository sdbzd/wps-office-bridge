//! Edits in the logical WordprocessingML table grid.

use std::{collections::BTreeMap, ops::Range};

use roxmltree::{Document, Node};

use crate::format::xml_text;
use crate::ooxml::encode_xml;
use crate::ooxml_table::{OoxmlRow, contained, grid_twips, invalid, parse_tables};
use crate::word_xml::{WORD_NAMESPACES, child};
use crate::{OoxmlTable, OoxmlWriter, TableCellAddress, WpsError};

type Edit = (Range<usize>, String);

impl OoxmlWriter<'_> {
    /// Insert blank columns before the given grid boundary, with widths in twips.
    ///
    /// A boundary inside an existing spanning cell extends that cell. The
    /// same operation is applied to each row of a vertical merge.
    ///
    /// # Errors
    ///
    /// Missing grid columns are materialized with unspecified widths.
    ///
    /// Fails for invalid widths, ambiguous row positions, combined legacy
    /// horizontal and vertical merges, or malformed XML.
    pub fn insert_table_columns(
        &mut self,
        part: &str,
        table: usize,
        boundary: u32,
        widths: &[u32],
    ) -> Result<(), WpsError> {
        self.edit_grid(part, table, Change::Insert { boundary, widths })
    }

    /// Delete logical grid columns, removing cells covered in their entirety.
    ///
    /// Surviving spanning cells are shortened and retain their content. A
    /// deletion can close a vertical merge only by deleting its entire width.
    ///
    /// # Errors
    ///
    /// Fails for an out-of-range selection, an edit that empties a row, an
    /// ambiguous row grid, a combined legacy horizontal and vertical merge,
    /// or malformed XML.
    pub fn delete_table_columns(
        &mut self,
        part: &str,
        table: usize,
        columns: Range<u32>,
    ) -> Result<(), WpsError> {
        self.edit_grid(part, table, Change::Delete { columns })
    }

    /// Restore separate cells in the grid coordinates occupied by a merged cell.
    ///
    /// Select an origin or continuation. For gridSpan and vertical merges,
    /// each source row keeps its content in its leftmost restored cell.
    /// In a legacy horizontal merge, original source cells keep their own
    /// content and formatting. Any additional cells are blank.
    ///
    /// # Errors
    ///
    /// Fails for an invalid address, a combination of legacy horizontal and
    /// vertical merges, a wrapped cell, or malformed XML.
    pub fn split_table_cell(&mut self, part: &str, cell: TableCellAddress) -> Result<(), WpsError> {
        self.edit_table_xml(part, cell.table, |table, edits| {
            let current = table
                .layout
                .rows
                .get(cell.row)
                .and_then(|r| r.cells.get(cell.cell))
                .ok_or_else(|| invalid("cell index outside the table"))?;
            let origin = current.merged_into.unwrap_or(cell);
            let anchor = &table.layout.rows[origin.row].cells[origin.cell];
            if anchor.column_span != anchor.columns.end - anchor.columns.start
                || horizontal_mark(
                    contained(table.rows[origin.row], table.ns, "tc")
                        .nth(origin.cell)
                        .map(|(_, node)| node)
                        .ok_or_else(|| invalid("missing source merge origin"))?,
                    table.ns,
                )
                .is_some()
            {
                return split_legacy_horizontal(table, origin, edits);
            }
            for row in origin.row..origin.row + anchor.row_span {
                let layout = &table.layout.rows[row];
                let idx = layout
                    .cells
                    .iter()
                    .position(|c| c.columns == anchor.columns)
                    .ok_or_else(|| invalid("merged cell has inconsistent grid coordinates"))?;
                let row_node = table.rows[row];
                let node = contained(row_node, table.ns, "tc")
                    .nth(idx)
                    .map(|(_, node)| node)
                    .ok_or_else(|| invalid("missing source cell"))?;
                let entry = &layout.cells[idx];
                if node.parent() != Some(row_node)
                    || child(node, table.ns, "tcPr")
                        .is_some_and(|pr| child(pr, table.ns, "hMerge").is_some())
                    || (row != origin.row && entry.merged_into != Some(origin))
                {
                    return Err(unsupported(
                        "split requires direct gridSpan and vMerge cells",
                    ));
                }
                if anchor.column_span == 1
                    && anchor.row_span == 1
                    && child(node, table.ns, "tcPr")
                        .is_none_or(|pr| child(pr, table.ns, "vMerge").is_none())
                {
                    return Ok(());
                }
                let mut xml = cell_geometry(
                    table,
                    node,
                    1,
                    table.width(anchor.columns.start),
                    Geometry::Split,
                )?;
                let markup = Markup::new(row_node, table.ns);
                for column in anchor.columns.start + 1..anchor.columns.end {
                    xml.push_str(&markup.blank_cell(table.width(column)));
                }
                edits.push((node.range(), xml));
            }
            Ok(())
        })
    }

    fn edit_grid(&mut self, part: &str, index: usize, change: Change<'_>) -> Result<(), WpsError> {
        self.edit_table_xml(part, index, |table, edits| {
            let cols = table.layout.column_count;
            let final_cols = change.validate(cols)?;
            if final_cols == cols {
                return Ok(());
            }
            edit_grid_markup(table, &change, edits)?;
            for (row, node) in table.layout.rows.iter().zip(&table.rows) {
                edit_row(table, row, *node, &change, edits)?;
            }
            table_width(table, &change, edits)
        })
    }

    fn edit_table_xml(
        &mut self,
        part: &str,
        index: usize,
        operation: impl FnOnce(&TableView<'_, '_>, &mut Vec<Edit>) -> Result<(), WpsError>,
    ) -> Result<(), WpsError> {
        let original = self.read_part(part)?;
        let xml = xml_text(&original)?;
        let doc = Document::parse(&xml).map_err(|e| invalid(e.to_string()))?;
        let table = TableView::new(&doc, &xml, index)?;
        let mut edits = Vec::new();
        operation(&table, &mut edits)?;
        if edits.is_empty() {
            return Ok(());
        }
        let updated = patch(&xml, edits)?;
        let reparsed = Document::parse(&updated).map_err(|e| invalid(e.to_string()))?;
        parse_tables(&reparsed)?;
        self.replace_part(part, encode_xml(&original, updated))
    }
}

struct TableView<'a, 'i> {
    source: &'i str,
    node: Node<'a, 'i>,
    ns: &'a str,
    rows: Vec<Node<'a, 'i>>,
    layout: OoxmlTable,
    inferred_widths: BTreeMap<u32, Option<u32>>,
}

impl<'a, 'i> TableView<'a, 'i> {
    fn new(doc: &'a Document<'i>, source: &'i str, index: usize) -> Result<Self, WpsError> {
        let ns = doc
            .root_element()
            .tag_name()
            .namespace()
            .filter(|ns| WORD_NAMESPACES.contains(ns))
            .ok_or_else(|| invalid("expected a WordprocessingML story"))?;
        let node = doc
            .descendants()
            .filter(|n| n.has_tag_name((ns, "tbl")))
            .nth(index)
            .ok_or_else(|| invalid("table index outside the story"))?;
        let layout = parse_tables(doc)?
            .tables
            .into_iter()
            .nth(index)
            .ok_or_else(|| invalid("missing table geometry"))?;
        let rows: Vec<_> = contained(node, ns, "tr").map(|(_, row)| row).collect();
        let mut inferred_widths = BTreeMap::new();
        for (row, &node) in layout.rows.iter().zip(&rows) {
            for (cell, (_, element)) in row.cells.iter().zip(contained(node, ns, "tc")) {
                let col = cell.columns.start;
                if cell.columns.end - col != 1
                    || layout
                        .grid_widths
                        .get(col as usize)
                        .is_some_and(Option::is_some)
                {
                    continue;
                }
                let width = child(element, ns, "tcPr")
                    .and_then(|pr| child(pr, ns, "tcW"))
                    .and_then(|node| dxa_width(node, ns))
                    .filter(|&width| width > 0);
                if let Some(width) = width {
                    inferred_widths
                        .entry(col)
                        .and_modify(|known| {
                            if *known != Some(width) {
                                *known = None;
                            }
                        })
                        .or_insert(Some(width));
                }
            }
        }
        Ok(Self {
            source,
            node,
            ns,
            rows,
            layout,
            inferred_widths,
        })
    }

    fn width(&self, col: u32) -> Option<u32> {
        self.layout
            .grid_widths
            .get(col as usize)
            .copied()
            .flatten()
            .or_else(|| self.inferred_widths.get(&col).copied().flatten())
    }

    fn width_sum(&self, columns: Range<u32>) -> Result<Option<u32>, WpsError> {
        sum_widths(columns.map(|col| self.width(col)))
    }
}

enum Change<'a> {
    Insert { boundary: u32, widths: &'a [u32] },
    Delete { columns: Range<u32> },
}

impl Change<'_> {
    fn validate(&self, count: u32) -> Result<u32, WpsError> {
        match self {
            Self::Insert { boundary, widths } => {
                if *boundary > count || widths.contains(&0) {
                    return Err(invalid("invalid insertion boundary or zero width"));
                }
                count
                    .checked_add(
                        u32::try_from(widths.len()).map_err(|_| invalid("too many columns"))?,
                    )
                    .ok_or_else(|| invalid("table column count overflow"))
            }
            Self::Delete { columns } => {
                if columns.start > columns.end || columns.end > count {
                    return Err(invalid("invalid deletion range"));
                }
                let final_count = count - (columns.end - columns.start);
                if final_count == 0 {
                    return Err(unsupported(
                        "deleting every grid column would empty the table",
                    ));
                }
                Ok(final_count)
            }
        }
    }

    fn crosses_legacy(&self, span: Range<u32>) -> bool {
        match self {
            Self::Insert { boundary, .. } => span.start < *boundary && *boundary < span.end,
            Self::Delete { columns } => overlap(&span, columns) != 0,
        }
    }
}

fn edit_grid_markup(
    table: &TableView<'_, '_>,
    change: &Change<'_>,
    edits: &mut Vec<Edit>,
) -> Result<(), WpsError> {
    let grid = child(table.node, table.ns, "tblGrid");
    let grid_cols: Vec<_> = grid
        .into_iter()
        .flat_map(|grid| {
            grid.children()
                .filter(|node| node.has_tag_name((table.ns, "gridCol")))
        })
        .collect();
    let existing = grid_cols.len() as u32;
    let count = table.layout.column_count;
    let markup = Markup::new(grid.unwrap_or(table.node), table.ns);
    if count - existing > u16::MAX.into() {
        return Err(unsupported("too many implicit grid columns to materialize"));
    }
    let (position, added) = match change {
        Change::Insert { boundary, widths } => {
            let added = widths
                .iter()
                .map(|w| markup.empty("gridCol", &[("w", &w.to_string())]))
                .collect::<String>();
            (*boundary, added)
        }
        Change::Delete { columns } => {
            let end = columns.end.min(existing);
            for node in &grid_cols[columns.start.min(end) as usize..end as usize] {
                edits.push((node.range(), String::new()));
            }
            (existing, String::new())
        }
    };
    let inferred = |range: Range<u32>| {
        range
            .filter(|col| !matches!(change, Change::Delete { columns } if columns.contains(col)))
            .map(|col| match table.width(col) {
                Some(width) => markup.empty("gridCol", &[("w", &width.to_string())]),
                None => markup.empty("gridCol", &[]),
            })
            .collect::<String>()
    };
    let xml = if position < existing {
        let at = grid_cols[position as usize].range().start;
        edits.push((at..at, added));
        inferred(existing..count)
    } else {
        format!(
            "{}{added}{}",
            inferred(existing..position),
            inferred(position..count)
        )
    };
    if xml.is_empty() {
        return Ok(());
    }
    if let Some(last) = grid_cols.last() {
        let at = last.range().end;
        edits.push((at..at, xml));
    } else if let Some(grid) = grid {
        let raw = &table.source[grid.range()];
        if raw.ends_with("/>") {
            let tag_end = raw[1..]
                .find(|ch: char| ch.is_whitespace() || ch == '/')
                .ok_or_else(|| invalid("malformed table grid"))?
                + 1;
            let end = grid.range().end;
            edits.push((end - 2..end, format!(">{xml}</{}>", &raw[1..tag_end])));
        } else {
            let at = grid.range().start
                + raw
                    .rfind("</")
                    .ok_or_else(|| invalid("missing table grid close tag"))?;
            let at = child(grid, table.ns, "tblGridChange").map_or(at, |node| node.range().start);
            edits.push((at..at, xml));
        }
    } else {
        let at = child(table.node, table.ns, "tblPr")
            .map(|node| node.range().end)
            .or_else(|| table.node.first_child().map(|node| node.range().start))
            .ok_or_else(|| invalid("missing table grid insertion point"))?;
        edits.push((at..at, markup.wrap("tblGrid", &xml)));
    }
    Ok(())
}

fn horizontal_mark<'a, 'i>(cell: Node<'a, 'i>, ns: &str) -> Option<Node<'a, 'i>> {
    child(cell, ns, "tcPr").and_then(|pr| child(pr, ns, "hMerge"))
}

fn legacy_groups(cells: &[Node<'_, '_>], ns: &str) -> Vec<Range<usize>> {
    let mut groups = Vec::<Range<usize>>::new();
    for (index, &cell) in cells.iter().enumerate() {
        if let Some(mark) = horizontal_mark(cell, ns) {
            if mark.attribute((ns, "val")) == Some("restart") {
                groups.push(index..index + 1);
            } else if let Some(group) = groups.last_mut().filter(|group| group.end == index) {
                group.end += 1;
            }
        }
    }
    groups
}

fn ensure_horizontal_only(cells: &[Node<'_, '_>], ns: &str) -> Result<(), WpsError> {
    if cells.iter().any(|node| {
        child(*node, ns, "tcPr")
            .and_then(|pr| child(pr, ns, "vMerge"))
            .is_some()
    }) {
        Err(unsupported(
            "editing combined legacy horizontal and vertical merges is unsupported",
        ))
    } else {
        Ok(())
    }
}

fn split_legacy_horizontal(
    table: &TableView<'_, '_>,
    origin: TableCellAddress,
    edits: &mut Vec<Edit>,
) -> Result<(), WpsError> {
    let row = table.rows[origin.row];
    let cells: Vec<_> = contained(row, table.ns, "tc")
        .map(|(_, node)| node)
        .collect();
    let group = legacy_groups(&cells, table.ns)
        .into_iter()
        .find(|group| group.start == origin.cell)
        .ok_or_else(|| invalid("missing legacy merge origin"))?;
    ensure_horizontal_only(&cells[group.clone()], table.ns)?;
    let markup = Markup::new(row, table.ns);
    for index in group {
        let node = cells[index];
        if node.parent() != Some(row) {
            return Err(unsupported(
                "splitting a wrapped cell requires editing its wrapper",
            ));
        }
        let columns = &table.layout.rows[origin.row].cells[index].columns;
        if columns.end - columns.start == 1 {
            if let Some(mark) = horizontal_mark(node, table.ns) {
                edits.push((mark.range(), String::new()));
            }
            continue;
        }
        let mut xml = cell_geometry(table, node, 1, table.width(columns.start), Geometry::Split)?;
        for col in columns.start + 1..columns.end {
            xml.push_str(&markup.blank_cell(table.width(col)));
        }
        edits.push((node.range(), xml));
    }
    Ok(())
}

fn edit_row(
    table: &TableView<'_, '_>,
    row: &OoxmlRow,
    node: Node<'_, '_>,
    change: &Change<'_>,
    edits: &mut Vec<Edit>,
) -> Result<(), WpsError> {
    let cells: Vec<_> = contained(node, table.ns, "tc")
        .map(|(_, cell)| cell)
        .collect();
    let Some(last) = row.cells.last() else {
        return Err(unsupported("column edits require rows with cells"));
    };
    let end = last.columns.end;
    let cols = table.layout.column_count;
    if end.checked_add(row.grid_after) != Some(cols)
        || node.parent() != Some(table.node)
        || cells.iter().any(|cell| cell.parent() != Some(node))
    {
        return Err(unsupported(
            "column edits require direct rows whose grid positions are explicit",
        ));
    }
    let ns = table.ns;
    let mut promoted = Vec::new();
    let mut inside_legacy_merge = false;
    for group in legacy_groups(&cells, ns) {
        let first = &row.cells[group.start].columns;
        let last = &row.cells[group.end - 1].columns;
        if !change.crosses_legacy(first.start..last.end) {
            continue;
        }
        ensure_horizontal_only(&cells[group.clone()], ns)?;
        match change {
            Change::Insert { .. } => inside_legacy_merge = true,
            Change::Delete { columns } if overlap(first, columns) == first.end - first.start => {
                if let Some(index) = group.skip(1).find(|&index| {
                    let cols = &row.cells[index].columns;
                    overlap(cols, columns) < cols.end - cols.start
                }) {
                    promoted.push(index);
                }
            }
            Change::Delete { .. } => {}
        }
    }

    match change {
        Change::Insert { boundary, widths } => {
            let pos = *boundary;
            let count = u32::try_from(widths.len()).map_err(|_| invalid("too many columns"))?;
            if pos < row.grid_before || pos > end {
                let (tag, w, range) = if pos < row.grid_before {
                    ("gridBefore", "wBefore", 0..row.grid_before)
                } else {
                    ("gridAfter", "wAfter", end..cols)
                };
                let value = range.end - range.start + count;
                let width = sum_widths(
                    range
                        .map(|c| table.width(c))
                        .chain(widths.iter().copied().map(Some)),
                )?;
                return edit_omission(table, node, tag, w, value, width, edits);
            }
            if let Some((cell, node)) = row
                .cells
                .iter()
                .zip(&cells)
                .find(|(cell, _)| cell.columns.start < pos && pos < cell.columns.end)
            {
                let span = cell.columns.end - cell.columns.start + count;
                let width = sum_widths(
                    cell.columns
                        .clone()
                        .map(|c| table.width(c))
                        .chain(widths.iter().copied().map(Some)),
                )?;
                edits.push((
                    node.range(),
                    cell_geometry(table, *node, span, width, Geometry::Resize)?,
                ));
                return Ok(());
            }
            let at = row
                .cells
                .iter()
                .position(|cell| cell.columns.start == pos)
                .map_or_else(
                    || cells.last().map(|n| n.range().end),
                    |index| Some(cells[index].range().start),
                )
                .ok_or_else(|| invalid("missing insertion position"))?;
            let markup = Markup::new(node, ns);
            edits.push((
                at..at,
                widths
                    .iter()
                    .map(|&w| {
                        if inside_legacy_merge {
                            let pr = format!("{}{}", markup.width(w), markup.empty("hMerge", &[]));
                            let body =
                                format!("{}{}", markup.wrap("tcPr", &pr), markup.empty("p", &[]));
                            markup.wrap("tc", &body)
                        } else {
                            markup.blank_cell(Some(w))
                        }
                    })
                    .collect(),
            ));
        }
        Change::Delete { columns } => {
            for (tag, w, range) in [
                ("gridBefore", "wBefore", 0..row.grid_before),
                ("gridAfter", "wAfter", end..cols),
            ] {
                let gone = overlap(&range, columns);
                if gone > 0 {
                    let width = sum_widths(
                        range
                            .clone()
                            .filter(|c| !columns.contains(c))
                            .map(|c| table.width(c)),
                    )?;
                    let value = range.end - range.start - gone;
                    edit_omission(table, node, tag, w, value, width, edits)?;
                }
            }
            let mut left = cells.len();
            for (index, (cell, node)) in row.cells.iter().zip(&cells).enumerate() {
                let gone = overlap(&cell.columns, columns);
                let promote = promoted.contains(&index);
                if gone == 0 {
                    if promote {
                        let mark = horizontal_mark(*node, ns)
                            .ok_or_else(|| invalid("missing legacy merge marker"))?;
                        edits.push((mark.range(), legacy_restart(table, mark)?));
                    }
                    continue;
                }
                let span = cell.columns.end - cell.columns.start - gone;
                if span == 0 {
                    edits.push((node.range(), String::new()));
                    left -= 1;
                } else {
                    let width = sum_widths(
                        cell.columns
                            .clone()
                            .filter(|c| !columns.contains(c))
                            .map(|c| table.width(c)),
                    )?;
                    edits.push((
                        node.range(),
                        cell_geometry(
                            table,
                            *node,
                            span,
                            width,
                            if promote {
                                Geometry::Promote
                            } else {
                                Geometry::Resize
                            },
                        )?,
                    ));
                }
            }
            if left == 0 {
                return Err(unsupported(
                    "deleting these columns would leave a row without cells",
                ));
            }
        }
    }
    Ok(())
}

// ECMA-376 Part 1 §17.4.87 defaults type to dxa and w to zero.
// A literal measurement/percent disambiguates contradictory units;
// legacy OOXML integer pct values are still percentage preferences.
// ST_TblWidth auto/nil determine presence/absence, not absolute width.
// Unknown/malformed values are not promoted to real measurements.
#[derive(Clone, Copy, PartialEq, Eq)]
enum WidthKind {
    Absolute(u32),
    Percentage,
    Auto,
    Nil,
    Invalid,
}

fn nonnegative_decimal(raw: &str) -> bool {
    let mut parts = raw.split('.');
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    parts.next().is_some_and(digits)
        && parts.next().is_none_or(digits)
        && parts.next().is_none()
}

fn width_kind(node: Node<'_, '_>, ns: &str) -> WidthKind {
    let kind = node.attribute((ns, "type")).unwrap_or("dxa");
    if !matches!(kind, "dxa" | "pct" | "auto" | "nil") {
        return WidthKind::Invalid;
    }
    let raw = node.attribute((ns, "w")).unwrap_or("0").trim();
    let literal_percent = raw.strip_suffix('%').is_some_and(nonnegative_decimal);
    let unit_measure = ["mm", "cm", "in", "pt", "pc", "pi"]
        .into_iter()
        .any(|unit| raw.strip_suffix(unit).is_some_and(nonnegative_decimal));
    let integer_digits = raw.strip_prefix('+').unwrap_or(raw);
    let integer = (!integer_digits.is_empty() && integer_digits.bytes().all(|b| b.is_ascii_digit()))
        .then(|| raw.parse::<u32>().ok()).flatten();
    let measure = unit_measure.then(|| grid_twips(raw).ok()).flatten();
    // Even ignored auto/nil numeric values must be syntactically valid;
    // malformed attributes are preserved rather than silently repaired.
    if !literal_percent && measure.is_none() && integer.is_none() {
        return WidthKind::Invalid;
    }
    match kind {
        // §17.18.90: auto is layout-determined; nil means no width
        // regardless of the supplied measurement. Both remain distinct.
        "auto" => WidthKind::Auto,
        "nil" => WidthKind::Nil,
        // A literal % or physical unit is stronger evidence than a
        // conflicting dxa/pct attribute, per §17.4.87.
        _ if literal_percent => WidthKind::Percentage,
        _ if measure.is_some() => measure.map_or(WidthKind::Invalid, WidthKind::Absolute),
        "pct" if integer.is_some() => WidthKind::Percentage,
        "dxa" => integer.map_or(WidthKind::Invalid, WidthKind::Absolute),
        _ => WidthKind::Invalid,
    }
}

fn dxa_width(node: Node<'_, '_>, ns: &str) -> Option<u32> {
    match width_kind(node, ns) {
        WidthKind::Absolute(width) => Some(width),
        _ => None,
    }
}

// The Strict CT_TblWidth.w union accepts percent literals or physical
// units, not the Transitional bare-twip integer. Unlike gridCol.w,
// an edited Strict preferred width must keep a unit suffix. One twip
// is exactly 0.05pt: use integer quotient/remainder, never float rounding.
fn absolute_width_value(ns: &str, width: u32) -> String {
    const STRICT_WORD: &str = "http://purl.oclc.org/ooxml/wordprocessingml/main";
    if ns != STRICT_WORD {
        return width.to_string();
    }
    let whole = width / 20;
    let hundredths = (width % 20) * 5;
    match hundredths {
        0 => format!("{whole}pt"),
        n if n % 10 == 0 => format!("{whole}.{}pt", n / 10),
        n => format!("{whole}.{n:02}pt"),
    }
}

#[cfg(test)]
#[test]
fn strict_width_value_never_loses_a_twip_or_changes_transitional_lexical_units() {
    let strict="http://purl.oclc.org/ooxml/wordprocessingml/main";
    let transitional="http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    for (width,expected) in [(0,"0pt"),(1,"0.05pt"),(2,"0.1pt"),(19,"0.95pt"),(20,"1pt"),
        (350,"17.5pt"),(351,"17.55pt"),(360,"18pt"),(u32::MAX,"214748364.75pt")] {
        assert_eq!(absolute_width_value(strict,width),expected);
        assert_eq!(grid_twips(expected).ok(),Some(width));
        assert_eq!(absolute_width_value(transitional,width),width.to_string());
    }
}

// Rewriting a physical measurement to integer twips must also normalize an
// explicitly contradictory pct/auto/nil type; retaining it would silently
// turn the new integer into a different unit. Preserve the original opening
// tag, namespaces and all unrelated/extension attributes.
fn absolute_width_element(
    table: &TableView<'_, '_>,
    node: Node<'_, '_>,
    width: u32,
) -> Result<String, WpsError> {
    let markup = Markup::new(node, table.ns);
    let source = &table.source[node.range()];
    let start = node.range().start;
    let value = absolute_width_value(table.ns, width);
    let mut edits = Vec::new();
    if let Some(attribute) = node.attribute_node((table.ns, "w")) {
        let range = attribute.range_value();
        edits.push((range.start - start..range.end - start, value.clone()));
    } else {
        let at = source[1..].find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
            .ok_or_else(|| invalid("malformed width element"))? + 1;
        edits.push((at..at, format!(r#"{} {}:w="{value}""#, markup.binding, markup.prefix)));
    }
    if let Some(attribute) = node.attribute_node((table.ns, "type"))
        && attribute.value() != "dxa"
    {
        let range = attribute.range_value();
        edits.push((range.start - start..range.end - start, "dxa".into()));
    }
    patch(source, edits)
}

fn table_width(
    table: &TableView<'_, '_>,
    change: &Change<'_>,
    edits: &mut Vec<Edit>,
) -> Result<(), WpsError> {
    let Some(node) = child(table.node, table.ns, "tblPr")
        .and_then(|pr| child(pr, table.ns, "tblW"))
        .filter(|width| dxa_width(*width, table.ns).is_some())
    else {
        return Ok(());
    };
    let total = table.width_sum(0..table.layout.column_count)?;
    let old = dxa_width(node, table.ns);
    if total.is_none() || old != total {
        return Ok(());
    }
    let new = match change {
        Change::Insert { widths, .. } => {
            sum_widths(total.into_iter().chain(widths.iter().copied()).map(Some))?
        }
        Change::Delete { columns } => sum_widths(
            (0..table.layout.column_count)
                .filter(|c| !columns.contains(c))
                .map(|c| table.width(c)),
        )?,
    };
    if let Some(new) = new {
        edits.push((node.range(), absolute_width_element(table, node, new)?));
    }
    Ok(())
}

fn edit_omission(
    table: &TableView<'_, '_>,
    row: Node<'_, '_>,
    tag: &str,
    width_tag: &str,
    value: u32,
    width: Option<u32>,
    edits: &mut Vec<Edit>,
) -> Result<(), WpsError> {
    let pr = child(row, table.ns, "trPr").ok_or_else(|| invalid("missing row properties"))?;
    let node = child(pr, table.ns, tag).ok_or_else(|| invalid("missing omitted grid count"))?;
    let markup = Markup::new(node, table.ns);
    edits.push((
        node.range(),
        numeric_element(table, node, &markup, tag, "val", value)?,
    ));
    if let Some(existing) = child(pr, table.ns, width_tag) {
        if value == 0 {
            edits.push((existing.range(), String::new()));
        } else if let Some(width) = width
            && dxa_width(existing, table.ns).is_some()
        {
            edits.push((existing.range(), absolute_width_element(table, existing, width)?));
        }
    }
    Ok(())
}

#[derive(PartialEq, Eq)]
enum Geometry {
    Resize,
    Split,
    Promote,
}

fn legacy_restart(table: &TableView<'_, '_>, mark: Node<'_, '_>) -> Result<String, WpsError> {
    let start = mark.range().start;
    let mut xml = table.source[mark.range()].to_owned();
    if let Some(attr) = mark.attribute_node((table.ns, "val")) {
        let range = attr.range_value();
        xml.replace_range(range.start - start..range.end - start, "restart");
    } else {
        let at = xml[1..]
            .find(|c: char| c.is_whitespace() || c == '/' || c == '>')
            .ok_or_else(|| invalid("malformed legacy merge marker"))?
            + 1;
        let markup = Markup::new(mark, table.ns);
        xml.insert_str(
            at,
            &format!("{} {}:val=\"restart\"", markup.binding, markup.prefix),
        );
    }
    Ok(xml)
}

fn cell_geometry(
    table: &TableView<'_, '_>,
    cell: Node<'_, '_>,
    span: u32,
    width: Option<u32>,
    geometry: Geometry,
) -> Result<String, WpsError> {
    let split = geometry == Geometry::Split;
    let ns = table.ns;
    let start = cell.range().start;
    let source = &table.source[cell.range()];
    let mut edits = Vec::new();
    let relative = |range: Range<usize>| range.start - start..range.end - start;
    if let Some(pr) = child(cell, ns, "tcPr") {
        let markup = Markup::new(pr, ns);
        let mut before = String::new();
        let w = child(pr, ns, "tcW");
        if let Some(width) = width {
            match w {
                Some(node) if dxa_width(node, ns).is_some() => {
                    edits.push((relative(node.range()), absolute_width_element(table, node, width)?));
                }
                Some(node) if split && matches!(width_kind(node, ns),
                    WidthKind::Percentage | WidthKind::Auto | WidthKind::Nil) => {
                    // Split materializes a known grid width in twips, even
                    // when the original preference was implicit percentage.
                    edits.push((relative(node.range()), absolute_width_element(table, node, width)?));
                }
                None => before.push_str(&markup.width(width)),
                _ => {}
            }
        } else if split && let Some(node) = w && width_kind(node,ns)!=WidthKind::Invalid {
            edits.push((relative(node.range()), String::new()));
        }
        let existing = child(pr, ns, "gridSpan");
        if let Some(node) = existing {
            let markup = Markup::new(node, ns);
            edits.push((
                relative(node.range()),
                numeric_element(table, node, &markup, "gridSpan", "val", span)?,
            ));
        } else if span > 1 {
            before.push_str(&markup.empty("gridSpan", &[("val", &span.to_string())]));
        }
        if !before.is_empty() {
            let raw = &table.source[pr.range()];
            if raw.ends_with("/>") {
                let token = raw[1..]
                    .find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
                    .ok_or_else(|| invalid("missing cell property tag"))?
                    + 1;
                let at = relative(pr.range()).end;
                edits.push((at - 2..at, format!(">{before}</{}>", &raw[1..token])));
            } else {
                let at = if let Some(previous) = w.or_else(|| child(pr, ns, "cnfStyle")) {
                    previous.range().end
                } else if let Some(first) = pr.first_child() {
                    first.range().start
                } else {
                    pr.range().start
                        + raw
                            .rfind("</")
                            .ok_or_else(|| invalid("missing cell property close tag"))?
                } - start;
                edits.push((at..at, before));
            }
        }
        if split && let Some(node) = child(pr, ns, "vMerge") {
            edits.push((relative(node.range()), String::new()));
        }
        if let Some(mark) = child(pr, ns, "hMerge") {
            if split {
                edits.push((relative(mark.range()), String::new()));
            } else if geometry == Geometry::Promote {
                edits.push((relative(mark.range()), legacy_restart(table, mark)?));
            }
        }
    } else if span > 1 || width.is_some() {
        let markup = Markup::new(cell, ns);
        let mut values = width.map_or_else(String::new, |n| markup.width(n));
        if span > 1 {
            values.push_str(&markup.empty("gridSpan", &[("val", &span.to_string())]));
        }
        let at = cell
            .first_child()
            .map(|n| n.range().start - start)
            .or_else(|| source.rfind("</"))
            .ok_or_else(|| invalid("self-closing cell"))?;
        edits.push((at..at, markup.wrap("tcPr", &values)));
    }
    patch(source, edits)
}

fn numeric_element(
    table: &TableView<'_, '_>,
    node: Node<'_, '_>,
    markup: &Markup<'_>,
    tag: &str,
    attr: &str,
    value: u32,
) -> Result<String, WpsError> {
    let mut xml = table.source[node.range()].to_owned();
    if let Some(attribute) = node.attribute_node((table.ns, attr)) {
        let at = attribute.range_value();
        xml.replace_range(
            at.start - node.range().start..at.end - node.range().start,
            &value.to_string(),
        );
        return Ok(xml);
    }
    // Insert into the original opening tag so extensions on the element survive.
    let at = xml[1..]
        .find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
        .ok_or_else(|| invalid(format!("malformed {tag} element")))?
        + 1;
    xml.insert_str(
        at,
        &format!("{} {}:{attr}=\"{value}\"", markup.binding, markup.prefix),
    );
    Ok(xml)
}

fn patch(source: &str, mut edits: Vec<Edit>) -> Result<String, WpsError> {
    edits.sort_by_key(|(r, _)| (std::cmp::Reverse(r.start), std::cmp::Reverse(r.end)));
    let mut updated = source.to_owned();
    let mut end = source.len();
    for (range, text) in edits {
        if range.end > end || source.get(range.clone()).is_none() {
            return Err(invalid("overlapping table XML edit"));
        }
        end = range.start;
        updated.replace_range(range, &text);
    }
    Ok(updated)
}

fn overlap(a: &Range<u32>, b: &Range<u32>) -> u32 {
    a.end.min(b.end).saturating_sub(a.start.max(b.start))
}

fn sum_widths(widths: impl Iterator<Item = Option<u32>>) -> Result<Option<u32>, WpsError> {
    let mut sum = 0u32;
    for width in widths {
        let Some(width) = width else { return Ok(None) };
        sum = sum
            .checked_add(width)
            .ok_or_else(|| invalid("table width overflow"))?;
    }
    Ok(Some(sum))
}

struct Markup<'a> {
    prefix: &'a str,
    binding: String,
}

impl<'a> Markup<'a> {
    fn new(node: Node<'a, '_>, ns: &str) -> Self {
        let prefix = node.lookup_prefix(ns).filter(|p| !p.is_empty());
        let fallback = ["wpsio", "wpsio1", "wpsio2"]
            .into_iter()
            .find(|name| node.lookup_namespace_uri(Some(name)).is_none())
            .unwrap_or("wpsio");
        Self {
            prefix: prefix.unwrap_or(fallback),
            binding: prefix
                .map_or_else(|| format!(" xmlns:{fallback}=\"{ns}\""), |_| String::new()),
        }
    }

    fn empty(&self, tag: &str, values: &[(&str, &str)]) -> String {
        let prefix = self.prefix;
        let mut xml = format!("<{prefix}:{tag}{}", self.binding);
        for &(attr, value) in values {
            xml.push_str(&format!(" {prefix}:{attr}=\"{value}\""));
        }
        xml.push_str("/>");
        xml
    }

    fn wrap(&self, tag: &str, body: &str) -> String {
        let prefix = self.prefix;
        format!("<{prefix}:{tag}{}>{body}</{prefix}:{tag}>", self.binding)
    }

    fn width(&self, twips: u32) -> String {
        self.empty("tcW", &[("w", &twips.to_string()), ("type", "dxa")])
    }

    fn blank_cell(&self, twips: Option<u32>) -> String {
        let mut body = twips.map_or_else(String::new, |n| self.wrap("tcPr", &self.width(n)));
        body.push_str(&self.empty("p", &[]));
        self.wrap("tc", &body)
    }
}

fn unsupported(reason: &str) -> WpsError {
    WpsError::Write(reason.into())
}
