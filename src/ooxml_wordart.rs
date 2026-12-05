//! Stored VML WordArt text in an OOXML Writer story.

use crate::format::xml_text;
use crate::{OoxmlWriter, WpsError, WpsFormatError};

const VML: &str = "urn:schemas-microsoft-com:vml";
const WORD: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

/// The direct text attributes of a VML shape, without resolving its shape type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VmlTextPath {
    /// The shape's own ID, if present.
    pub shape_id: Option<String>,
    /// The literal shape-type reference, including any leading `#`.
    pub shape_type: Option<String>,
    /// The decoded value of the text path's `string` attribute.
    pub text: String,
    /// The stored text style declaration, without interpreting CSS.
    pub style: Option<String>,
    /// The literal `on` setting, if explicitly stored on this text path.
    pub on: Option<String>,
    /// The literal `fitshape` setting, if explicitly stored on this text path.
    pub fit_shape: Option<String>,
}

impl OoxmlWriter<'_> {
    /// Read shape-owned VML text paths in the specified WordprocessingML part.
    ///
    /// Includes inline and floating `v:shape` elements, including those in VML
    /// groups. Reports stored VML even in markup-compatibility fallback branches;
    /// this does not choose the effective representation or render the text.
    /// Shape-type defaults, DrawingML text effects, and ordinary textbox runs
    /// are not included.
    ///
    /// # Errors
    ///
    /// Returns an error when the part is missing or cannot be read as XML.
    pub fn read_vml_text_paths(&self, part: &str) -> Result<Vec<VmlTextPath>, WpsError> {
        let bytes = self.read_part(part)?;
        let source = xml_text(&bytes)?;
        let doc = roxmltree::Document::parse(&source)
            .map_err(|error| WpsFormatError::Inconsistent(format!("{part}: {error}")))?;
        Ok(doc
            .descendants()
            .filter(|node| node.has_tag_name((VML, "textpath")))
            .filter_map(|node| {
                let shape = node.parent().filter(|n| n.has_tag_name((VML, "shape")))?;
                let container = shape
                    .ancestors()
                    .skip(1)
                    .find(|ancestor| !ancestor.has_tag_name((VML, "group")))?;
                if !container.has_tag_name((WORD, "pict")) {
                    return None;
                }
                Some(VmlTextPath {
                    shape_id: unqualified(shape, "id").map(str::to_owned),
                    shape_type: unqualified(shape, "type").map(str::to_owned),
                    text: unqualified(node, "string")?.to_owned(),
                    style: unqualified(node, "style").map(str::to_owned),
                    on: unqualified(node, "on").map(str::to_owned),
                    fit_shape: unqualified(node, "fitshape").map(str::to_owned),
                })
            })
            .collect())
    }
}


// roxmltree's local-name shorthand also accepts namespaced attributes.
fn unqualified<'a>(node: roxmltree::Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|attr| attr.namespace().is_none() && attr.name() == name)
        .map(|attr| attr.value())
}
