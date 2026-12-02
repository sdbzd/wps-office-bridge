//! MS-DOC File Information Block (FIB) as used by WPS `.wps`.
//!
//! WPS writes the same word identifier as Word 97 (`0xA5EC`), so the FIB
//! layout is the standard one. The WPS-specific parts are the version values
//! and the extra records, which live in the record stream, not here.

use crate::errors::{WpsError, WpsFormatError};

/// Word identifier written by Word 97 and WPS Writer.
pub const WORD_IDENTIFIER_W97: u16 = 0xA5EC;
/// Word identifier written by Word 95.
pub const WORD_IDENTIFIER_W95: u16 = 0xA5DC;

/// Byte offset of `flags` inside `FibBase`.
pub const FIB_FLAGS_OFFSET: usize = 0x0A;
/// `fEncrypted` bit within `flags`.
pub const FIB_ENCRYPTED_FLAG: u16 = 0x0100;
/// `fWhichTblStm` bit within `flags` selects `1Table` when set.
pub const FIB_FWHICHTBLSTM_FLAG: u16 = 0x0200;

/// Byte offset of `fcMin`.
pub const FIB_FCMIN_OFFSET: usize = 0x18;
/// Byte offset of `fcMac`.
pub const FIB_FCMAC_OFFSET: usize = 0x1C;
/// Byte offset of `csw`.
pub const FIB_CSW_OFFSET: usize = 0x20;
/// Byte offset of `ccpText` (main-document character count).
///
/// WPS reads the main text length from this field, not from `fcMac` or from
/// the CLX piece table, so a writer must keep it in step with the text.
pub const FIB_CCP_TEXT_OFFSET: usize = 0x4C;

/// Parsed `FibBase` plus the fibre coordinates the writer needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fib {
    pub word_identifier: u16,
    pub n_fib: u16,
    pub flags: u16,
    pub fc_min: u32,
    pub fc_mac: u32,
    /// `ccpText`: main-document character count.
    pub ccp_text: u32,
    pub csw: u16,
    pub cslw: u16,
    pub cb_rg_fc_lcb: u16,
    /// Byte offset of the `rgFcLcb` array inside the `WordDocument` stream.
    pub rg_fc_lcb_offset: usize,
    /// Byte offset of the `rgFcLcb` array inside the `WordDocument` stream.
    pub fc_clx: u32,
    pub lcb_clx: u32,
    /// `fcStshf`: byte offset of the style sheet inside the table stream.
    pub fc_stshf: u32,
    /// `lcbStshf`: byte length of the style sheet.
    pub lcb_stshf: u32,
}

impl Fib {
    /// Parse the FIB from the start of the `WordDocument` stream.
    ///
    /// # Errors
    ///
    /// Returns [`WpsFormatError::Truncated`] when the stream is too short to
    /// hold the FIB, and [`WpsFormatError::BadWordIdentifier`] when the stream
    /// does not start with a MS-DOC word identifier.
    pub fn parse(word_document: &[u8]) -> Result<Self, WpsError> {
        if word_document.len() < FIB_CSW_OFFSET + 2 {
            return Err(WpsFormatError::Truncated("WordDocument".into()).into());
        }

        let word_identifier = u16::from_le_bytes([word_document[0], word_document[1]]);
        if word_identifier != WORD_IDENTIFIER_W97 && word_identifier != WORD_IDENTIFIER_W95 {
            return Err(WpsFormatError::BadWordIdentifier {
                found: word_identifier,
            }
            .into());
        }

        let n_fib = u16::from_le_bytes([word_document[2], word_document[3]]);
        let flags = u16::from_le_bytes([
            word_document[FIB_FLAGS_OFFSET],
            word_document[FIB_FLAGS_OFFSET + 1],
        ]);
        let fc_min = u32::from_le_bytes([
            word_document[FIB_FCMIN_OFFSET],
            word_document[FIB_FCMIN_OFFSET + 1],
            word_document[FIB_FCMIN_OFFSET + 2],
            word_document[FIB_FCMIN_OFFSET + 3],
        ]);
        let fc_mac = u32::from_le_bytes([
            word_document[FIB_FCMAC_OFFSET],
            word_document[FIB_FCMAC_OFFSET + 1],
            word_document[FIB_FCMAC_OFFSET + 2],
            word_document[FIB_FCMAC_OFFSET + 3],
        ]);
        let csw = u16::from_le_bytes([
            word_document[FIB_CSW_OFFSET],
            word_document[FIB_CSW_OFFSET + 1],
        ]);
        let ccp_text = read_u32(word_document, FIB_CCP_TEXT_OFFSET, "ccpText")?;

        // Walk the variable-length FIB sections to reach rgFcLcb.
        let mut cursor = FIB_CSW_OFFSET + 2 + csw as usize * 2;
        let cslw = read_u16(word_document, cursor, "cslw")?;
        cursor += 2 + cslw as usize * 4;
        let cb_rg_fc_lcb = read_u16(word_document, cursor, "cbRgFcLcb")?;
        cursor += 2;

        // fcClx / lcbClx are entry 0x21 of the FibRgFcLcb97 array.
        const FC_CLX_INDEX: usize = 0x21;
        let fc_clx_offset = cursor + FC_CLX_INDEX * 8;
        let fc_clx = read_u32(word_document, fc_clx_offset, "fcClx")?;
        let lcb_clx = read_u32(word_document, fc_clx_offset + 4, "lcbClx")?;

        // fcStshf / lcbStshf are entry 0x01 of the FibRgFcLcb97 array.
        const FC_STSHF_INDEX: usize = 0x01;
        let fc_stshf_offset = cursor + FC_STSHF_INDEX * 8;
        let fc_stshf = read_u32(word_document, fc_stshf_offset, "fcStshf")?;
        let lcb_stshf = read_u32(word_document, fc_stshf_offset + 4, "lcbStshf")?;

        Ok(Self {
            word_identifier,
            n_fib,
            flags,
            fc_min,
            fc_mac,
            ccp_text,
            csw,
            cslw,
            cb_rg_fc_lcb,
            rg_fc_lcb_offset: cursor,
            fc_clx,
            lcb_clx,
            fc_stshf,
            lcb_stshf,
        })
    }

