//! Page geometry, paragraph flow rules, and pagination of measured lines.

use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};

use roxmltree::{Document, Node};

use crate::container::STREAM_WORD_DOCUMENT;
use crate::doc::resolve_units;
use crate::float_layout::EmuRect;
use crate::format::xml_text;
use crate::ooxml_headers::{document_body, section_nodes};
use crate::ooxml_table::grid_twips;
use crate::page_footnotes::{FootnoteArea, FootnoteFlow, tail_height};
use crate::theme_parts::settings_namespace;
use crate::word_xml::{WORD_NAMESPACES, child, related_part, value};
use crate::{
    BinaryFormatting, EffectiveParagraph, OoxmlWriter, SectionLayout, WpsDocument, WpsError,
    WpsFormatError,
};

mod balance;
mod floating_table;
mod header_floats;
mod merged_cells;
mod note_reflow;
mod reflow;
pub(crate) use balance::edit_column_balancing;
pub use balance::{
    BalancedColumnTail, BalancedSourceTail, ColumnTailLine, ColumnTailParagraph,
    PositionedSourceLine, balance_column_tail, balance_source_column_tail,
    paginate_balanced_columns,
};
pub use floating_table::{FloatingTableFrame, PositionedFloatingTable};
pub use header_floats::{BinaryPageHeaderFloat, HeaderFloatHost};
pub use merged_cells::PositionedVerticalMerge;
use note_reflow::FootnoteReflowTrial;
pub use note_reflow::paginate_blocks_with_page_footnote_reflow;
pub use reflow::{
    AnchoredFloatingTable, BinaryFloatHost, BinaryFloatPlacement, BinaryFloatReflow,
    BinaryTableReflow, FixedPageFloat, FloatReflowPass, FloatReflowStop, FloatingTablePlacement,
    MeasuredFloatPass, MeasuredTableReflowPass, TableReflowPass, reflow_binary_floats,
    reflow_binary_tables,
};

/// Number of English Metric Units in a WordprocessingML twip.
pub const EMU_PER_TWIP: i64 = 635;

/// The section's relationship to the previous section.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SectionStart {
    Continuous,
    NextColumn,
    #[default]
    NextPage,
    EvenPage,
    OddPage,
}

/// The standard binary document's binding and mirrored-margin options.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryBindingMode {
    /// Use a side gutter without alternating the left and right margins.
    Side,
    /// Swap the left and right margins and their binding edge on even pages.
    Mirrored,
    /// Place the binding gutter at the top of the page.
    Top,
}

/// Page margins in EMU.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageMargins {
    pub left: i64,
    pub top: i64,
    pub right: i64,
    pub bottom: i64,
    pub header: i64,
    pub footer: i64,
    pub gutter: i64,
}

/// A stored or inherited set of section columns, in EMU.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageColumns {
    Equal { count: u16, space: i64 },
    Custom(Vec<ColumnWidth>),
}

/// Page column width and space to the next column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColumnWidth {
    pub width: i64,
    pub space_after: i64,
}

/// Section-level page and column layout inputs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageSection {
    /// Byte range of the body assigned to this section in decoded XML.
    pub xml_range: Range<usize>,
    pub start: SectionStart,
    pub width: i64,
    pub height: i64,
    pub margins: PageMargins,
    pub columns: PageColumns,
    pub mirrored_margins: bool,
    pub gutter_at_top: bool,
    pub right_gutter: bool,
    pub right_to_left: bool,
    pub page_number_start: Option<i64>,
    pub page_number_format: Option<String>,
    /// Explicit section text direction. OOXML retains its lexical value.
    /// Binary horizontal flow is `lrTb`; other MSOTXFL codes are exposed as
    /// `msotxfl:0xNNNN` without flattening them to the same orientation.
    pub text_direction: Option<String>,
}

/// Pagination rules after paragraph style cascade.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageFlow {
    pub break_before: bool,
    pub keep_with_next: bool,
    pub keep_lines: bool,
    pub widow_control: bool,
}

impl Default for PageFlow {
    fn default() -> Self {
        Self {
            break_before: false,
            keep_with_next: false,
            keep_lines: false,
            widow_control: true,
        }
    }
}

impl EffectiveParagraph {
    /// Decode inherited page flow flags including the default widow control.
    #[must_use]
    pub fn page_flow(&self) -> PageFlow {
        let flag = |key, default| {
            self.properties
                .get(key)
                .map_or(default, |property| property.attribute("val").is_none_or(on))
        };
        PageFlow {
            break_before: flag("pageBreakBefore", false),
            keep_with_next: flag("keepNext", false),
            keep_lines: flag("keepLines", false),
            widow_control: flag("widowControl", true),
        }
    }
}

impl BinaryFormatting {
    /// Decode the composed MS-DOC paragraph's page flow flags.
    #[must_use]
    pub fn page_flow(&self) -> PageFlow {
        let flag = |opcode, default| {
            self.paragraph
                .iter()
                .rev()
                .filter(|op| op.opcode == opcode)
                // All four operands are Bool8. An invalid later value
                // does not clear a valid value from a lower layer.
                .find_map(|op| crate::sprm::absolute_toggle(&op.operand))
                .unwrap_or(default)
        };
        PageFlow {
            break_before: flag(0x2407, false),
            keep_with_next: flag(0x2406, false),
            keep_lines: flag(0x2405, false),
            widow_control: flag(0x2431, true),
        }
    }
}

impl SectionLayout {
    /// Format a page number with this section's stored binary number style.
    /// Unspecified styles use decimal. Unsupported styles return no label.
    #[must_use]
    pub fn binary_page_number_label(&self, number: i64) -> Option<String> {
        let style = self.stored_page_number_code().unwrap_or(0);
        crate::list_label::format_number(crate::binary_list_labels::formatted_code(style)?, number)
    }

    fn stored_page_number_code(&self) -> Option<u8> {
        self.modifiers
            .iter()
            .rev()
            .find(|op| op.opcode == 0x300e)?
            .operand
            .first()
            .copied()
    }

    /// Read the explicitly stored binary footnote placement for this section.
    /// A missing operand leaves placement to the document default.
    ///
    /// # Errors
    /// Returns an error for an unknown value in a stored `sprmSFpc`.
    pub fn stored_footnote_layout(&self) -> Result<Option<FootnoteLayout>, WpsError> {
        let value = self
            .modifiers
            .iter()
            .rev()
            .find(|op| op.opcode == 0x303b)
            .and_then(|op| op.operand.first());
        match value {
            None => Ok(None),
            Some(1) => Ok(Some(FootnoteLayout::PageBottom)),
            Some(2) => Ok(Some(FootnoteLayout::BeneathText)),
            _ => Err(invalid("invalid stored section footnote placement")),
        }
    }
}

/// A stored page or column break in decoded story XML.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoryFlowBreak {
    pub xml_range: Range<usize>,
    pub paragraph_range: Range<usize>,
    pub kind: FlowBreak,
}

/// One manual page or column break in the binary main story.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BinaryFlowBreak {
    /// Absolute UTF-16 position of the break character.
    pub cp: u32,
    pub kind: FlowBreak,
}

/// A main-story MS-DOC section associated with its page plan inputs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryPageSection {
    /// Section range in UTF-16 character positions.
    pub cp: Range<u32>,
    /// Geometry and flow options. The XML range is empty for binary input.
    pub setup: PageSection,
    /// Stored MS-ODRAW text flow code, if present.
    pub text_flow: Option<u16>,
}

/// A manual break before a measured line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowBreak {
    Page,
    Column,
}

/// Measured height of a shaped and wrapped line, in EMU.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MeasuredLine {
    pub height: i64,
    pub break_before: Option<FlowBreak>,
}

/// The measured lines and spacing of one paragraph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeasuredParagraph {
    pub lines: Vec<MeasuredLine>,
    pub flow: PageFlow,
    pub before: i64,
    pub after: i64,
}

/// A section and the paragraphs belonging to it, in document order.
pub struct MeasuredSection<'a> {
    pub setup: &'a PageSection,
    pub paragraphs: &'a [MeasuredParagraph],
}

/// Measured row, with one height in EMU per indivisible band across its cells.
/// Measurements include row padding, borders and any explicit height constraint.
#[derive(Debug, Clone, Copy)]
pub struct MeasuredTableRow<'a> {
    pub bands: &'a [i64],
    pub repeat_header: bool,
    pub cannot_split: bool,
}

