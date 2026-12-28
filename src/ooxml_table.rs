//! Source-ordered tables and logical grid cells in a WordprocessingML story.

use std::{
    collections::{BTreeMap, HashMap},
    ops::Range,
};

use roxmltree::{Document, Node, NodeId};

use crate::float_layout::{AnchorOffset, AnchorPosition, WrapInsets};
use crate::page_layout::EMU_PER_TWIP;
use crate::table_layout::FloatingTablePosition;
use crate::word_xml::{WORD_NAMESPACES, child, value};
use crate::{OoxmlWriter, WpsError, WpsFormatError, format::xml_text};

/// A cell position using table, row and source-cell indices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TableCellAddress {
    pub table: usize,
    pub row: usize,
    pub cell: usize,
}

/// A stored WordprocessingML cell and its resolved merge position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OoxmlCell {
    /// Byte range in the decoded XML returned by the package reader.
    pub xml_range: Range<usize>,
    /// Grid columns occupied by this source cell.
    pub columns: Range<u32>,
    /// Logical grid span of the merge origin, including legacy horizontal merges.
    pub column_span: u32,
    /// Number of rows occupied by this merge origin, including the current row.
    pub row_span: usize,
    /// Origin when this source cell continues a merge.
    pub merged_into: Option<TableCellAddress>,
}

/// A stored row. Omitted grid units at its ends have no corresponding cells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OoxmlRow {
    pub xml_range: Range<usize>,
    pub grid_before: u32,
    pub grid_after: u32,
    pub cells: Vec<OoxmlCell>,
}

/// One table in story order. Nested tables point to their source parent cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OoxmlTable {
    pub xml_range: Range<usize>,
    pub parent: Option<TableCellAddress>,
    pub style: Option<String>,
    /// Declared grid widths, in twips. No value means the width is unspecified.
    pub grid_widths: Vec<Option<u32>>,
    /// Effective column count, including implicit columns from grid spans.
    pub column_count: u32,
    pub rows: Vec<OoxmlRow>,
}

/// An absolutely positioned table in a WordprocessingML story.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OoxmlFloatingTable {
    /// Matches the table's range returned by [`OoxmlWriter::read_tables`].
    pub xml_range: Range<usize>,
    pub position: FloatingTablePosition,
}

