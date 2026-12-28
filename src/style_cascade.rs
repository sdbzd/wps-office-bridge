//! Resolve stored WordprocessingML properties in formatting precedence order.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ops::Range,
};

use roxmltree::{Document, Node};

use crate::ooxml_numbering::{ListLabels, OoxmlListLabel, numbering_part, signed};
use crate::ooxml_table::{StoryTables, contained, parse_tables};
use crate::word_xml::{WORD_NAMESPACES, child, value};
use crate::{OoxmlWriter, TableCellAddress, WpsError, WpsFormatError, format::xml_text};

use crate::table_conditions::{
    Conditions, EVEN_COL, EVEN_ROW, FIRST_COL, FIRST_ROW, LAST_COL, LAST_ROW, ODD_COL, ODD_ROW,
    STYLE_ORDER, Scope,
};

/// A namespace-qualified formatting property and its XML data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordProperty {
    pub namespace: Option<String>,
    pub name: String,
    pub attributes: BTreeMap<(Option<String>, String), String>,
    pub children: Vec<WordProperty>,
    pub text: Option<String>,
}

impl WordProperty {
    /// A WordprocessingML attribute from either standard namespace.
    #[must_use]
    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes.iter().find_map(|((ns, key), value)| {
            (key == name
                && ns
                    .as_deref()
                    .is_some_and(|ns| WORD_NAMESPACES.contains(&ns)))
            .then_some(value.as_str())
        })
    }
}

/// Composed formatting properties with later applicable values taking precedence.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WordProperties(pub Vec<WordProperty>);

impl WordProperties {
    /// Get a property in either WordprocessingML namespace.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&WordProperty> {
        self.0.iter().find(|p| {
            p.name == name
                && p.namespace
                    .as_deref()
                    .is_some_and(|ns| WORD_NAMESPACES.contains(&ns))
        })
    }
}

/// Computed formatting of a run. The range is in the decoded story XML.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectiveRun {
    pub xml_range: Range<usize>,
    pub properties: WordProperties,
}

/// Computed formatting of a paragraph and its runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectiveParagraph {
    pub xml_range: Range<usize>,
    pub cell: Option<TableCellAddress>,
    /// Effective properties of the table cell containing this paragraph.
    pub cell_properties: Option<WordProperties>,
    pub properties: WordProperties,
    pub runs: Vec<EffectiveRun>,
    /// Character properties for the numbering label, separate from run text.
    pub numbering_mark: WordProperties,
}

/// Effective paragraph formatting and computed numbering labels of an OOXML story.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectiveStory {
    pub paragraphs: Vec<EffectiveParagraph>,
    /// Numbered paragraphs in source order. Match them by XML range.
    pub numbering: Vec<OoxmlListLabel>,
}

/// Composed table properties and row formatting in source order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectiveTable {
    /// Byte range of the table in the decoded story XML.
    pub xml_range: Range<usize>,
    /// Table-wide defaults from the style chain and direct table properties.
    pub properties: WordProperties,
    pub rows: Vec<EffectiveTableRow>,
}

/// Composed row properties and table-wide properties as seen by this row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectiveTableRow {
    /// Byte range of the row in the decoded story XML.
    pub xml_range: Range<usize>,
    /// Row properties from the table style, row conditions, and direct trPr.
    pub properties: WordProperties,
    /// Effective table properties after applying row conditions and tblPrEx.
    pub table_properties: WordProperties,
}

#[derive(Clone, Copy)]
enum Mode {
    Absolute,
    Toggle,
}

