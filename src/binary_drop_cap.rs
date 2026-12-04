//! Drop-cap settings and measured frame placement for binary Writer paragraphs.

use crate::float_layout::{EmuRect, PlacedFloat, WrapInsets, WrapMode, WrapSide};
use crate::page_layout::EMU_PER_TWIP;
use crate::{BinaryFormatting, Sprm, WpsDocument, WpsError, WpsFormatError};

const STYLE: u16 = 0x442c;
const HORIZONTAL_DISTANCE: [u16; 2] = [0x842f, 0x4622];
const VERTICAL_DISTANCE: [u16; 1] = [0x842e];

/// Where a dropped capital is placed relative to the paragraph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropCapPosition {
    /// The cap occupies space at the paragraph's leading edge.
    InText,
    /// The cap sits outside the paragraph, in its leading margin.
    InMargin,
}

/// Drop-cap style and frame distances from effective binary paragraph properties.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BinaryDropCap {
    pub position: DropCapPosition,
    /// Number of measured text lines the cap sinks into.
    pub lines_to_drop: u8,
    /// Minimum horizontal frame-to-text distance, in twips.
    pub horizontal_distance_twips: u16,
    /// Minimum vertical frame-to-text distance, in twips.
    pub vertical_distance_twips: u16,
}

impl BinaryFormatting {
    /// Interpret the effective drop-cap style and its text distances in a
    /// standard binary Writer paragraph.
    ///
    /// # Errors
    /// Returns an error for truncated operands or an invalid drop-cap setting.
    pub fn drop_cap(&self) -> Result<Option<BinaryDropCap>, WpsError> {
        let read = |codes: &[u16]| {
            self.paragraph
                .iter()
                .rev()
                .find(|property| codes.contains(&property.opcode))
                .map(|property| {
                    property
                        .operand
                        .first_chunk::<2>()
                        .copied()
                        .map(u16::from_le_bytes)
                        .ok_or_else(|| {
                            WpsFormatError::Truncated(format!(
                                "drop cap property {:#x}",
                                property.opcode
                            ))
                        })
                })
                .transpose()
        };
        let Some(dcs) = read(&[STYLE])? else {
            return Ok(None);
        };
        let position = match dcs & 7 {
            0 => return Ok(None),
            1 => DropCapPosition::InText,
            2 => DropCapPosition::InMargin,
            _ => return Err(invalid("invalid drop cap position")),
        };
        let lines_to_drop = ((dcs >> 3) & 31) as u8;
        if !(1..=10).contains(&lines_to_drop) {
            return Err(invalid("invalid number of dropped lines"));
        }
        let distance = |codes: &[u16]| {
            let value = read(codes)?.unwrap_or_default();
            if value > 31_680 {
                return Err(invalid("invalid drop cap text distance"));
            }
            Ok(value)
        };
        Ok(Some(BinaryDropCap {
            position,
            lines_to_drop,
            horizontal_distance_twips: distance(&HORIZONTAL_DISTANCE)?,
            vertical_distance_twips: distance(&VERTICAL_DISTANCE)?,
        }))
    }
}