impl OoxmlWriter<'_> {
    /// Read direct floating-table positioning in story order.
    /// # Errors
    /// Returns an error for unreadable XML or invalid positioning distances.
    pub fn read_floating_tables(&self, part: &str) -> Result<Vec<OoxmlFloatingTable>, WpsError> {
        let bytes = self.read_part(part)?;
        let xml = xml_text(&bytes)?;
        let doc = Document::parse(&xml).map_err(|error| invalid(error.to_string()))?;
        let mut tables = Vec::new();
        for table in doc.descendants().filter(|node| {
            WORD_NAMESPACES
                .iter()
                .any(|ns| node.has_tag_name((*ns, "tbl")))
        }) {
            let ns = table.tag_name().namespace().unwrap_or_default();
            let Some(properties) = child(table, ns, "tblPr") else {
                continue;
            };
            let Some(anchor) = child(properties, ns, "tblpPr") else {
                continue;
            };
            if !anchor
                .attributes()
                .any(|attribute| attribute.namespace() == Some(ns))
                || table.ancestors().any(|node| {
                    node.tag_name().namespace() == Some(ns)
                        && matches!(
                            node.tag_name().name(),
                            "txbxContent" | "footnote" | "endnote" | "comment"
                        )
                })
            {
                continue;
            }
            let attr = |name| anchor.attribute((ns, name));
            let horizontal = match attr("horzAnchor").unwrap_or("text") {
                "text" => "column",
                other => other,
            };
            let vertical = match attr("vertAnchor").unwrap_or("margin") {
                "text" => "paragraph",
                other => other,
            };
            let [x, y, left, top, right, bottom] = [
                "tblpX",
                "tblpY",
                "leftFromText",
                "topFromText",
                "rightFromText",
                "bottomFromText",
            ]
            .map(|name| {
                attr(name)
                    .map(|value| {
                        value
                            .parse::<i32>()
                            .map(i64::from)
                            .map_err(|_| invalid(format!("invalid tblpPr {name}")))
                    })
                    .transpose()
            });
            let x = x?;
            let y = y?;
            let x_align = attr("tblpXSpec");
            let y_align = attr("tblpYSpec");
            if horizontal == "column"
                && vertical != "paragraph"
                && x == Some(0)
                && y == Some(0)
                && x_align.is_none()
                && y_align.is_none()
            {
                continue;
            }
            let axis =
                |relative_from: &str, stored: Option<i64>, align: Option<&str>| AnchorPosition {
                    relative_from: relative_from.to_owned(),
                    offset: align.filter(|value| *value != "inline").map_or_else(
                        || AnchorOffset::Emu(stored.map_or(0, |n| n - 1) * EMU_PER_TWIP),
                        |value| AnchorOffset::Align(value.to_owned()),
                    ),
                };
            tables.push(OoxmlFloatingTable {
                xml_range: table.range(),
                position: FloatingTablePosition {
                    horizontal: axis(horizontal, x, x_align),
                    vertical: axis(vertical, y, y_align),
                    distances: WrapInsets {
                        left: left?.unwrap_or(0) * EMU_PER_TWIP,
                        top: top?.unwrap_or(0) * EMU_PER_TWIP,
                        right: right?.unwrap_or(0) * EMU_PER_TWIP,
                        bottom: bottom?.unwrap_or(0) * EMU_PER_TWIP,
                    },
                    allow_overlap: value(properties, ns, "tblOverlap") != Some("never"),
                },
            });
        }
        Ok(tables)
    }

    /// Read tables in a document, header, footer or other WordprocessingML part.
    ///
    /// # Errors
    ///
    /// Returns an error for unreadable XML, invalid counts or a merge whose
    /// continuation has no matching origin.
    pub fn read_tables(&self, part: &str) -> Result<Vec<OoxmlTable>, WpsError> {
        let bytes = self.read_part(part)?;
        let xml = xml_text(&bytes)?;
        let doc = Document::parse(&xml).map_err(|e| invalid(e.to_string()))?;
        Ok(parse_tables(&doc)?.tables)
    }
    /// Replace a range of direct rows with WordprocessingML row elements.
    ///
    /// An empty range inserts rows. An empty fragment removes rows. Prefixes
    /// in the fragment can be inherited from the target table. Relationships
    /// used in pasted rows must already exist in the target story.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid XML, a range inside a wrapper, out-of-
    /// range indices, a resulting table with inconsistent merges, or an
    /// operation that would leave the selected table without any rows.
    pub fn splice_table_rows(
        &mut self,
        part: &str,
        table: usize,
        rows: Range<usize>,
        rows_xml: &str,
    ) -> Result<(), WpsError> {
        let bytes = self.read_part(part)?;
        let source = xml_text(&bytes)?;
        let doc = Document::parse(&source).map_err(|e| invalid(e.to_string()))?;
        let ns = doc
            .root_element()
            .tag_name()
            .namespace()
            .filter(|ns| WORD_NAMESPACES.contains(ns))
            .ok_or_else(|| invalid("expected a WordprocessingML story"))?;
        let target = doc
            .descendants()
            .filter(|node| node.has_tag_name((ns, "tbl")))
            .nth(table)
            .ok_or_else(|| invalid("table index outside the story"))?;
        let source_rows: Vec<_> = contained(target, ns, "tr").map(|(_, row)| row).collect();
        let selected = source_rows
            .get(rows.clone())
            .ok_or_else(|| invalid("row range outside the table"))?;
        if selected.iter().any(|n| n.parent() != Some(target)) {
            return Err(WpsError::Write(
                "replacing wrapped rows requires editing their wrapper".into(),
            ));
        }

        let inserted_rows = validate_rows_xml(target, ns, rows_xml)?;
        if selected.is_empty() && rows_xml.trim().is_empty() {
            return Ok(());
        }
        if selected.len() == source_rows.len() && inserted_rows == 0 {
            return Err(WpsError::Write(
                "deleting these rows would leave the table without rows".into(),
            ));
        }
        let at = if let Some(next) = source_rows.get(rows.start) {
            if next.parent() != Some(target) {
                return Err(WpsError::Write(
                    "insertion before a wrapped row is ambiguous".into(),
                ));
            }
            next.range().start
        } else {
            let range = target.range();
            range.start
                + source[range].rfind("</").ok_or_else(|| {
                    WpsError::Write("expand a self-closing table before adding rows".into())
                })?
        };
        let mut updated = source.to_string();
        for row in selected.iter().rev() {
            updated.replace_range(row.range(), "");
        }
        updated.insert_str(at, rows_xml);
        let modified = Document::parse(&updated).map_err(|e| invalid(e.to_string()))?;
        parse_tables(&modified)?;
        self.replace_part(part, crate::ooxml::encode_xml(&bytes, updated))
    }
    /// Merge a rectangular area of a table in logical grid coordinates.
    ///
    /// The selection must cover whole cells with no existing merge in the
    /// rectangle. Source content is moved into the top-left cell in row order.
    /// Formatting attached to the top-left cell becomes the merged format.
    ///
    /// # Errors
    ///
    /// Returns an error for a partial grid selection, wrapped or previously
    /// merged cells, incompatible namespace scopes, or an invalid result.
    pub fn merge_table_cells(
        &mut self,
        part: &str,
        table: usize,
        rows: Range<usize>,
        columns: Range<u32>,
    ) -> Result<(), WpsError> {
        let bytes = self.read_part(part)?;
        let source = xml_text(&bytes)?;
        let doc = Document::parse(&source).map_err(|e| invalid(e.to_string()))?;
        let ns = doc
            .root_element()
            .tag_name()
            .namespace()
            .filter(|ns| WORD_NAMESPACES.contains(ns))
            .ok_or_else(|| invalid("expected a WordprocessingML story"))?;
        let parsed = parse_tables(&doc)?;
        let grid = parsed
            .tables
            .get(table)
            .ok_or_else(|| invalid("table index outside the story"))?;
        if rows.is_empty() || columns.is_empty() || columns.end > grid.column_count {
            return Err(invalid("invalid merge rectangle"));
        }
        let row_nodes = doc
            .descendants()
            .filter(|node| node.has_tag_name((ns, "tbl")))
            .nth(table)
            .ok_or_else(|| invalid("missing source table"))?;
        let table_rows: Vec<_> = contained(row_nodes, ns, "tr").map(|(_, row)| row).collect();
        let slice = grid
            .rows
            .get(rows.clone())
            .ok_or_else(|| invalid("merge row range outside the table"))?;
        let mut selected = Vec::new();
        for (row, node) in slice.iter().zip(&table_rows[rows.clone()]) {
            selected.push(select_merge_cells(row, *node, ns, &columns)?);
        }
        if selected.len() == 1 && selected[0].len() == 1 {
            return Ok(());
        }
        let anchor = selected[0][0];
        for cell in selected.iter().flatten() {
            if !same_cell_context(anchor, *cell) {
                return Err(WpsError::Write(
                    "merge crosses differing XML cell scopes".into(),
                ));
            }
        }
        let width = columns.end - columns.start;
        let preferred = grid
            .grid_widths
            .get(columns.start as usize..columns.end as usize)
            .and_then(|widths| {
                widths
                    .iter()
                    .try_fold(0u32, |sum, width| sum.checked_add((*width)?))
            });
        let size = (width, preferred);
        let mut combined = String::new();
        let mut replacements = Vec::new();
        for (index, cells) in selected.iter().enumerate() {
            for (cell_index, &cell) in cells.iter().enumerate() {
                let (_, body, _) = cell_parts(&source, cell, ns)?;
                if cell_index > 0
                    && let (Some(first), Some(properties)) =
                        (cell.first_child(), child(cell, ns, "tcPr"))
                {
                    combined.push_str(&source[first.range().start..properties.range().start]);
                }
                combined.push_str(body);
                if cell_index > 0 {
                    replacements.push((cell.range(), String::new()));
                }
            }
            if index > 0 {
                let node = cells[0];
                replacements.push((
                    node.range(),
                    merged_cell_xml(&source, node, ns, size, Some("continue"), None)?,
                ));
            }
        }
        replacements.push((
            anchor.range(),
            merged_cell_xml(
                &source,
                anchor,
                ns,
                size,
                (selected.len() > 1).then_some("restart"),
                Some(&combined),
            )?,
        ));
        replacements.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
        let mut updated = source.to_string();
        for (range, replacement) in replacements {
            updated.replace_range(range, &replacement);
        }
        let document = Document::parse(&updated).map_err(|e| invalid(e.to_string()))?;
        parse_tables(&document)?;
        self.replace_part(part, crate::ooxml::encode_xml(&bytes, updated))
    }
}

