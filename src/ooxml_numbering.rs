//! Counter state and label text for WordprocessingML numbering.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use roxmltree::{Document, Node, NodeId};

use crate::format::xml_text;
use crate::list_label::{ListSuffix, format_number};
use crate::style_cascade::NumberingLevels;
use crate::word_xml::{WORD_NAMESPACES, child, related_part, value};
use crate::{OoxmlWriter, Relationship, WpsError, WpsFormatError};

/// A numbered paragraph of an OOXML story.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OoxmlListLabel {
    /// Paragraph range in the decoded XML of the story.
    pub xml_range: Range<usize>,
    /// The referencing list instance (w:numId).
    pub num_id: u32,
    /// Zero-based list level.
    pub level: usize,
    /// Counter value at this level. Bullet and unnumbered levels have none.
    pub number: Option<i64>,
    /// Text before the suffix. None indicates an unsupported number format.
    pub text: Option<String>,
    /// Original level-text template.
    pub template: String,
    /// Stored number format (w:numFmt), or decimal when omitted.
    pub number_format: String,
    /// Stored label justification (w:lvlJc), when present.
    pub justification: Option<String>,
    pub suffix: ListSuffix,
    /// Numbering part picture bullet ID, if one is associated with the level.
    pub picture_bullet_id: Option<u32>,
}

/// A picture-bullet definition and its drawing resources.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OoxmlPictureBullet {
    /// ID used in `OoxmlListLabel::picture_bullet_id`.
    pub id: u32,
    /// Decoded XML byte range in the numbering part.
    pub xml_range: Range<usize>,
    /// Numbering part that owns this picture definition and relationships.
    pub part: String,
    /// Original XML fragment, whose prefixes may be declared on ancestors.
    pub xml: String,
    /// Referenced relationships of the numbering part, in first-use order.
    pub resources: Vec<Relationship>,
}

impl OoxmlWriter<'_> {
    /// Read a document's VML or DrawingML picture-bullet definitions and the
    /// numbering part relationships used by each definition.
    ///
    /// # Errors
    /// Returns an error for malformed numbering XML, duplicate picture IDs,
    /// or references to absent relationships.
    pub fn read_picture_bullets(&self, source: &str) -> Result<Vec<OoxmlPictureBullet>, WpsError> {
        let Some(part) = numbering_part(self, source)? else {
            return Ok(Vec::new());
        };
        let bytes = self.read_part(part)?;
        let xml = xml_text(&bytes)?;
        let doc = Document::parse(&xml).map_err(|err| invalid(&err.to_string()))?;
        let root = doc.root_element();
        let ns = WORD_NAMESPACES
            .into_iter()
            .find(|ns| root.has_tag_name((*ns, "numbering")))
            .ok_or_else(|| invalid("expected a WordprocessingML numbering part"))?;
        let pictures = root
            .children()
            .filter(|node| node.has_tag_name((ns, "numPicBullet")));
        let relationships = self.relationships(Some(part))?;
        let mut seen = HashSet::new();
        let mut result = Vec::new();
        for node in pictures {
            let id = node
                .attribute((ns, "numPicBulletId"))
                .and_then(|id| id.trim().parse().ok())
                .ok_or_else(|| invalid("missing or invalid picture bullet ID"))?;
            if !seen.insert(id) {
                return Err(invalid("duplicate picture bullet ID"));
            }
            let mut refs = HashSet::new();
            let mut resources = Vec::new();
            for attr in node
                .descendants()
                .filter(Node::is_element)
                .flat_map(|node| node.attributes())
            {
                if is_resource(attr.namespace(), attr.name()) && refs.insert(attr.value()) {
                    let relationship = relationships
                        .iter()
                        .find(|rel| rel.id == attr.value())
                        .ok_or_else(|| {
                            invalid("picture bullet references an absent relationship")
                        })?;
                    resources.push(relationship.clone());
                }
            }
            result.push(OoxmlPictureBullet {
                id,
                xml_range: node.range(),
                part: part.to_owned(),
                xml: xml[node.range()].to_owned(),
                resources,
            });
        }
        Ok(result)
    }
}

pub(crate) fn numbering_part<'a>(
    writer: &'a OoxmlWriter<'_>,
    source: &str,
) -> Result<Option<&'a str>, WpsError> {
    let relationships = writer.relationships(Some(source))?;
    related_part(writer, &relationships, "numbering")
}

fn is_resource(namespace: Option<&str>, name: &str) -> bool {
    match namespace {
        Some(
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
            | "http://purl.oclc.org/ooxml/officeDocument/relationships",
        ) => matches!(name, "id" | "embed" | "link"),
        Some("urn:schemas-microsoft-com:office:office") => name == "relid",
        _ => false,
    }
}

fn invalid(message: &str) -> WpsError {
    WpsFormatError::Inconsistent(message.into()).into()
}

