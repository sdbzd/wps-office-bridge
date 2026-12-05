//! Effective alignment from binary Writer paragraph properties.

use crate::{Sprm, WpsError, WpsFormatError};

const PHYSICAL: u16 = 0x2403;
const LOGICAL: u16 = 0x2461;

/// Binary paragraph alignment, before resolving writing direction and language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryParagraphAlignment {
    /// Physical left edge, independent of writing direction.
    PhysicalLeft,
    /// Physical right edge, independent of writing direction.
    PhysicalRight,
    /// Beginning edge in the paragraph's writing direction.
    Start,
    /// Ending edge in the paragraph's writing direction.
    End,
    /// Centered.
    Center,
    /// Justified to both edges.
    Justified,
    /// Legacy physical justification with low character compression.
    LegacyJustifiedLow,
    /// Legacy physical justification with medium character compression.
    LegacyJustifiedMedium,
    /// Legacy physical justification with high character compression.
    LegacyJustifiedHigh,
    /// Distribute characters across the entire width.
    Distributed,
    /// Medium Kashida (medium character compression in non-Arabic text).
    MediumKashida,
    /// Indented alignment.
    Indented,
    /// High Kashida.
    HighKashida,
    /// Low Kashida.
    LowKashida,
    /// Thai distributed alignment.
    ThaiDistributed,
}

impl BinaryParagraphAlignment {
    /// Decode an ordered group of paragraph modifiers (one style or PAPX).
    ///
    /// A WPS group can place a same-byte legacy companion immediately after
    /// its logical counterpart. Keep the logical member of that mirrored
    /// pair, but allow the last property of a genuinely different value or
    /// later group to override it. See [MS-DOC paragraph properties](
    /// https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-doc/484822ee-a9d9-4af4-8423-29fda67a6a58).
    ///
    /// # Errors
    /// Returns an error if the winning nonempty operand has an invalid length
    /// or an unrecognized value for its opcode.
    pub fn from_property_group(properties: &[Sprm]) -> Result<Option<Self>, WpsError> {
        alignment_operand(properties.iter()).map(Self::decode).transpose()
    }

    pub(crate) fn decode(op: &Sprm) -> Result<Self, WpsError> {
        use BinaryParagraphAlignment::{
            Center, Distributed, End, HighKashida, Indented, Justified,
            LegacyJustifiedHigh, LegacyJustifiedLow, LegacyJustifiedMedium, LowKashida,
            MediumKashida, PhysicalLeft, PhysicalRight, Start, ThaiDistributed,
        };

        let alignment = match (op.opcode, op.operand.as_slice()) {
            (_, [1]) => Center,
            (PHYSICAL, [0]) => PhysicalLeft,
            (PHYSICAL, [2]) => PhysicalRight,
            (PHYSICAL, [3]) => LegacyJustifiedLow,
            (PHYSICAL, [4]) => LegacyJustifiedMedium,
            (PHYSICAL, [5]) => LegacyJustifiedHigh,
            (LOGICAL, [0]) => Start,
            (LOGICAL, [2]) => End,
            (LOGICAL, [3]) => Justified,
            (LOGICAL, [4]) => Distributed,
            (LOGICAL, [5]) => MediumKashida,
            (LOGICAL, [6]) => Indented,
            (LOGICAL, [7]) => HighKashida,
            (LOGICAL, [8]) => LowKashida,
            (LOGICAL, [9]) => ThaiDistributed,
            _ => {
                return Err(
                    WpsFormatError::Inconsistent("invalid binary paragraph alignment".into()).into(),
                );
            }
        };
        Ok(alignment)
    }
}

pub(crate) fn alignment_operand<'a>(
    properties: impl IntoIterator<Item = &'a Sprm>,
) -> Option<&'a Sprm> {
    let mut winner = None;
    let mut previous: Option<&Sprm> = None;
    for op in properties {
        if matches!(op.opcode, LOGICAL | PHYSICAL) && !op.operand.is_empty() {
            let mirrored = op.opcode == PHYSICAL
                && matches!(op.operand.as_slice(), [0..=5])
                && previous.is_some_and(|logical| {
                    logical.opcode == LOGICAL && logical.operand == op.operand
                });
            if !mirrored {
                winner = Some(op);
            }
        }
        previous = Some(op);
    }
    winner
}