pub(crate) struct StoryTables {
    pub tables: Vec<OoxmlTable>,
    pub cells: HashMap<NodeId, TableCellAddress>,
}

pub(crate) fn parse_tables(doc: &Document<'_>) -> Result<StoryTables, WpsError> {
    let mut result = StoryTables {
        tables: Vec::new(),
        cells: HashMap::new(),
    };
    let ns = doc
        .root_element()
        .tag_name()
        .namespace()
        .filter(|ns| WORD_NAMESPACES.contains(ns))
        .ok_or_else(|| invalid("expected a WordprocessingML story"))?;
    let is_cell = |n: Node<'_, '_>| n.has_tag_name((ns, "tc"));
    for node in doc.descendants().filter(|n| n.has_tag_name((ns, "tbl"))) {
        let parent = node
            .ancestors()
            .skip(1)
            .find(|&n| is_cell(n))
            .and_then(|n| result.cells.get(&n.id()).copied());
        let index = result.tables.len();
        let mut table = read_table(node, ns, parent)?;
        let mut vertical = BTreeMap::<(u32, u32), TableCellAddress>::new();
        for (row_index, tr) in contained(node, ns, "tr") {
            let tr_pr = child(tr, ns, "trPr");
            let mut grid_before = read_count(tr_pr, ns, "gridBefore", 0)?;
            if !table.grid_widths.is_empty() && grid_before as usize > table.grid_widths.len() {
                grid_before = 0;
            }
            let grid_after = read_count(tr_pr, ns, "gridAfter", 0)?;
            let mut row = OoxmlRow {
                xml_range: tr.range(),
                grid_before,
                grid_after,
                cells: Vec::new(),
            };
            let mut column = grid_before;
            let mut horizontal: Option<usize> = None;
            let mut next_vertical = BTreeMap::new();
            for (cell_index, tc) in contained(tr, ns, "tc") {
                let tc_pr = child(tc, ns, "tcPr");
                let span = read_count(tc_pr, ns, "gridSpan", 1)?;
                let end = column
                    .checked_add(span)
                    .filter(|&end| end > column)
                    .ok_or_else(|| invalid("invalid table grid span"))?;
                let address = TableCellAddress {
                    table: index,
                    row: row_index,
                    cell: cell_index,
                };
                let h = merge(tc_pr, ns, "hMerge")?;
                let v = merge(tc_pr, ns, "vMerge")?;
                let mut merged_into = None;
                if h == Some(Merge::Continue) {
                    let origin = horizontal
                        .ok_or_else(|| invalid("legacy horizontal merge has no origin"))?;
                    row.cells[origin].column_span = end - row.cells[origin].columns.start;
                    merged_into = Some(TableCellAddress {
                        cell: origin,
                        ..address
                    });
                } else {
                    horizontal = (h == Some(Merge::Start)).then_some(cell_index);
                }

                match v {
                    Some(Merge::Start) => {
                        next_vertical.insert((column, end), address);
                    }
                    Some(Merge::Continue) => {
                        let origin = *vertical.get(&(column, end)).ok_or_else(|| {
                            invalid("vertical merge does not match the previous row grid")
                        })?;
                        let anchor = table.rows[origin.row].cells[origin.cell]
                            .merged_into
                            .unwrap_or(origin);
                        table.rows[anchor.row].cells[anchor.cell].row_span =
                            row_index - anchor.row + 1;
                        merged_into = Some(anchor);
                        next_vertical.insert((column, end), origin);
                    }
                    None => {}
                }
                row.cells.push(OoxmlCell {
                    xml_range: tc.range(),
                    columns: column..end,
                    column_span: span,
                    row_span: 1,
                    merged_into,
                });
                result.cells.insert(tc.id(), address);
                column = end;
            }
            table.column_count = table.column_count.max(
                column
                    .checked_add(grid_after)
                    .ok_or_else(|| invalid("table grid size overflow"))?,
            );
            table.rows.push(row);
            vertical = next_vertical;
        }
        result.tables.push(table);
    }
    Ok(result)
}

