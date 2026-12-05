//! Page borders stored in binary Writer section properties.

use super::SectionLayout;
use crate::{BinaryParagraphBorderStyle, Sprm, WpsError, WpsFormatError};

/// Stored page border for one physical edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryPageBorder {
    /// Legacy four-byte Brc80, retained without applying a color palette.
    Legacy(u32),
    /// Modern border with a full COLORREF, line type, width and spacing.
    Modern(BinaryParagraphBorderStyle),
}

/// Pages of this section to which the stored border applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryPageBorderScope {
    AllPages,
    FirstPageOnly,
    AllButFirst,
    Other(u8),
}

/// Whether the border is in front of the page content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryPageBorderDepth {
    InFront,
    Behind,
    Other(u8),
}

/// Reference point for the stored border spacing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryPageBorderOffset {
    FromText,
    FromPageEdge,
    Other(u8),
}

/// Explicit page border placement. This does not imply any visible stroke.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BinaryPageBorderPlacement {
    pub scope: BinaryPageBorderScope,
    pub depth: BinaryPageBorderDepth,
    pub offset: BinaryPageBorderOffset,
    /// Original placement word, including any nonstandard reserved bits.
    pub raw: u16,
}

/// The four independent borders and optional placement record.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BinaryPageBorders {
    pub top: Option<BinaryPageBorder>,
    pub left: Option<BinaryPageBorder>,
    pub bottom: Option<BinaryPageBorder>,
    pub right: Option<BinaryPageBorder>,
    pub placement: Option<BinaryPageBorderPlacement>,
}

impl SectionLayout {
    /// Read borders and placement in source order. Later records for the same
    /// edge win, including an explicit no-line border. This does not lay out
    /// or draw a border, or assume that a placement record supplies edges.
    ///
    /// # Errors
    /// Returns an error if a winning border or placement operand is malformed.
    pub fn page_borders(&self) -> Result<BinaryPageBorders, WpsError> {
        let mut edges = [None; 4];
        let mut placement = None;
        for property in &self.modifiers {
            match property.opcode {
                0x702b..=0x702e => edges[usize::from(property.opcode - 0x702b)] = Some(property),
                0xd234..=0xd237 => edges[usize::from(property.opcode - 0xd234)] = Some(property),
                0x522f => placement = Some(property),
                _ => {}
            }
        }
        let [top, left, bottom, right] = edges;
        let edge = |op: Option<&Sprm>| op.map(decode_edge).transpose();
        Ok(BinaryPageBorders {
            top: edge(top)?,
            left: edge(left)?,
            bottom: edge(bottom)?,
            right: edge(right)?,
            placement: placement.map(decode_placement).transpose()?,
        })
    }
}

fn decode_edge(op: &Sprm) -> Result<BinaryPageBorder, WpsError> {
    match (op.opcode, op.operand.as_slice()) {
        (0x702b..=0x702e, [a, b, c, d]) => {
            Ok(BinaryPageBorder::Legacy(u32::from_le_bytes([*a, *b, *c, *d])))
        }
        (0xd234..=0xd237, [8, bytes @ ..]) => {
            let bytes: &[u8; 8] = bytes.try_into().map_err(|_| invalid(op.opcode))?;
            Ok(BinaryPageBorder::Modern(crate::binary_table_borders::border(bytes, false)))
        }
        _ => Err(invalid(op.opcode)),
    }
}

fn decode_placement(op: &Sprm) -> Result<BinaryPageBorderPlacement, WpsError> {
    let &[flags, reserved] = op.operand.as_slice() else {
        return Err(invalid(op.opcode));
    };
    let scope = match flags & 0x07 {
        0 => BinaryPageBorderScope::AllPages,
        1 => BinaryPageBorderScope::FirstPageOnly,
        2 => BinaryPageBorderScope::AllButFirst,
        other => BinaryPageBorderScope::Other(other),
    };
    let depth = match (flags >> 3) & 0x03 {
        0 => BinaryPageBorderDepth::InFront,
        1 => BinaryPageBorderDepth::Behind,
        other => BinaryPageBorderDepth::Other(other),
    };
    let offset = match flags >> 5 {
        0 => BinaryPageBorderOffset::FromText,
        1 => BinaryPageBorderOffset::FromPageEdge,
        other => BinaryPageBorderOffset::Other(other),
    };
    Ok(BinaryPageBorderPlacement { scope, depth, offset, raw: u16::from_le_bytes([flags, reserved]) })
}

fn invalid(opcode: u16) -> WpsError {
    WpsFormatError::Inconsistent(format!("invalid binary page border operand {opcode:#06x}")).into()
}