impl OoxmlWriter<'_> {
    /// Resolve paragraphs and runs in a Writer story.
    ///
    /// `source` owns the styles and numbering relationships, usually the
    /// main document. `story` may be that document or a header/footer part.
    /// Layers include document defaults, table style and conditions,
    /// numbering indentation, named styles, then direct formatting.
    ///
    /// # Errors
    ///
    /// Returns an error for malformed referenced XML, invalid grids, or
    /// cyclic style inheritance.
    pub fn resolve_formatting(
        &self,
        source: &str,
        story: &str,
    ) -> Result<Vec<EffectiveParagraph>, WpsError> {
        self.resolve_story(source, story, false)
            .map(|story| story.paragraphs)
    }

    /// Resolve paragraph formatting and numbering labels in one pass.
    /// Numbering honors style links, level/start overrides, level restart
    /// rules and configured section restarts.
    ///
    /// # Errors
    /// Returns an error for malformed referenced XML, invalid grids, or
    /// cyclic style or numbering inheritance.
    pub fn resolve_story_formatting(
        &self,
        source: &str,
        story: &str,
    ) -> Result<EffectiveStory, WpsError> {
        self.resolve_story(source, story, true)
    }

    fn resolve_story(
        &self,
        source: &str,
        story: &str,
        collect_labels: bool,
    ) -> Result<EffectiveStory, WpsError> {
        let story_bytes = self.read_part(story)?;
        let story_xml = xml_text(&story_bytes)?;
        let story = parse(&story_xml)?;
        let ns = namespace(story.root_element())?;
        let tables = parse_tables(&story)?;
        let style_bytes = self
            .style_part(source)?
            .map(|name| self.read_part(name))
            .transpose()?;
        let style_xml = style_bytes
            .as_ref()
            .map(|bytes| xml_text(bytes))
            .transpose()?;
        let styles = style_xml.as_deref().map(parse).transpose()?;
        let styles = Styles::new(styles.as_ref())?;
        let numbering_bytes = numbering_part(self, source)?
            .map(|name| self.read_part(name))
            .transpose()?;
        let numbering_xml = numbering_bytes
            .as_ref()
            .map(|bytes| xml_text(bytes))
            .transpose()?;
        let numbering = numbering_xml.as_deref().map(parse).transpose()?;
        let table_nodes: Vec<_> = story
            .descendants()
            .filter(|n| n.has_tag_name((ns, "tbl")))
            .collect();
        let mut result = Vec::new();
        let mut labels = collect_labels.then(ListLabels::default);

        for paragraph in story.descendants().filter(|n| n.has_tag_name((ns, "p"))) {
            let properties = child(paragraph, ns, "pPr");
            let cell_node = paragraph.ancestors().find(|n| n.has_tag_name((ns, "tc")));
            let cell = cell_node.and_then(|n| tables.cells.get(&n.id()).copied());
            let mut paragraph_format = WordProperties::default();
            let mut character_format = WordProperties::default();
            styles.defaults("pPr", &mut paragraph_format);
            styles.defaults("rPr", &mut character_format);
            let cell_properties = if let (Some(address), Some(node)) = (cell, cell_node) {
                let row = node.ancestors().find(|n| n.has_tag_name((ns, "tr")));
                let scopes = [row, child(node, ns, "tcPr"), properties];
                let mut cell_format = apply_table(
                    &styles,
                    &tables,
                    table_nodes[address.table],
                    (address, scopes),
                    ns,
                    &mut paragraph_format,
                    &mut character_format,
                )?;
                merge(&mut cell_format, child(node, ns, "tcPr"), Mode::Absolute);
                Some(cell_format)
            } else {
                None
            };

            let para_chain =
                styles.chain(properties.and_then(|p| value(p, ns, "pStyle")), "paragraph")?;
            let mut list_selector = paragraph_format.clone();
            for &style in &para_chain {
                merge(
                    &mut list_selector,
                    child(style, styles.ns, "pPr"),
                    Mode::Absolute,
                );
            }
            merge(&mut list_selector, properties, Mode::Absolute);
            let mut numbering_mark = WordProperties::default();
            let selected = numbering
                .as_ref()
                .map(|numbering| {
                    select_numbering(numbering, &styles, &list_selector, &para_chain, properties)
                })
                .transpose()?
                .flatten();
            if let Some((_, level, levels)) = &selected
                && let Some(lvl) = levels.level(*level)
            {
                merge(
                    &mut paragraph_format,
                    child(lvl, levels.ns, "pPr"),
                    Mode::Absolute,
                );
                merge(
                    &mut numbering_mark,
                    child(lvl, levels.ns, "rPr"),
                    Mode::Absolute,
                );
            }
            if let Some(labels) = &mut labels {
                labels.paragraph(paragraph, ns, selected);
            }
            for style in para_chain {
                merge(
                    &mut paragraph_format,
                    child(style, styles.ns, "pPr"),
                    Mode::Absolute,
                );
                merge(
                    &mut character_format,
                    child(style, styles.ns, "rPr"),
                    Mode::Toggle,
                );
            }
            merge(&mut paragraph_format, properties, Mode::Absolute);
            let mut runs = Vec::new();
            for run in paragraph.descendants().filter(|n| {
                n.has_tag_name((ns, "r"))
                    && n.ancestors().find(|p| p.has_tag_name((ns, "p"))) == Some(paragraph)
            }) {
                let pr = child(run, ns, "rPr");
                let mut properties = character_format.clone();
                for style in styles.chain(pr.and_then(|p| value(p, ns, "rStyle")), "character")? {
                    merge(
                        &mut properties,
                        child(style, styles.ns, "rPr"),
                        Mode::Toggle,
                    );
                }
                merge(&mut properties, pr, Mode::Absolute);
                runs.push(EffectiveRun {
                    xml_range: run.range(),
                    properties,
                });
            }
            result.push(EffectiveParagraph {
                xml_range: paragraph.range(),
                cell,
                cell_properties,
                properties: paragraph_format,
                runs,
                numbering_mark,
            });
        }
        Ok(EffectiveStory {
            paragraphs: result,
            numbering: labels.map_or_else(Vec::new, |labels| labels.labels),
        })
    }

    /// Resolve the table and row layers of the style cascade. Table and row
    /// indices match `read_tables`. Cell and run layers are available through
    /// `resolve_formatting`.
    ///
    /// # Errors
    /// Returns an error for malformed XML, cyclic styles or invalid table grids.
    pub fn resolve_table_formatting(
        &self,
        source: &str,
        story: &str,
    ) -> Result<Vec<EffectiveTable>, WpsError> {
        let story_bytes = self.read_part(story)?;
        let story_xml = xml_text(&story_bytes)?;
        let story = parse(&story_xml)?;
        let ns = namespace(story.root_element())?;
        let tables = parse_tables(&story)?;
        let style_bytes = self
            .style_part(source)?
            .map(|part| self.read_part(part))
            .transpose()?;
        let style_xml = style_bytes.as_deref().map(xml_text).transpose()?;
        let style_doc = style_xml.as_deref().map(parse).transpose()?;
        let styles = Styles::new(style_doc.as_ref())?;
        let nodes = story.descendants().filter(|n| n.has_tag_name((ns, "tbl")));
        tables
            .tables
            .iter()
            .zip(nodes)
            .map(|(table, node)| {
                let chain = styles.chain(table.style.as_deref(), "table")?;
                let direct_table = child(node, ns, "tblPr");
                let inherited = style_table_properties(&chain, styles.ns);
                let mut properties = inherited.clone();
                merge(&mut properties, direct_table, Mode::Absolute);
                let mut rows = Vec::with_capacity(table.rows.len());
                for (index, row) in contained(node, ns, "tr") {
                    let direct = child(row, ns, "trPr");
                    let exceptions = child(row, ns, "tblPrEx");
                    let mut table_properties = inherited.clone();
                    let mut row_options = properties.clone();
                    merge(&mut row_options, exceptions, Mode::Absolute);
                    let mut conditions = TableLook(&row_options).row(index, table.rows.len());
                    conditions.overlay(direct, ns, Scope::Row)?;
                    let mut row_properties = WordProperties::default();
                    for &style in &chain {
                        merge(
                            &mut row_properties,
                            child(style, styles.ns, "trPr"),
                            Mode::Absolute,
                        );
                    }
                    for layer in conditional_layers(&chain, styles.ns, conditions, ROW_FLAGS) {
                        merge(
                            &mut table_properties,
                            child(layer, styles.ns, "tblPr"),
                            Mode::Absolute,
                        );
                        merge(
                            &mut row_properties,
                            child(layer, styles.ns, "trPr"),
                            Mode::Absolute,
                        );
                    }
                    row_properties
                        .0
                        .retain(|p| p.name != "hidden" || !is_word(p));
                    merge(&mut row_properties, direct, Mode::Absolute);
                    merge(&mut table_properties, direct_table, Mode::Absolute);
                    merge(&mut table_properties, exceptions, Mode::Absolute);
                    rows.push(EffectiveTableRow {
                        xml_range: row.range(),
                        properties: row_properties,
                        table_properties,
                    });
                }
                Ok(EffectiveTable {
                    xml_range: node.range(),
                    properties,
                    rows,
                })
            })
            .collect()
    }
}