fn select_merge_cells<'a, 'i>(
    row: &OoxmlRow,
    node: Node<'a, 'i>,
    ns: &'a str,
    columns: &Range<u32>,
) -> Result<Vec<Node<'a, 'i>>, WpsError> {
    let mut selected = Vec::new();
    let mut next = columns.start;
    for (index, cell) in contained(node, ns, "tc") {
        let layout = &row.cells[index];
        if layout.columns.end <= columns.start || layout.columns.start >= columns.end {
            continue;
        }
        let pr = child(cell, ns, "tcPr");
        if layout.columns.start != next
            || layout.columns.end > columns.end
            || cell.parent() != Some(node)
            || layout.merged_into.is_some()
            || layout.row_span != 1
            || merge(pr, ns, "vMerge")?.is_some()
            || merge(pr, ns, "hMerge")?.is_some()
        {
            return Err(WpsError::Write(
                "merge requires whole, unmerged direct cells".into(),
            ));
        }
        next = layout.columns.end;
        selected.push(cell);
    }
    if selected.is_empty() || next != columns.end {
        return Err(WpsError::Write(
            "merge rectangle crosses an omitted cell".into(),
        ));
    }
    Ok(selected)
}

fn same_cell_context(anchor: Node<'_, '_>, cell: Node<'_, '_>) -> bool {
    let scopes = ["space", "lang", "base"];
    let inherited_xml = |node: Node<'_, '_>, key| {
        node.ancestors()
            .find_map(|parent| parent.attribute(("http://www.w3.org/XML/1998/namespace", key)))
            .map(str::to_owned)
    };
    anchor.lookup_namespace_uri(None) == cell.lookup_namespace_uri(None)
        && cell.namespaces().all(|ns| anchor.lookup_namespace_uri(ns.name()) == Some(ns.uri()))
        && cell.attributes().len() == anchor.attributes().len()
        && cell.attributes().all(|attr| match attr.namespace() {
            Some(ns) => anchor.attribute((ns, attr.name())),
            None => anchor.attribute(attr.name()),
        } == Some(attr.value()))
        && scopes.into_iter().all(|key| inherited_xml(anchor, key) == inherited_xml(cell, key))
}

