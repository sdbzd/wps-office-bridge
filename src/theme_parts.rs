//! Shared relationship and namespace lookup for Writer themes.

use roxmltree::Node;

use crate::word_xml::{WORD_NAMESPACES, child};
use crate::{OoxmlWriter, Relationship, RelationshipTarget, WpsError, WpsFormatError};

const DRAWING_NS: [&str; 2] = [
    "http://schemas.openxmlformats.org/drawingml/2006/main",
    "http://purl.oclc.org/ooxml/drawingml/main",
];

pub(crate) fn related_part<'a>(
    writer: &'a OoxmlWriter<'_>,
    links: &[Relationship],
    role: &str,
) -> Result<Option<&'a str>, WpsError> {
    let mut matching = links.iter().filter(|rel| {
        rel.relationship_type
            .strip_prefix("http://schemas.openxmlformats.org/officeDocument/2006/relationships/")
            .or_else(|| {
                rel.relationship_type
                    .strip_prefix("http://purl.oclc.org/ooxml/officeDocument/relationships/")
            })
            == Some(role)
    });
    let Some(rel) = matching.next() else {
        return Ok(None);
    };
    if matching.next().is_some() {
        return Err(invalid(format!("ambiguous {role} relationships")));
    }
    let RelationshipTarget::Internal {
        part,
        fragment: None,
    } = &rel.target
    else {
        return Err(invalid(format!(
            "{role} relationship requires an internal part"
        )));
    };
    writer
        .resolve_part_name(part)?
        .map(Some)
        .ok_or_else(|| WpsFormatError::MissingStream(part.clone()).into())
}

pub(crate) fn scheme<'a, 'i>(
    root: Node<'a, 'i>,
    name: &str,
) -> Result<(Node<'a, 'i>, &'static str), WpsError> {
    let ns = DRAWING_NS
        .into_iter()
        .find(|ns| root.has_tag_name((*ns, "theme")))
        .ok_or_else(|| invalid("expected a DrawingML theme"))?;
    let result = child(root, ns, "themeElements")
        .and_then(|node| child(node, ns, name))
        .ok_or_else(|| invalid(format!("missing DrawingML {name}")))?;
    Ok((result, ns))
}

pub(crate) fn settings_namespace(root: Node<'_, '_>) -> Result<&'static str, WpsError> {
    WORD_NAMESPACES
        .into_iter()
        .find(|ns| root.has_tag_name((*ns, "settings")))
        .ok_or_else(|| invalid("expected WordprocessingML settings"))
}

pub(crate) fn invalid(message: impl Into<String>) -> WpsError {
    WpsFormatError::Inconsistent(message.into()).into()
}
