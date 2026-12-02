//! Identify which WPS file format a byte buffer holds.
//!
//! WPS Office writes its documents in **six extensions over three
//! containers**, and the extension is not evidence: `.dps` is written as
//! OLE2 by `SaveAs(..., 0)` and as ZIP by `SaveAs(..., 1)`, and a `.wps`
//! renamed from `.docx` is still OOXML. So the container is read from the
//! magic, and the payload is read from the streams inside it.
//!
//! | extension | container | payload | main stream |
//! |---|---|---|---|
//! | `.wps` | OLE2 | MS-DOC | `WordDocument` |
//! | `.wpt` | OLE2 | MS-DOC template | `WordDocument` |
//! | `.et` | OLE2 | MS-XLS (BIFF8) | `Workbook` |
//! | `.ett` | OLE2 | MS-XLS template | `Workbook` |
//! | `.dps` | OLE2 | MS-PPT | `PowerPoint Document` |
//! | `.dpt` | OLE2 | MS-PPT template | `PowerPoint Document` |
//! | `.wpsx` | ZIP | OOXML | `word/document.xml` |
//! | `.etx` | ZIP | OOXML | `xl/workbook.xml` |
//! | `.dpsx` | ZIP | OOXML | `ppt/presentation.xml` |
//!
//! The `.wpsx`/`.etx`/`.dpsx` forms are the OOXML path; the `.wps`/`.et`/`.dps`
//! forms are the binary path. Both are WPS documents, so a reader that
//! decides by extension alone opens half of them.

use crate::container::{Container as OleContainer, Stream};
use crate::dps::{ZIP_MAGIC, Zip};
use crate::errors::{WpsError, WpsFormatError};

/// OLE2 magic.
pub const OLE2_MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

/// The container a file uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Container {
    /// An OLE2 compound file.
    Ole2,
    /// A ZIP archive.
    Zip,
}

/// The application a document belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum App {
    /// WPS Writer (`wps`).
    Writer,
    /// WPS Spreadsheets (`et`).
    Spreadsheets,
    /// WPS Presentation (`wpp`).
    Presentation,
}

/// The payload format inside a container.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Payload {
    /// MS-DOC, the Word 97-2003 binary document format.
    MsDoc,
    /// MS-XLS (BIFF8), the Excel 97-2003 binary workbook format.
    MsXls,
    /// MS-PPT, the PowerPoint 97-2003 binary presentation format.
    MsPpt,
    /// OOXML, the `.wpsx`/`.etx`/`.dpsx` form.
    Ooxml,
}

/// A document's format, as far as the reader can tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Format {
    /// The application the document belongs to.
    pub app: App,
    /// The container.
    pub container: Container,
    /// The payload inside the container.
    pub payload: Payload,
    /// Whether the document is a template.
    pub template: bool,
}

impl Format {
    /// The extension WPS Office writes for this format.
    #[must_use]
    pub fn extension(self) -> &'static str {
        match (self.app, self.template, self.payload) {
            (App::Writer, false, Payload::MsDoc) => "wps",
            (App::Writer, true, Payload::MsDoc) => "wpt",
            (App::Writer, false, Payload::Ooxml) => "wpsx",
            (App::Writer, true, Payload::Ooxml) => "wptx",
            (App::Spreadsheets, false, Payload::MsXls) => "et",
            (App::Spreadsheets, true, Payload::MsXls) => "ett",
            (App::Spreadsheets, false, Payload::Ooxml) => "etx",
            (App::Spreadsheets, true, Payload::Ooxml) => "ettx",
            (App::Presentation, false, Payload::MsPpt) => "dps",
            (App::Presentation, true, Payload::MsPpt) => "dpt",
            (App::Presentation, false, Payload::Ooxml) => "dpsx",
            (App::Presentation, true, Payload::Ooxml) => "dptx",
            // A payload that does not belong to the app is a corrupt file;
            // report the extension of the payload rather than guessing.
            (_, false, _) => "bin",
            (_, true, _) => "bin",
        }
    }

    /// The container from the magic, or `None` when the bytes are neither.
    #[must_use]
    pub fn container_of(bytes: &[u8]) -> Option<Container> {
        if bytes.starts_with(&OLE2_MAGIC) {
            return Some(Container::Ole2);
        }
        if bytes.starts_with(&ZIP_MAGIC) {
            return Some(Container::Zip);
        }
        None
    }
}

/// Identify a document's format from its bytes.
///
/// # Errors
///
/// Returns [`WpsError::Unsupported`] when the buffer is neither OLE2 nor ZIP,
/// and [`WpsFormatError::MissingStream`] when the container holds no stream
/// that names a WPS application.
pub fn identify(bytes: &[u8]) -> Result<Format, WpsError> {
    match Format::container_of(bytes) {
        Some(Container::Ole2) => identify_ole2(bytes),
        Some(Container::Zip) => identify_zip(bytes),
        None => Err(WpsError::Unsupported(
            "not an OLE2 or ZIP container".into(),
        )),
    }
}

