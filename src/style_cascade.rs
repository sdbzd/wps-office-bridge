//! Resolve stored WordprocessingML properties in formatting precedence order.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ops::Range,
};

use roxmltree::{Document, Node};

use crate::ooxml_table::{StoryTables, parse_tables};
use crate::word_xml::{WORD_NAMESPACES, child, value};
use crate::{
    OoxmlWriter, RelationshipTarget, TableCellAddress, WpsError, WpsFormatError, format::xml_text,
};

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

        for paragraph in story.descendants().filter(|n| n.has_tag_name((ns, "p"))) {
            let properties = child(paragraph, ns, "pPr");
            let cell_node = paragraph.ancestors().find(|n| n.has_tag_name((ns, "tc")));
            let cell = cell_node.and_then(|n| tables.cells.get(&n.id()).copied());
            let mut paragraph_format = WordProperties::default();
            let mut character_format = WordProperties::default();
            styles.defaults("pPr", &mut paragraph_format);
            styles.defaults("rPr", &mut character_format);
            let cell_properties = if let (Some(address), Some(node)) = (cell, cell_node) {
                let row_pr = node
                    .ancestors()
                    .find(|n| n.has_tag_name((ns, "tr")))
                    .and_then(|row| child(row, ns, "trPr"));
                let scopes = [row_pr, child(node, ns, "tcPr"), properties];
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
            if let Some(numbering) = &numbering {
                apply_numbering(
                    numbering,
                    &styles,
                    (&list_selector, &para_chain, properties),
                    &mut paragraph_format,
                    &mut numbering_mark,
                )?;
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
        Ok(result)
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
                if let Some(kind) = style.attribute((ns, "type"))
                    && style.attribute((ns, "default")).is_some_and(on)
                {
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
                .filter(|style| style.attribute((self.ns, "type")) == Some(kind))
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
    let tbl_pr = child(table_node, ns, "tblPr");
    let mut options = WordProperties::default();
    let mut cell_format = WordProperties::default();
    for &style in &chain {
        merge(
            &mut options,
            child(style, styles.ns, "tblPr"),
            Mode::Absolute,
        );
        merge(paragraph, child(style, styles.ns, "pPr"), Mode::Absolute);
        merge(
            &mut cell_format,
            child(style, styles.ns, "tcPr"),
            Mode::Absolute,
        );
        merge(character, child(style, styles.ns, "rPr"), Mode::Absolute);
    }
    merge(&mut options, tbl_pr, Mode::Absolute);
    let look = options.get("tblLook");
    let flag = |name: &str, bit| {
        look.and_then(|p| p.attribute(name)).map_or_else(
            || {
                look.and_then(|p| p.attribute("val"))
                    .and_then(|v| u16::from_str_radix(v, 16).ok())
                    .is_some_and(|value| value & bit != 0)
            },
            on,
        )
    };
    let first_row = flag("firstRow", 0x20);
    let last_row = flag("lastRow", 0x40);
    let first_col = flag("firstColumn", 0x80);
    let last_col = flag("lastColumn", 0x100);
    let top = first_row && address.row == 0;
    let bottom = last_row && address.row + 1 == table.rows.len();
    let left = first_col && cell.columns.start == 0;
    let right = last_col && cell.columns.end == table.column_count;
    let band = |key| {
        options
            .get(key)
            .and_then(|p| p.attribute("val"))
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|&n| n != 0)
            .unwrap_or(1)
    };
    let h_band = address.row.saturating_sub(usize::from(first_row)) / band("tblStyleRowBandSize");
    let v_band = (cell.columns.start as usize).saturating_sub(usize::from(first_col))
        / band("tblStyleColBandSize");
    let mut cell_conditions = Conditions::default();
    for (flag, enabled) in [
        (FIRST_ROW, top),
        (LAST_ROW, bottom),
        (FIRST_COL, left),
        (LAST_COL, right),
        (
            ODD_ROW,
            !flag("noHBand", 0x200) && !top && !bottom && h_band % 2 == 0,
        ),
        (
            EVEN_ROW,
            !flag("noHBand", 0x200) && !top && !bottom && h_band % 2 != 0,
        ),
        (
            ODD_COL,
            !flag("noVBand", 0x400) && !left && !right && v_band % 2 == 0,
        ),
        (
            EVEN_COL,
            !flag("noVBand", 0x400) && !left && !right && v_band % 2 != 0,
        ),
    ] {
        cell_conditions.position(flag, enabled);
    }
    cell_conditions.overlay(scopes[0], ns, Scope::Row)?;
    cell_conditions.overlay(scopes[1], ns, Scope::Cell)?;
    let mut text_conditions = cell_conditions;
    text_conditions.overlay(scopes[2], ns, Scope::Paragraph)?;

    for (kind, flag) in std::iter::once(("wholeTable", 0)).chain(STYLE_ORDER) {
        let cell_enabled = flag == 0 || cell_conditions.active(flag);
        let text_enabled = flag == 0 || text_conditions.active(flag);
        if !cell_enabled && !text_enabled {
            continue;
        }
        for &style in &chain {
            for layer in style.children().filter(|n| {
                n.has_tag_name((styles.ns, "tblStylePr"))
                    && n.attribute((styles.ns, "type")) == Some(kind)
            }) {
                if cell_enabled {
                    merge(
                        &mut cell_format,
                        child(layer, styles.ns, "tcPr"),
                        Mode::Absolute,
                    );
                }
                if text_enabled {
                    merge(paragraph, child(layer, styles.ns, "pPr"), Mode::Absolute);
                    merge(character, child(layer, styles.ns, "rPr"), Mode::Absolute);
                }
            }
        }
    }
    Ok(cell_format)
}

fn numbering_part<'a>(
    writer: &'a OoxmlWriter<'_>,
    source: &str,
) -> Result<Option<&'a str>, WpsError> {
    let relationships = writer.relationships(Some(source))?;
    let mut matches = relationships.iter().filter(|r| {
        matches!(
            r.relationship_type.as_str(),
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering"
                | "http://purl.oclc.org/ooxml/officeDocument/relationships/numbering"
        )
    });
    let Some(rel) = matches.next() else {
        return Ok(None);
    };
    if matches.next().is_some() {
        return Err(invalid("ambiguous numbering relationship"));
    }
    let RelationshipTarget::Internal {
        part,
        fragment: None,
    } = &rel.target
    else {
        return Err(invalid("invalid numbering target"));
    };
    writer
        .resolve_part_name(part)?
        .map(Some)
        .ok_or_else(|| WpsFormatError::MissingStream(part.clone()).into())
}