struct Styles<'a, 'i> {
    ns: &'a str,
    root: Option<Node<'a, 'i>>,
    by_id: HashMap<&'a str, Node<'a, 'i>>,
    defaults: HashMap<&'a str, Node<'a, 'i>>,
}

impl<'a, 'i> Styles<'a, 'i> {
    fn new(doc: Option<&'a Document<'i>>) -> Result<Self, WpsError> {
        let root = doc.map(Document::root_element);
        let ns = root
            .map(namespace)
            .transpose()?
            .unwrap_or(WORD_NAMESPACES[0]);
        let mut result = Self {
            ns,
            root,
            by_id: HashMap::new(),
            defaults: HashMap::new(),
        };
        if let Some(root) = root {
            if !root.has_tag_name((ns, "styles")) {
                return Err(invalid("expected a styles part"));
            }
            for style in root.children().filter(|n| n.has_tag_name((ns, "style"))) {
                if let Some(id) = style.attribute((ns, "styleId"))
                    && result.by_id.insert(id, style).is_some()
                {
                    return Err(invalid("duplicate style ID"));
                }
                // ECMA-376 Part 1 §17.7.4.17: an omitted style type is
                // paragraph, not an undefined style. This is effective
                // formatting only; the original XML and declared type stay intact.
                let kind = style.attribute((ns, "type")).unwrap_or("paragraph");
                if style.attribute((ns, "default")).is_some_and(on) {
                    // The last style marked default is used when several occur.
                    result.defaults.insert(kind, style);
                }
            }
        }
        Ok(result)
    }