/// Identify the app from an OLE2 container's main stream.
fn identify_ole2(bytes: &[u8]) -> Result<Format, WpsError> {
    let container = OleContainer::from_bytes(bytes)?;
    let has = |name: &str| container.get(name).is_some();

    if has("WordDocument") {
        // The FIB's `wIdent` distinguishes a Word document from a template
        // only through the `nFib` version; the template flag is the
        // `fDot` bit in `flags`, which is not part of the measured set, so
        // only the extension caller knows. Report the document form.
        return Ok(Format {
            app: App::Writer,
            container: Container::Ole2,
            payload: Payload::MsDoc,
            template: false,
        });
    }
    if has("Workbook") {
        return Ok(Format {
            app: App::Spreadsheets,
            container: Container::Ole2,
            payload: Payload::MsXls,
            template: false,
        });
    }
    if has("PowerPoint Document") {
        return Ok(Format {
            app: App::Presentation,
            container: Container::Ole2,
            payload: Payload::MsPpt,
            template: false,
        });
    }
    Err(WpsFormatError::MissingStream(
        "WordDocument, Workbook or PowerPoint Document".into(),
    )
    .into())
}

/// Identify the app from a ZIP archive's OOXML parts.
fn identify_zip(bytes: &[u8]) -> Result<Format, WpsError> {
    let zip = Zip::from_bytes(bytes)?;
    let has = |name: &str| zip.bytes(name).is_some();

    let app = if has("word/document.xml") {
        App::Writer
    } else if has("xl/workbook.xml") {
        App::Spreadsheets
    } else if has("ppt/presentation.xml") {
        App::Presentation
    } else {
        return Err(WpsFormatError::MissingStream(
            "word/document.xml, xl/workbook.xml or ppt/presentation.xml".into(),
        )
        .into());
    };
    Ok(Format {
        app,
        container: Container::Zip,
        payload: Payload::Ooxml,
        template: false,
    })
}

/// The extension a `Stream`'s name implies, for callers that only have the
/// container.
#[must_use]
pub fn extension_of(stream: &Stream) -> Option<&'static str> {
    match stream.name.as_str() {
        "WordDocument" => Some("wps"),
        "Workbook" => Some("et"),
        "PowerPoint Document" => Some("dps"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn the_container_comes_from_the_magic() {
        assert_eq!(Format::container_of(&OLE2_MAGIC), Some(Container::Ole2));
        assert_eq!(Format::container_of(&ZIP_MAGIC), Some(Container::Zip));
        assert_eq!(Format::container_of(b"not a container"), None);
        assert_eq!(Format::container_of(&[]), None);
    }

    #[test]
    fn the_extension_follows_the_app_and_the_template_flag() {
        let cases = [
            (App::Writer, Payload::MsDoc, false, "wps"),
            (App::Writer, Payload::MsDoc, true, "wpt"),
            (App::Writer, Payload::Ooxml, false, "wpsx"),
            (App::Writer, Payload::Ooxml, true, "wptx"),
            (App::Spreadsheets, Payload::MsXls, false, "et"),
            (App::Spreadsheets, Payload::MsXls, true, "ett"),
            (App::Spreadsheets, Payload::Ooxml, false, "etx"),
            (App::Spreadsheets, Payload::Ooxml, true, "ettx"),
            (App::Presentation, Payload::MsPpt, false, "dps"),
            (App::Presentation, Payload::MsPpt, true, "dpt"),
            (App::Presentation, Payload::Ooxml, false, "dpsx"),
            (App::Presentation, Payload::Ooxml, true, "dptx"),
        ];
        for (app, payload, template, expected) in cases {
            let format = Format {
                app,
                container: Container::Ole2,
                payload,
                template,
            };
            assert_eq!(format.extension(), expected, "{app:?} {payload:?} {template}");
        }
    }

    #[test]
    fn a_payload_that_does_not_belong_to_the_app_is_bin() {
        // A Writer app with a presentation payload is a corrupt file, not a
        // `.wps`.
        let format = Format {
            app: App::Writer,
            container: Container::Ole2,
            payload: Payload::MsPpt,
            template: false,
        };
        assert_eq!(format.extension(), "bin");
    }

    #[test]
    fn a_buffer_that_is_not_a_container_is_unsupported() {
        let error = identify(b"plain text").unwrap_err();
        assert!(
            matches!(error, WpsError::Unsupported(_)),
            "expected Unsupported, got {error:?}"
        );
    }
}
