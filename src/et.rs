//! Read and write WPS Spreadsheets (`.et`) workbooks.
//!
//! `.et` is an OLE2 compound file whose `Workbook` stream carries a BIFF8
//! record stream — the same container as MS-XLS, with WPS-specific records.
//! The layout below is **measured** on `rich.et`, `copy.et`, `newfile.et`
//! and `roundtrip.et` in `G:\ai\wps-samples`.
//!
//! # Streams
//!
//! | stream | size | storage |
//! |---|---|---|
//! | `Workbook` | 16,429 | regular sectors (33 × 512) |
//! | `ETExtData` | 578 | mini stream (10 slots) |
//! | `SummaryInformation` | 224 | mini stream (4 slots) |
//! | `DocumentSummaryInformation` | 424 | mini stream (7 slots) |
//!
//! The 4096-byte threshold is the same as `.wps`: a stream under it goes to
//! the mini stream, one at or above it to regular sectors. The directory
//! entry's `isectStart` is a mini-stream slot index in the first case and a
//! sector number in the second.
//!
//! # Records
//!
//! A BIFF8 record is a 2-byte type, a 2-byte length, then that many bytes.
//! `rich.et` has 366 records; the most frequent are WPS's own:
//!
//! | type | count | meaning |
//! |---|---|---|
//! | `0x087D` | 52 | non-standard |
//! | `0x0293` | 49 | WPS-specific |
//! | `0x0892` | 42 | non-standard |
//! | `0x0031` | 24 | font |
//! | `0x088D` | 17 | non-standard |
//! | `0x0890` | 17 | non-standard |
//! | `0x041E` | 12 | non-standard |
//! | `0x00E0` | 66 | `XF` (standard) |
//!
//! Standard records (`XF`, `SST`, `LABELSST`, `FORMULA`, `ROW`, `MERGEDCELLS`,
//! `BOUNDSHEET`, `WINDOW1`, `COUNTRY`, `CODEPAGE`) are a minority. The
//! strategy is the same as for `.wps`: **preserve every record verbatim**,
//! and only rewrite the bytes of the record being edited.
//!
//! # L3
//!
//! An in-place write replaces the string inside an `SST` entry and leaves the
//! record lengths alone, so the `Workbook` stream and every other stream keep
//! their size. Measured on `rich.et`: rewriting `Header` → `HDR001` changes
//! 5 bytes at `0x42C2..0x42CA` and nothing else.

use crate::container::{Container, Stream};
use crate::errors::{WpsError, WpsFormatError};

/// Name of the main workbook stream.
pub const STREAM_WORKBOOK: &str = "Workbook";

/// One BIFF8 record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    /// The record type.
    pub kind: u16,
    /// The record's payload, without its 4-byte header.
    pub data: Vec<u8>,
    /// Offset of the record in the stream.
    pub offset: usize,
}

impl Record {
    /// The record's total length in the stream, header included.
    #[must_use]
    pub fn total_len(&self) -> usize {
        4 + self.data.len()
    }
}

/// Parse a BIFF8 stream into its records.
///
/// # Errors
///
/// Returns [`WpsFormatError::Truncated`] when a record's header or payload
/// runs past the end of the stream.
pub fn parse_records(stream: &[u8]) -> Result<Vec<Record>, WpsError> {
    let mut out = Vec::new();
    let mut at = 0usize;
    while at + 4 <= stream.len() {
        let kind = read_u16(stream, at)?;
        let len = read_u16(stream, at + 2)? as usize;
        let start = at + 4;
        let end = start
            .checked_add(len)
            .ok_or_else(|| WpsFormatError::Truncated("record".to_string()))?;
        if end > stream.len() {
            return Err(WpsFormatError::Truncated(format!("record 0x{kind:04X}")).into());
        }
        out.push(Record {
            kind,
            data: stream[start..end].to_vec(),
            offset: at,
        });
        at = end;
    }
    Ok(out)
}

/// Serialise records back into a stream.
///
/// The record order and every payload are preserved, so a stream that parsed
/// and serialised again is byte-identical.
#[must_use]
pub fn build_records(records: &[Record]) -> Vec<u8> {
    let total: usize = records.iter().map(Record::total_len).sum();
    let mut out = Vec::with_capacity(total);
    for record in records {
        out.extend_from_slice(&record.kind.to_le_bytes());
        let len = u16::try_from(record.data.len()).unwrap_or(u16::MAX);
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&record.data);
    }
    out
}