    fn defaults(&self, name: &str, out: &mut WordProperties) {
        let wrapper = if name == "pPr" {
            "pPrDefault"
        } else {
            "rPrDefault"
        };
        let node = self
            .root
            .and_then(|r| child(r, self.ns, "docDefaults"))
            .and_then(|r| child(r, self.ns, wrapper))
            .and_then(|r| child(r, self.ns, name));
        merge(out, node, Mode::Absolute);
    }

    fn chain(&self, requested: Option<&str>, kind: &str) -> Result<Vec<Node<'a, 'i>>, WpsError> {
        let matching = |id: &str| {
            self.by_id
                .get(id)
                .copied()
                .filter(|style| style.attribute((self.ns, "type")).unwrap_or("paragraph") == kind)
        };
        let mut current = requested
            .and_then(matching)
            .or_else(|| self.defaults.get(kind).copied());
        let mut chain = Vec::new();
        let mut seen = HashSet::new();
        while let Some(style) = current {
            if !seen.insert(style.id()) {
                return Err(invalid("cyclic style inheritance"));
            }
            chain.push(style);
            current = value(style, self.ns, "basedOn").and_then(matching);
        }
        chain.reverse();
        Ok(chain)
    }
}

fn apply_table(
    styles: &Styles<'_, '_>,
    tables: &StoryTables,
    table_node: Node<'_, '_>,
    (address, scopes): (TableCellAddress, [Option<Node<'_, '_>>; 3]),
    ns: &str,
    paragraph: &mut WordProperties,
    character: &mut WordProperties,
) -> Result<WordProperties, WpsError> {
    let table = &tables.tables[address.table];
    let cell = &table.rows[address.row].cells[address.cell];
    let chain = styles.chain(table.style.as_deref(), "table")?;
    let mut options = style_table_properties(&chain, styles.ns);
    let mut cell_format = WordProperties::default();
    for &style in &chain {
        merge(paragraph, child(style, styles.ns, "pPr"), Mode::Absolute);
        merge(
            &mut cell_format,
            child(style, styles.ns, "tcPr"),
            Mode::Absolute,
        );
        merge(character, child(style, styles.ns, "rPr"), Mode::Absolute);
    }
    merge(&mut options, child(table_node, ns, "tblPr"), Mode::Absolute);
    merge(
        &mut options,
        scopes[0].and_then(|row| child(row, ns, "tblPrEx")),
        Mode::Absolute,
    );
    let look = TableLook(&options);
    let mut cell_conditions = look.row(address.row, table.rows.len());
    look.add_columns(&mut cell_conditions, &cell.columns, table.column_count);
    cell_conditions.overlay(
        scopes[0].and_then(|row| child(row, ns, "trPr")),
        ns,
        Scope::Row,
    )?;
    cell_conditions.overlay(scopes[1], ns, Scope::Cell)?;
    let mut text_conditions = cell_conditions;
    text_conditions.overlay(scopes[2], ns, Scope::Paragraph)?;

    for layer in conditional_layers(&chain, styles.ns, cell_conditions, u16::MAX) {
        merge(
            &mut cell_format,
            child(layer, styles.ns, "tcPr"),
            Mode::Absolute,
        );
    }
    for layer in conditional_layers(&chain, styles.ns, text_conditions, u16::MAX) {
        merge(paragraph, child(layer, styles.ns, "pPr"), Mode::Absolute);
        merge(character, child(layer, styles.ns, "rPr"), Mode::Absolute);
    }
    Ok(cell_format)
}

