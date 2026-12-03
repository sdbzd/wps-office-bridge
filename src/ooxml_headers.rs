//! WordprocessingML header and footer story references and package edits.

use roxmltree::{Document, Node};

use crate::format::xml_text;
use crate::ooxml::encode_xml;
use crate::word_xml::{WORD_NAMESPACES, child};
use crate::{
    HeaderFooterSlot as Slot, OoxmlWriter, Relationship, RelationshipTarget, SectionHeaders,
    WpsError, WpsFormatError,
};

const REL_NAMESPACES: [&str; 2] = [
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
    "http://purl.oclc.org/ooxml/officeDocument/relationships",
];

/// A header or footer part reachable from the main document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OoxmlHeaderFooter {
    /// Canonical package path. Use it with formatting, table and XML APIs.
    pub part: String,
    /// The main document's relationship ID.
    pub relationship_id: String,
}

impl OoxmlWriter<'_> {
    /// Read current section header and footer references and their inherited
    /// values, in document order. Section indices are zero-based.
    ///
    /// # Errors
    /// Returns an error for malformed section XML, settings or relationships,
    /// including missing or mistyped story targets.
    pub fn read_section_headers(
        &self,
        source: &str,
    ) -> Result<Vec<SectionHeaders<OoxmlHeaderFooter>>, WpsError> {
        let bytes = self.read_part(source)?;
        let xml = xml_text(&bytes)?;
        let doc = parse(&xml)?;
        let (body, ns) = document_body(&doc)?;
        let relationships = self.relationships(Some(source))?;
        let even = self.even_headers(&relationships)?;
        let mut sections = Vec::new();
        for section in section_nodes(body, ns) {
            let mut declared = std::array::from_fn(|_| None);
            let mut first = false;
            if let Some(section) = section {
                first = toggle(section, ns, "titlePg")?;
                for (slot, node) in references(section, ns)? {
                    let id = node
                        .attribute((relationship_ns(ns), "id"))
                        .ok_or_else(|| invalid("header/footer reference has no relationship ID"))?;
                    declared[slot.index()] = Some(self.header_target(&relationships, id, slot)?);
                }
            }
            sections.push(SectionHeaders::new(first, even, declared, sections.last()));
        }
        Ok(sections)
    }

    /// Bind a section slot to an existing header/footer relationship, or pass
    /// `None` to inherit the slot. Existing parts and relationships are kept
    /// so other sections and their outgoing relationships retain their data.
    ///
    /// # Errors
    /// Returns an error for an invalid section, relationship, XML or a signed package.
    pub fn set_section_header(
        &mut self,
        source: &str,
        section: usize,
        slot: Slot,
        id: Option<&str>,
    ) -> Result<(), WpsError> {
        if let Some(id) = id {
            self.header_target(&self.relationships(Some(source))?, id, slot)?;
        }
        self.edit_header_reference(source, section, slot, id)
    }

    /// Add a new header/footer part and assign it to a section slot in one
    /// operation. Supply a matching WordprocessingML header or footer XML
    /// payload. Use the existing XML APIs for subsequent content edits.
    ///
    /// # Errors
    /// Returns an error for invalid XML, metadata, an existing part or ID,
    /// an invalid section, or a signed package.
    pub fn insert_section_header(
        &mut self,
        source: &str,
        section: usize,
        slot: Slot,
        part: &str,
        id: &str,
        payload: Vec<u8>,
    ) -> Result<(), WpsError> {
        let (_, ns) = document_body(&parse(&xml_text(&self.read_part(source)?)?)?)?;
        story_payload(&payload, slot, Some(ns))?;
        let kind = kind(slot);
        let content_type =
            format!("application/vnd.openxmlformats-officedocument.wordprocessingml.{kind}+xml");
        let relationship = format!("{}/{kind}", relationship_ns(ns));
        self.transaction(|writer| {
            writer.insert_related_part(source, part, payload, &content_type, id, &relationship)?;
            writer.edit_header_reference(source, section, slot, Some(id))
        })
    }

    /// Enable or disable a section's separate first-page stories.
    ///
    /// # Errors
    /// Returns an error for a missing section, invalid XML, or a signed package.
    pub fn set_first_page_headers(
        &mut self,
        source: &str,
        index: usize,
        enabled: bool,
    ) -> Result<(), WpsError> {
        self.require_unsigned()?;
        let bytes = self.read_part(source)?.into_owned();
        let xml = xml_text(&bytes)?;
        let doc = parse(&xml)?;
        let (body, ns) = document_body(&doc)?;
        let section = *section_nodes(body, ns)
            .get(index)
            .ok_or_else(|| WpsError::Write(format!("unknown section {index}")))?;
        let mut updated = xml.to_string();
        if let Some(section) = section {
            let before = section.children().find(|child| {
                child.tag_name().namespace() == Some(ns)
                    && matches!(
                        child.tag_name().name(),
                        "textDirection"
                            | "bidi"
                            | "rtlGutter"
                            | "docGrid"
                            | "printerSettings"
                            | "sectPrChange"
                    )
            });
            set_toggle(&mut updated, section, ns, "titlePg", enabled, before)?;
        } else if enabled {
            let element = toggle_element(ns, "titlePg");
            append_child(
                &mut updated,
                body,
                &format!("<w:sectPr xmlns:w=\"{ns}\">{element}</w:sectPr>"),
            )?;
        }
        self.write_story_edit(source, &bytes, &xml, updated)
    }

    /// Enable or disable separate even-page stories for the document. If it
    /// has no settings relationship, enabling the option creates one.
    ///
    /// # Errors
    /// Returns an error for invalid XML, package metadata, or a signed package.
    pub fn set_even_page_headers(&mut self, source: &str, enabled: bool) -> Result<(), WpsError> {
        self.require_unsigned()?;
        let relationships = self.relationships(Some(source))?;
        if let Some(part) = self.settings_target(&relationships)?.map(str::to_owned) {
            let bytes = self.read_part(&part)?.into_owned();
            let xml = xml_text(&bytes)?;
            let doc = parse(&xml)?;
            let root = doc.root_element();
            let ns = word_namespace(root, "settings")?;
            let mut updated = xml.to_string();
            let before = root.children().filter(Node::is_element).find(|child| {
                child.tag_name().namespace() != Some(ns)
                    || !EARLY_SETTINGS.contains(&child.tag_name().name())
            });
            set_toggle(&mut updated, root, ns, "evenAndOddHeaders", enabled, before)?;
            return self.write_story_edit(&part, &bytes, &xml, updated);
        }
        let (_, ns) = document_body(&parse(&xml_text(&self.read_part(source)?)?)?)?;
        if !enabled {
            return Ok(());
        }
        let dir = source
            .rsplit_once('/')
            .map_or(String::new(), |(dir, _)| format!("{dir}/"));
        let mut index = 1;
        let (part, id) = loop {
            let part = format!("{dir}settings{index}.xml");
            let id = format!("rIdHeaderSettings{index}");
            if self.resolve_part_name(&part)?.is_none()
                && relationships.iter().all(|rel| rel.id != id)
            {
                break (part, id);
            }
            index += 1;
        };
        let payload = format!("<w:settings xmlns:w=\"{ns}\"><w:evenAndOddHeaders/></w:settings>");
        self.insert_related_part(
            source,
            &part,
            payload.into_bytes(),
            "application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml",
            &id,
            &format!("{}/settings", relationship_ns(ns)),
        )
    }

    fn related_target(&self, relationship: &Relationship) -> Result<&str, WpsError> {
        let RelationshipTarget::Internal {
            part,
            fragment: None,
        } = &relationship.target
        else {
            return Err(invalid(
                "expected an internal story relationship without a fragment",
            ));
        };
        self.resolve_part_name(part)?
            .ok_or_else(|| WpsFormatError::MissingStream(part.clone()).into())
    }

    fn header_target(
        &self,
        relationships: &[Relationship],
        id: &str,
        slot: Slot,
    ) -> Result<OoxmlHeaderFooter, WpsError> {
        let relationship = relationships
            .iter()
            .find(|rel| rel.id == id)
            .filter(|rel| is_relationship(rel, kind(slot)))
            .ok_or_else(|| {
                invalid(format!(
                    "missing or mismatched header/footer relationship {id}"
                ))
            })?;
        let part = self.related_target(relationship)?;
        story_payload(&self.read_part(part)?, slot, None)?;
        Ok(OoxmlHeaderFooter {
            part: part.to_owned(),
            relationship_id: id.to_owned(),
        })
    }

    fn settings_target(&self, relationships: &[Relationship]) -> Result<Option<&str>, WpsError> {
        let mut matches = relationships
            .iter()
            .filter(|rel| is_relationship(rel, "settings"));
        let first = matches.next();
        if matches.next().is_some() {
            return Err(invalid("ambiguous settings relationships"));
        }
        first.map(|rel| self.related_target(rel)).transpose()
    }

    fn even_headers(&self, relationships: &[Relationship]) -> Result<bool, WpsError> {
        let Some(part) = self.settings_target(relationships)? else {
            return Ok(false);
        };
        let bytes = self.read_part(part)?;
        let xml = xml_text(&bytes)?;
        let doc = parse(&xml)?;
        let root = doc.root_element();
        let ns = word_namespace(root, "settings")?;
        toggle(root, ns, "evenAndOddHeaders")
    }

    fn edit_header_reference(
        &mut self,
        source: &str,
        index: usize,
        slot: Slot,
        id: Option<&str>,
    ) -> Result<(), WpsError> {
        self.require_unsigned()?;
        let bytes = self.read_part(source)?.into_owned();
        let xml = xml_text(&bytes)?;
        let doc = parse(&xml)?;
        let (body, ns) = document_body(&doc)?;
        let section = *section_nodes(body, ns)
            .get(index)
            .ok_or_else(|| WpsError::Write(format!("unknown section {index}")))?;
        let mut updated = xml.to_string();
        let element = id.map(|id| reference_element(slot, ns, id));
        if let Some(section) = section {
            let refs = references(section, ns)?;
            if let Some((_, old)) = refs.iter().find(|(current, _)| *current == slot) {
                if id.is_some() && old.attribute((relationship_ns(ns), "id")) == id {
                    return Ok(());
                }
                if let Some(id) = id
                    && let Some(attr) = old.attributes().find(|attr| {
                        attr.name() == "id" && attr.namespace() == Some(relationship_ns(ns))
                    })
                {
                    updated.replace_range(attr.range_value(), &escape_id(id));
                } else {
                    updated.replace_range(old.range(), element.as_deref().unwrap_or(""));
                }
            } else if let Some(element) = element {
                // Header/footer references precede all other section properties.
                if let Some(first) = section.children().find(Node::is_element) {
                    updated.insert_str(first.range().start, &element);
                } else {
                    append_child(&mut updated, section, &element)?;
                }
            } else {
                return Ok(());
            }
        } else if let Some(element) = element {
            append_child(
                &mut updated,
                body,
                &format!("<w:sectPr xmlns:w=\"{ns}\">{element}</w:sectPr>"),
            )?;
        } else {
            return Ok(());
        }
        self.write_story_edit(source, &bytes, &xml, updated)
    }

    fn write_story_edit(
        &mut self,
        part: &str,
        bytes: &[u8],
        xml: &str,
        updated: String,
    ) -> Result<(), WpsError> {
        if updated == xml {
            return Ok(());
        }
        parse(&updated)?;
        self.replace_part(part, encode_xml(bytes, updated))
    }
}