impl<'a> MeasuredTableRow<'a> {
    /// Use the row's stored binary WPS pagination flags.
    #[must_use]
    pub fn from_binary(row: &crate::BinaryRow, bands: &'a [i64]) -> Self {
        Self {
            bands,
            repeat_header: row.properties.repeat_header == Some(true),
            cannot_split: row.properties.cannot_split == Some(true),
        }
    }
}

/// One paragraph or inline table in the main document flow.
pub enum MeasuredBlock<'a> {
    Paragraph(&'a MeasuredParagraph),
    Table(&'a [MeasuredTableRow<'a>]),
}

/// Measured paragraphs and inline tables in source order.
pub struct MeasuredBlockSection<'a> {
    pub setup: &'a PageSection,
    pub blocks: &'a [MeasuredBlock<'a>],
}

/// A table row fragment in the shared page and column coordinate system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PositionedTableRow {
    pub page: usize,
    pub section: usize,
    pub block: usize,
    pub row: usize,
    pub bands: Range<usize>,
    pub column: usize,
    pub repeated: bool,
    pub rect: EmuRect,
}

/// Paginated block layout. Paragraph positions refer to indices in `blocks`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedBlockFlow {
    pub pages: Vec<PlannedPage>,
    pub table_rows: Vec<PositionedTableRow>,
}

/// A measured page-bottom footnote anchored to a paragraph line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MeasuredFootnote {
    pub section: usize,
    pub block: usize,
    pub line: usize,
    /// Source reference CP returned by `WpsDocument::read_binary_footnotes`.
    pub reference_cp: u32,
    /// Total measured note height in EMU, excluding the shared separator.
    pub height: i64,
}

/// Footnote position on the physical page containing its reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PositionedFootnote {
    pub reference_cp: u32,
    pub page: usize,
    pub rect: EmuRect,
}

/// Paragraphs, inline tables and page-bottom notes in one layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedFootnoteFlow {
    pub body: PlannedBlockFlow,
    pub footnotes: Vec<PositionedFootnote>,
}

/// A page-bottom footnote measured in indivisible bands, typically lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MeasuredFootnoteBands<'a> {
    pub section: usize,
    pub block: usize,
    pub line: usize,
    pub reference_cp: u32,
    /// Band heights in EMU, excluding the shared separator.
    pub bands: &'a [i64],
}

/// Position of a footnote reference within a measured body block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MeasuredFootnoteAnchor {
    ParagraphLine(usize),
    /// Band index within the source table row containing the reference.
    TableBand {
        row: usize,
        band: usize,
    },
}

/// A measured footnote referenced by a paragraph or an inline table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnchoredFootnote<'a> {
    pub section: usize,
    pub block: usize,
    pub anchor: MeasuredFootnoteAnchor,
    /// Global UTF-16 position returned by the binary footnote reader.
    pub reference_cp: u32,
    /// Measured footnote band heights in EMU, excluding the separator.
    pub bands: &'a [i64],
}

/// One footnote fragment in physical page coordinates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PositionedFootnoteFragment {
    pub reference_cp: u32,
    pub page: usize,
    /// Source bands in this fragment. A nonzero start indicates continuation.
    pub bands: Range<usize>,
    pub rect: EmuRect,
}

/// Paragraphs, inline tables, and measured footnote fragments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedFootnoteFragments {
    pub body: PlannedBlockFlow,
    pub footnotes: Vec<PositionedFootnoteFragment>,
}

/// Measured heights in EMU of the three page-bottom footnote stories.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FootnoteDecorationHeights {
    pub separator: i64,
    pub continuation_separator: i64,
    pub continuation_notice: i64,
}

/// Footnote placement for measured page and column flow.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum FootnoteLayout {
    /// One footnote area across the page body.
    #[default]
    PageBottom,
    /// A separate footnote area at the foot of each body column.
    ColumnBottom,
    /// One page-wide footnote area immediately beneath the last body line.
    BeneathText,
}

/// The story used for a footnote decoration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FootnoteDecorationKind {
    Separator,
    ContinuationSeparator,
    ContinuationNotice,
}

/// A separator or notice in physical page coordinates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PositionedFootnoteDecoration {
    pub page: usize,
    pub kind: FootnoteDecorationKind,
    pub rect: EmuRect,
}

/// Body and footnote fragments together with their separator and notice positions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedDecoratedFootnoteFlow {
    pub plan: PlannedFootnoteFragments,
    pub decorations: Vec<PositionedFootnoteDecoration>,
}

/// A positioned line in reading order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PositionedLine {
    pub section: usize,
    pub paragraph: usize,
    pub line: usize,
    pub column: usize,
    pub rect: EmuRect,
}

/// Pagination result for one physical page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedPage {
    /// Zero-based section with which the page begins.
    pub section: usize,
    pub number: i64,
    pub width: i64,
    pub height: i64,
    pub lines: Vec<PositionedLine>,
}

impl OoxmlWriter<'_> {
    /// Read explicit page and column breaks. Last-saved layout hints are
    /// excluded. Use the enclosing paragraph's range to match measured lines.
    ///
    /// # Errors
    /// Returns an error for unreadable story XML.
    pub fn read_flow_breaks(&self, story: &str) -> Result<Vec<StoryFlowBreak>, WpsError> {
        let bytes = self.read_part(story)?;
        let xml = xml_text(&bytes)?;
        let doc = Document::parse(&xml).map_err(|error| invalid(error.to_string()))?;
        let ns = doc
            .root_element()
            .tag_name()
            .namespace()
            .filter(|ns| WORD_NAMESPACES.contains(ns))
            .ok_or_else(|| invalid("expected a WordprocessingML story"))?;
        Ok(doc
            .descendants()
            .filter(|node| node.has_tag_name((ns, "br")))
            .filter_map(|node| {
                let kind = match node.attribute((ns, "type"))? {
                    "page" => FlowBreak::Page,
                    "column" => FlowBreak::Column,
                    _ => return None,
                };
                if node.ancestors().any(|node| {
                    node.has_tag_name((ns, "del")) || node.has_tag_name((ns, "moveFrom"))
                }) {
                    return None;
                }
                let paragraph = node.ancestors().find(|node| node.has_tag_name((ns, "p")))?;
                Some(StoryFlowBreak {
                    xml_range: node.range(),
                    paragraph_range: paragraph.range(),
                    kind,
                })
            })
            .collect())
    }

    /// Read the main document's ordered section page geometry and column setup.
    /// Unspecified geometry uses Letter and one-inch margins.
    ///
    /// # Errors
    /// Returns an error when the document, settings or page geometry is malformed.
    pub fn read_page_sections(&self, source: &str) -> Result<Vec<PageSection>, WpsError> {
        let bytes = self.read_part(source)?;
        let xml = xml_text(&bytes)?;
        let doc = Document::parse(&xml).map_err(|error| invalid(error.to_string()))?;
        let (body, ns) = document_body(&doc)?;
        let rels = self.relationships(Some(source))?;
        let mut settings = (false, false);
        if let Some(settings_part) = related_part(self, &rels, "settings")? {
            let data = self.read_part(settings_part)?;
            let xml = xml_text(&data)?;
            let doc = Document::parse(&xml).map_err(|error| invalid(error.to_string()))?;
            let root = doc.root_element();
            let ns = settings_namespace(root)?;
            settings = (
                flag(root, ns, "mirrorMargins"),
                flag(root, ns, "gutterAtTop"),
            );
        }
        let sections = section_nodes(body, ns);
        let final_section = sections.len() - 1;
        let mut start = body.range().start;
        let mut result = Vec::with_capacity(sections.len());
        for (index, section) in sections.into_iter().enumerate() {
            let end = section
                .filter(|_| index != final_section)
                .and_then(|node| node.parent()?.parent())
                .map_or(body.range().end, |paragraph| paragraph.range().end);
            result.push(parse_section(section, ns, start..end, settings)?);
            start = end;
        }
        Ok(result)
    }
}

impl WpsDocument {
    pub(crate) fn edit_binary_binding_mode(
        &mut self,
        mode: BinaryBindingMode,
    ) -> Result<(), WpsError> {
        let (offset, dop) = self
            .table_block_with_offset(31)?
            .filter(|(_, dop)| dop.len() >= 84)
            .ok_or_else(|| WpsError::Write("missing binary DOP binding fields".into()))?;
        let mut updated = dop.to_vec();
        updated[6] = (updated[6] & !0x20) | (u8::from(mode == BinaryBindingMode::Mirrored) << 5);
        updated[83] = (updated[83] & !0x80) | (u8::from(mode == BinaryBindingMode::Top) << 7);
        self.table.overwrite(offset, &updated)
    }

