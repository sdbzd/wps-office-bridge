//! Shared relationship and namespace lookup for Writer themes.

use roxmltree::Node;

use crate::word_xml::{WORD_NAMESPACES, child};
use crate::{WpsError, WpsFormatError};

const DRAWING_NS: [&str; 2] = [
    "http://schemas.openxmlformats.org/drawingml/2006/main",
    "http://purl.oclc.org/ooxml/drawingml/main",
];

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
