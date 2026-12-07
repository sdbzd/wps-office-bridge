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

    /// Locate Equation Editor objects referenced by main-story EMBED fields.
    ///
    /// Reads field references and original OLE directory metadata only. It
    /// does not activate the object, decode the equation, or select a rendering.
    /// Other object types, subdocuments, linked objects, and old nonstandard
    /// field tables are not supported by this accessor.
    ///
    /// # Errors
    /// Returns an error for unreadable container, field, or formatting metadata.
    pub fn read_binary_equation_references(
        &self,
    ) -> Result<Vec<crate::BinaryEquationReference>, WpsError> {
        crate::binary_equations::references(self.original, &self.document)
    }

    /// Edit an existing native drop cap at its paragraph-mark UTF-16 position.
    ///
    /// Updates the stored position, line count and any changed text distances
    /// in place. Existing frame and paragraph structure remain available for
    /// Wordcraft to render after reopening the document.
    ///
    /// # Errors
    /// Returns an error for an invalid setting or paragraph mark, an inherited
    /// or ambiguous drop cap, an absent changed distance, or shared PAPX data.
    pub fn set_drop_cap(
        &mut self,
        paragraph_mark_cp: u32,
        cap: crate::BinaryDropCap,
    ) -> Result<(), WpsError> {
        self.document.replace_drop_cap(paragraph_mark_cp, cap)
    }

    /// Replace one existing, directly stored binary paragraph line-spacing rule.
    ///
    /// Select a normal paragraph mark in the main story by UTF-16 position.
    /// This preserves the surrounding paragraph, named styles and binary
    /// structure; it does not insert a missing property or change the layout engine.
    ///
    /// # Errors
    /// Returns an error for invalid values, non-paragraph or out-of-story marks,
    /// inherited or ambiguous spacing, piece overrides, or a shared PAPX edit.
    pub fn set_paragraph_line_spacing(
        &mut self,
        paragraph_mark_cp: u32,
        spacing: crate::BinaryLineSpacing,
    ) -> Result<(), WpsError> {
        self.document.replace_line_spacing(paragraph_mark_cp, spacing)
    }

    /// Set continuous-section column balancing in the binary DOP in place.
    ///
    /// # Errors
    /// Returns an error when no stored compatibility field is available for
    /// the edit, or the table block is invalid.
    pub fn set_column_balancing(&mut self, enabled: bool) -> Result<(), WpsError> {
        crate::page_layout::edit_column_balancing(&mut self.document, enabled)
    }

    /// Change the binary document's binding mode within its stored DOP fields.
    ///
    /// # Errors
    /// Returns an error when the DOP is missing or too short for these fields.
    pub fn set_binding_mode(&mut self, mode: crate::page_layout::BinaryBindingMode) -> Result<(), WpsError> {
        self.document.edit_binary_binding_mode(mode)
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

    /// Replace a fixed-width modifier already stored in a standard MS-DOC section.
    ///
    /// See [`WpsDocument::layout_sections`] for the indexed section records
    /// and the original operands. Page dimensions and horizontal margins use
    /// little-endian twips, for example opcode `0xB021` for the left margin.
    ///
    /// # Errors
    ///
    /// Returns an error for absent, ambiguous or nonstandard records and
    /// when the supplied operand does not match the fixed width.
    pub fn replace_section_operand(
        &mut self,
        index: usize,
        opcode: u16,
        operand: &[u8],
    ) -> Result<(), WpsError> {
        self.document
            .replace_section_operand(index, opcode, operand)
    }

    /// Set the position of footnotes in a section with a stored `sprmSFpc`.
    ///
    /// # Errors
    /// Returns an error when the modifier cannot be replaced in place or
    /// the requested layout has no value in this section modifier.
    pub fn set_section_footnote_layout(
        &mut self,
        index: usize,
        layout: crate::page_layout::FootnoteLayout,
    ) -> Result<(), WpsError> {
        use crate::page_layout::FootnoteLayout;
        let value = match layout {
            FootnoteLayout::PageBottom => 1,
            FootnoteLayout::BeneathText => 2,
            FootnoteLayout::ColumnBottom => {
                return Err(WpsError::Unsupported(
                    "column-bottom footnotes in sprmSFpc".into(),
                ));
            }
        };
        self.replace_section_operand(index, 0x303b, &[value])
    }

    /// Replace an existing table row setting in the PAPX containing `cp`.
    ///
    /// Accepts header repetition (`0x3404`), row splitting (`0x3403` or
    /// `0x3466`) and row height (`0x9407`). Supply one byte for a boolean
    /// or two little-endian signed bytes for a height in twips.
    /// For preferred table width (`0xF614`), supply the unit byte followed
    /// by the two little-endian width bytes. For cell width (`0xD635`),
    /// supply 5, the first cell index, the exclusive cell limit, the unit
    /// byte and the two width bytes. For cell padding (`0xD632`) or row
    /// default padding (`0xD634`), supply 6, the first index, exclusive limit,
    /// side mask, unit byte and the two width bytes. The original cell
    /// range and side mask identify the stored modifier to update.
    ///
    /// # Errors
    ///
    /// Returns an error if the selected row property is absent, repeated or shared,
    /// the CP does not select a row terminator run, or the value is invalid.
    pub fn replace_table_row_operand(
        &mut self,
        cp: u32,
        opcode: u16,
        operand: &[u8],
    ) -> Result<(), WpsError> {
        self.document.replace_row_operand(cp, opcode, operand)
    }

    /// Change the alignment bits of an existing TC80 cell descriptor in place.
    ///
    /// Locate the row by its terminating UTF-16 CP and use a zero-based cell
    /// index in that row. No cell geometry or neighboring flag bits change.
    ///
    /// # Errors
    /// Returns an error when the cell has no unique editable descriptor or
    /// its alignment is overridden by a cell range.
    pub fn set_binary_cell_vertical_alignment(
        &mut self,
        row_mark_cp: u32,
        cell: usize,
        alignment: crate::BinaryCellVerticalAlignment,
    ) -> Result<(), WpsError> {
        self.document.replace_cell_vertical_alignment(row_mark_cp, cell, alignment)
    }

    /// Replace the raw binary STSH while retaining its range and style slots.
    ///
    /// Use `document().table_block(1)` to read the original payload. The
    /// caller supplies an edited STSH carrying any proprietary bytes it needs.
    ///
    /// # Errors
    ///
    /// Returns an error if the style sheet is absent, cannot be parsed, or
    /// the replacement would move its record or alter referenced style slots.
    pub fn replace_style_sheet(&mut self, bytes: &[u8]) -> Result<(), WpsError> {
        let original = self
            .document
            .table_block(1)?
            .ok_or_else(|| WpsError::Write("missing binary style sheet".into()))?;
        if original == bytes {
            return Ok(());
        }
        if original.len() != bytes.len() {
            return Err(WpsError::Write(
                "binary STSH must keep its original length".into(),
            ));
        }
        let before = crate::stsh::parse(original)?;
        let after = crate::stsh::parse(bytes)?;
        let same_slots = before
            .styles
            .iter()
            .map(|style| (style.istd, style.offset, style.cb_std))
            .eq(after
                .styles
                .iter()
                .map(|style| (style.istd, style.offset, style.cb_std)));
        if before.styles.is_empty()
            || !same_slots
            || before.cstd != after.cstd
            || before.cb_std_base_in_file != after.cb_std_base_in_file
        {
            return Err(WpsError::Write(
                "binary STSH must keep its style slots".into(),
            ));
        }
        self.document
            .table
            .overwrite(self.document.fib.fc_stshf, bytes)
    }

    /// Export using the original CFB image. Only changed stream bytes are patched.
    ///
    /// # Errors
    ///
    /// Returns an error if the original stream's physical offsets cannot be
    /// validated for an exact-length write. The nonstandard Writer DIFAT tail
    /// supported for reading and unchanged exports cannot be edited in place.
    pub fn to_bytes(&self) -> Result<Cow<'_, [u8]>, WpsError> {
        use crate::container::{Container, STREAM_DATA, STREAM_WORD_DOCUMENT, open_compound};

        let (mut source, compatibility_read) = open_compound(std::io::Cursor::new(self.original))?;
        let mut patch = Container {
            streams: Vec::new(),
        };
        for (name, updated) in [
            (
                STREAM_WORD_DOCUMENT,
                Some(self.document.container.require(STREAM_WORD_DOCUMENT)?),
            ),
            (&self.document.table_name, Some(self.document.table.bytes())),
            (
                STREAM_DATA,
                self.document
                    .container
                    .get(STREAM_DATA)
                    .map(|stream| stream.bytes.as_slice()),
            ),
        ] {
            let Some(updated) = updated else {
                continue;
            };
            let mut stream = source.open_stream(name)?;
            let mut original = Vec::new();
            std::io::Read::read_to_end(&mut stream, &mut original)?;
            if original != updated {
                patch.set(name, updated.to_vec());
            }
        }
        if patch.streams.is_empty() {
            return Ok(Cow::Borrowed(self.original));
        }
        if compatibility_read {
            return Err(WpsError::Write(
                "editing a nonstandard Writer CFB DIFAT tail is unsupported".into(),
            ));
        }
        let mut output = self.original.to_vec();
        patch.apply_in_place(&mut output)?;
        Ok(Cow::Owned(output))
    }
}