    /// Read manual breaks in the binary main story. Section boundaries are
    /// represented separately by [`Self::read_binary_page_sections`].
    /// # Errors
    /// Returns an error for an unreadable piece table or PlcfSed.
    pub fn read_binary_flow_breaks(&self) -> Result<Vec<BinaryFlowBreak>, WpsError> {
        let sections = self
            .table_block(6)?
            .map(crate::sep::section_offsets)
            .transpose()?
            .unwrap_or_default();
        let section_starts: Vec<_> = sections
            .iter()
            .skip(1)
            .map(|(range, _)| range.start)
            .collect();
        let units = resolve_units(self.container.require(STREAM_WORD_DOCUMENT)?, &self.clx)?;
        let main = units
            .get(..self.fib.ccp_text as usize)
            .ok_or_else(|| invalid("main story exceeds the piece table"))?;
        Ok(main
            .iter()
            .copied()
            .enumerate()
            .filter_map(|(cp, unit)| {
                let cp = cp as u32;
                let kind = match unit {
                    0x0c if section_starts.binary_search(&(cp + 1)).is_err() => FlowBreak::Page,
                    0x0e => FlowBreak::Column,
                    _ => return None,
                };
                Some(BinaryFlowBreak { cp, kind })
            })
            .collect())
    }

    /// Decode the page geometry and columns of standard binary sections.
    ///
    /// # Errors
    /// Returns an error for an unreadable section or missing unequal columns.
    pub fn read_binary_page_sections(&self) -> Result<Vec<BinaryPageSection>, WpsError> {
        let mut records = self.layout_sections()?;
        if records.is_empty() {
            records.push(SectionLayout {
                cp: 0..self.fib.ccp_text,
                sepx_offset: None,
                modifiers: Vec::new(),
            });
        }
        let dop = self.table_block(31)?.unwrap_or_default();
        let mirrored = dop.get(6).is_some_and(|byte| byte & 0x20 != 0);
        let gutter_at_top = !mirrored && dop.get(83).is_some_and(|byte| byte & 0x80 != 0);
        records
            .iter()
            .map(|section| binary_section(section, mirrored, gutter_at_top))
            .collect()
    }
}

fn binary_section(
    section: &SectionLayout,
    mirrored_margins: bool,
    gutter_at_top: bool,
) -> Result<BinaryPageSection, WpsError> {
    let bytes = |opcode| {
        section
            .modifiers
            .iter()
            .rev()
            .find(|op| op.opcode == opcode)
            .map(|op| op.operand.as_slice())
    };
    let byte = |opcode| bytes(opcode)?.first().copied();
    let word = |opcode| {
        bytes(opcode)?
            .first_chunk::<2>()
            .copied()
            .map(u16::from_le_bytes)
    };
    let dxa = |opcode, default| i64::from(word(opcode).unwrap_or(default)) * EMU_PER_TWIP;
    let signed = |opcode, default| {
        i64::from(
            word(opcode)
                .map(|raw| (raw as i16).unsigned_abs())
                .unwrap_or(default),
        ) * EMU_PER_TWIP
    };
    let count = word(0x500b)
        .unwrap_or(0)
        .checked_add(1)
        .ok_or_else(|| invalid("invalid binary column count"))?;
    let space = dxa(0x900c, 720);
    let start = match byte(0x3009) {
        Some(0) => SectionStart::Continuous,
        Some(1) => SectionStart::NextColumn,
        Some(3) => SectionStart::EvenPage,
        Some(4) => SectionStart::OddPage,
        _ => SectionStart::NextPage,
    };
    let columns = if byte(0x3005) == Some(0) {
        let widths = |opcode, index| {
            section
                .modifiers
                .iter()
                .rev()
                .find(|op| {
                    op.opcode == opcode && op.operand.first().copied().map(u16::from) == Some(index)
                })
                .and_then(|op| op.operand.get(1..3)?.first_chunk::<2>().copied())
                .map(|raw| i64::from(u16::from_le_bytes(raw)) * EMU_PER_TWIP)
        };
        PageColumns::Custom(
            (0..count)
                .map(|index| {
                    Ok(ColumnWidth {
                        width: widths(0xf203, index)
                            .ok_or_else(|| invalid("missing binary column width"))?,
                        space_after: widths(0xf204, index).unwrap_or(space),
                    })
                })
                .collect::<Result<_, WpsError>>()?,
        )
    } else {
        PageColumns::Equal { count, space }
    };
    let mut number_start = None;
    if byte(0x3011) == Some(1) {
        number_start = Some(
            bytes(0x7044)
                .and_then(|raw| raw.first_chunk::<4>())
                .copied()
                .map(i32::from_le_bytes)
                .map(i64::from)
                .unwrap_or_else(|| i64::from(word(0x501c).unwrap_or(0))),
        );
    }
    let text_flow = word(0x5033);
    Ok(BinaryPageSection {
        cp: section.cp.clone(),
        text_flow,
        setup: PageSection {
            xml_range: 0..0,
            start,
            width: dxa(0xb01f, 12240),
            height: dxa(0xb020, 15840),
            margins: PageMargins {
                left: dxa(0xb021, 1440),
                top: signed(0x9023, 1440),
                right: dxa(0xb022, 1440),
                bottom: signed(0x9024, 1440),
                header: dxa(0xb017, 720),
                footer: dxa(0xb018, 720),
                gutter: dxa(0xb025, 0),
            },
            columns,
            mirrored_margins,
            gutter_at_top,
            right_gutter: byte(0x322a) == Some(1),
            right_to_left: byte(0x3228) == Some(1),
            page_number_start: number_start,
            page_number_format: section
                .stored_page_number_code()
                .and_then(crate::binary_list_labels::formatted_code)
                .map(str::to_owned),
            text_direction: text_flow.map(|code| match code {
                0 | 4 => "lrTb".to_owned(),
                other => format!("msotxfl:{other:#06x}"),
            }),
        },
    })
}

impl PageSection {
    // The measured page planner advances down horizontal columns; geometry
    // alone does not authorize interpreting rotated or vertical glyph flows.
    fn require_horizontal_flow(&self) -> Result<(), WpsError> {
        match self.text_direction.as_deref() {
            None | Some("lrTb" | "tb") => Ok(()),
            Some(direction) => Err(WpsError::Unsupported(format!(
                "page pagination does not support section text direction {direction}"
            ))),
        }
    }

    fn body_rectangle(&self, odd: bool) -> Result<EmuRect, WpsError> {
        let margins = self.margins;
        let mirror = self.mirrored_margins && !odd;
        let (mut left, mut right) = if mirror {
            (margins.right, margins.left)
        } else {
            (margins.left, margins.right)
        };
        let mut top = margins.top;
        if self.gutter_at_top {
            top = top.saturating_add(margins.gutter);
        } else if self.right_gutter ^ mirror {
            right = right.saturating_add(margins.gutter);
        } else {
            left = left.saturating_add(margins.gutter);
        }
        let right = self.width.saturating_sub(right);
        let bottom = self.height.saturating_sub(margins.bottom);
        if right <= left || bottom <= top {
            return Err(invalid("section margins leave no positive page body"));
        }
        Ok(EmuRect {
            left,
            top,
            right,
            bottom,
        })
    }

    /// Calculate the body area and ordered column rectangles for a given
    /// physical page parity. The first physical page is odd.
    ///
    /// # Errors
    /// Returns an error for a nonpositive body or invalid columns.
    pub fn column_rectangles(&self, odd: bool) -> Result<Vec<EmuRect>, WpsError> {
        let EmuRect {
            left,
            top,
            right,
            bottom,
        } = self.body_rectangle(odd)?;
        let width = right.saturating_sub(left);
        let sizes = match &self.columns {
            PageColumns::Equal { count, space } => {
                let count = i64::from(*count);
                let usable = width.saturating_sub(space.saturating_mul(count - 1));
                if count == 0 || *space < 0 || usable < count {
                    return Err(invalid("invalid equal section columns"));
                }
                (0..count)
                    .map(|i| ColumnWidth {
                        width: usable / count + if i + 1 == count { usable % count } else { 0 },
                        space_after: *space,
                    })
                    .collect()
            }
            PageColumns::Custom(cols) if !cols.is_empty() => cols.clone(),
            PageColumns::Custom(_) => return Err(invalid("missing custom section columns")),
        };
        let mut columns = Vec::with_capacity(sizes.len());
        let mut x = if self.right_to_left { right } else { left };
        for size in sizes {
            let (start, end) = if self.right_to_left {
                (x.saturating_sub(size.width), x)
            } else {
                (x, x.saturating_add(size.width))
            };
            if size.width <= 0 || size.space_after < 0 || start < left || end > right {
                return Err(invalid("section columns exceed the page body"));
            }
            columns.push(EmuRect {
                left: start,
                top,
                right: end,
                bottom,
            });
            x = if self.right_to_left {
                start.saturating_sub(size.space_after)
            } else {
                end.saturating_add(size.space_after)
            };
        }
        Ok(columns)
    }
}