fn apply_numbering(
    document: &Document<'_>,
    styles: &Styles<'_, '_>,
    (selector, paragraph_styles, direct): (&WordProperties, &[Node<'_, '_>], Option<Node<'_, '_>>),
    out: &mut WordProperties,
    mark: &mut WordProperties,
) -> Result<(), WpsError> {
    let find_field = |name| {
        selector
            .get("numPr")?
            .children
            .iter()
            .find(|p| p.name == name && is_word(p))?
            .attribute("val")
    };
    let Some(id) = find_field("numId").and_then(number).filter(|&id| id != 0) else {
        return Ok(());
    };
    let root = document.root_element();
    let ns = namespace(root)?;
    if !root.has_tag_name((ns, "numbering")) {
        return Err(invalid("expected a WordprocessingML numbering part"));
    }
    let Some(instance) = numbered_child(root, ns, "num", "numId", id) else {
        return Ok(());
    };
    let Some(levels) = NumberingLevels::resolve(root, ns, instance, styles)? else {
        return Ok(());
    };

    let explicit_level = direct.and_then(|p| {
        let ns = p.tag_name().namespace()?;
        number(value(child(p, ns, "numPr")?, ns, "ilvl")?)
    });
    let linked_level = || {
        paragraph_styles.iter().rev().find_map(|style| {
            let name = style.attribute((styles.ns, "styleId"))?;
            (0..9u32).find(|&level| {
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
        find_field("ilvl").and_then(number)
    };
    let level = explicit_level
        .or_else(linked_level)
        .or_else(contextual_level)
        .unwrap_or(0);
    if let Some(lvl) = levels.level(level) {
        merge(out, child(lvl, ns, "pPr"), Mode::Absolute);
        merge(mark, child(lvl, ns, "rPr"), Mode::Absolute);
    }
    Ok(())
}

struct NumberingLevels<'a, 'i> {
    ns: &'a str,
    instances: Vec<Node<'a, 'i>>,
    definition: Node<'a, 'i>,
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
        }
        Ok(Some(Self {
            ns,
            instances,
            definition,
        }))
    }

    fn level(&self, level: u32) -> Option<Node<'a, 'i>> {
        // The referencing instance's explicit level wins over linked instances.
        self.instances
            .iter()
            .find_map(|&instance| {
                numbered_child(instance, self.ns, "lvlOverride", "ilvl", level)
                    .and_then(|node| child(node, self.ns, "lvl"))
            })
            .or_else(|| numbered_child(self.definition, self.ns, "lvl", "ilvl", level))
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
                "pStyle" | "rStyle" | "tblStyle" | "pPrChange" | "rPrChange" | "cnfStyle"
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
                        | "tblLook"
                        | "numPr"
                        | "pBdr"
                        | "tcBorders"
                        | "tcMar"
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
