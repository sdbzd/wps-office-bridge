//! Direct DrawingML line properties of WordprocessingShapes.

use std::ops::Range;

use roxmltree::Node;

use crate::float_layout::{DRAWING, selected_branch};
use crate::format::xml_text;
use crate::{OoxmlWriter, WpsError, WpsFormatError};

const A: [&str; 2] = [
    "http://schemas.openxmlformats.org/drawingml/2006/main",
    "http://purl.oclc.org/ooxml/drawingml/main",
];
const WPS: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingShape";
const WPG: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingGroup";

/// The directly stored paint of a line, without color transformations or themes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DrawingLinePaint {
    /// The shape explicitly suppresses stroke paint.
    NoFill,
    /// Base sRGB components; any transformations remain in the original XML.
    Srgb([u8; 3]),
    /// System color token and its optional last-known sRGB value.
    System { name: String, last_rgb: Option<[u8; 3]> },
    /// Other paint, such as a gradient or a theme color, not evaluated here.
    Other(String),
}

/// A direct DrawingML outline associated with its containing Word drawing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrawingShapeOutline {
    /// Byte range in decoded story XML of the containing anchor or inline.
    pub drawing_range: Range<usize>,
    /// Byte range in decoded story XML of this shape, including in a group.
    pub shape_range: Range<usize>,
    /// The containing drawing's wp:docPr ID, not a child shape ID.
    pub drawing_id: Option<u32>,
    /// Explicit line width in EMU; absent and explicit zero stay distinct.
    pub width_emu: Option<u32>,
    /// Direct paint; absence is distinct from `noFill`.
    pub paint: Option<DrawingLinePaint>,
}

impl OoxmlWriter<'_> {
    /// Read explicit `a:ln` outline records for WordprocessingShapes.
    ///
    /// Includes inline and anchored drawings and shapes inside WPG groups.
    /// Uses the same supported AlternateContent branch as the anchor reader.
    /// Does not interpret stylized defaults, transforms, VML fallback strokes
    /// or actual rendered appearance.
    ///
    /// # Errors
    /// Returns an error if the XML is unreadable or a selected stored width or
    /// recognized sRGB value is malformed.
    pub fn read_drawing_shape_outlines(
        &self,
        story: &str,
    ) -> Result<Vec<DrawingShapeOutline>, WpsError> {
        let bytes = self.read_part(story)?;
        let xml = xml_text(&bytes)?;
        let doc = roxmltree::Document::parse(&xml)
            .map_err(|error| invalid(&format!("XML: {error}")))?;
        let mut result = Vec::new();
        for shape in doc.descendants().filter(|node| node.has_tag_name((WPS, "wsp"))) {
            let Some(drawing) = drawing_of(shape).filter(|_| selected_branch(shape)) else {
                continue;
            };
            let Some(line) = shape.children()
                .find(|node| node.has_tag_name((WPS, "spPr")))
                .and_then(|properties| properties.children().find(|node| a_tag(*node, "ln")))
            else {
                continue;
            };
            let width_emu = unqualified(line, "w")
                .map(|width| width.parse().map_err(|_| invalid("line width")))
                .transpose()?;
            let drawing_id = drawing.children()
                .find(|node| DRAWING.iter().any(|ns| node.has_tag_name((*ns, "docPr"))))
                .and_then(|properties| unqualified(properties, "id"))
                .and_then(|id| id.parse().ok());
            result.push(DrawingShapeOutline {
                drawing_range: drawing.range(),
                shape_range: shape.range(),
                drawing_id,
                width_emu,
                paint: paint(line)?,
            });
        }
        Ok(result)
    }
}

fn a_tag(node: Node<'_, '_>, name: &str) -> bool {
    A.iter().any(|ns| node.has_tag_name((*ns, name)))
}

fn drawing_of<'a, 'input>(shape: Node<'a, 'input>) -> Option<Node<'a, 'input>> {
    let data = shape.ancestors().skip(1)
        .find(|node| !node.has_tag_name((WPG, "wgp")) && !node.has_tag_name((WPG, "grpSp")))?;
    let graphic = data.parent()?;
    if !a_tag(data, "graphicData") || !a_tag(graphic, "graphic") {
        return None;
    }
    graphic.parent().filter(|node| DRAWING.iter().any(|ns| {
        node.has_tag_name((*ns, "anchor")) || node.has_tag_name((*ns, "inline"))
    }))
}

fn paint(line: Node<'_, '_>) -> Result<Option<DrawingLinePaint>, WpsError> {
    let Some(fill) = line.children().find(|node| {
        ["noFill", "solidFill", "gradFill", "pattFill"].into_iter().any(|key| a_tag(*node, key))
    }) else {
        return Ok(None);
    };
    if a_tag(fill, "noFill") {
        return Ok(Some(DrawingLinePaint::NoFill));
    }
    if !a_tag(fill, "solidFill") {
        return Ok(Some(DrawingLinePaint::Other(fill.tag_name().name().into())));
    }
    let color = fill.children().find(|node| {
        node.tag_name().namespace().is_some_and(|ns| A.contains(&ns))
    }).ok_or_else(|| invalid("missing solid fill color"))?;
    let value = unqualified(color, "val");
    Ok(Some(if a_tag(color, "srgbClr") {
        DrawingLinePaint::Srgb(rgb(value.ok_or_else(|| invalid("missing sRGB color"))?)?)
    } else if a_tag(color, "sysClr") {
        DrawingLinePaint::System {
            name: value.ok_or_else(|| invalid("missing system color name"))?.to_owned(),
            last_rgb: unqualified(color, "lastClr").map(rgb).transpose()?,
        }
    } else {
        DrawingLinePaint::Other(color.tag_name().name().into())
    }))
}

fn rgb(value: &str) -> Result<[u8; 3], WpsError> {
    if value.len() != 6 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(invalid("invalid sRGB color"));
    }
    let [_, r, g, b] = u32::from_str_radix(value, 16)
        .map_err(|_| invalid("invalid sRGB color"))?.to_be_bytes();
    Ok([r, g, b])
}

fn invalid(message: &str) -> WpsError {
    WpsFormatError::Inconsistent(format!("DrawingML shape outline: {message}")).into()
}


fn unqualified<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|attr| attr.namespace().is_none() && attr.name() == name)
        .map(|attr| attr.value())
}