/// A `.et` workbook: its container plus the parsed record stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workbook {
    /// The whole OLE2 container, so every other stream survives.
    pub container: Container,
    /// The `Workbook` stream's records, in order.
    pub records: Vec<Record>,
}

impl Workbook {
    /// Open a `.et` workbook.
    ///
    /// # Errors
    ///
    /// Returns [`WpsError::Container`] when the bytes are not an OLE2
    /// compound file, [`WpsFormatError::MissingStream`] when the `Workbook`
    /// stream is absent, and [`WpsFormatError::Truncated`] when the record
    /// stream does not parse.
    pub fn open(path: impl AsRef<std::path::Path>) -> Result<Self, WpsError> {
        Self::from_bytes(&std::fs::read(path)?)
    }

    /// Read a workbook from an in-memory buffer.
    ///
    /// # Errors
    ///
    /// See [`Workbook::open`].
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, WpsError> {
        let container = Container::from_bytes(bytes)?;
        let stream = container
            .get(STREAM_WORKBOOK)
            .ok_or_else(|| WpsFormatError::MissingStream(STREAM_WORKBOOK.to_string()))?;
        let records = parse_records(&stream.bytes)?;
        Ok(Self { container, records })
    }

    /// The records of one type.
    pub fn records_of(&self, kind: u16) -> impl Iterator<Item = &Record> {
        self.records.iter().filter(move |r| r.kind == kind)
    }

    /// The workbook's bytes: the `Workbook` stream rebuilt from the records,
    /// every other stream unchanged.
    ///
    /// # Errors
    ///
    /// Returns [`WpsError::Container`] when the container cannot be written.
    pub fn to_bytes(&self) -> Result<Vec<u8>, WpsError> {
        let mut out = self.clone();
        out.set(STREAM_WORKBOOK, build_records(&out.records));
        out.container.to_bytes()
    }

    /// Replace a stream's bytes.
    pub fn set(&mut self, name: &str, bytes: Vec<u8>) {
        self.container.set(name, bytes);
    }

    /// Write the workbook in place, replacing the `Workbook` stream.
    ///
    /// # Errors
    ///
    /// Returns [`WpsError::Io`] when the write fails, and [`WpsError::Write`]
    /// when the rebuilt stream no longer fits the original sectors.
    pub fn write_in_place(&self, path: impl AsRef<std::path::Path>) -> Result<(), WpsError> {
        let mut patched = self.clone();
        patched.set(STREAM_WORKBOOK, build_records(&patched.records));
        patched.container.write_in_place(path)
    }

    /// The stream at `name`, if the container has one.
    #[must_use]
    pub fn stream(&self, name: &str) -> Option<&Stream> {
        self.container.get(name)
    }
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, WpsError> {
    let end = offset
        .checked_add(2)
        .ok_or_else(|| WpsFormatError::Truncated("record".to_string()))?;
    let slice = bytes
        .get(offset..end)
        .ok_or_else(|| WpsFormatError::Truncated("record".to_string()))?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_round_trips() -> Result<(), WpsError> {
        // 0x00E0 XF with a 4-byte payload, then 0x000A BOF.
        let stream = [0xE0, 0x00, 0x04, 0x00, 0x01, 0x02, 0x03, 0x04, 0x0A, 0x00, 0x00, 0x00];
        let records = parse_records(&stream)?;
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].kind, 0x00E0);
        assert_eq!(records[0].data, vec![1, 2, 3, 4]);
        assert_eq!(records[1].kind, 0x000A);
        assert_eq!(build_records(&records), stream);
        Ok(())
    }

    #[test]
    fn a_truncated_record_is_rejected() {
        // The length says 8 bytes but only 2 follow.
        assert!(parse_records(&[0xE0, 0x00, 0x08, 0x00, 0x01, 0x02]).is_err());
    }

    #[test]
    fn a_trailing_partial_header_is_ignored() -> Result<(), WpsError> {
        let records = parse_records(&[0xE0, 0x00, 0x00, 0x00, 0x0A])?;
        assert_eq!(records.len(), 1);
        Ok(())
    }
}
