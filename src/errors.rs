//! Errors raised by `wpsio`.

use thiserror::Error;

/// Any failure produced by this crate.
#[derive(Debug, Error)]
pub enum WpsError {
    #[error("container error: {0}")]
    Container(String),

    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),

    #[error("not a valid .wps file: {0}")]
    Format(#[from] WpsFormatError),

    #[error("encrypted document: {0}")]
    Encrypted(String),

    #[error("unsupported operation: {0}")]
    Unsupported(String),

    #[error("write would lose fidelity: {0}")]
    Write(String),
}

/// A structural problem in the container or the record stream.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum WpsFormatError {
    #[error("missing stream {0}")]
    MissingStream(String),

    #[error("word identifier {found:#06X} is not a WPS/MS-DOC document")]
    BadWordIdentifier { found: u16 },

    #[error("FIB is truncated: {0}")]
    Truncated(String),

    #[error("record stream is inconsistent: {0}")]
    Inconsistent(String),

    #[error("stream {stream} is {actual} bytes, expected {expected}")]
    StreamSize {
        stream: String,
        actual: usize,
        expected: usize,
    },
}

/// A requested operation lies outside the L2 scope.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum WpsUnsupportedError {
    #[error("encrypted documents are not supported")]
    Encrypted,

    #[error("word 6 / 95 documents are not supported")]
    Word6,

    #[error("{0} is not supported at L2")]
    Level(String),
}

/// A write that cannot be completed without losing information.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum WpsWriteError {
    #[error("unknown record {kind:#06X} at offset {offset} would be dropped")]
    UnknownRecordDropped { kind: u16, offset: usize },

    #[error("text length changed but the piece table could not be rebuilt")]
    PieceTableRebuild,
}
