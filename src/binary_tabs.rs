//! Custom paragraph tab stops from binary Writer paragraph modifiers.

use std::collections::BTreeMap;

use crate::{BinaryFormatting, WpsError, WpsFormatError};

const TAB_PAPX: u16 = 0xc60d;
const TAB_WITH_TOLERANCE: u16 = 0xc615;
const MIN_TOLERANCE_TWIPS: i32 = 25;

/// Alignment operation performed by a custom tab stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryTabAlignment {
    Left,
    Center,
    Right,
    Decimal,
    Bar,
    List,
    Other(u8),
}

/// Leader associated with a custom tab stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryTabLeader {
    None,
    Dot,
    Hyphen,
    Underscore,
    Heavy,
    MiddleDot,
    Default,
    Other(u8),
}

/// A positioned custom tab stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BinaryTabStop {
    /// Signed position in twips.
    pub position_twips: i16,
    pub alignment: BinaryTabAlignment,
    pub leader: BinaryTabLeader,
}

impl BinaryFormatting {
    /// Resolve custom tab stops from the paragraph's stored property layers.
    ///
    /// Returns stops sorted by signed position, after ordered deletions and
    /// additions. Does not include the document's repeated default tab interval.
    ///
    /// # Errors
    /// Returns an error for malformed nonempty tab modifiers.
    pub fn custom_tab_stops(&self) -> Result<Vec<BinaryTabStop>, WpsError> {
        let mut tabs = BTreeMap::new();
        for op in self.paragraph.iter().filter(|op| matches!(op.opcode, TAB_PAPX | TAB_WITH_TOLERANCE)) {
            // The binary reader preserves omitted terminal operands as empty.
            if !op.operand.is_empty() {
                apply(&mut tabs, &op.operand, op.opcode == TAB_WITH_TOLERANCE)?;
            }
        }
        Ok(tabs.into_values().collect())
    }
}

fn apply(
    tabs: &mut BTreeMap<i16, BinaryTabStop>,
    bytes: &[u8],
    has_tolerance: bool,
) -> Result<(), WpsError> {
    let [length, deleted, data @ ..] = bytes else {
        return Err(invalid("missing counts"));
    };
    if !(has_tolerance && *length == 255) && usize::from(*length) + 1 != bytes.len() {
        return Err(invalid("invalid operand length"));
    }
    let deleted = usize::from(*deleted);
    let delete_bytes = deleted * if has_tolerance { 4 } else { 2 };
    if deleted > 64 {
        return Err(invalid("too many deletions"));
    }
    let positions = data.get(..2 * deleted).ok_or_else(|| invalid("truncated deletions"))?;
    let [added, add_data @ ..] = data.get(delete_bytes..).ok_or_else(|| invalid("truncated tolerances"))?
    else {
        return Err(invalid("missing additions"));
    };
    let added = usize::from(*added);
    if added > 64 || add_data.len() != 3 * added {
        return Err(invalid("invalid additions"));
    }

    for (index, &raw) in positions.as_chunks::<2>().0.iter().enumerate() {
        let position = i32::from(i16::from_le_bytes(raw));
        let radius = if has_tolerance {
            let start = 2 * deleted + 2 * index;
            i32::from(i16::from_le_bytes([data[start], data[start + 1]])).max(MIN_TOLERANCE_TWIPS)
        } else {
            MIN_TOLERANCE_TWIPS
        };
        tabs.retain(|&existing, _| (i32::from(existing) - position).abs() > radius);
    }
    for (&raw, &format) in add_data[..2 * added].as_chunks::<2>().0.iter().zip(&add_data[2 * added..]) {
        let position_twips = i16::from_le_bytes(raw);
        let alignment = match format & 7 {
            0 => BinaryTabAlignment::Left,
            1 => BinaryTabAlignment::Center,
            2 => BinaryTabAlignment::Right,
            3 => BinaryTabAlignment::Decimal,
            4 => BinaryTabAlignment::Bar,
            6 => BinaryTabAlignment::List,
            other => BinaryTabAlignment::Other(other),
        };
        let leader = if alignment == BinaryTabAlignment::Bar {
            BinaryTabLeader::None
        } else {
            match (format >> 3) & 7 {
                0 => BinaryTabLeader::None,
                1 => BinaryTabLeader::Dot,
                2 => BinaryTabLeader::Hyphen,
                3 => BinaryTabLeader::Underscore,
                4 => BinaryTabLeader::Heavy,
                5 => BinaryTabLeader::MiddleDot,
                7 => BinaryTabLeader::Default,
                other => BinaryTabLeader::Other(other),
            }
        };
        tabs.insert(position_twips, BinaryTabStop { position_twips, alignment, leader });
    }
    Ok(())
}

fn invalid(reason: &str) -> WpsError {
    WpsFormatError::Inconsistent(format!("invalid binary tab stops: {reason}")).into()
}
