//! Binary Writer formatting as stored in the file. CP ranges use UTF-16 units.
//!
//! The records expose the source properties and style IDs. A consumer can
//! apply its own inheritance, list, table and layout rules against these records.

use std::{borrow::Cow, ops::Range};

use crate::fkp::{self, ChpxRun, PapxRun};
use crate::{Font, StyleSheet, WpsDocument, WpsError, WpsFormatError, container, fonts, stsh};

/// A formatting record projected from file offsets back to character positions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatRun<T> {
    /// UTF-16 positions in the complete Writer piece table.
    pub cp: Range<u32>,
    /// Original FKP record, including its byte range and property bytes.
    pub record: T,
}

/// Direct formatting and named styles from a binary Writer document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Formatting {
    /// Named style sheet when it is present.
    pub styles: Option<StyleSheet>,
    /// Font definitions referenced by character properties.
    pub fonts: Vec<Font>,
    /// Character runs in CP order.
    pub characters: Vec<FormatRun<ChpxRun>>,
    /// Paragraph formatting runs in CP order.
    pub paragraphs: Vec<FormatRun<PapxRun>>,
}

impl WpsDocument {
    /// Get the raw bytes of a table record by its FibRgFcLcb index.
    ///
    /// Use this for style, list, font and other records whose raw payload is
    /// needed by the caller. Missing and zero-length records return `None`.
    ///
    /// # Errors
    ///
    /// Returns an error when a declared record is truncated.
    pub fn table_block(&self, index: usize) -> Result<Option<&[u8]>, WpsError> {
        Ok(self.table_block_with_offset(index)?.map(|(_, block)| block))
    }

    pub(crate) fn table_block_with_offset(
        &self,
        index: usize,
    ) -> Result<Option<(u32, &[u8])>, WpsError> {
        if index >= self.fib.cb_rg_fc_lcb as usize {
            return Ok(None);
        }
        let word = self.container.require(container::STREAM_WORD_DOCUMENT)?;
        let at = self
            .fib
            .rg_fc_lcb_offset
            .checked_add(index * 8)
            .ok_or_else(|| WpsFormatError::Truncated("FibRgFcLcb".into()))?;
        let fc = read_u32(word, at)?;
        let lcb = read_u32(word, at + 4)? as usize;
        if lcb == 0 {
            return Ok(None);
        }
        let end = (fc as usize)
            .checked_add(lcb)
            .ok_or_else(|| WpsFormatError::Truncated(format!("table record {index:#x}")))?;
        self.table
            .bytes()
            .get(fc as usize..end)
            .map(|block| Some((fc, block)))
            .ok_or_else(|| WpsFormatError::Truncated(format!("table record {index:#x}")).into())
    }

    /// Read named styles and map direct formatting onto the piece table.
    ///
    /// # Errors
    ///
    /// Returns an error if a referenced table record, FKP or style is malformed.
    pub fn formatting(&self) -> Result<Formatting, WpsError> {
        Ok(Formatting {
            styles: self.table_block(1)?.map(stsh::parse).transpose()?,
            fonts: self
                .table_block(0x0f)?
                .map(fonts::parse)
                .transpose()?
                .unwrap_or_default(),
            characters: self.project_runs(
                fkp::RGFCLCB_PLCF_BTE_CHPX,
                fkp::parse_fkp_page,
                |r| r.fc_start..r.fc_end,
            )?,
            paragraphs: self.paragraph_runs()?,
        })
    }

    pub(crate) fn paragraph_runs(&self) -> Result<Vec<FormatRun<PapxRun>>, WpsError> {
        self.project_runs(fkp::RGFCLCB_PLCF_BTE_PAPX, fkp::parse_papx_fkp_page, |r| {
            r.fc_start..r.fc_end
        })
    }