// CT_Settings children that precede evenAndOddHeaders.
const EARLY_SETTINGS: &[&str] = &[
    "writeProtection",
    "view",
    "zoom",
    "removePersonalInformation",
    "removeDateAndTime",
    "doNotDisplayPageBoundaries",
    "displayBackgroundShape",
    "printPostScriptOverText",
    "printFractionalCharacterWidth",
    "printFormsData",
    "embedTrueTypeFonts",
    "embedSystemFonts",
    "saveSubsetFonts",
    "saveFormsData",
    "mirrorMargins",
    "alignBordersAndEdges",
    "bordersDoNotSurroundHeader",
    "bordersDoNotSurroundFooter",
    "gutterAtTop",
    "hideSpellingErrors",
    "hideGrammaticalErrors",
    "activeWritingStyle",
    "proofState",
    "formsDesign",
    "attachedTemplate",
    "linkStyles",
    "stylePaneFormatFilter",
    "stylePaneSortMethod",
    "documentType",
    "mailMerge",
    "revisionView",
    "trackRevisions",
    "doNotTrackMoves",
    "doNotTrackFormatting",
    "documentProtection",
    "autoFormatOverride",
    "styleLockTheme",
    "styleLockQFSet",
    "defaultTabStop",
    "autoHyphenation",
    "consecutiveHyphenLimit",
    "hyphenationZone",
    "doNotHyphenateCaps",
    "showEnvelope",
    "summaryLength",
    "clickAndTypeStyle",
    "defaultTableStyle",
];