const ROW_FLAGS: u16 = FIRST_ROW | LAST_ROW | ODD_ROW | EVEN_ROW;

fn style_table_properties(chain: &[Node<'_, '_>], ns: &str) -> WordProperties {
    let mut properties = WordProperties::default();
    for &style in chain {
        merge(&mut properties, child(style, ns, "tblPr"), Mode::Absolute);
    }
    for layer in conditional_layers(chain, ns, Conditions::default(), 0) {
        merge(&mut properties, child(layer, ns, "tblPr"), Mode::Absolute);
    }
    properties
}

fn conditional_layers<'a, 'i>(
    chain: &'a [Node<'a, 'i>],
    ns: &'a str,
    conditions: Conditions,
    scope: u16,
) -> impl Iterator<Item = Node<'a, 'i>> + 'a {
    std::iter::once(("wholeTable", 0))
        .chain(STYLE_ORDER)
        .filter(move |&(_, flag)| flag == 0 || (scope & flag != 0 && conditions.active(flag)))
        .flat_map(move |(kind, _)| {
            chain.iter().flat_map(move |style| {
                style.children().filter(move |n| {
                    n.has_tag_name((ns, "tblStylePr")) && n.attribute((ns, "type")) == Some(kind)
                })
            })
        })
}

struct TableLook<'a>(&'a WordProperties);

impl TableLook<'_> {
    fn flag(&self, name: &str, bit: u16) -> bool {
        let Some(look) = self.0.get("tblLook") else {
            return false;
        };
        const NAMED: [&str; 6] = [
            "firstRow",
            "lastRow",
            "firstColumn",
            "lastColumn",
            "noHBand",
            "noVBand",
        ];
        if NAMED.into_iter().any(|name| look.attribute(name).is_some()) {
            return look.attribute(name).is_some_and(on);
        }
        look.attribute("val")
            .and_then(|v| u16::from_str_radix(v, 16).ok())
            .is_some_and(|value| value & bit != 0)
    }

    fn band(&self, index: usize, key: &str) -> Option<usize> {
        let width = self
            .0
            .get(key)
            .and_then(|p| p.attribute("val"))
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(1);
        index.checked_div(width)
    }

    fn row(&self, index: usize, count: usize) -> Conditions {
        let first = self.flag("firstRow", 0x20);
        let last = self.flag("lastRow", 0x40);
        let top = first && index == 0;
        let bottom = last && index + 1 == count;
        let mut conditions = Conditions::default();
        conditions.position(FIRST_ROW, top);
        conditions.position(LAST_ROW, bottom);
        if !self.flag("noHBand", 0x200)
            && !top
            && !bottom
            && let Some(band) = self.band(
                index.saturating_sub(usize::from(first)),
                "tblStyleRowBandSize",
            )
        {
            conditions.position(if band % 2 == 0 { ODD_ROW } else { EVEN_ROW }, true);
        }
        conditions
    }

    fn add_columns(&self, conditions: &mut Conditions, columns: &Range<u32>, count: u32) {
        let first = self.flag("firstColumn", 0x80);
        let last = self.flag("lastColumn", 0x100);
        let left = first && columns.start == 0;
        let right = last && columns.end == count;
        conditions.position(FIRST_COL, left);
        conditions.position(LAST_COL, right);
        if !self.flag("noVBand", 0x400)
            && !left
            && !right
            && let Some(band) = self.band(
                (columns.start as usize).saturating_sub(usize::from(first)),
                "tblStyleColBandSize",
            )
        {
            conditions.position(if band % 2 == 0 { ODD_COL } else { EVEN_COL }, true);
        }
    }
}

