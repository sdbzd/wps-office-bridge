//! Named-style relationships and gallery flags in the counted STSH layout.

use super::{STSHI_SIZE, parse_word_sheet, read_u16, standard_header_size};
use crate::{WpsDocument, WpsError, WpsFormatError};

/// Style kind from a standard STD. Unrecognized values are retained.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryStyleKind {
    Paragraph,
    Character,
    Table,
    Numbering,
    Other(u8),
}

/// Distinguishes an older STD without a link field from an explicit zero link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryStyleLink {
    NotStored,
    Unlinked,
    Linked(u16),
}

/// Stored named-style attributes, independent of formatting inheritance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryNamedStyleMetadata {
    /// Slot ID in the stylesheet, not the invariant built-in style ID.
    pub istd: u16,
    pub name: String,
    pub kind: BinaryStyleKind,
    /// Next paragraph style. Slot zero is valid.
    pub next_paragraph_style: Option<u16>,
    /// Stored link, without applying or synthesizing a reciprocal link.
    pub linked_style: BinaryStyleLink,
    /// Explicit Quick Style gallery flag. No UI policy is applied.
    pub quick_style: bool,
}

impl WpsDocument {
    /// Read standard named-style metadata from the document's stylesheet.
    ///
    /// Returns `None` if the sheet is absent or is not a recognized counted
    /// STSH with a 10- or 18-byte base. This includes older proprietary WPS.
    /// A recognized sheet without records returns an empty list.
    /// This does not resolve style defaults or alter the document.
    ///
    /// # Errors
    /// Returns an error if a declared sheet or record is malformed.
    pub fn binary_named_style_metadata(&self) -> Result<Option<Vec<BinaryNamedStyleMetadata>>, WpsError> {
        match self.table_block(1)? {
            Some(bytes) => standard_style_metadata(bytes),
            None => Ok(None),
        }
    }
}

/// Read named-style metadata from the STSH slice (not the whole Table stream).
///
/// Returns `None` for layouts other than the recognized counted STSH with a
/// 10- or 18-byte base. Metadata is stored, not
/// inferred from base styles, style names, or default style declarations.
///
/// # Errors
/// Returns an error for a truncated sheet or malformed standard STD.
pub fn standard_style_metadata(bytes: &[u8]) -> Result<Option<Vec<BinaryNamedStyleMetadata>>, WpsError> {
    if bytes.len() < STSHI_SIZE {
        return Err(WpsFormatError::Truncated("STSH".into()).into());
    }
    let Some(header_size) = standard_header_size(bytes) else {
        return Ok(None);
    };
    if bytes.len() < 2 + header_size {
        return Err(WpsFormatError::Truncated("STSHI".into()).into());
    }
    let sheet = parse_word_sheet(bytes, header_size, false)?;
    let mut metadata = Vec::with_capacity(sheet.styles.len());
    for style in sheet.styles {
        let start = style.offset + 2; // skip the LPStd length, not part of STD
        let record = bytes.get(start..start + usize::from(style.cb_std))
            .ok_or_else(|| WpsFormatError::Truncated("STD metadata".into()))?;
        let kind = match (read_u16(record, 2, "stk")? & 0x000f) as u8 {
            1 => BinaryStyleKind::Paragraph,
            2 => BinaryStyleKind::Character,
            3 => BinaryStyleKind::Table,
            4 => BinaryStyleKind::Numbering,
            other => BinaryStyleKind::Other(other),
        };
        let next_paragraph_style = if kind == BinaryStyleKind::Paragraph {
            Some(read_u16(record, 4, "istdNext")? >> 4)
        } else {
            None
        };
        let quick_style = read_u16(record, 8, "grfstd")? & 0x1000 != 0;
        let linked_style = if sheet.cb_std_base_in_file == 18 {
            match read_u16(record, 10, "istdLink")? & 0x0fff {
                0 => BinaryStyleLink::Unlinked,
                linked => BinaryStyleLink::Linked(linked),
            }
        } else {
            BinaryStyleLink::NotStored
        };
        metadata.push(BinaryNamedStyleMetadata {
            istd: style.istd,
            name: style.name,
            kind,
            next_paragraph_style,
            linked_style,
            quick_style,
        });
    }
    Ok(Some(metadata))
}