fn toggle_element(ns: &str, name: &str) -> String {
    format!("<w:{name} xmlns:w=\"{ns}\"/>")
}

fn set_toggle(
    xml: &mut String,
    parent: Node<'_, '_>,
    ns: &str,
    name: &str,
    enabled: bool,
    before: Option<Node<'_, '_>>,
) -> Result<(), WpsError> {
    if toggle(parent, ns, name)? == enabled {
        return Ok(());
    }
    if let Some(old) = child(parent, ns, name) {
        if let Some(attr) = old
            .attributes()
            .find(|attr| attr.name() == "val" && attr.namespace() == Some(ns))
        {
            xml.replace_range(attr.range_value(), if enabled { "1" } else { "0" });
        } else {
            // A val-less existing element is on. Insert a namespaced value
            // without discarding any vendor attributes on the original tag.
            let at = old.range().start + 1;
            let tag = &xml[at..old.range().end];
            let end = tag
                .find(|ch: char| ch.is_whitespace() || matches!(ch, '/' | '>'))
                .ok_or_else(|| invalid("missing toggle XML opening tag"))?;
            let prefix = tag[..end]
                .split_once(':')
                .map(|(prefix, _)| prefix.to_owned());
            let attribute = if let Some(prefix) = prefix {
                format!(" {prefix}:val=\"0\"")
            } else {
                let mut index = 0;
                let prefix = loop {
                    let prefix = format!("wpsio{index}");
                    if old.lookup_namespace_uri(Some(&prefix)).is_none() {
                        break prefix;
                    }
                    index += 1;
                };
                format!(" xmlns:{prefix}=\"{ns}\" {prefix}:val=\"0\"")
            };
            xml.insert_str(at + end, &attribute);
        }
    } else if let Some(before) = before {
        xml.insert_str(before.range().start, &toggle_element(ns, name));
    } else {
        append_child(xml, parent, &toggle_element(ns, name))?;
    }
    Ok(())
}

