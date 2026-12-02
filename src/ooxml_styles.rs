//! Named styles from a WordprocessingML style definitions part.

use std::collections::HashSet;

use crate::{OoxmlWriter, RelationshipTarget, WpsError, WpsFormatError};
use crate::{format::xml_text, word_xml::WORD_NAMESPACES};

const STYLE_RELATIONSHIPS: [&str; 2] = [
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles",
    "http://purl.oclc.org/ooxml/officeDocument/relationships/styles",
];
/// One named WordprocessingML style and its original XML element.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OoxmlStyle {
    /// The style ID referenced by document elements, when explicitly present.
    pub id: Option<String>,
    /// The paragraph, character, table or numbering type as declared.
    pub kind: Option<String>,
    /// The style's display name, when declared.
    pub name: Option<String>,
    /// The explicitly linked base style.
    pub based_on: Option<String>,
    /// The next paragraph style, when declared.
    pub next: Option<String>,
    /// The linked paragraph or character style, when declared.
    pub linked: Option<String>,
    /// Source XML. Namespace declarations may be inherited from the style part.
    pub xml: String,
}

/// Style definitions reachable from a particular WordprocessingML part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OoxmlStyleSheet {
    /// The resolved styles part path within the package.
    pub part: String,
    /// Named style elements in document order.
    pub styles: Vec<OoxmlStyle>,
    /// Original document defaults XML, if present.
    pub defaults_xml: Option<String>,
}

impl OoxmlStyleSheet {
    /// Look up an explicitly identified style.
    #[must_use]
    pub fn style(&self, id: &str) -> Option<&OoxmlStyle> {
        self.styles
            .iter()
            .find(|style| style.id.as_deref() == Some(id))
    }

    /// Follow explicit base links and return their definitions in base-first
    /// order. All source properties remain available in each element.
    ///
    /// # Errors
    ///
    /// Returns an error when a referenced style is missing or the links cycle.
    pub fn inheritance_chain(&self, id: &str) -> Result<Vec<&OoxmlStyle>, WpsError> {
        let mut seen = HashSet::new();
        let mut chain = Vec::new();
        let mut next = Some(id);
        while let Some(id) = next {
            let style = self
                .style(id)
                .ok_or_else(|| malformed(format!("undefined OOXML style {id}")))?;
            let key = style.id.as_deref().unwrap_or_default();
            if !seen.insert(key) {
                return Err(malformed(format!("OOXML style inheritance cycle at {id}")));
            }
            chain.push(style);
            next = style.based_on.as_deref();
        }
        chain.reverse();
        Ok(chain)
    }
}

impl OoxmlWriter<'_> {
    /// Read the style definitions attached to a document or glossary part.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid relationships part, ambiguous styles
    /// relationship, missing target, malformed XML or duplicate style IDs.
    /// A source with no attached styles returns `None`.
    pub fn read_styles(&self, source: &str) -> Result<Option<OoxmlStyleSheet>, WpsError> {
        let Some(part) = self.style_part(source)? else {
            return Ok(None);
        };
        let bytes = self.read_part(part)?;
        let xml = xml_text(&bytes)?;
        let doc = roxmltree::Document::parse(&xml).map_err(|error| malformed(error.to_string()))?;
        let root = doc.root_element();
        let namespace = root
            .tag_name()
            .namespace()
            .filter(|namespace| WORD_NAMESPACES.contains(namespace))
            .ok_or_else(|| malformed("unrecognized WordprocessingML styles namespace"))?;
        if !root.has_tag_name((namespace, "styles")) {
            return Err(malformed("expected a WordprocessingML styles element"));
        }
        let children = |name| {
            root.children()
                .filter(move |node| node.has_tag_name((namespace, name)))
        };
        let defaults_xml = children("docDefaults")
            .next()
            .map(|node| xml[node.range()].to_owned());
        let mut ids = HashSet::new();
        let mut definitions = Vec::new();
        for node in children("style") {
            let id = node.attribute((namespace, "styleId"));
            if id.is_some_and(|id| !ids.insert(id)) {
                return Err(malformed("duplicated OOXML style ID"));
            }
            let property = |name| {
                node.children()
                    .find(|child| child.has_tag_name((namespace, name)))
                    .and_then(|child| child.attribute((namespace, "val")))
                    .map(str::to_owned)
            };
            definitions.push(OoxmlStyle {
                id: id.map(str::to_owned),
                kind: node.attribute((namespace, "type")).map(str::to_owned),
                name: property("name"),
                based_on: property("basedOn"),
                next: property("next"),
                linked: property("link"),
                xml: xml[node.range()].to_owned(),
            });
        }
        Ok(Some(OoxmlStyleSheet {
            part: part.to_owned(),
            styles: definitions,
            defaults_xml,
        }))
    }
    pub(crate) fn style_part(&self, source: &str) -> Result<Option<&str>, WpsError> {
        let relationships = self.relationships(Some(source))?;
        let mut styles = relationships
            .iter()
            .filter(|rel| STYLE_RELATIONSHIPS.contains(&rel.relationship_type.as_str()));
        let Some(rel) = styles.next() else {
            return Ok(None);
        };
        if styles.next().is_some() {
            return Err(malformed("multiple OOXML style relationships"));
        }
        let RelationshipTarget::Internal {
            part,
            fragment: None,
        } = &rel.target
        else {
            return Err(malformed("invalid OOXML style relationship target"));
        };
        let part = self
            .resolve_part_name(part)?
            .ok_or_else(|| WpsFormatError::MissingStream(part.clone()))?;
        Ok(Some(part))
    }
}

fn malformed(reason: impl Into<String>) -> WpsError {
    WpsFormatError::Inconsistent(reason.into()).into()
}