fn select_numbering<'a, 'i>(
    document: &'a Document<'i>,
    styles: &Styles<'_, '_>,
    selector: &WordProperties,
    paragraph_styles: &[Node<'_, '_>],
    direct: Option<Node<'_, '_>>,
) -> Result<Option<(u32, usize, NumberingLevels<'a, 'i>)>, WpsError> {
    let find_field = |name| {
        selector
            .get("numPr")?
            .children
            .iter()
            .find(|p| p.name == name && is_word(p))?
            .attribute("val")
    };
    let Some(id) = find_field("numId").and_then(number).filter(|&id| id != 0) else {
        return Ok(None);
    };
    let root = document.root_element();
    let ns = namespace(root)?;
    if !root.has_tag_name((ns, "numbering")) {
        return Err(invalid("expected a WordprocessingML numbering part"));
    }
    let Some(instance) = numbered_child(root, ns, "num", "numId", id) else {
        return Ok(None);
    };
    let Some(levels) = NumberingLevels::resolve(root, ns, instance, styles)? else {
        return Ok(None);
    };

    let explicit_level = direct.and_then(|p| {
        let ns = p.tag_name().namespace()?;
        level_index(value(child(p, ns, "numPr")?, ns, "ilvl")?)
    });
    let linked_level = || {
        paragraph_styles.iter().rev().find_map(|style| {
            let name = style.attribute((styles.ns, "styleId"))?;
            (0..9).find(|&level| {
                levels
                    .level(level)
                    .and_then(|node| value(node, ns, "pStyle"))
                    == Some(name)
            })
        })
    };
    let contextual_level = || {
        // An ilvl stored by a named paragraph style is selected from lvl/pStyle
        // instead. Direct paragraph formatting can still name an explicit level.
        if paragraph_styles.iter().any(|style| {
            child(*style, styles.ns, "pPr")
                .and_then(|p| child(p, styles.ns, "numPr"))
                .and_then(|p| value(p, styles.ns, "ilvl"))
                .is_some()
        }) {
            return None;
        }
        find_field("ilvl").and_then(level_index)
    };
    let level = explicit_level
        .or_else(linked_level)
        .or_else(contextual_level)
        .unwrap_or(0);
    Ok(Some((id, level, levels)))
}

fn level_index(raw: &str) -> Option<usize> {
    number(raw).map(|index| index as usize)
}

pub(crate) struct NumberingLevels<'a, 'i> {
    pub(crate) ns: &'a str,
    instances: Vec<Node<'a, 'i>>,
    definition: Node<'a, 'i>,
    pub(crate) restart_after_section: bool,
}

impl<'a, 'i> NumberingLevels<'a, 'i> {
    fn resolve(
        root: Node<'a, 'i>,
        ns: &'a str,
        instance: Node<'a, 'i>,
        styles: &Styles<'_, '_>,
    ) -> Result<Option<Self>, WpsError> {
        let find_definition = |num| {
            value(num, ns, "abstractNumId")
                .and_then(number)
                .and_then(|id| numbered_child(root, ns, "abstractNum", "abstractNumId", id))
        };
        let Some(mut definition) = find_definition(instance) else {
            return Ok(None);
        };
        let mut instances = vec![instance];
        let restart = |node: Node<'_, '_>| {
            node.attribute((
                "http://schemas.microsoft.com/office/word/2012/wordml",
                "restartNumberingAfterBreak",
            ))
            .map(on)
        };
        let mut restart_after_section = restart(definition);
        let mut visited = HashSet::new();
        while let Some(style_id) = value(definition, ns, "numStyleLink") {
            if !visited.insert(definition.id()) {
                return Err(invalid("cyclic numbering style links"));
            }
            let mut bound_num = None;
            if styles
                .by_id
                .get(style_id)
                .is_some_and(|style| style.attribute((styles.ns, "type")) == Some("numbering"))
            {
                bound_num = styles
                    .chain(Some(style_id), "numbering")?
                    .into_iter()
                    .rev()
                    .find_map(|style| {
                        let ppr = child(style, styles.ns, "pPr")?;
                        let numpr = child(ppr, styles.ns, "numPr")?;
                        number(value(numpr, styles.ns, "numId")?)
                    });
            }
            if let Some(id) = bound_num {
                if id == 0 {
                    return Ok(None);
                }
                let Some(linked) = numbered_child(root, ns, "num", "numId", id) else {
                    break;
                };
                let Some(linked_definition) = find_definition(linked) else {
                    break;
                };
                instances.push(linked);
                definition = linked_definition;
            } else {
                let mut providers = root.children().filter(|node| {
                    node.has_tag_name((ns, "abstractNum"))
                        && value(*node, ns, "styleLink") == Some(style_id)
                });
                let Some(provider) = providers.next() else {
                    break;
                };
                if providers.next().is_some() {
                    return Err(invalid(
                        "multiple abstract numbering definitions provide the same numbering style",
                    ));
                }
                definition = provider;
            }
            restart_after_section = restart_after_section.or_else(|| restart(definition));
        }
        Ok(Some(Self {
            ns,
            instances,
            definition,
            restart_after_section: restart_after_section.unwrap_or(false),
        }))
    }