fn append_child(xml: &mut String, parent: Node<'_, '_>, child: &str) -> Result<(), WpsError> {
    let range = parent.range();
    let source = &xml[range.clone()];
    if let Some(opening) = source.strip_suffix("/>") {
        let end = opening[1..]
            .find(char::is_whitespace)
            .map_or(opening.len(), |end| end + 1);
        let closing = &opening[1..end];
        xml.replace_range(range.end - 2..range.end, &format!(">{child}</{closing}>"));
    } else {
        let offset = source
            .rfind("</")
            .ok_or_else(|| invalid("missing XML close tag"))?;
        xml.insert_str(range.start + offset, child);
    }
    Ok(())
}

fn reference_element(slot: Slot, ns: &str, id: &str) -> String {
    let (kind, variant) = slot_names(slot);
    format!(
        "<w:{kind}Reference xmlns:w=\"{ns}\" xmlns:r=\"{}\" w:type=\"{variant}\" r:id=\"{}\"/>",
        relationship_ns(ns),
        escape_id(id),
    )
}

fn escape_id(id: &str) -> String {
    id.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub(crate) fn section_nodes<'a, 'i>(body: Node<'a, 'i>, ns: &str) -> Vec<Option<Node<'a, 'i>>> {
    let mut sections = Vec::new();
    for node in body
        .descendants()
        .filter(|node| node.has_tag_name((ns, "p")))
    {
        if node
            .ancestors()
            .skip(1)
            .take_while(|ancestor| *ancestor != body)
            .all(|ancestor| {
                ancestor.tag_name().namespace() == Some(ns)
                    && matches!(
                        ancestor.tag_name().name(),
                        "sdt" | "sdtContent" | "customXml" | "ins" | "moveTo"
                    )
            })
            && let Some(section) =
                child(node, ns, "pPr").and_then(|props| child(props, ns, "sectPr"))
        {
            sections.push(Some(section));
        }
    }
    sections.push(child(body, ns, "sectPr"));
    sections
}

fn references<'a, 'i>(
    section: Node<'a, 'i>,
    ns: &str,
) -> Result<Vec<(Slot, Node<'a, 'i>)>, WpsError> {
    let mut items = Vec::new();
    for node in section.children().filter(Node::is_element) {
        let kind = if node.has_tag_name((ns, "headerReference")) {
            "header"
        } else if node.has_tag_name((ns, "footerReference")) {
            "footer"
        } else {
            continue;
        };
        let variant = node.attribute((ns, "type"));
        let slot = Slot::ALL
            .into_iter()
            .find(|&slot| {
                let (target_kind, target_variant) = slot_names(slot);
                kind == target_kind && variant == Some(target_variant)
            })
            .ok_or_else(|| invalid("unrecognized header/footer type"))?;
        if items.iter().any(|(previous, _)| *previous == slot) {
            return Err(invalid("duplicate header/footer slot"));
        }
        items.push((slot, node));
    }
    Ok(items)
}

fn slot_names(slot: Slot) -> (&'static str, &'static str) {
    match slot {
        Slot::EvenHeader => ("header", "even"),
        Slot::DefaultHeader => ("header", "default"),
        Slot::EvenFooter => ("footer", "even"),
        Slot::DefaultFooter => ("footer", "default"),
        Slot::FirstHeader => ("header", "first"),
        Slot::FirstFooter => ("footer", "first"),
    }
}

fn kind(slot: Slot) -> &'static str {
    slot_names(slot).0
}

