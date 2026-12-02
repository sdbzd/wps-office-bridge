//! Byte-level access to the `0Table` / `1Table` stream.
//!
//! The table stream is **not** a BIFF record list. It is a flat arena that the
//! FIB addresses through `rgFcLcb` pairs (`fcClx`/`lcbClx`, `fcPlcf`/`lcbPlcf`,
//! …). Each block is a `Plc` (a CP array followed by a fixed-size element
//! array) or a `Prc` (a single `sprm`).
//!
//! Because the arena is position-addressed, the only safe way to preserve
//! data we do not understand is to keep the **whole block** verbatim and
//! re-emit it at its original offset. That is what [`Table`] does.

use crate::errors::{WpsError, WpsFormatError};

/// A table block we have not interpreted.
///
/// `offset` is the offset inside the owning table stream. `bytes` covers the
/// whole block, so writing it back is a byte copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownRecord {
    pub kind: u16,
    pub offset: usize,
    pub bytes: Vec<u8>,
}

impl UnknownRecord {
    /// Number of payload bytes held by this record.
    #[must_use]
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    /// `true` when the record carries no payload.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }
}

/// The table stream, kept as a byte arena plus the blocks the FIB names.
///
/// Fidelity rule: the arena is never re-serialised from a parsed model.
/// Edits are applied as in-place overwrites of the affected block, and a
/// block that changes length is refused at L2 (see [`Table::replace_block`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Table {
    bytes: Vec<u8>,
    blocks: Vec<Block>,
}

/// One FIB-addressed block inside the table stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Block {
    /// `fc` from the FIB pair.
    pub fc: u32,
    /// `lcb` from the FIB pair.
    pub lcb: u32,
}

impl Block {
    /// Byte range this block occupies inside the table arena.
    #[must_use]
    pub fn range(&self) -> std::ops::Range<usize> {
        let start = self.fc as usize;
        start..start + self.lcb as usize
    }
}

impl Table {
    /// Wrap a table arena and its FIB-addressed blocks.
    #[must_use]
    pub fn parse(bytes: Vec<u8>, blocks: Vec<Block>) -> Self {
        Self { bytes, blocks }
    }

    /// The raw table arena.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The FIB-addressed blocks, in FIB order.
    #[must_use]
    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    /// Read a block's bytes, or `None` when the FIB pair is outside the arena.
    #[must_use]
    pub fn block(&self, index: usize) -> Option<&[u8]> {
        let block = self.blocks.get(index)?;
        self.bytes.get(block.range())
    }

    /// Overwrite a block in place.
    ///
    /// L2 requires a same-length replacement: a longer or shorter block would
    /// move every following block, and the FIB addresses are absolute. The
    /// caller that needs a resize must rebuild the FIB too (L3).
    ///
    /// # Errors
    ///
    /// Returns [`WpsFormatError::Inconsistent`] when no block has that index,
    /// and [`WpsError::Write`] when `payload` is not the block's length.
    pub fn replace_block(&mut self, index: usize, payload: &[u8]) -> Result<(), WpsError> {
        let block = self
            .blocks
            .get(index)
            .copied()
            .ok_or_else(|| WpsFormatError::Inconsistent(format!("no block at index {index}")))?;
        if payload.len() != block.lcb as usize {
            return Err(WpsError::Write(format!(
                "block {index} is {} bytes; a same-length replacement is required at L2",
                block.lcb
            )));
        }
        self.bytes[block.range()].copy_from_slice(payload);
        Ok(())
    }

    /// Append a block at the end of the arena and return its new `Block`.
    ///
    /// # Errors
    ///
    /// Returns [`WpsError::Write`] when the payload is too large for a 32-bit
    /// `lcb` field.
    pub fn append(&mut self, payload: &[u8]) -> Result<Block, WpsError> {
        if payload.len() > u32::MAX as usize {
            return Err(WpsError::Write("block exceeds u32".into()));
        }
        let block = Block {
            fc: self.bytes.len() as u32,
            lcb: payload.len() as u32,
        };
        self.bytes.extend_from_slice(payload);
        self.blocks.push(block);
        Ok(block)
    }

    /// Overwrite a block in place, keeping the FIB pair unchanged.
    ///
    /// This is the L2-safe path: the FIB address stays valid, so WPS (which
    /// resolves `fcClx` at its original offset) finds the new CLX.
    ///
    /// # Errors
    ///
    /// Returns [`WpsError::Write`] when the byte range overflows or runs past
    /// the end of the arena.
    pub fn overwrite(&mut self, fc: u32, payload: &[u8]) -> Result<(), WpsError> {
        let start = fc as usize;
        let end = start
            .checked_add(payload.len())
            .ok_or_else(|| WpsError::Write("block range overflows".into()))?;
        if end > self.bytes.len() {
            return Err(WpsError::Write(format!(
                "block {fc:#X}..{end:#X} does not fit in the {} byte table",
                self.bytes.len()
            )));
        }
        self.bytes[start..end].copy_from_slice(payload);
        Ok(())
    }
}