    fn overrides(&self, level: usize) -> impl Iterator<Item = Node<'a, 'i>> + '_ {
        self.instances.iter().filter_map(move |&instance| {
            numbered_child(instance, self.ns, "lvlOverride", "ilvl", level as u32)
        })
    }

    fn base_level(&self, level: usize) -> Option<Node<'a, 'i>> {
        numbered_child(self.definition, self.ns, "lvl", "ilvl", level as u32)
    }

    pub(crate) fn level(&self, level: usize) -> Option<Node<'a, 'i>> {
        // The referencing instance's explicit level wins over linked instances.
        self.overrides(level)
            .find_map(|node| child(node, self.ns, "lvl"))
            .or_else(|| self.base_level(level))
    }

    pub(crate) fn start_override(&self, level: usize) -> Option<i64> {
        for node in self.overrides(level) {
            if let Some(start) = value(node, self.ns, "startOverride").and_then(signed) {
                return Some(start);
            }
            if child(node, self.ns, "lvl").is_some() {
                // Replacing a level also replaces any lower instance start.
                break;
            }
        }
        None
    }

    pub(crate) fn restart_limit(&self, level: usize) -> usize {
        // Word takes lvlRestart from the abstract definition, even if the
        // instance replaces the rest of the level.
        self.base_level(level)
            .and_then(|node| value(node, self.ns, "lvlRestart"))
            .and_then(number)
            .map(|value| value as usize)
            .filter(|&value| value <= level)
            .unwrap_or(level)
    }
}

fn numbered_child<'a, 'i>(
    node: Node<'a, 'i>,
    ns: &str,
    tag: &str,
    key: &str,
    id: u32,
) -> Option<Node<'a, 'i>> {
    node.children()
        .find(|n| n.has_tag_name((ns, tag)) && n.attribute((ns, key)).and_then(number) == Some(id))
}

fn number(raw: &str) -> Option<u32> {
    raw.trim().parse().ok()
}

fn merge(target: &mut WordProperties, node: Option<Node<'_, '_>>, mode: Mode) {
    let Some(node) = node else { return };
    let ns = node.tag_name().namespace();
    for child in node.children().filter(Node::is_element) {
        let name = child.tag_name().name();
        if child.tag_name().namespace() == ns
            && matches!(
                name,
                "pStyle"
                    | "rStyle"
                    | "tblStyle"
                    | "pPrChange"
                    | "rPrChange"
                    | "cnfStyle"
                    | "tblPrChange"
                    | "tblPrExChange"
                    | "trPrChange"
                    | "tcPrChange"
            )
        {
            continue;
        }
        let mut property = read_property(child);
        let old = target.0.iter_mut().find(|p| same_name(p, &property));
        if is_word(&property) && toggle(name) {
            let enabled = property.attribute("val").is_none_or(on);
            let effective = match mode {
                Mode::Toggle if !enabled => continue,
                Mode::Toggle => !old
                    .as_deref()
                    .and_then(|p| p.attribute("val"))
                    .is_some_and(on),
                Mode::Absolute => enabled,
            };
            property.attributes.insert(
                (property.namespace.clone(), "val".into()),
                if effective { "1" } else { "0" }.into(),
            );
        }
        if let Some(old) = old {
            if is_word(&property)
                && matches!(
                    name,
                    "ind"
                        | "spacing"
                        | "rFonts"
                        | "lang"
                        | "numPr"
                        | "pBdr"
                        | "tcBorders"
                        | "tcMar"
                        | "tblBorders"
                        | "tblCellMar"
                        | "tabs"
                )
            {
                merge_compound(old, property);
            } else {
                *old = property;
            }
        } else {
            target.0.push(property);
        }
    }
}

