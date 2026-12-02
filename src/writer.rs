//! Format routing and preserving edits for Writer files.

use std::borrow::Cow;
use std::ops::Range;

use crate::{App, Format, Payload, WpsDocument, WpsError, identify};

/// Writer input classified by its payload, regardless of filename extension.
#[derive(Debug)]
pub enum WriterSource<'a> {
    /// WPS or Word binary Writer document.
    Binary(Box<BinaryWriter<'a>>),
    /// Complete original OOXML package for a DOCX-compatible engine.
    Ooxml { format: Format, package: &'a [u8] },
}

impl<'a> WriterSource<'a> {
    /// Route a Writer file to its binary or OOXML reader.
    ///
    /// # Errors
    ///
    /// Returns an error for unknown formats, non-Writer files or an invalid
    /// binary Writer document.
    pub fn from_bytes(bytes: &'a [u8]) -> Result<Self, WpsError> {
        let format = identify(bytes)?;
        match (format.app, format.payload) {
            (App::Writer, Payload::MsDoc) => Ok(Self::Binary(Box::new(BinaryWriter {
                format,
                original: bytes,
                document: WpsDocument::from_bytes(bytes)?,
            }))),
            (App::Writer, Payload::Ooxml) => Ok(Self::Ooxml {
                format,
                package: bytes,
            }),
            _ => Err(WpsError::Unsupported(
                "expected a WPS or Word Writer document".into(),
            )),
        }
    }

    /// The detected Writer format.
    #[must_use]
    pub fn format(&self) -> Format {
        match self {
            Self::Binary(binary) => binary.format,
            Self::Ooxml { format, .. } => *format,
        }
    }
}

/// Binary Writer input tied to the exact compound file read at import.
#[derive(Debug)]
pub struct BinaryWriter<'a> {
    format: Format,
    original: &'a [u8],
    document: WpsDocument,
}

impl BinaryWriter<'_> {
    /// Parsed text and formatting records.
    #[must_use]
    pub fn document(&self) -> &WpsDocument {
        &self.document
    }

    /// Apply an equal-length, structure-preserving UTF-16 edit.
    ///
    /// # Errors
    ///
    /// See [`WpsDocument::replace_text_range`].
    pub fn replace_text_range(
        &mut self,
        range: Range<u32>,
        replacement: &str,
    ) -> Result<(), WpsError> {
        self.document.replace_text_range(range, replacement)
    }

    /// Export using the original CFB image. Only the text stream needs patching.
    ///
    /// # Errors
    ///
    /// Returns an error if the original stream's physical offsets cannot be
    /// validated for an exact-length write.
    pub fn to_bytes(&self) -> Result<Cow<'_, [u8]>, WpsError> {
        use crate::container::{Container, STREAM_WORD_DOCUMENT};

        let mut source = cfb::CompoundFile::open(std::io::Cursor::new(self.original))?;
        let mut word = source.open_stream(STREAM_WORD_DOCUMENT)?;
        let mut original = Vec::new();
        std::io::Read::read_to_end(&mut word, &mut original)?;
        let updated = self.document.container.require(STREAM_WORD_DOCUMENT)?;
        if original == updated {
            return Ok(Cow::Borrowed(self.original));
        }
        let mut output = self.original.to_vec();
        let mut patch = Container {
            streams: Vec::new(),
        };
        patch.set(STREAM_WORD_DOCUMENT, updated.to_vec());
        patch.apply_in_place(&mut output)?;
        Ok(Cow::Owned(output))
    }
}