    /// Resolve paragraph modifiers stored in the Data stream.
    ///
    /// Regular runs borrow their inline bytes. Huge PAPX replaces the inline
    /// pointer, and external table properties precede any inline modifiers.
    ///
    /// # Errors
    ///
    /// Returns an error if the Data stream or a referenced payload is missing.
    pub fn paragraph_properties<'a>(&'a self, run: &'a PapxRun) -> Result<Cow<'a, [u8]>, WpsError> {
        let raw = run.papx.as_slice();
        let Some((range, append_inline)) = self.external_papx(run)? else {
            return Ok(Cow::Borrowed(raw));
        };
        let payload = &self.container.require(container::STREAM_DATA)?[range];
        if append_inline {
            return Ok(Cow::Owned([payload, &raw[6..]].concat()));
        }
        Ok(Cow::Borrowed(payload))
    }

    pub(crate) fn external_papx(
        &self,
        run: &PapxRun,
    ) -> Result<Option<(Range<usize>, bool)>, WpsError> {
        let raw = run.papx.as_slice();
        let Some(&opcode) = raw.first_chunk::<2>() else {
            return Ok(None);
        };
        let opcode = u16::from_le_bytes(opcode);
        if !matches!(opcode, 0x6645 | 0x6646 | 0x646b) {
            return Ok(None);
        }
        let data = self.container.require(container::STREAM_DATA)?;
        let at = read_u32(raw, 2)? as usize;
        let tail = data
            .get(at..)
            .ok_or_else(|| WpsFormatError::Truncated("external PAPX".into()))?;
        let len = u16::from_le_bytes(
            *tail
                .first_chunk::<2>()
                .ok_or_else(|| WpsFormatError::Truncated("external PAPX length".into()))?,
        ) as usize;
        tail.get(2..2 + len)
            .ok_or_else(|| WpsFormatError::Truncated("external PAPX".into()))?;
        Ok(Some((at + 2..at + 2 + len, opcode == 0x646b)))
    }

    fn project_runs<T: Clone>(
        &self,
        index: usize,
        parse: impl Fn(&[u8]) -> Result<Vec<T>, WpsError>,
        fc: impl Fn(&T) -> Range<u32>,
    ) -> Result<Vec<FormatRun<T>>, WpsError> {
        let Some(block) = self.table_block(index)? else {
            return Ok(Vec::new());
        };
        let word = self.container.require(container::STREAM_WORD_DOCUMENT)?;
        let mut runs = Vec::new();
        for entry in fkp::parse_plcf_bte(block)? {
            for record in parse(fkp::fkp_page(word, entry.pn)?)? {
                let range = fc(&record);
                let start = range.start.max(entry.fc_start);
                let end = range.end.min(entry.fc_end);
                if start < end {
                    runs.push((start, end, record));
                }
            }
        }
        runs.sort_by_key(|(start, _, _)| *start);
        if runs.windows(2).any(|pair| pair[0].1 > pair[1].0) {
            return Err(
                WpsFormatError::Inconsistent("overlapping formatting ranges".into()).into(),
            );
        }

        let mut projected = Vec::new();
        for piece in &self.clx.pieces {
            let width = if piece.compressed { 1 } else { 2 };
            let first = piece.byte_offset() as u32;
            let last = first
                .checked_add(
                    piece
                        .char_len()
                        .checked_mul(width)
                        .ok_or_else(|| WpsFormatError::Truncated("piece range".into()))?,
                )
                .ok_or_else(|| WpsFormatError::Truncated("piece range".into()))?;
            for (start, end, record) in &runs[runs.partition_point(|(_, end, _)| *end <= first)..] {
                if *start >= last {
                    break;
                }
                let start = start.max(&first) - first;
                let end = end.min(&last) - first;
                if start >= end {
                    continue;
                }
                if !start.is_multiple_of(width) || !end.is_multiple_of(width) {
                    return Err(WpsFormatError::Inconsistent(
                        "formatting splits a UTF-16 unit".into(),
                    )
                    .into());
                }
                projected.push(FormatRun {
                    cp: piece.cp_start + start / width..piece.cp_start + end / width,
                    record: record.clone(),
                });
            }
        }
        Ok(projected)
    }
}

fn read_u32(bytes: &[u8], at: usize) -> Result<u32, WpsError> {
    bytes
        .get(at..at.saturating_add(4))
        .and_then(|slice| slice.try_into().ok())
        .map(u32::from_le_bytes)
        .ok_or_else(|| WpsFormatError::Truncated("FibRgFcLcb".into()).into())
}
