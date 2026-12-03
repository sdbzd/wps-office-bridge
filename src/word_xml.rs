//! Helpers for the Strict and Transitional WordprocessingML namespaces.

use roxmltree::Node;

use crate::{OoxmlWriter, Relationship, RelationshipTarget, WpsError, WpsFormatError};

pub(crate) const WORD_NAMESPACES: [&str; 2] = [
    "http://schemas.openxmlformats.org/wordprocessingml/2006/main",
    "http://purl.oclc.org/ooxml/wordprocessingml/main",
];

pub(crate) fn child<'a, 'i>(node: Node<'a, 'i>, ns: &str, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|n| n.has_tag_name((ns, name)))
}

pub(crate) fn value<'a>(node: Node<'a, '_>, ns: &str, name: &str) -> Option<&'a str> {
    child(node, ns, name)?.attribute((ns, "val"))
}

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
        return Err(WpsFormatError::Inconsistent(format!("ambiguous {role} relationships")).into());
    }
    let RelationshipTarget::Internal {
        part,
        fragment: None,
    } = &rel.target
    else {
        return Err(WpsFormatError::Inconsistent(format!(
            "{role} relationship requires an internal part"
        ))
        .into());
    };
    writer
        .resolve_part_name(part)?
        .map(Some)
        .ok_or_else(|| WpsFormatError::MissingStream(part.clone()).into())
}
