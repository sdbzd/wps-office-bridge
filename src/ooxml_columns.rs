//! Edits in the logical WordprocessingML table grid.

use std::ops::Range;

use roxmltree::{Document, Node};

use crate::format::xml_text;
use crate::ooxml::encode_xml;
use crate::ooxml_table::{OoxmlRow, contained, invalid, parse_tables};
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
    /// Fails for invalid widths, an implicit or ambiguous grid, a legacy
    /// horizontal merge crossing the edit, or malformed XML.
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
    /// implicit grid, an intersecting legacy merge, or malformed XML.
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
    /// Either the origin or a vertical continuation may be selected. Each
    /// source row retains its original content in its leftmost restored cell.
    /// Additional cells are blank and inherit the table's formatting.
    ///
    /// # Errors
    ///
    /// Fails for an invalid address, a legacy horizontal merge, a non-direct
    /// cell, or malformed XML.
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
            if anchor.column_span != anchor.columns.end - anchor.columns.start {
                return Err(unsupported(
                    "split requires a gridSpan merge, rather than legacy hMerge",
                ));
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
                let mut xml =
                    cell_geometry(table, node, 1, table.width(anchor.columns.start), true)?;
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
            let Some(grid) = child(table.node, table.ns, "tblGrid") else {
                return Err(unsupported("column edits require an explicit table grid"));
            };
            let grid_cols: Vec<_> = grid
                .children()
                .filter(|n| n.has_tag_name((table.ns, "gridCol")))
                .collect();
            if grid_cols.len() != cols as usize {
                return Err(unsupported(
                    "column edits require grid columns to cover all rows",
                ));
            }
            let final_cols = change.validate(cols)?;
            if final_cols == cols {
                return Ok(());
            }
            let markup = Markup::new(grid, table.ns);
            match &change {
                Change::Insert { boundary, widths } => {
                    let at = match grid_cols.get(*boundary as usize) {
                        Some(node) => node.range().start,
                        None => grid_cols
                            .last()
                            .map(|node| node.range().end)
                            .ok_or_else(|| unsupported("empty table grid"))?,
                    };
                    let xml = widths
                        .iter()
                        .map(|w| markup.empty("gridCol", &[("w", &w.to_string())]))
                        .collect();
                    edits.push((at..at, xml));
                }
                Change::Delete { columns } => {
                    edits.extend(
                        grid_cols[columns.start as usize..columns.end as usize]
                            .iter()
                            .map(|node| (node.range(), String::new())),
                    );
                }
            }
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
        let rows = contained(node, ns, "tr").map(|(_, row)| row).collect();
        Ok(Self {
            source,
            node,
            ns,
            rows,
            layout,
        })
    }

    fn width(&self, col: u32) -> Option<u32> {
        self.layout.grid_widths.get(col as usize).copied().flatten()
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
    for (cell, node) in row.cells.iter().zip(&cells) {
        if child(*node, ns, "tcPr").is_some_and(|pr| child(pr, ns, "hMerge").is_some())
            && change.crosses_legacy(cell.columns.start..cell.columns.start + cell.column_span)
        {
            return Err(unsupported(
                "column edit intersects a legacy horizontal merge",
            ));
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
                    cell_geometry(table, *node, span, width, false)?,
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
                widths.iter().map(|&w| markup.blank_cell(Some(w))).collect(),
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
            for (cell, node) in row.cells.iter().zip(&cells) {
                let gone = overlap(&cell.columns, columns);
                if gone == 0 {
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
                        cell_geometry(table, *node, span, width, false)?,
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

fn table_width(
    table: &TableView<'_, '_>,
    change: &Change<'_>,
    edits: &mut Vec<Edit>,
) -> Result<(), WpsError> {
    let Some(node) = child(table.node, table.ns, "tblPr")
        .and_then(|pr| child(pr, table.ns, "tblW"))
        .filter(|width| width.attribute((table.ns, "type")) == Some("dxa"))
    else {
        return Ok(());
    };
    let total = table.width_sum(0..table.layout.column_count)?;
    let old = node
        .attribute((table.ns, "w"))
        .and_then(|width| width.parse::<u32>().ok());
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
        let markup = Markup::new(node, table.ns);
        edits.push((
            node.range(),
            numeric_element(table, node, &markup, "tblW", "w", new)?,
        ));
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
            && existing.attribute((table.ns, "type")) == Some("dxa")
        {
            let markup = Markup::new(existing, table.ns);
            edits.push((
                existing.range(),
                numeric_element(table, existing, &markup, width_tag, "w", width)?,
            ));
        }
    }
    Ok(())
}

fn cell_geometry(
    table: &TableView<'_, '_>,
    cell: Node<'_, '_>,
    span: u32,
    width: Option<u32>,
    split: bool,
) -> Result<String, WpsError> {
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
                Some(node) if node.attribute((ns, "type")) == Some("dxa") || split => {
                    let markup = Markup::new(node, ns);
                    let xml = if node.attribute((ns, "type")) == Some("dxa") {
                        numeric_element(table, node, &markup, "tcW", "w", width)?
                    } else {
                        markup.width(width)
                    };
                    edits.push((relative(node.range()), xml));
                }
                None => before.push_str(&markup.width(width)),
                _ => {}
            }
        } else if split && let Some(node) = w {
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