    /// `true` when the document is encrypted (`fEncrypted`).
    #[must_use]
    pub fn is_encrypted(&self) -> bool {
        self.flags & FIB_ENCRYPTED_FLAG != 0
    }

    /// Which table stream carries the character data.
    #[must_use]
    pub fn table_stream_name(&self) -> &'static str {
        if self.flags & FIB_FWHICHTBLSTM_FLAG != 0 {
            crate::container::STREAM_1_TABLE
        } else {
            crate::container::STREAM_0_TABLE
        }
    }

    /// Write `fcMin`/`fcMac` back into the `WordDocument` bytes.
    pub fn store_fc_range(&self, word_document: &mut [u8]) {
        word_document[FIB_FCMIN_OFFSET..FIB_FCMIN_OFFSET + 4]
            .copy_from_slice(&self.fc_min.to_le_bytes());
        word_document[FIB_FCMAC_OFFSET..FIB_FCMAC_OFFSET + 4]
            .copy_from_slice(&self.fc_mac.to_le_bytes());
    }

    /// Write `ccpText` back into the `WordDocument` bytes.
    pub fn store_ccp_text(&mut self, word_document: &mut [u8], ccp_text: u32) {
        self.ccp_text = ccp_text;
        word_document[FIB_CCP_TEXT_OFFSET..FIB_CCP_TEXT_OFFSET + 4]
            .copy_from_slice(&ccp_text.to_le_bytes());
    }

    /// Write `fcClx`/`lcbClx` back into the `WordDocument` bytes.
    pub fn store_clx(&mut self, word_document: &mut [u8], fc_clx: u32, lcb_clx: u32) {
        self.fc_clx = fc_clx;
        self.lcb_clx = lcb_clx;
        const FC_CLX_INDEX: usize = 0x21;
        let offset = self.rg_fc_lcb_offset + FC_CLX_INDEX * 8;
        word_document[offset..offset + 4].copy_from_slice(&fc_clx.to_le_bytes());
        word_document[offset + 4..offset + 8].copy_from_slice(&lcb_clx.to_le_bytes());
    }
}

fn read_u16(bytes: &[u8], offset: usize, field: &str) -> Result<u16, WpsError> {
    let end = offset
        .checked_add(2)
        .ok_or_else(|| WpsFormatError::Truncated(field.to_string()))?;
    let slice = bytes
        .get(offset..end)
        .ok_or_else(|| WpsFormatError::Truncated(field.to_string()))?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(bytes: &[u8], offset: usize, field: &str) -> Result<u32, WpsError> {
    let end = offset
        .checked_add(4)
        .ok_or_else(|| WpsFormatError::Truncated(field.to_string()))?;
    let slice = bytes
        .get(offset..end)
        .ok_or_else(|| WpsFormatError::Truncated(field.to_string()))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}