#[derive(Default)]
pub(crate) struct ListLabels {
    counters: HashMap<(Option<NodeId>, u32), ListState>,
    pub(crate) labels: Vec<OoxmlListLabel>,
}

#[derive(Default)]
struct ListState {
    numbers: [Option<i64>; 9],
    restart_after_section: bool,
}

impl ListLabels {
    pub(crate) fn paragraph(
        &mut self,
        paragraph: Node<'_, '_>,
        ns: &str,
        selection: Option<(u32, usize, NumberingLevels<'_, '_>)>,
    ) {
        let ancestors = || {
            paragraph
                .ancestors()
                .filter(|node| node.tag_name().namespace() == Some(ns))
        };
        if ancestors().any(|node| matches!(node.tag_name().name(), "del" | "moveFrom")) {
            return;
        }
        let scope = ancestors()
            .find(|node| {
                matches!(
                    node.tag_name().name(),
                    "txbxContent" | "footnote" | "endnote" | "comment"
                )
            })
            .map(|node| node.id());

        if let Some((num_id, index, levels)) = selection {
            let state = self.counters.entry((scope, num_id)).or_default();
            state.restart_after_section = levels.restart_after_section;
            if let Some(label) = state.advance(paragraph.range(), num_id, index, &levels) {
                self.labels.push(label);
            }
        }
        if scope.is_none()
            && child(paragraph, ns, "pPr")
                .and_then(|p| child(p, ns, "sectPr"))
                .is_some()
            && ancestors().any(|node| node.tag_name().name() == "body")
            && !ancestors().any(|node| node.tag_name().name() == "tc")
        {
            self.counters
                .retain(|(scope, _), state| scope.is_some() || !state.restart_after_section);
        }
    }
}

impl ListState {
    fn advance(
        &mut self,
        xml_range: Range<usize>,
        num_id: u32,
        index: usize,
        levels: &NumberingLevels<'_, '_>,
    ) -> Option<OoxmlListLabel> {
        let ns = levels.ns;
        let defs = std::array::from_fn::<_, 9, _>(|index| levels.level(index));
        let current = defs.get(index).copied().flatten()?;
        let field = |node, name| value(node, ns, name);
        let starting = |level: usize| {
            levels
                .start_override(level)
                .or_else(|| field(defs[level]?, "start").and_then(signed))
                .unwrap_or(0)
        };
        for (level, def) in defs.iter().enumerate() {
            if def.is_none() {
                continue;
            }
            if level < index {
                self.numbers[level].get_or_insert_with(|| starting(level));
            } else if level > index && index < levels.restart_limit(level) {
                self.numbers[level] = None;
            }
        }
        let number = self.numbers[index].map_or_else(|| starting(index), |n| n.saturating_add(1));
        self.numbers[index] = Some(number);
        let number_format = |node| field(node, "numFmt").unwrap_or("decimal");
        let legal = child(current, ns, "isLgl").is_some_and(|node| {
            node.attribute((ns, "val"))
                .is_none_or(|value| matches!(value, "true" | "on" | "1"))
        });
        let template = field(current, "lvlText").unwrap_or_default();
        let format = number_format(current);
        let text = if format == "bullet" {
            Some(template.to_owned())
        } else {
            expand_template(template, index, |level| {
                let (Some(def), Some(count)) = (defs[level], self.numbers[level]) else {
                    return Some(String::new());
                };
                let format = number_format(def);
                let format = if legal && !matches!(format, "none" | "bullet") {
                    "decimal"
                } else {
                    format
                };
                format_number(format, count)
            })
        };
        let suffix = match field(current, "suff") {
            Some("space") => ListSuffix::Space,
            Some("nothing") => ListSuffix::Nothing,
            _ => ListSuffix::Tab,
        };
        Some(OoxmlListLabel {
            xml_range,
            num_id,
            level: index,
            number: (!matches!(format, "bullet" | "none")).then_some(number),
            text,
            template: template.to_owned(),
            number_format: format.to_owned(),
            justification: field(current, "lvlJc").map(str::to_owned),
            suffix,
            picture_bullet_id: field(current, "lvlPicBulletId")
                .and_then(|id| id.trim().parse().ok()),
        })
    }
}

fn expand_template(
    template: &str,
    index: usize,
    mut number: impl FnMut(usize) -> Option<String>,
) -> Option<String> {
    let mut then = template.chars().peekable();
    let mut text = String::new();
    while let Some(ch) = then.next() {
        if ch == '%'
            && let Some(&digit @ '1'..='9') = then.peek()
        {
            then.next();
            let level = (digit as u8 - b'1') as usize;
            if level <= index {
                text.push_str(&number(level)?);
            }
        } else {
            text.push(ch);
        }
    }
    Some(text)
}

pub(crate) fn signed(raw: &str) -> Option<i64> {
    raw.trim().parse().ok()
}