impl WpsDocument {
    pub(crate) fn replace_drop_cap(&mut self, cp: u32, cap: BinaryDropCap) -> Result<(), WpsError> {
        if !(1..=10).contains(&cap.lines_to_drop)
            || cap.horizontal_distance_twips > 31_680
            || cap.vertical_distance_twips > 31_680
        {
            return Err(WpsError::Write("invalid drop-cap settings".into()));
        }
        let units = crate::doc::resolve_units(
            self.container
                .require(crate::container::STREAM_WORD_DOCUMENT)?,
            &self.clx,
        )?;
        if units.get(cp as usize) != Some(&13) {
            return Err(WpsError::Write(
                "drop-cap CP must select a paragraph mark".into(),
            ));
        }
        self.edit_direct_papx(cp, |document, run, modifiers| {
            let runs = document.paragraph_runs()?;
            let same_run = runs.iter().filter(|projected| &projected.record == run);
            if !same_run
                .clone()
                .any(|projected| projected.cp.end.checked_sub(1) == Some(cp))
            {
                return Err(WpsError::Write(
                    "drop-cap paragraph mark does not end its PAPX run".into(),
                ));
            }
            let mut marks = same_run
                .flat_map(|projected| projected.cp.clone())
                .filter(|&position| matches!(units.get(position as usize), Some(7 | 13)));
            if marks.next() != Some(cp) || marks.next().is_some() {
                return Err(WpsError::Write(
                    "drop-cap PAPX is shared across paragraphs".into(),
                ));
            }
            let before = document
                .resolve_formatting_at(cp)?
                .drop_cap()?
                .ok_or_else(|| WpsError::Write("paragraph has no existing drop cap".into()))?;
            let piece = document.piece_modifiers(cp)?;
            let index = stored_operand(modifiers, &[STYLE])?;
            let previous =
                u16::from_le_bytes([modifiers[index].operand[0], modifiers[index].operand[1]]);
            if !matches!(previous & 7, 1 | 2) {
                return Err(WpsError::Write(
                    "paragraph has no directly stored drop cap".into(),
                ));
            }
            let position = match cap.position {
                DropCapPosition::InText => 1,
                DropCapPosition::InMargin => 2,
            };
            let style = (previous & 0xff00) | (u16::from(cap.lines_to_drop) << 3) | position;
            let mut edits = Vec::new();
            if (before.position, before.lines_to_drop) != (cap.position, cap.lines_to_drop) {
                reject_piece_override(&piece, &[STYLE])?;
                edits.push((index, style.to_le_bytes().to_vec()));
            }
            for (codes, before, after) in [
                (
                    HORIZONTAL_DISTANCE.as_slice(),
                    before.horizontal_distance_twips,
                    cap.horizontal_distance_twips,
                ),
                (
                    VERTICAL_DISTANCE.as_slice(),
                    before.vertical_distance_twips,
                    cap.vertical_distance_twips,
                ),
            ] {
                if before != after {
                    reject_piece_override(&piece, codes)?;
                    let index = stored_operand(modifiers, codes)?;
                    edits.push((index, after.to_le_bytes().to_vec()));
                }
            }
            Ok(edits)
        })
    }
}

fn stored_operand(modifiers: &[Sprm], codes: &[u16]) -> Result<usize, WpsError> {
    let mut matches = modifiers
        .iter()
        .enumerate()
        .filter(|(_, modifier)| codes.contains(&modifier.opcode));
    let (index, modifier) = matches
        .next()
        .ok_or_else(|| WpsError::Write("missing directly stored drop-cap modifier".into()))?;
    if modifier.operand.len() != 2 || matches.next().is_some() {
        return Err(WpsError::Write(
            "incomplete or repeated drop-cap modifier".into(),
        ));
    }
    Ok(index)
}

fn reject_piece_override(piece: &[Sprm], codes: &[u16]) -> Result<(), WpsError> {
    if piece
        .iter()
        .any(|modifier| codes.contains(&modifier.opcode))
    {
        return Err(WpsError::Write(
            "drop-cap modifier has a piece-level override".into(),
        ));
    }
    Ok(())
}

impl BinaryDropCap {
    /// Place a drop-cap frame from an already measured glyph width and the
    /// heights of its affected body lines. The paragraph rectangle supplies
    /// the leading text edge and the top of the first line. All geometry is
    /// in EMU. Use the result with [wrap_line](crate::float_layout::wrap_line).
    ///
    /// The caller shapes the capital glyph. This helper places its frame and
    /// provides a text exclusion for both left-to-right and right-to-left
    /// paragraphs. It returns no placement if the measurements lack a full
    /// span of dropped lines or exceed the paragraph rectangle vertically.
    #[must_use]
    pub fn place(
        &self,
        paragraph: EmuRect,
        glyph_width: i64,
        line_heights: &[i64],
        right_to_left: bool,
    ) -> Option<PlacedFloat> {
        if glyph_width <= 0
            || paragraph.left >= paragraph.right
            || !(1..=10).contains(&self.lines_to_drop)
        {
            return None;
        }
        let height = line_heights
            .get(..usize::from(self.lines_to_drop))?
            .iter()
            .try_fold(0i64, |height, &line| {
                (line > 0).then(|| height.checked_add(line)).flatten()
            })?;
        let bottom = paragraph.top.checked_add(height)?;
        if bottom > paragraph.bottom {
            return None;
        }
        let horizontal = i64::from(self.horizontal_distance_twips) * EMU_PER_TWIP;
        let vertical = i64::from(self.vertical_distance_twips) * EMU_PER_TWIP;
        let left = match (self.position, right_to_left) {
            (DropCapPosition::InText, false) => paragraph.left,
            (DropCapPosition::InText, true) => paragraph.right.checked_sub(glyph_width)?,
            (DropCapPosition::InMargin, false) => paragraph
                .left
                .checked_sub(horizontal)?
                .checked_sub(glyph_width)?,
            (DropCapPosition::InMargin, true) => paragraph.right.checked_add(horizontal)?,
        };
        let frame = EmuRect {
            left,
            right: left.checked_add(glyph_width)?,
            top: paragraph.top,
            bottom,
        };
        PlacedFloat::from_geometry(
            frame,
            WrapMode::Square,
            WrapSide::Both,
            WrapInsets::default(),
            WrapInsets {
                left: horizontal,
                right: horizontal,
                top: vertical,
                bottom: vertical,
            },
            &[],
        )
    }
}