fn merge_compound(old: &mut WordProperty, new: WordProperty) {
    if new.name == "rFonts" {
        // An explicit face replaces the competing theme face, and vice versa.
        for (literal, theme) in [
            ("ascii", "asciiTheme"),
            ("hAnsi", "hAnsiTheme"),
            ("eastAsia", "eastAsiaTheme"),
            ("cs", "cstheme"),
        ] {
            for (raised, lower) in [(literal, theme), (theme, literal)] {
                if new.attribute(raised).is_some() && new.attribute(lower).is_none() {
                    old.attributes.retain(|(_, name), _| name != lower);
                }
            }
        }
    }
    if new.name == "ind" {
        for (higher, lower) in [
            ("hanging", "firstLine"),
            ("firstLine", "hanging"),
            ("hangingChars", "firstLineChars"),
            ("firstLineChars", "hangingChars"),
        ] {
            if new.attribute(higher).is_some() && new.attribute(lower).is_none() {
                old.attributes.retain(|(ns, name), _| {
                    ns.as_deref() != Some(WORD_NAMESPACES[0]) || name != lower
                });
            }
        }
    }
    old.attributes.extend(new.attributes);
    for child in new.children {
        let match_child = |prior: &WordProperty| {
            same_name(prior, &child)
                && (old.name != "tabs" || child.attribute("pos") == prior.attribute("pos"))
        };
        if let Some(prior) = old.children.iter_mut().find(|p| match_child(p)) {
            *prior = child;
        } else {
            old.children.push(child);
        }
    }
}

fn read_property(node: Node<'_, '_>) -> WordProperty {
    WordProperty {
        namespace: canonical_namespace(node.tag_name().namespace()),
        name: node.tag_name().name().to_owned(),
        attributes: node
            .attributes()
            .map(|a| {
                (
                    (canonical_namespace(a.namespace()), a.name().to_owned()),
                    a.value().to_owned(),
                )
            })
            .collect(),
        children: node
            .children()
            .filter(Node::is_element)
            .map(read_property)
            .collect(),
        text: node
            .children()
            .find(Node::is_text)
            .and_then(|n| n.text())
            .map(str::to_owned),
    }
}

fn canonical_namespace(ns: Option<&str>) -> Option<String> {
    ns.map(|ns| {
        if WORD_NAMESPACES.contains(&ns) {
            WORD_NAMESPACES[0]
        } else {
            ns
        }
    })
    .map(str::to_owned)
}

fn same_name(a: &WordProperty, b: &WordProperty) -> bool {
    a.name == b.name && (a.namespace == b.namespace || (is_word(a) && is_word(b)))
}

fn is_word(property: &WordProperty) -> bool {
    property
        .namespace
        .as_deref()
        .is_some_and(|ns| WORD_NAMESPACES.contains(&ns))
}

fn toggle(name: &str) -> bool {
    matches!(
        name,
        "b" | "bCs"
            | "i"
            | "iCs"
            | "caps"
            | "smallCaps"
            | "strike"
            | "outline"
            | "shadow"
            | "emboss"
            | "imprint"
            | "vanish"
    )
}

fn on(value: &str) -> bool {
    matches!(value, "true" | "1" | "on")
}

fn parse(xml: &str) -> Result<Document<'_>, WpsError> {
    Document::parse(xml).map_err(|e| invalid(e.to_string()))
}

fn namespace<'a>(node: Node<'a, '_>) -> Result<&'a str, WpsError> {
    node.tag_name()
        .namespace()
        .filter(|ns| WORD_NAMESPACES.contains(ns))
        .ok_or_else(|| invalid("expected WordprocessingML XML"))
}

fn invalid(message: impl Into<String>) -> WpsError {
    WpsFormatError::Inconsistent(message.into()).into()
}