fn relationship_ns(ns: &str) -> &'static str {
    if ns == WORD_NAMESPACES[1] {
        REL_NAMESPACES[1]
    } else {
        REL_NAMESPACES[0]
    }
}

fn is_relationship(relationship: &Relationship, kind: &str) -> bool {
    relationship
        .relationship_type
        .rsplit_once('/')
        .is_some_and(|(ns, suffix)| REL_NAMESPACES.contains(&ns) && suffix == kind)
}

fn toggle(parent: Node<'_, '_>, ns: &str, name: &str) -> Result<bool, WpsError> {
    let Some(node) = child(parent, ns, name) else {
        return Ok(false);
    };
    match node.attribute((ns, "val")) {
        None | Some("1" | "true" | "on") => Ok(true),
        Some("0" | "false" | "off") => Ok(false),
        _ => Err(invalid(format!("invalid {name} toggle"))),
    }
}

fn story_payload(payload: &[u8], slot: Slot, ns: Option<&str>) -> Result<(), WpsError> {
    let xml = xml_text(payload)?;
    let doc = parse(&xml)?;
    let root = if kind(slot) == "header" { "hdr" } else { "ftr" };
    let payload_ns = word_namespace(doc.root_element(), root)?;
    if ns.is_some_and(|ns| ns != payload_ns) {
        return Err(invalid("header/footer namespace differs from the document"));
    }
    Ok(())
}

pub(crate) fn document_body<'a, 'i>(
    doc: &'a Document<'i>,
) -> Result<(Node<'a, 'i>, &'static str), WpsError> {
    let root = doc.root_element();
    let ns = word_namespace(root, "document")?;
    let body = child(root, ns, "body").ok_or_else(|| invalid("WordprocessingML body is absent"))?;
    Ok((body, ns))
}

fn word_namespace(node: Node<'_, '_>, name: &str) -> Result<&'static str, WpsError> {
    WORD_NAMESPACES
        .into_iter()
        .find(|ns| node.has_tag_name((*ns, name)))
        .ok_or_else(|| invalid(format!("expected WordprocessingML {name}")))
}

fn parse(xml: &str) -> Result<Document<'_>, WpsError> {
    Document::parse(xml).map_err(|error| invalid(error.to_string()))
}

fn invalid(message: impl Into<String>) -> WpsError {
    WpsFormatError::Inconsistent(message.into()).into()
}