fn invalid(message: &str) -> WpsError {
    WpsFormatError::Inconsistent(message.into()).into()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::{Sprm, float_layout::wrap_line};

    fn sprm(opcode: u16, operand: u16) -> Sprm {
        Sprm {
            opcode,
            operand: operand.to_le_bytes().to_vec(),
        }
    }

    fn formatting(paragraph: Vec<Sprm>) -> BinaryFormatting {
        BinaryFormatting {
            paragraph,
            paragraph_style: 0,
            character_style: None,
            character: Vec::new(),
        }
    }

    #[test]
    fn uses_last_drop_cap_and_distances_with_reserved_bits_ignored() {
        let mut effective = formatting(vec![
            sprm(0x442c, 0x21),
            sprm(0x842f, 10),
            sprm(0x442c, 0xdb1a),
            sprm(0x4622, 20),
            sprm(0x842e, 5),
        ]);
        let cap = effective.drop_cap().unwrap().unwrap();
        assert_eq!(
            cap,
            BinaryDropCap {
                position: DropCapPosition::InMargin,
                lines_to_drop: 3,
                horizontal_distance_twips: 20,
                vertical_distance_twips: 5,
            }
        );
        effective.paragraph.push(sprm(0x442c, 0));
        assert!(effective.drop_cap().unwrap().is_none());
        effective.paragraph.push(sprm(0x442c, 0x59));
        assert!(effective.drop_cap().is_err());
        effective.paragraph.push(Sprm {
            opcode: 0x442c,
            operand: vec![1],
        });
        assert!(effective.drop_cap().is_err());
    }

    #[test]
    fn wraps_into_measured_ltr_and_rtl_lines_without_blocking_margin_text() {
        let frame = EmuRect {
            left: 10_000,
            top: 5_000,
            right: 50_000,
            bottom: 30_000,
        };
        let cap = BinaryDropCap {
            position: DropCapPosition::InText,
            lines_to_drop: 2,
            horizontal_distance_twips: 2,
            vertical_distance_twips: 0,
        };
        let ltr = cap.place(frame, 4_000, &[3_000, 4_000], false).unwrap();
        let rtl = cap.place(frame, 4_000, &[3_000, 4_000], true).unwrap();
        assert_eq!(ltr.object.bottom, 12_000);
        let column = frame.left..frame.right;
        assert_eq!(
            wrap_line(column.clone(), 5_000..8_000, &[ltr]),
            std::iter::once(15_270..50_000).collect::<Vec<_>>()
        );
        assert_eq!(
            wrap_line(column.clone(), 8_000..12_000, &[rtl]),
            std::iter::once(10_000..44_730).collect::<Vec<_>>()
        );
        let margin_cap = BinaryDropCap {
            position: DropCapPosition::InMargin,
            ..cap
        };
        let margin = margin_cap
            .place(frame, 4_000, &[3_000, 4_000], false)
            .unwrap();
        assert_eq!(margin.object.right, 8_730);
        assert_eq!(
            wrap_line(column.clone(), 5_000..8_000, &[margin]),
            vec![column]
        );
        assert!(margin_cap.place(frame, 4_000, &[3_000], false).is_none());
    }
}