/// Paginate already measured lines into section columns. Supports explicit
/// page/column breaks, page-break-before, keep rules, widow/orphan control,
/// and section starts. A line too tall for an empty frame is placed once
/// and may extend beyond the frame. Reflow and column balancing are separate.
///
/// # Errors
/// Returns an error for nonpositive line heights or invalid page geometry.
pub fn paginate(sections: &[MeasuredSection<'_>]) -> Result<Vec<PlannedPage>, WpsError> {
    paginate_paragraphs(sections, false)
}

fn paginate_paragraphs(
    sections: &[MeasuredSection<'_>],
    balance: bool,
) -> Result<Vec<PlannedPage>, WpsError> {
    let mut cursor = FlowCursor::default();
    for (index, section) in sections.iter().enumerate() {
        section.setup.require_horizontal_flow()?;
        let continued = balance
            && index > 0
            && cursor.start_balanced_section(index, &sections[index - 1], section)?;
        if !continued {
            cursor.start_section(index, section.setup, None)?;
        }
        for (paragraph, item) in section.paragraphs.iter().enumerate() {
            cursor.flow_paragraph(
                index,
                paragraph,
                section.setup,
                item,
                &[],
                section.paragraphs[paragraph..]
                    .iter()
                    .map(|item| (item, &[][..])),
            )?;
        }
    }
    Ok(cursor.pages)
}

/// Paginate measured paragraphs and inline tables together. The contiguous
/// leading header rows repeat on a continuation column or page when they fit
/// alongside body content. Overheight rows can continue at band boundaries.
/// # Errors
/// Returns an error for invalid measurements or page geometry.
pub fn paginate_blocks(
    sections: &[MeasuredBlockSection<'_>],
) -> Result<PlannedBlockFlow, WpsError> {
    paginate_flow(
        sections,
        &BTreeMap::new(),
        FootnoteFlow::default(),
        None,
        false,
    )
    .map(|layout| layout.plan.body)
}

/// Reserve page-bottom space for measured notes and keep each note on the
/// page of its reference. The separator height is charged once per note page.
/// # Errors
/// Returns an error for invalid measurements, duplicate or missing reference
/// positions, or a note group that cannot
/// fit on an empty page alongside its reference line.
pub fn paginate_blocks_with_footnotes(
    sections: &[MeasuredBlockSection<'_>],
    notes: &[MeasuredFootnote],
    separator_height: i64,
) -> Result<PlannedFootnoteFlow, WpsError> {
    let anchored: Vec<_> = notes
        .iter()
        .map(|note| AnchoredFootnote {
            section: note.section,
            block: note.block,
            anchor: MeasuredFootnoteAnchor::ParagraphLine(note.line),
            reference_cp: note.reference_cp,
            bands: std::slice::from_ref(&note.height),
        })
        .collect();
    let plan = paginate_blocks_with_anchored_footnotes(
        sections,
        &anchored,
        separator_height,
        separator_height,
    )?;
    Ok(PlannedFootnoteFlow {
        body: plan.body,
        footnotes: plan
            .footnotes
            .into_iter()
            .map(|f| PositionedFootnote {
                reference_cp: f.reference_cp,
                page: f.page,
                rect: f.rect,
            })
            .collect(),
    })
}

/// Paginate full-width page-bottom footnotes alongside measured body blocks.
/// Each note begins on its reference page. Remaining bands flow onto following
/// pages with a continuation separator measured independently from the initial
/// separator. Both separator heights use EMU.
/// # Errors
/// Returns an error for invalid measurements or references, a note whose first
/// band cannot fit alongside its reference, or an overheight continuation band.
pub fn paginate_blocks_with_footnote_bands(
    sections: &[MeasuredBlockSection<'_>],
    notes: &[MeasuredFootnoteBands<'_>],
    separator_height: i64,
    continuation_separator_height: i64,
) -> Result<PlannedFootnoteFragments, WpsError> {
    let notes: Vec<_> = notes
        .iter()
        .map(|note| AnchoredFootnote {
            section: note.section,
            block: note.block,
            anchor: MeasuredFootnoteAnchor::ParagraphLine(note.line),
            reference_cp: note.reference_cp,
            bands: note.bands,
        })
        .collect();
    paginate_blocks_with_anchored_footnotes(
        sections,
        &notes,
        separator_height,
        continuation_separator_height,
    )
}

/// Paginate full-width page-bottom footnotes anchored to paragraph lines
/// or source table bands. Repeated table headers preserve their rendered
/// reference marks while the footnote itself is allocated only once.
/// # Errors
/// Returns an error for invalid measurements or anchors, or a footnote that
/// cannot start alongside its reference on an empty page.
pub fn paginate_blocks_with_anchored_footnotes(
    sections: &[MeasuredBlockSection<'_>],
    notes: &[AnchoredFootnote<'_>],
    separator_height: i64,
    continuation_separator_height: i64,
) -> Result<PlannedFootnoteFragments, WpsError> {
    paginate_blocks_with_footnote_decorations(
        sections,
        notes,
        FootnoteDecorationHeights {
            separator: separator_height,
            continuation_separator: continuation_separator_height,
            continuation_notice: 0,
        },
    )
    .map(|layout| layout.plan)
}

/// Paginate page-bottom footnotes with measured separators and a continuation
/// notice. Measure notes and decorations at page body width for multicolumn
/// sections. All columns on a page share the footnote reservation. If a new
/// reference in a later column needs space occupied by a completed column,
/// flow the reference onto the next page. Notices appear below pending notes.
/// # Errors
/// Returns an error for invalid measurements or if the required footnote
/// content and decorations cannot fit in an empty page frame.
pub fn paginate_blocks_with_footnote_decorations(
    sections: &[MeasuredBlockSection<'_>],
    notes: &[AnchoredFootnote<'_>],
    decorations: FootnoteDecorationHeights,
) -> Result<PlannedDecoratedFootnoteFlow, WpsError> {
    paginate_blocks_with_footnote_layout(sections, notes, decorations, FootnoteLayout::PageBottom)
}

/// Paginate measured notes with page-wide or per-column reservations.
/// For column-bottom layout, measure the notes and decorations for the column
/// width. Pending notes continue into the next body column in reading order.
/// A manual page break advances the pending note to the next physical page.
/// For beneath-text layout, the reserved footnote area follows the deepest
/// body column on the page.
///
/// # Errors
/// Returns an error for invalid measurements, anchors or geometry, or when
/// the reference and its first footnote band cannot fit in an empty frame.
pub fn paginate_blocks_with_footnote_layout(
    sections: &[MeasuredBlockSection<'_>],
    notes: &[AnchoredFootnote<'_>],
    decorations: FootnoteDecorationHeights,
    layout: FootnoteLayout,
) -> Result<PlannedDecoratedFootnoteFlow, WpsError> {
    let flow = FootnoteFlow::new(decorations, layout)?;
    let by_block = index_footnotes(sections, notes)?;
    paginate_flow(sections, &by_block, flow, None, false)
}

/// Paginate paragraphs, tables and notes across continuous sections.
///
/// When the page size and body rectangle agree, a change of column geometry
/// starts below the deepest occupied column on the same page, provided room
/// remains after page-wide footnote reservations. Measure the blocks for
/// their own section widths. Column-bottom notes stay inside their original
/// band. If a note still needs continuation at a width change, finish it in
/// the old section's frames before starting the new section on another page.
///
/// # Errors
/// Returns an error for invalid measurements, note references or page geometry.
pub fn paginate_continuous_blocks_with_footnotes(
    sections: &[MeasuredBlockSection<'_>],
    notes: &[AnchoredFootnote<'_>],
    decorations: FootnoteDecorationHeights,
    layout: FootnoteLayout,
) -> Result<PlannedDecoratedFootnoteFlow, WpsError> {
    let flow = FootnoteFlow::new(decorations, layout)?;
    let by_block = index_footnotes(sections, notes)?;
    paginate_flow(sections, &by_block, flow, None, true)
}

fn index_footnotes<'a>(
    sections: &[MeasuredBlockSection<'_>],
    notes: &[AnchoredFootnote<'a>],
) -> Result<BTreeMap<(usize, usize), Vec<AnchoredFootnote<'a>>>, WpsError> {
    let mut refs = BTreeSet::new();
    let mut by_block = BTreeMap::<_, Vec<_>>::new();
    for &note in notes {
        let section = sections
            .get(note.section)
            .ok_or_else(|| invalid("invalid footnote section"))?;
        let valid_position = match (section.blocks.get(note.block), note.anchor) {
            (
                Some(MeasuredBlock::Paragraph(paragraph)),
                MeasuredFootnoteAnchor::ParagraphLine(line),
            ) => line < paragraph.lines.len(),
            (Some(MeasuredBlock::Table(rows)), MeasuredFootnoteAnchor::TableBand { row, band }) => {
                rows.get(row).is_some_and(|row| band < row.bands.len())
            }
            _ => false,
        };
        if note.bands.is_empty()
            || note.bands.iter().any(|&height| height <= 0)
            || !valid_position
            || !refs.insert(note.reference_cp)
        {
            return Err(invalid("invalid footnote measurement or reference"));
        }
        by_block
            .entry((note.section, note.block))
            .or_default()
            .push(note);
    }
    for notes in by_block.values_mut() {
        notes.sort_by_key(|note| (note.anchor, note.reference_cp));
    }
    Ok(by_block)
}

fn paginate_flow<'a>(
    sections: &[MeasuredBlockSection<'_>],
    notes: &BTreeMap<(usize, usize), Vec<AnchoredFootnote<'a>>>,
    footnotes: FootnoteFlow<'a>,
    footnote_reflow: Option<&'a FootnoteReflowTrial<'a>>,
    continuous_bands: bool,
) -> Result<PlannedDecoratedFootnoteFlow, WpsError> {
    let mut cursor = FlowCursor {
        footnotes,
        footnote_reflow,
        continuous_bands,
        ..FlowCursor::default()
    };
    let mut table_rows = Vec::new();
    let mut previous = None;
    for (index, section) in sections.iter().enumerate() {
        cursor.start_section(index, section.setup, previous)?;
        previous = Some(section.setup);
        let in_block = |block| notes.get(&(index, block)).map_or(&[][..], Vec::as_slice);
        for (block, item) in section.blocks.iter().enumerate() {
            match item {
                MeasuredBlock::Paragraph(item) => cursor.flow_paragraph(
                    index,
                    block,
                    section.setup,
                    item,
                    in_block(block),
                    section.blocks[block..].iter().enumerate().map_while(
                        |(offset, item)| match item {
                            MeasuredBlock::Paragraph(paragraph) => {
                                Some((*paragraph, in_block(block + offset)))
                            }
                            MeasuredBlock::Table(_) => None,
                        },
                    ),
                )?,
                MeasuredBlock::Table(rows) => cursor.table(
                    index,
                    block,
                    |cursor| cursor.advance(FlowBreak::Column, index, section.setup),
                    rows,
                    in_block(block),
                    &mut table_rows,
                )?,
            }
        }
    }
    if let Some(setup) = previous {
        cursor.finish_notes(sections.len() - 1, setup)?;
        cursor.close_note_area();
    }
    let (footnotes, decorations) = cursor.footnotes.into_positions();
    Ok(PlannedDecoratedFootnoteFlow {
        plan: PlannedFootnoteFragments {
            body: PlannedBlockFlow {
                pages: cursor.pages,
                table_rows,
            },
            footnotes,
        },
        decorations,
    })
}

#[derive(Default)]
struct FlowCursor<'a> {
    pages: Vec<PlannedPage>,
    columns: Vec<EmuRect>,
    column: usize,
    y: i64,
    band_top: Option<i64>,
    note_band: usize,
    completed_column_bottom: Option<i64>,
    page_content_bottom: Option<i64>,
    page_body: Option<EmuRect>,
    floating_table_capacity: Option<i64>,
    next_number: i64,
    footnotes: FootnoteFlow<'a>,
    footnote_reflow: Option<&'a FootnoteReflowTrial<'a>>,
    continuous_bands: bool,
    // The immediately following paragraph of a natural oversized keepNext
    // group. Section/block identity prevents continuation across a table,
    // section boundary, or unrelated paragraph.
    oversized_keep_next_tail: Option<(usize, usize)>,
}

impl<'a> FlowCursor<'a> {
    fn start_section(
        &mut self,
        index: usize,
        setup: &PageSection,
        previous: Option<&PageSection>,
    ) -> Result<(), WpsError> {
        setup.require_horizontal_flow()?;
        if self.pages.is_empty() {
            self.next_number = setup.page_number_start.unwrap_or(1);
            return self.page(index, setup);
        }
        let odd = !self.pages.len().is_multiple_of(2);
        let next_columns = setup.column_rectangles(odd)?;
        let same_page = self
            .pages
            .last()
            .is_some_and(|page| page.width == setup.width && page.height == setup.height);
        let same = same_page && self.columns == next_columns;
        if setup.start == SectionStart::Continuous && same {
            if let Some(number) = setup.page_number_start {
                self.next_number = number;
            }
            return Ok(());
        }
        if self.continuous_bands
            && setup.start == SectionStart::Continuous
            && same_page
            && previous.is_some()
            && self.page_body == Some(setup.body_rectangle(odd)?)
            && self.start_continuous_band(setup, next_columns)
        {
            return Ok(());
        }
        if setup.start == SectionStart::NextColumn && same && self.column + 1 < self.columns.len() {
            self.next_column(index, setup)?;
            return Ok(());
        }
        if let Some(previous) = previous {
            self.finish_notes(index - 1, previous)?;
        }
        let next_odd = self.pages.len().is_multiple_of(2);
        if matches!(
            (setup.start, next_odd),
            (SectionStart::EvenPage, true) | (SectionStart::OddPage, false)
        ) {
            let previous = self
                .pages
                .last()
                .ok_or_else(|| invalid("missing previous page"))?;
            self.pages.push(PlannedPage {
                section: previous.section,
                width: previous.width,
                height: previous.height,
                number: self.next_number,
                lines: Vec::new(),
            });
            self.next_number = self.next_number.saturating_add(1);
        }
        if let Some(number) = setup.page_number_start {
            self.next_number = number;
        }
        self.page(index, setup)
    }

    fn start_continuous_band(&mut self, setup: &PageSection, columns: Vec<EmuRect>) -> bool {
        let per_column = self.footnotes.per_column();
        let (top, bottom) = if per_column {
            self.fill_footnotes();
            if self.footnotes.has_pending() {
                return false;
            }
            let end = self.column_note_end();
            (
                self.completed_column_bottom
                    .map_or(end, |previous| previous.max(end)),
                columns[0].bottom,
            )
        } else {
            (
                self.note_text_end(),
                columns[0]
                    .bottom
                    .saturating_sub(self.footnotes.reserved())
                    .saturating_sub(self.footnotes.notice_space(0)),
            )
        };
        if top >= bottom {
            return false;
        }
        if per_column {
            let area = self.note_area();
            let frame = self.note_frame();
            self.footnotes.close_area(area, frame, self.y);
            self.footnotes.end_column_band(area, top);
            self.footnotes.new_area();
            self.note_band += 1;
        }
        self.band_top = (top > columns[0].top).then_some(top);
        self.completed_column_bottom = self.band_top;
        self.columns = columns;
        self.column = 0;
        self.y = self.frame().top;
        self.next_number = setup.page_number_start.unwrap_or(self.next_number);
        true
    }

    fn page(&mut self, index: usize, setup: &PageSection) -> Result<(), WpsError> {
        let odd = self.pages.len().is_multiple_of(2);
        self.open_page(
            index,
            (setup.width, setup.height),
            setup.column_rectangles(odd)?,
            setup.body_rectangle(odd)?,
        )
    }

    fn open_page(
        &mut self,
        index: usize,
        size: (i64, i64),
        columns: Vec<EmuRect>,
        body: EmuRect,
    ) -> Result<(), WpsError> {
        if !self.pages.is_empty() {
            self.close_note_area();
        }
        self.columns = columns;
        self.page_body = Some(body);
        self.column = 0;
        self.band_top = None;
        self.note_band = 0;
        self.completed_column_bottom = None;
        self.page_content_bottom = None;
        self.y = self.frame().top;
        self.footnotes.new_area();
        self.pages.push(PlannedPage {
            section: index,
            width: size.0,
            height: size.1,
            number: self.next_number,
            lines: Vec::new(),
        });
        self.next_number = self.next_number.saturating_add(1);
        self.start_pending_notes()
    }

    fn fill_footnotes(&mut self) {
        let frame = self.note_frame();
        self.footnotes.fill(
            self.note_area(),
            frame,
            frame.bottom.saturating_sub(self.note_text_end()),
        );
    }

    fn note_text_end(&self) -> i64 {
        if self.footnotes.per_column() {
            self.y
        } else {
            self.completed_column_bottom
                .map_or(self.y, |bottom| bottom.max(self.y))
        }
    }

    fn close_note_area(&mut self) {
        self.fill_footnotes();
        let frame = self.note_frame();
        self.footnotes.close_area(
            self.note_area(),
            frame,
            self.page_content_bottom.unwrap_or(frame.top),
        );
    }

    fn start_pending_notes(&mut self) -> Result<(), WpsError> {
        if self.footnotes.has_pending() {
            self.fill_footnotes();
            if self.footnotes.reserved() == 0 {
                return Err(invalid(
                    "footnote continuation band exceeds an empty page frame",
                ));
            }
        }
        Ok(())
    }

    fn finish_notes(&mut self, section: usize, setup: &PageSection) -> Result<(), WpsError> {
        self.fill_footnotes();
        while self.footnotes.has_pending() {
            if self.footnotes.per_column() {
                self.advance(FlowBreak::Column, section, setup)?;
            } else {
                self.page(section, setup)?;
            }
        }
        Ok(())
    }

    fn advance(
        &mut self,
        kind: FlowBreak,
        index: usize,
        setup: &PageSection,
    ) -> Result<(), WpsError> {
        if kind == FlowBreak::Column && self.column + 1 < self.columns.len() {
            self.next_column(index, setup)
        } else {
            self.page(index, setup)
        }
    }

    fn next_column(&mut self, index: usize, setup: &PageSection) -> Result<(), WpsError> {
        let per_column = self.footnotes.per_column();
        if per_column {
            self.close_note_area();
        }
        let end = if per_column && self.continuous_bands {
            self.column_note_end()
        } else {
            self.y
        };
        self.completed_column_bottom = Some(
            self.completed_column_bottom
                .map_or(end, |bottom| bottom.max(end)),
        );
        self.column += 1;
        self.y = self.frame().top;
        if per_column {
            self.footnotes.new_area();
            if self.band_top.is_some() {
                self.fill_footnotes();
                if self.footnotes.has_pending() && self.footnotes.reserved() == 0 {
                    return self.page(index, setup);
                }
            } else {
                self.start_pending_notes()?;
            }
        }
        Ok(())
    }

    fn column_note_end(&self) -> i64 {
        self.y
            .saturating_add(self.footnotes.reserved())
            .saturating_add(self.footnotes.continuation_notice_height())
    }

    fn note_area(&self) -> FootnoteArea {
        FootnoteArea {
            page: self.pages.len() - 1,
            band: self.note_band,
            column: if self.footnotes.per_column() {
                self.column
            } else {
                0
            },
        }
    }

    fn note_frame(&self) -> EmuRect {
        if (self.columns.len() > 1 || self.continuous_bands) && !self.footnotes.per_column() {
            self.page_body.unwrap_or_else(|| self.frame())
        } else {
            self.frame()
        }
    }

    fn frame(&self) -> EmuRect {
        let mut frame = self.columns[self.column];
        if let Some(top) = self.band_top {
            frame.top = top;
        }
        frame
    }

    fn at_top(&self) -> bool {
        self.y == self.frame().top
    }

    fn capacity(&self) -> i64 {
        self.frame().bottom.saturating_sub(self.frame().top)
    }

    fn remaining(&self) -> i64 {
        self.frame()
            .bottom
            .saturating_sub(self.y)
            .saturating_sub(self.footnotes.reserved())
            .saturating_sub(self.footnotes.notice_space(0))
    }

    fn note_separator(&self) -> i64 {
        if self.footnotes.reserved() == 0 {
            self.footnotes.first_separator()
        } else {
            0
        }
    }

    fn extra_body_reservation(&self) -> i64 {
        let Some(trial) = self.footnote_reflow else {
            return 0;
        };
        let floor = trial.floor(self.pages.len() - 1);
        floor
            .saturating_sub(self.footnotes.reserved())
            .saturating_sub(self.footnotes.notice_space(0))
            .max(0)
    }

    fn fits_completed_columns(&self, extra_notes: i128) -> bool {
        extra_notes == 0
            || self.footnotes.per_column()
            || self.completed_column_bottom.is_none_or(|bottom| {
                let reserve = i128::from(self.footnotes.reserved())
                    + i128::from(self.footnotes.notice_space(0))
                    + extra_notes;
                if i128::from(self.frame().bottom) - i128::from(bottom) >= reserve {
                    true
                } else {
                    if let Some(trial) = self.footnote_reflow {
                        trial.propose(self.pages.len() - 1, reserve, self.capacity());
                    }
                    false
                }
            })
    }

    fn flow_paragraph<'p>(
        &mut self,
        section: usize,
        paragraph: usize,
        setup: &PageSection,
        item: &MeasuredParagraph,
        notes: &[AnchoredFootnote<'a>],
        chain: impl Iterator<Item = (&'p MeasuredParagraph, &'p [AnchoredFootnote<'a>])>,
    ) -> Result<(), WpsError>
    where
        'a: 'p,
    {
        let continuing_oversized_chain =
            self.oversized_keep_next_tail.take() == Some((section, paragraph));
        if item.before < 0 || item.after < 0 || item.lines.iter().any(|line| line.height <= 0) {
            return Err(invalid("invalid line height or paragraph spacing"));
        }
        if item.lines.is_empty() {
            return Ok(());
        }
        if item.flow.break_before && (self.column != 0 || !self.at_top() || self.band_top.is_some())
        {
            self.page(section, setup)?;
        }
        // Once an oversized natural group starts on a fresh page, do not
        // reapply the remaining keepNext suffix as a new indivisible group:
        // a suffix that now fits a fresh page could orphan an earlier heading.
        // The individual keepLines rule still applies to each paragraph.
        let (kept, natural_group) = if item.flow.keep_with_next && !continuing_oversized_chain {
            kept_demand(chain, self.note_separator())
        } else if item.flow.keep_lines {
            kept_demand(std::iter::once((item, notes)), self.note_separator())
        } else {
            (NoteDemand::default(), false)
        };
        let missing_separator = if kept.notes > 0 {
            self.footnotes.first_separator() - self.note_separator()
        } else {
            0
        };
        let fresh_height = kept.fresh(&self.footnotes) + i128::from(missing_separator);
        let original = self.columns[self.column];
        // An oversized keepNext chain starts on a fresh page and then flows.
        // Do this at the chain's first paragraph only, not at each remaining
        // heading. Keep the separate multi-column/note/manual-break rules.
        let oversized_plain_chain = item.flow.keep_with_next
            && !continuing_oversized_chain
            && natural_group
            && self.columns.len() == 1
            && self.band_top.is_none()
            && self.footnotes.reserved() == 0
            && !self.footnotes.has_pending()
            && self.footnotes.notice_space(0) == 0
            && self.extra_body_reservation() == 0
            && fresh_height > i128::from(self.capacity());
        if (oversized_plain_chain || continuing_oversized_chain) && item.flow.keep_with_next {
            self.oversized_keep_next_tail = paragraph.checked_add(1).map(|next| (section, next));
        }
        if (oversized_plain_chain && !self.at_top())
            || (self.band_top.is_some()
                && fresh_height > i128::from(self.capacity())
                && fresh_height <= i128::from(original.bottom.saturating_sub(original.top)))
        {
            self.page(section, setup)?;
        } else if fresh_height <= i128::from(self.capacity()) {
            if !self.fits_completed_columns(kept.extra_notes(&self.footnotes)) {
                self.page(section, setup)?;
            } else if !kept.fits(self, self.remaining()) {
                let new_column_budget = self
                    .remaining()
                    .saturating_add(self.y.saturating_sub(self.frame().top));
                if self.extra_body_reservation() > 0 && !kept.fits(self, new_column_budget) {
                    self.page(section, setup)?;
                } else if !self.at_top() {
                    self.advance(FlowBreak::Column, section, setup)?;
                }
            }
        }
        self.paragraph(section, paragraph, setup, item, notes)
    }

    fn table(
        &mut self,
        section: usize,
        block: usize,
        mut advance: impl FnMut(&mut Self) -> Result<(), WpsError>,
        rows: &[MeasuredTableRow<'_>],
        mut notes: &[AnchoredFootnote<'a>],
        output: &mut Vec<PositionedTableRow>,
    ) -> Result<(), WpsError> {
        use MeasuredFootnoteAnchor::TableBand;

        if rows
            .iter()
            .any(|row| row.bands.is_empty() || row.bands.iter().any(|&height| height <= 0))
        {
            return Err(invalid("invalid measured table bands"));
        }
        let floating = self.floating_table_capacity.is_some();
        // A table can move from a shortened section band onto a full page.
        let nominal = self.columns[self.column];
        let capacity = i128::from(
            self.floating_table_capacity
                .unwrap_or_else(|| nominal.bottom.saturating_sub(nominal.top)),
        );
        let separator = self.footnotes.first_separator();
        let headers = rows.iter().take_while(|row| row.repeat_header).count();
        let header_height = rows[..headers]
            .iter()
            .map(MeasuredTableRow::height)
            .fold(0, i64::saturating_add);
        if headers > 0 {
            let header_end = notes.partition_point(|note| {
                note.anchor
                    < TableBand {
                        row: headers,
                        band: 0,
                    }
            });
            let body_end = notes_through(
                notes,
                TableBand {
                    row: headers,
                    band: usize::MAX,
                },
            );
            let body_notes = &notes[header_end..body_end];
            let (body_height, body_notes) = rows.get(headers).map_or((0, &[][..]), |row| {
                let full = row.height();
                if row.cannot_split
                    && note_demand(full, body_notes, separator).fresh(&self.footnotes) <= capacity
                {
                    (full, body_notes)
                } else {
                    let first = notes_through(
                        body_notes,
                        TableBand {
                            row: headers,
                            band: 0,
                        },
                    );
                    (row.bands[0], &body_notes[..first])
                }
            });
            let start_height =
                |separator| {
                    let after_header_separator = if header_end == 0 { separator } else { 0 };
                    note_demand(header_height, &notes[..header_end], separator)
                        .together(note_demand(body_height, body_notes, after_header_separator))
                };
            while start_height(separator).fresh(&self.footnotes) <= capacity
                && !start_height(self.note_separator()).fits(self, self.remaining())
                && (floating
                    || !self.at_top()
                    || self.footnotes.reserved() > 0
                    || self.column > 0
                    || self.band_top.is_some()
                    || self.extra_body_reservation() > 0)
            {
                advance(self)?;
            }
        }

        for (row, item) in rows.iter().enumerate() {
            let (mut row_notes, rest) = notes.split_at(notes_through(
                notes,
                TableBand {
                    row,
                    band: usize::MAX,
                },
            ));
            notes = rest;
            let row_height = item.height();
            let row_fits =
                note_demand(row_height, row_notes, separator).fresh(&self.footnotes) <= capacity;
            let keep = item.cannot_split || row < headers;
            let mut start = 0;
            while start < item.bands.len() {
                let initial_notes = notes_through(row_notes, TableBand { row, band: start });
                let minimum = |separator| {
                    if start == 0 && keep && row_fits {
                        note_demand(row_height, row_notes, separator)
                    } else {
                        note_demand(item.bands[start], &row_notes[..initial_notes], separator)
                    }
                };
                let oversized_kept_row =
                    item.cannot_split && !row_fits && (headers == 0 || row != headers);
                let fits = |cursor: &Self| {
                    minimum(cursor.note_separator()).fits(cursor, cursor.remaining())
                };
                let can_wait_on_empty_column = |cursor: &Self| {
                    floating
                        || cursor.band_top.is_some()
                        || cursor.footnotes.reserved() > 0
                        || (cursor.column > 0 && initial_notes > 0)
                        || (keep && row_fits && cursor.extra_body_reservation() > 0)
                };
                if (!self.at_top() && (start > 0 || !fits(self) || oversized_kept_row))
                    || (can_wait_on_empty_column(self) && !fits(self))
                {
                    advance(self)?;
                    while can_wait_on_empty_column(self) && !fits(self) {
                        advance(self)?;
                    }
                    if row >= headers
                        && minimum(self.note_separator())
                            .fits(self, self.remaining().saturating_sub(header_height))
                    {
                        for (row, header) in rows[..headers].iter().enumerate() {
                            output.push(self.row_fragment(
                                section,
                                block,
                                row,
                                0..header.bands.len(),
                                header.height(),
                                true,
                            ));
                        }
                    }
                }
                let mut height = 0i64;
                let mut demand = NoteDemand::default();
                let mut trial_notes = row_notes;
                let mut separator = self.note_separator();
                let mut end = start;
                for (band, &body_height) in item.bands.iter().enumerate().skip(start) {
                    let (band_notes, rest) =
                        trial_notes.split_at(notes_through(trial_notes, TableBand { row, band }));
                    demand = demand.together(note_demand(body_height, band_notes, separator));
                    if !demand.fits(self, self.remaining()) {
                        break;
                    }
                    if !band_notes.is_empty() {
                        separator = 0;
                    }
                    trial_notes = rest;
                    height = height.saturating_add(body_height);
                    end = band + 1;
                }
                if end == start {
                    if initial_notes != 0 {
                        return Err(invalid(
                            "footnote and reference table band exceed an empty page",
                        ));
                    }
                    // Preserve the existing overflow behavior for an overheight band.
                    height = item.bands[start];
                    end += 1;
                }
                let (placed_notes, rest) =
                    row_notes.split_at(notes_through(row_notes, TableBand { row, band: end - 1 }));
                let frame = self.note_frame();
                for &note in placed_notes {
                    self.footnotes.reference(note, self.note_area(), frame);
                }
                row_notes = rest;
                output.push(self.row_fragment(section, block, row, start..end, height, false));
                start = end;
            }
        }
        Ok(())
    }

    fn row_fragment(
        &mut self,
        section: usize,
        block: usize,
        row: usize,
        bands: Range<usize>,
        height: i64,
        repeated: bool,
    ) -> PositionedTableRow {
        let rect = EmuRect {
            top: self.y,
            bottom: self.y.saturating_add(height),
            ..self.frame()
        };
        self.y = rect.bottom;
        self.record_content_bottom(rect.bottom);
        PositionedTableRow {
            page: self.pages.len() - 1,
            section,
            block,
            row,
            bands,
            column: self.column,
            repeated,
            rect,
        }
    }

    fn paragraph(
        &mut self,
        section: usize,
        paragraph: usize,
        setup: &PageSection,
        item: &MeasuredParagraph,
        mut notes: &[AnchoredFootnote<'a>],
    ) -> Result<(), WpsError> {
        let mut index = 0;
        while index < item.lines.len() {
            if let Some(kind) = item.lines[index].break_before {
                self.advance(kind, section, setup)?;
            }
            let segment = item.lines[index..]
                .iter()
                .enumerate()
                .skip(1)
                .find(|(_, line)| line.break_before.is_some())
                .map_or(item.lines.len(), |(offset, _)| index + offset);
            while index < segment {
                let before = if index == 0 { item.before } else { 0 };
                let budget = self.remaining().saturating_sub(before);
                let mut demand = NoteDemand::default();
                let mut fit = 0;
                let mut trial = notes;
                let mut separator = self.note_separator();
                for (offset, line) in item.lines[index..segment].iter().enumerate() {
                    let (line_notes, rest) = trial.split_at(notes_through(
                        trial,
                        MeasuredFootnoteAnchor::ParagraphLine(index + offset),
                    ));
                    demand = demand.together(note_demand(line.height, line_notes, separator));
                    if !line_notes.is_empty() {
                        separator = 0;
                    }
                    trial = rest;
                    if !demand.fits(self, budget) {
                        break;
                    }
                    fit += 1;
                }
                let left = segment - index;
                if item.flow.widow_control && fit < left {
                    let require_pair = !self.at_top() || self.band_top.is_some();
                    if fit > 1 && left - fit == 1 && (fit > 2 || require_pair) {
                        fit -= 1;
                    }
                    if fit == 1 && require_pair {
                        fit = 0;
                    }
                }
                if fit == 0 && self.at_top() && self.band_top.is_some() {
                    self.page(section, setup)?;
                    continue;
                }
                let first_line_has_note = notes.first().is_some_and(|note| {
                    note.anchor == MeasuredFootnoteAnchor::ParagraphLine(index)
                });
                if fit == 0
                    && (!self.at_top()
                        || self.footnotes.reserved() > 0
                        || (self.column > 0 && first_line_has_note))
                {
                    self.advance(FlowBreak::Column, section, setup)?;
                    continue;
                }
                if fit == 0 && first_line_has_note {
                    return Err(invalid("footnote and reference line exceed an empty page"));
                }
                // A line or an orphan-control pair can exceed an empty frame.
                let end = index + fit.max(1);
                self.y = self.y.saturating_add(before);
                for (offset, measured) in item.lines[index..end].iter().enumerate() {
                    let line = index + offset;
                    let frame = self.frame();
                    while let Some((note, rest)) = notes.split_first() {
                        if note.anchor != MeasuredFootnoteAnchor::ParagraphLine(line) {
                            break;
                        }
                        let note_frame = self.note_frame();
                        self.footnotes
                            .reference(*note, self.note_area(), note_frame);
                        notes = rest;
                    }
                    let bottom = self.y.saturating_add(measured.height);
                    self.record_content_bottom(bottom);
                    let page = self
                        .pages
                        .last_mut()
                        .ok_or_else(|| invalid("missing page frame"))?;
                    page.lines.push(PositionedLine {
                        section,
                        paragraph,
                        line,
                        column: self.column,
                        rect: EmuRect {
                            top: self.y,
                            bottom,
                            ..frame
                        },
                    });
                    self.y = bottom;
                }
                index = end;
                if index < segment {
                    self.advance(FlowBreak::Column, section, setup)?;
                }
            }
        }
        self.y = self.y.saturating_add(item.after);
        Ok(())
    }

    fn record_content_bottom(&mut self, bottom: i64) {
        self.page_content_bottom = Some(
            self.page_content_bottom
                .map_or(bottom, |previous| previous.max(bottom)),
        );
    }
}

fn indivisible_height(paragraph: &MeasuredParagraph) -> i64 {
    if paragraph
        .lines
        .iter()
        .any(|line| line.break_before.is_some())
    {
        return i64::MAX;
    }
    paragraph.lines.iter().fold(
        paragraph.before.saturating_add(paragraph.after),
        |sum, line| sum.saturating_add(line.height),
    )
}

impl MeasuredTableRow<'_> {
    fn height(&self) -> i64 {
        self.bands.iter().copied().fold(0, i64::saturating_add)
    }
}

fn notes_through(notes: &[AnchoredFootnote<'_>], anchor: MeasuredFootnoteAnchor) -> usize {
    notes.partition_point(|note| note.anchor <= anchor)
}

#[derive(Default)]
struct NoteDemand {
    body: i128,
    notes: i128,
    tail: i128,
}

impl NoteDemand {
    fn together(self, next: Self) -> Self {
        Self {
            body: self.body + next.body,
            notes: self.notes + next.notes,
            tail: self.tail + next.tail,
        }
    }

    fn fresh(&self, notes: &FootnoteFlow<'_>) -> i128 {
        self.body + self.notes + i128::from(notes.fresh_notice_space(self.tail))
    }

    fn extra_notes(&self, notes: &FootnoteFlow<'_>) -> i128 {
        self.notes + i128::from(notes.notice_space(self.tail) - notes.notice_space(0))
    }

    fn fits(&self, cursor: &FlowCursor<'_>, budget: i64) -> bool {
        let extra = self.extra_notes(&cursor.footnotes);
        self.body + extra <= i128::from(budget)
            && self.body + i128::from(cursor.extra_body_reservation()) <= i128::from(budget)
            && cursor.fits_completed_columns(extra)
    }
}

fn note_demand(body: i64, notes: &[AnchoredFootnote<'_>], separator: i64) -> NoteDemand {
    let mut demand = NoteDemand {
        body: i128::from(body),
        ..NoteDemand::default()
    };
    if !notes.is_empty() {
        demand.notes = i128::from(separator);
    }
    for &note in notes {
        demand.notes += i128::from(note.bands[0]);
        demand.tail += tail_height(note);
    }
    demand
}

fn kept_demand<'a, 'b: 'a>(
    paragraphs: impl Iterator<Item = (&'a MeasuredParagraph, &'a [AnchoredFootnote<'b>])>,
    mut separator: i64,
) -> (NoteDemand, bool) {
    let mut demand = NoteDemand::default();
    let mut count = 0;
    let mut natural = true;
    for (index, (paragraph, notes)) in paragraphs.enumerate() {
        if index != 0 && paragraph.flow.break_before {
            break;
        }
        count += 1;
        natural &= notes.is_empty()
            && !paragraph.lines.is_empty()
            && paragraph.before >= 0
            && paragraph.after >= 0
            && paragraph
                .lines
                .iter()
                .all(|line| line.height > 0 && line.break_before.is_none());
        demand = demand.together(note_demand(indivisible_height(paragraph), notes, separator));
        if !notes.is_empty() {
            separator = 0;
        }
        if !paragraph.flow.keep_with_next {
            break;
        }
    }
    (demand, natural && count >= 2)
}

fn parse_section(
    node: Option<Node<'_, '_>>,
    ns: &str,
    xml_range: Range<usize>,
    settings: (bool, bool),
) -> Result<PageSection, WpsError> {
    let property = |name| node.and_then(|node| child(node, ns, name));
    let attr = |element, name| property(element).and_then(|node| node.attribute((ns, name)));
    let size = |element, attr_name, default: i64| {
        attr(element, attr_name)
            .map(twips)
            .transpose()
            .map(|value| value.unwrap_or(default * EMU_PER_TWIP))
    };
    let start = match node.and_then(|node| value(node, ns, "type")) {
        Some("continuous") => SectionStart::Continuous,
        Some("nextColumn") => SectionStart::NextColumn,
        Some("oddPage") => SectionStart::OddPage,
        Some("evenPage") => SectionStart::EvenPage,
        _ => SectionStart::NextPage,
    };
    let columns = property("cols");
    let count = attr("cols", "num")
        .and_then(|raw| raw.parse().ok())
        .unwrap_or(1);
    let space = size("cols", "space", 720)?;
    let equal = attr("cols", "equalWidth").is_none_or(on);
    let columns = if equal {
        PageColumns::Equal { count, space }
    } else {
        let cols = columns
            .into_iter()
            .flat_map(|node| node.children())
            .filter(|node| node.has_tag_name((ns, "col")))
            .map(|node| {
                Ok::<_, WpsError>(ColumnWidth {
                    width: twips(
                        node.attribute((ns, "w"))
                            .ok_or_else(|| invalid("missing section column width"))?,
                    )?,
                    space_after: node
                        .attribute((ns, "space"))
                        .map(twips)
                        .transpose()?
                        .unwrap_or(space),
                })
            })
            .collect::<Result<_, _>>()?;
        PageColumns::Custom(cols)
    };
    Ok(PageSection {
        xml_range,
        start,
        width: size("pgSz", "w", 12240)?,
        height: size("pgSz", "h", 15840)?,
        margins: PageMargins {
            left: size("pgMar", "left", 1440)?,
            top: size("pgMar", "top", 1440)?,
            right: size("pgMar", "right", 1440)?,
            bottom: size("pgMar", "bottom", 1440)?,
            header: size("pgMar", "header", 720)?,
            footer: size("pgMar", "footer", 720)?,
            gutter: size("pgMar", "gutter", 0)?,
        },
        columns,
        mirrored_margins: settings.0,
        gutter_at_top: settings.1,
        right_gutter: node.is_some_and(|node| flag(node, ns, "rtlGutter")),
        right_to_left: node.is_some_and(|node| flag(node, ns, "bidi")),
        page_number_start: attr("pgNumType", "start").and_then(|raw| raw.parse().ok()),
        page_number_format: attr("pgNumType", "fmt").map(str::to_owned),
        text_direction: node
            .and_then(|node| value(node, ns, "textDirection"))
            .map(str::to_owned),
    })
}

fn twips(raw: &str) -> Result<i64, WpsError> {
    // Negative vertical margin values allow header/footer overlap in Word.
    // The page body starts at the magnitude of the stored margin.
    let value = grid_twips(raw.trim().trim_start_matches('-'))?;
    Ok(i64::from(value) * EMU_PER_TWIP)
}

fn flag(parent: Node<'_, '_>, ns: &str, tag: &str) -> bool {
    child(parent, ns, tag).is_some_and(|node| node.attribute((ns, "val")).is_none_or(on))
}

fn on(raw: &str) -> bool {
    matches!(raw, "1" | "true" | "on")
}

fn invalid(message: impl Into<String>) -> WpsError {
    WpsFormatError::Inconsistent(message.into()).into()
}