fn cell_parts<'s>(
    source: &'s str,
    node: Node<'_, '_>,
    ns: &str,
) -> Result<(&'s str, &'s str, &'s str), WpsError> {
    let raw = &source[node.range()];
    let close = raw
        .rfind("</")
        .ok_or_else(|| invalid("self-closing table cell"))?;
    let pr = child(node, ns, "tcPr");
    let start = pr.map_or_else(
        || {
            node.first_child()
                .map(|n| n.range().start - node.range().start)
                .unwrap_or(close)
        },
        |p| p.range().end - node.range().start,
    );
    Ok((&raw[..start], &raw[start..close], &raw[close..]))
}

fn merged_cell_xml(
    source: &str,
    node: Node<'_, '_>,
    ns: &str,
    size: (u32, Option<u32>),
    vertical: Option<&str>,
    content: Option<&str>,
) -> Result<String, WpsError> {
    let (opening, _, closing) = cell_parts(source, node, ns)?;
    let prefix = node.lookup_prefix(ns).filter(|s| !s.is_empty());
    let qname = |name| format!("{}:{name}", prefix.unwrap_or("wpsio"));
    let binding = if prefix.is_some() {
        String::new()
    } else {
        format!(" xmlns:wpsio=\"{ns}\"")
    };
    let element = |name, value: &str| {
        let name = qname(name);
        let attr = qname("val");
        format!("<{name}{binding} {attr}=\"{value}\"/>")
    };
    let (width, preferred) = size;
    let width_xml = || {
        preferred.map_or_else(String::new, |twips| {
            let name = qname("tcW");
            let value = qname("w");
            let unit = qname("type");
            format!("<{name}{binding} {value}=\"{twips}\" {unit}=\"dxa\"/>")
        })
    };
    let mut merge_xml = String::new();
    if width > 1 {
        merge_xml.push_str(&element("gridSpan", &width.to_string()));
    }
    if let Some(mode) = vertical {
        merge_xml.push_str(&element("vMerge", mode));
    }
    let mut result = opening.to_owned();
    let needed = |position| position - node.range().start;
    if let Some(pr) = child(node, ns, "tcPr") {
        let width_node = child(pr, ns, "tcW");
        if width > 1 && width_node.is_none() {
            merge_xml.insert_str(0, &width_xml());
        }
        let mut edits = Vec::new();
        if let Some(span) = child(pr, ns, "gridSpan") {
            let r = span.range();
            edits.push((needed(r.start)..needed(r.end), merge_xml));
        } else if let Some(old_width) = width_node {
            let at = needed(old_width.range().end);
            edits.push((at..at, merge_xml));
        } else if let Some(first) = pr.first_child() {
            let at = needed(first.range().start);
            edits.push((at..at, merge_xml));
        } else if result.ends_with("/>") {
            let raw = &source[pr.range()];
            let name_end = raw[1..]
                .find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
                .ok_or_else(|| invalid("missing cell property name"))?
                + 1;
            let name = &raw[1..name_end];
            edits.push((
                result.len() - 2..result.len(),
                format!(">{merge_xml}</{name}>"),
            ));
        } else {
            let at = result
                .rfind("</")
                .ok_or_else(|| invalid("missing cell property close tag"))?;
            edits.push((at..at, merge_xml));
        }
        // Without a complete grid width, the merged preferred width
        // cannot be derived. Keep the anchor's stored preference instead
        // of replacing it with an empty string (which means auto width).
        if width > 1
            && preferred.is_some()
            && let Some(old_width) = width_node
        {
            let r = old_width.range();
            edits.push((needed(r.start)..needed(r.end), width_xml()));
        }
        edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
        for (range, replacement) in edits {
            result.replace_range(range, &replacement);
        }
    } else {
        let pr = qname("tcPr");
        if width > 1 {
            merge_xml.insert_str(0, &width_xml());
        }
        result.push_str(&format!("<{pr}{binding}>{merge_xml}</{pr}>"));
    }
    if let Some(content) = content.filter(|str| !str.trim().is_empty()) {
        result.push_str(content);
    } else {
        let paragraph = qname("p");
        result.push_str(&format!("<{paragraph}{binding}/>"));
    }
    result.push_str(closing);
    Ok(result)
}

