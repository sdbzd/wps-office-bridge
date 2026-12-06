//! Stored document-level East Asian typography and grid-specific preferences.

use crate::{WpsDocument, WpsError};

use super::invalid;

// MS-DOC: Dop97's DopTypography follows the 88-byte Dop95 and a 2-byte adt.
const DOP95_END: usize = 88;
const TYPOGRAPHY_START: usize = 90;
const TYPOGRAPHY_END: usize = 400;
// Dop2000.copts starts at 508; four bytes of Copts80 precede flags O and P.
const COPTS_FLAGS_BYTE: usize = 513;
const COPTS_END: usize = 540;

/// Whitespace compression preferences from the binary document's DopTypography.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryPunctuationCompression {
    None,
    Punctuation,
    PunctuationAndJapaneseKana,
}

/// Stored compatibility flags for punctuation and character compression with a grid.
///
/// These are format preferences, not evidence that WPS honors them in every grid mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BinaryGridPunctuationCompatibility {
    pub suppress_hanging_punctuation: bool,
    pub suppress_asian_character_compression: bool,
}

/// Stored East Asian typography settings, independent of paragraph-level preferences.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BinaryDocumentTypography {
    pub kern_punctuation: bool,
    pub compression: BinaryPunctuationCompression,
    /// None means the full Dop2000 Copts block is absent.
    pub grid_compatibility: Option<BinaryGridPunctuationCompatibility>,
}

impl WpsDocument {
    /// Read document-level punctuation kerning, character compression, and Copts flags.
    ///
    /// An absent or pre-Dop97 record returns None. A complete all-zero typography
    /// record is distinct: it explicitly stores no compression and no kerning.
    /// This does not interpret a custom kinsoku table or change line fitting.
    ///
    /// # Errors
    /// Returns an error for an unreadable DOP, a partial typography block, or a
    /// reserved character compression value.
    pub fn read_binary_document_typography(
        &self,
    ) -> Result<Option<BinaryDocumentTypography>, WpsError> {
        self.table_block(31)?.map(read_dop_typography).transpose().map(Option::flatten)
    }
}

fn read_dop_typography(dop: &[u8]) -> Result<Option<BinaryDocumentTypography>, WpsError> {
    if dop.len() <= DOP95_END {
        return Ok(None);
    }
    let raw = dop
        .get(TYPOGRAPHY_START..TYPOGRAPHY_END)
        .ok_or_else(|| invalid("truncated DOP typography"))?;
    let flags = raw[0];
    let compression = match (flags >> 1) & 3 {
        0 => BinaryPunctuationCompression::None,
        1 => BinaryPunctuationCompression::Punctuation,
        2 => BinaryPunctuationCompression::PunctuationAndJapaneseKana,
        _ => return Err(invalid("reserved DOP character compression mode")),
    };
    let grid_compatibility = dop.get(..COPTS_END).map(|complete| {
        let b = complete[COPTS_FLAGS_BYTE];
        BinaryGridPunctuationCompatibility {
            suppress_hanging_punctuation: b & 0x40 != 0,
            suppress_asian_character_compression: b & 0x80 != 0,
        }
    });
    Ok(Some(BinaryDocumentTypography {
        kern_punctuation: flags & 1 != 0,
        compression,
        grid_compatibility,
    }))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn binary_document_typography_separates_flags_and_rejects_truncation() {
        assert_eq!(read_dop_typography(&[0; 88]).unwrap(), None);
        for len in [89, 90, 91, 399] {
            assert!(read_dop_typography(&vec![0; len]).is_err(), "{len}");
        }
        let mut dop = [0; COPTS_END];
        let default = read_dop_typography(&dop[..500]).unwrap().unwrap();
        assert_eq!(default.compression, BinaryPunctuationCompression::None);
        assert!(!default.kern_punctuation);
        assert_eq!(default.grid_compatibility, None);
        dop[TYPOGRAPHY_START] = 0x05; // kern independently of compression+Kana
        dop[COPTS_FLAGS_BYTE] = 0x40;
        let value = read_dop_typography(&dop).unwrap().unwrap();
        assert_eq!(value.compression, BinaryPunctuationCompression::PunctuationAndJapaneseKana);
        assert!(value.kern_punctuation);
        assert_eq!(
            value.grid_compatibility,
            Some(BinaryGridPunctuationCompatibility {
                suppress_hanging_punctuation: true,
                suppress_asian_character_compression: false,
            })
        );
        dop[COPTS_FLAGS_BYTE] = 0x80;
        assert_eq!(
            read_dop_typography(&dop).unwrap().unwrap().grid_compatibility,
            Some(BinaryGridPunctuationCompatibility {
                suppress_hanging_punctuation: false,
                suppress_asian_character_compression: true,
            })
        );
        dop[TYPOGRAPHY_START] = 0x06;
        assert!(read_dop_typography(&dop).is_err());
    }
}
