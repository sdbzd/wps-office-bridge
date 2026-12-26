//! The `.wps` document: container + FIB + text, with L2 read/write.

use std::{ops::Range, path::Path};

use crate::container::{self, Container, Stream};
use crate::errors::{WpsError, WpsFormatError};
use crate::fib::{Fib, WORD_IDENTIFIER_W95};
use crate::fkp;
use crate::piece::Clx;
use crate::record::{Block, Table};

/// A WPS Writer document.
///
/// Everything read from the container is retained. `table` keeps the record
/// stream in its original order, so a write only replaces the records that
/// were actually changed.
#[derive(Debug, Clone)]
pub struct WpsDocument {
    pub container: Container,
    pub fib: Fib,
    pub table: Table,
    pub table_name: String,
    /// The text as stored (piece table already resolved).
    pub text: String,
    /// The parsed piece table, kept so a write can rebuild it.
    pub clx: Clx,
}

impl WpsDocument {
    /// Open a `.wps` file.
    ///
    /// # Errors
    ///
    /// Returns [`WpsError::Io`] when the file cannot be read, and the errors
    /// documented by [`Self::from_container`] when the contents are not a
    /// supported `.wps` document.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, WpsError> {
        let container = Container::open(path)?;
        Self::from_container(container)
    }

    /// Parse a `.wps` from bytes.
    ///
    /// # Errors
    ///
    /// Returns [`WpsError::Container`] when `bytes` is not a valid OLE2
    /// compound file, and the errors documented by [`Self::from_container`].
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, WpsError> {
        let container = Container::from_bytes(bytes)?;
        Self::from_container(container)
    }

    /// Build a document from an already-open container.
    ///
    /// # Errors
    ///
    /// Returns [`WpsFormatError::MissingStream`] when the `WordDocument` or
    /// table stream is absent, [`WpsError::Unsupported`] for Word 95 / legacy
    /// documents, and [`WpsError::Encrypted`] when the document is encrypted.
    pub fn from_container(container: Container) -> Result<Self, WpsError> {
        let word_document = container.require(container::STREAM_WORD_DOCUMENT)?;
        if word_document.starts_with(&WORD_IDENTIFIER_W95.to_le_bytes()) {
            return Err(WpsError::Unsupported(
                "Word 95 / WPS legacy documents are not supported".into(),
            ));
        }
        let fib = Fib::parse(word_document)?;
        if fib.is_encrypted() {
            return Err(WpsError::Encrypted("fEncrypted is set".into()));
        }

        let table_name = fib.table_stream_name().to_string();
        let table_bytes = container.require(&table_name)?.to_vec();
        let table = Table::parse(
            table_bytes,
            vec![Block {
                fc: fib.fc_clx,
                lcb: fib.lcb_clx,
            }],
        );
        let clx_bytes = read_clx(table.bytes(), &fib)?;
        let clx = Clx::parse(&clx_bytes)?;
        let text = String::from_utf16_lossy(&resolve_units(word_document, &clx)?);

        Ok(Self {
            container,
            fib,
            table,
            table_name,
            text,
            clx,
        })
    }

    /// Write the document back out.
    ///
    /// L2 rebuild: the table stream is regenerated from the record list, so
    /// every record — including unknown ones — is written back in its original
    /// order. Other streams are copied verbatim.
    ///
    /// # Errors
    ///
    /// Returns the errors documented by [`Container::write`].
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), WpsError> {
        self.to_container().write(path)
    }

    /// Serialise the document into memory.
    ///
    /// # Errors
    ///
    /// Returns the errors documented by [`Container::to_bytes`].
    pub fn to_bytes(&self) -> Result<Vec<u8>, WpsError> {
        self.to_container().to_bytes()
    }

    /// Build the container that represents this document.
    #[must_use]
    pub fn to_container(&self) -> Container {
        let mut container = self.container.clone();
        container.set(&self.table_name, self.table.bytes().to_vec());
        container
    }

    /// Stream names present in the container.
    #[must_use]
    pub fn stream_names(&self) -> Vec<&str> {
        self.container
            .streams
            .iter()
            .map(|s: &Stream| s.name.as_str())
            .collect()
    }

    /// Number of FIB-addressed blocks in the table stream.
    #[must_use]
    pub fn block_count(&self) -> usize {
        self.table.blocks().len()
    }

    /// Replace the document text.
    ///
    /// L2 strategy: the text is written as a single piece at `fcMin`
    /// (or appended if `fcMin` is zero), the CLX is rebuilt as one `Pcdt`, and the FIB
    /// `fcMin`/`fcMac`/`fcClx`/`lcbClx` are updated. Every other stream and
    /// every other table block is preserved byte-for-byte.
    ///
    /// The text is stored as UTF-16LE (uncompressed) so that any character
    /// survives the round trip.
    ///
    /// # Structured documents
    ///
    /// A single piece means the caller's text is the *whole* document body.
    /// Tables, inline pictures, hyperlinks and fields are not separate
    /// structures: MS-DOC keeps them as control characters inside the text
    /// (`\x07` ends a cell, `\x01` holds an inline picture, `\x13`/`\x14`/`\x15`
    /// wrap a field, `\x0C` is a page break). Replacing the text with plain
    /// prose therefore drops all of them — measured on a WPS-generated
    /// 306-character document, the result kept 21 characters and no table,
    /// picture, hyperlink or field. Use [`Self::set_text_in_place`] when the
    /// document has structure and the length can stay the same.
    ///
    /// # Errors
    ///
    /// Returns [`WpsFormatError::MissingStream`] when the `WordDocument` stream
    /// is absent, and [`WpsError::Write`] when the CLX or an FKP page cannot
    /// be rewritten.
    pub fn set_text(&mut self, text: &str) -> Result<(), WpsError> {
        let mut word_document = self
            .container
            .require(container::STREAM_WORD_DOCUMENT)?
            .to_vec();

        // MS-DOC uses CR (0x0D) as the paragraph delimiter. Normalise CR/LF
        // pairs to a single CR so a caller's natural newlines become real
        // paragraphs, then always terminate the document with a paragraph
        // mark. WPS's own files always end with one: "Hello WPS Longer Text"
        // is stored as 22 code units, the 22nd being the CR.
        let mut normalized = text.replace("\r\n", "\r").replace('\n', "\r");
        if !normalized.ends_with('\r') {
            normalized.push('\r');
        }

        // WPS resolves the FKP/CHPX chain against the original text area, so
        // the new text must land at `fcMin` rather than at the end of the
        // stream. Appending makes WPS walk stale character properties and
        // silently drop characters.
        let fc = if self.fib.fc_min > 0 {
            self.fib.fc_min
        } else {
            if word_document.len() % 2 != 0 {
                word_document.push(0);
            }
            word_document.len() as u32
        };
        let mut encoded = Vec::with_capacity(normalized.len() * 2);
        let mut units = 0u32;
        for unit in normalized.encode_utf16() {
            encoded.extend_from_slice(&unit.to_le_bytes());
            units += 1;
        }
        let start = fc as usize;
        let encoded_len = u32::try_from(encoded.len())
            .map_err(|_| WpsError::Write("replacement text exceeds the FC range".into()))?;
        let fc_end = fc
            .checked_add(encoded_len)
            .ok_or_else(|| WpsError::Write("replacement text exceeds the FC range".into()))?;
        let end = fc_end as usize;
        for index in [fkp::RGFCLCB_PLCF_BTE_CHPX, fkp::RGFCLCB_PLCF_BTE_PAPX] {
            if let Some(block) = self.table_block(index)? {
                for entry in fkp::parse_plcf_bte(block)? {
                    let page_start = u64::from(entry.pn) * fkp::FKP_PAGE_SIZE as u64;
                    if page_start < end as u64
                        && (start as u64) < page_start + fkp::FKP_PAGE_SIZE as u64
                    {
                        return Err(WpsError::Write(
                            "replacement would overwrite an FKP page".into(),
                        ));
                    }
                }
            }
        }
        if end > word_document.len() {
            word_document.resize(end, 0);
        }
        word_document[start..end].copy_from_slice(&encoded);

        // CPs count UTF-16 code units, not scalar values.
        let char_count = units;
        let mut clx = self.clx.clone();
        clx.prcs.clear();
        clx.pieces = vec![crate::piece::Piece {
            cp_start: 0,
            cp_end: char_count,
            fc,
            compressed: false,
        }];
        let clx_bytes = clx.to_bytes();

        // WPS resolves the CLX at the FIB address `fcClx`. Overwriting that
        // block in place keeps the FIB valid; appending would move the CLX
        // and leave WPS reading an empty document.
        let mut table = self.table.clone();
        let mut fib = self.fib.clone();
        if clx_bytes.len() == self.fib.lcb_clx as usize {
            table.overwrite(self.fib.fc_clx, &clx_bytes)?;
        } else {
            // The CLX can only grow when the piece table grows. Grow the
            // table arena and move the FIB address, then re-point the FIB.
            let block = table.append(&clx_bytes)?;
            fib.store_clx(&mut word_document, block.fc, block.lcb);
        }
        // fcMin/fcMac are the main-text window in *file* coordinates:
        // the shipped template has fcMin=0x800, fcMac=0x802, i.e. the two
        // bytes of one CR. WPS reads the window from these two fields, so
        // both must move together with the text.
        fib.fc_min = fc;
        fib.fc_mac = fc_end;
        fib.store_fc_range(&mut word_document);
        // WPS takes the main-document character count from `ccpText`, not
        // from the CLX `cp_end`. Keep it in step or the document reads back
        // empty even though the CLX is correct.
        fib.store_ccp_text(&mut word_document, char_count);

        // WPS walks PlcBteChpx -> FKP page -> CHPX runs to decide which
        // characters are formatted. A longer text leaves the old run table
        // covering only the first characters, so WPS advances by the wrong
        // step and silently drops characters. Rebuild the CHPX run to cover
        // the whole new range.
        let rg = fib.rg_fc_lcb_offset;
        let chpx_index = rg + fkp::RGFCLCB_PLCF_BTE_CHPX * 8;
        let fc_chpx = u32::from_le_bytes(
            word_document[chpx_index..chpx_index + 4]
                .try_into()
                .unwrap_or([0; 4]),
        ) as usize;
        let lcb_chpx = u32::from_le_bytes(
            word_document[chpx_index + 4..chpx_index + 8]
                .try_into()
                .unwrap_or([0; 4]),
        ) as usize;

        if lcb_chpx > 0 {
            let plc = table
                .bytes()
                .get(fc_chpx..fc_chpx + lcb_chpx)
                .map(|s| s.to_vec())
                .unwrap_or_default();
            let entries = fkp::parse_plcf_bte(&plc)?;
            // Every FKP page the bin table names must be updated: a WPS file
            // carries two pages for one paragraph (CHPX and PAPX), and leaving
            // the second one at the old FC range makes WPS drop the final
            // character.
            for entry in &entries {
                let page_offset = entry.pn as usize * fkp::FKP_PAGE_SIZE;
                if page_offset + fkp::FKP_PAGE_SIZE <= word_document.len() {
                    let mut page =
                        word_document[page_offset..page_offset + fkp::FKP_PAGE_SIZE].to_vec();
                    fkp::rewrite_fkp_page(&mut page, fc, fc_end)?;
                    word_document[page_offset..page_offset + fkp::FKP_PAGE_SIZE]
                        .copy_from_slice(&page);
                }
            }

            // The block table's FC range must cover the new text too.
            let mut rebuilt: Vec<fkp::FkpEntry> = entries;
            if let Some(first) = rebuilt.first_mut() {
                first.fc_start = fc;
                first.fc_end = fc_end;
            } else {
                rebuilt.push(fkp::FkpEntry {
                    fc_start: fc,
                    fc_end,
                    pn: 0,
                });
            }
            let new_plc = fkp::build_plcf_bte(&rebuilt);
            if new_plc.len() == lcb_chpx {
                table.overwrite(fc_chpx as u32, &new_plc)?;
            }
        }

        // PlcfBtePapx uses FC (byte) coordinates, not CP. WPS's own file for
        // "Hello WPS Longer Text" carries 0x0800..0x082C, which is the same
        // byte range as the text itself, so the last entry must be the new
        // byte end.
        let papx_index = rg + fkp::RGFCLCB_PLCF_BTE_PAPX * 8;
        let fc_papx = u32::from_le_bytes(
            word_document[papx_index..papx_index + 4]
                .try_into()
                .unwrap_or([0; 4]),
        ) as usize;
        let lcb_papx = u32::from_le_bytes(
            word_document[papx_index + 4..papx_index + 8]
                .try_into()
                .unwrap_or([0; 4]),
        ) as usize;
        if lcb_papx > 0 {
            let plc = table
                .bytes()
                .get(fc_papx..fc_papx + lcb_papx)
                .map(|s| s.to_vec())
                .unwrap_or_default();
            if let Ok(mut entries) = fkp::parse_plcf_bte(&plc) {
                // The PAPX page carries its own FKP; leaving it at the old
                // range makes WPS drop closing characters.
                for entry in &entries {
                    let page_offset = entry.pn as usize * fkp::FKP_PAGE_SIZE;
                    if page_offset + fkp::FKP_PAGE_SIZE <= word_document.len() {
                        let mut page =
                            word_document[page_offset..page_offset + fkp::FKP_PAGE_SIZE].to_vec();
                        fkp::rewrite_fkp_page(&mut page, fc, fc_end)?;
                        word_document[page_offset..page_offset + fkp::FKP_PAGE_SIZE]
                            .copy_from_slice(&page);
                    }
                }
                if let Some(first) = entries.first_mut() {
                    first.fc_start = fc;
                    first.fc_end = fc_end;
                }
                let new_plc = fkp::build_plcf_bte(&entries);
                if new_plc.len() == lcb_papx {
                    table.overwrite(fc_papx as u32, &new_plc)?;
                }
            }
        }
        fib.store_fc_range(&mut word_document);

        self.container
            .set(container::STREAM_WORD_DOCUMENT, word_document);
        self.table = table;
        self.clx = clx;
        self.fib = fib;
        self.text = normalized;
        Ok(())
    }

    /// Replace the document text **in place**, keeping the character count.
    ///
    /// This is the path WPS actually accepts without extra structure: the
    /// FKP pages (CHPX/PlcBteChpx) and paragraph properties are left exactly
    /// as they are, so the reader walks the same piece and finds the same
    /// character properties. Only the text bytes change.
    ///
    /// The replacement must have the same number of UTF-16 code units as the
    /// current text, and existing paragraph, field, table and other document
    /// control codes must remain at the same positions. [`Self::set_text`] is
    /// a separate, potentially destructive whole-document reconstruction API;
    /// use it only for intentionally replaced unstructured documents.
    ///
    /// # Why the length comes from the piece table, not `ccpText`
    ///
    /// `ccpText` counts only the *main document* text. A document with
    /// headers, footers, footnotes or comments stores those sub-documents in
    /// the same piece table, so the piece table can be longer than `ccpText`.
    /// Measured on a WPS-generated document with a header, footer, footnote
    /// and comment: `ccpText` is 720 but the single piece spans 837 units.
    /// The in-place writer must cover the whole piece, otherwise it reports a
    /// phantom length mismatch and refuses to write.
    ///
    /// # Errors
    ///
    /// Returns [`WpsFormatError::MissingStream`] when the `WordDocument` stream
    /// is absent, [`WpsError::Write`] when `text` is not the current length or
    /// when the replacement changes document control codes or cannot be encoded
    /// in the existing pieces. A failed edit leaves the document unchanged.
    pub fn set_text_in_place(&mut self, text: &str) -> Result<(), WpsError> {
        let current = self.clx.total_chars();
        let mut normalized = text.replace("\r\n", "\r").replace('\n', "\r");
        if normalized.encode_utf16().count() + 1 == current as usize && !normalized.ends_with('\r')
        {
            normalized.push('\r');
        }
        self.replace_units(0..current, &normalized)
    }

    /// Replace a range of UTF-16 character positions while preserving its format.
    ///
    /// Positions are relative to the complete piece table, including headers,
    /// footers and other stories. The replacement has the same UTF-16 length as
    /// the range. Paragraph, field, table and other control codes must stay at
    /// their existing positions.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid ranges, changes to controls, split surrogate
    /// pairs, unrepresentable compressed text or conflicting shared pieces.
    pub fn replace_text_range(&mut self, range: Range<u32>, text: &str) -> Result<(), WpsError> {
        self.replace_units(range, text)
    }

    fn replace_units(&mut self, range: Range<u32>, text: &str) -> Result<(), WpsError> {
        let word = self.container.require(container::STREAM_WORD_DOCUMENT)?;
        let mut units = resolve_units(word, &self.clx)?;
        let range = range.start as usize..range.end as usize;
        let Some(previous) = units.get(range.clone()) else {
            return Err(WpsError::Write(
                "text range is outside the piece table".into(),
            ));
        };
        let replacement: Vec<u16> = text.encode_utf16().collect();
        if previous.len() != replacement.len() {
            return Err(WpsError::Write(format!(
                "replacement needs {} UTF-16 units, got {}",
                previous.len(),
                replacement.len()
            )));
        }
        if previous == replacement {
            return Ok(());
        }
        for boundary in [range.start, range.end] {
            if boundary > 0
                && matches!(units[boundary - 1], 0xd800..=0xdbff)
                && matches!(units.get(boundary), Some(0xdc00..=0xdfff))
            {
                return Err(WpsError::Write("text range splits a surrogate pair".into()));
            }
        }
        if previous
            .iter()
            .zip(&replacement)
            .any(|(&old, &new)| old != new && (structure_code(old) || structure_code(new)))
        {
            return Err(WpsError::Write(
                "replacement moves or changes a document control code".into(),
            ));
        }

        units[range.clone()].copy_from_slice(&replacement);
        let mut updated = word.to_vec();
        for piece in &self.clx.pieces {
            let piece_start = piece.cp_start as usize;
            let start = range.start.max(piece_start);
            let end = range.end.min(piece.cp_end as usize);
            if start >= end {
                continue;
            }
            let width = if piece.compressed { 1 } else { 2 };
            let offset = piece.byte_offset() + (start - piece_start) * width;
            for (unit, dest) in units[start..end]
                .iter()
                .zip(updated[offset..offset + (end - start) * width].chunks_exact_mut(width))
            {
                if piece.compressed {
                    // Preserve the original byte for unchanged text.
                    if *unit != decode_compressed(dest[0]) {
                        dest[0] = encode_compressed(*unit).ok_or_else(|| {
                            WpsError::Write(format!(
                                "U+{unit:04X} cannot be stored in a compressed piece"
                            ))
                        })?;
                    }
                } else {
                    dest.copy_from_slice(&unit.to_le_bytes());
                }
            }
        }
        if resolve_units(&updated, &self.clx)? != units {
            return Err(WpsError::Write(
                "shared pieces would change other text positions".into(),
            ));
        }
        self.container.set(container::STREAM_WORD_DOCUMENT, updated);
        self.text = String::from_utf16_lossy(&units);
        Ok(())
    }
}