fn validate_rows_xml(table: Node<'_, '_>, ns: &str, fragment: &str) -> Result<usize, WpsError> {
    let mut wrapped = String::from("<rowContext");
    for mapping in table.namespaces() {
        if mapping.name() == Some("xml") {
            continue;
        }
        wrapped.push_str(" xmlns");
        if let Some(prefix) = mapping.name() {
            wrapped.push(':');
            wrapped.push_str(prefix);
        }
        wrapped.push_str("=\"");
        wrapped.push_str(
            &mapping
                .uri()
                .replace('&', "&amp;")
                .replace('"', "&quot;")
                .replace('<', "&lt;"),
        );
        wrapped.push('"');
    }
    wrapped.push('>');
    wrapped.push_str(fragment);
    wrapped.push_str("</rowContext>");
    let doc = Document::parse(&wrapped).map_err(|e| invalid(e.to_string()))?;
    if doc.root_element().children().any(|node| {
        (node.is_element() && !node.has_tag_name((ns, "tr")))
            || node.is_text() && node.text().is_some_and(|text| !text.trim().is_empty())
    }) {
        return Err(invalid(
            "row fragment must contain only WordprocessingML rows",
        ));
    }
    if doc
        .root_element()
        .children()
        .filter(|n| n.is_element())
        .any(|row| contained(row, ns, "tc").next().is_none())
    {
        return Err(invalid("inserted row has no cells"));
    }
    Ok(doc.root_element().children().filter(Node::is_element).count())
}

fn read_table(
    node: Node<'_, '_>,
    ns: &str,
    parent: Option<TableCellAddress>,
) -> Result<OoxmlTable, WpsError> {
    let properties = child(node, ns, "tblPr");
    let style = properties
        .and_then(|pr| value(pr, ns, "tblStyle"))
        .map(str::to_owned);
    let mut widths = Vec::new();
    if let Some(grid) = child(node, ns, "tblGrid") {
        for col in grid.children().filter(|n| n.has_tag_name((ns, "gridCol"))) {
            widths.push(col.attribute((ns, "w")).map(grid_twips).transpose()?);
        }
    }
    Ok(OoxmlTable {
        xml_range: node.range(),
        parent,
        style,
        column_count: u32::try_from(widths.len()).map_err(|_| invalid("too many grid columns"))?,
        grid_widths: widths,
        rows: Vec::new(),
    })
}

pub(crate) fn grid_twips(raw: &str) -> Result<u32, WpsError> {
    if let Ok(twips) = raw.parse() {
        return Ok(twips);
    }
    let units = [
        ("mm", 1440.0 / 25.4),
        ("cm", 1440.0 / 2.54),
        ("in", 1440.0),
        ("pt", 20.0),
        ("pc", 240.0),
        ("pi", 240.0),
    ];
    for (unit, scale) in units {
        if let Some(amount) = raw.strip_suffix(unit)
            && let Ok(amount) = amount.parse::<f64>()
        {
            let twips = (amount * scale).round();
            if amount >= 0.0 && (0.0..=f64::from(u32::MAX)).contains(&twips) {
                return Ok(twips as u32);
            }
        }
    }
    Err(invalid("invalid grid column width"))
}

pub(crate) fn contained<'a, 'i>(
    node: Node<'a, 'i>,
    ns: &'a str,
    tag: &'a str,
) -> impl Iterator<Item = (usize, Node<'a, 'i>)> {
    node.descendants()
        .filter(move |candidate| {
            candidate.has_tag_name((ns, tag))
                && candidate.ancestors().skip(1).find(|ancestor| {
                    ancestor.tag_name().namespace() == Some(ns)
                        && matches!(ancestor.tag_name().name(), "tbl" | "tr" | "tc")
                }) == Some(node)
        })
        .enumerate()
}

fn read_count(
    node: Option<Node<'_, '_>>,
    ns: &str,
    field: &str,
    default: u32,
) -> Result<u32, WpsError> {
    node.and_then(|n| value(n, ns, field))
        .map_or(Ok(default), |raw| {
            raw.parse().map_err(|_| invalid(format!("invalid {field}")))
        })
}

#[derive(PartialEq, Eq)]
enum Merge {
    Start,
    Continue,
}

fn merge(node: Option<Node<'_, '_>>, ns: &str, field: &str) -> Result<Option<Merge>, WpsError> {
    let Some(element) = node.and_then(|n| child(n, ns, field)) else {
        return Ok(None);
    };
    match element.attribute((ns, "val")) {
        Some("restart") => Ok(Some(Merge::Start)),
        None | Some("continue") => Ok(Some(Merge::Continue)),
        _ => Err(invalid(format!("invalid {field}"))),
    }
}

pub(crate) fn invalid(message: impl Into<String>) -> WpsError {
    WpsFormatError::Inconsistent(message.into()).into()
}