/// Read the CLX slice out of the table stream.
fn read_clx(table: &[u8], fib: &Fib) -> Result<Vec<u8>, WpsError> {
    let start = fib.fc_clx as usize;
    let end = start
        .checked_add(fib.lcb_clx as usize)
        .ok_or_else(|| WpsFormatError::Truncated("CLX".into()))?;
    table
        .get(start..end)
        .map(|slice| slice.to_vec())
        .ok_or_else(|| WpsFormatError::Truncated("CLX".into()).into())
}

/// Resolve the text as UTF-16 units before decoding to preserve surrogate pairs
/// spanning two pieces and positions in all stories.
pub(crate) fn resolve_units(word: &[u8], clx: &Clx) -> Result<Vec<u16>, WpsError> {
    let mut units = Vec::new();
    for piece in &clx.pieces {
        if piece.cp_start as usize != units.len() || piece.cp_end < piece.cp_start {
            return Err(WpsFormatError::Inconsistent("non-contiguous piece CPs".into()).into());
        }
        let offset = piece.byte_offset();
        let width = if piece.compressed { 1 } else { 2 };
        let end = (piece.char_len() as usize)
            .checked_mul(width)
            .and_then(|len| offset.checked_add(len))
            .ok_or_else(|| WpsFormatError::Truncated("piece text".into()))?;
        let bytes = word
            .get(offset..end)
            .ok_or_else(|| WpsFormatError::Truncated("piece text".into()))?;
        if piece.compressed {
            units.extend(bytes.iter().map(|&byte| decode_compressed(byte)));
        } else {
            units.extend(
                bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&pair| u16::from_le_bytes(pair)),
            );
        }
    }
    Ok(units)
}

fn structure_code(unit: u16) -> bool {
    matches!(unit, 0..=0x1f | 0x7f..=0x9f | 0xfffc..=0xfffd)
}

// [MS-DOC] FcCompressed maps these bytes specially and maps the remaining
// values to the corresponding Unicode code point.
const COMPRESSED_SPECIAL: [u16; 32] = [
    0x20ac, 0x81, 0x201a, 0x0192, 0x201e, 0x2026, 0x2020, 0x2021, 0x02c6, 0x2030, 0x0160, 0x2039,
    0x0152, 0x8d, 0x017d, 0x8f, 0x90, 0x2018, 0x2019, 0x201c, 0x201d, 0x2022, 0x2013, 0x2014,
    0x02dc, 0x2122, 0x0161, 0x203a, 0x0153, 0x9d, 0x017e, 0x0178,
];

fn decode_compressed(byte: u8) -> u16 {
    if (0x80..=0x9f).contains(&byte) {
        COMPRESSED_SPECIAL[(byte - 0x80) as usize]
    } else {
        u16::from(byte)
    }
}

fn encode_compressed(unit: u16) -> Option<u8> {
    if let Ok(byte) = u8::try_from(unit)
        && decode_compressed(byte) == unit
    {
        return Some(byte);
    }
    COMPRESSED_SPECIAL
        .iter()
        .position(|&mapped| mapped == unit)
        .map(|index| 0x80 + index as u8)
}
