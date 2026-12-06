//! Binary Writer document grid properties in a section's SEPX.

use super::SectionLayout;
use crate::page_layout::EMU_PER_TWIP;
use crate::{BinaryFormatting, BinaryWriter, WpsDocument, WpsError, WpsFormatError};

const GRID_MODE: u16 = 0x5032;
const LINE_PITCH: u16 = 0x9031;
const CHARACTER_PITCH_DELTA: u16 = 0x7030;
const LINE_PITCH_RANGE: std::ops::RangeInclusive<i16> = 1..=31_680;
const CHARACTER_DELTA_RANGE: std::ops::RangeInclusive<i32> = -670_925..=6_488_064;
const PITCH_UNITS_PER_POINT: i64 = 4096;
// [MS-DOC] Dop2000.copts starts at 508; four bytes of Copts80 precede bit D.
const DOP_COPTS_END: usize = 540;
const DOP_DONT_ADJUST_LINE_HEIGHT_IN_TABLE: usize = 512;

/// The grid mode of a binary section.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[repr(u16)]
pub enum BinaryGridMode {
    #[default]
    Disabled = 0,
    CharactersAndLines = 1,
    LinesOnly = 2,
    SnapToCharacters = 3,
}

/// Stored pitch settings of a binary Writer document grid.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BinaryDocumentGrid {
    pub mode: BinaryGridMode,
    /// The stored line pitch, in twips. Disabled grids may retain this operand.
    pub line_pitch_twips: Option<i16>,
    /// The signed difference from the Normal font pitch, in 1/4096 of a point.
    pub character_pitch_delta: Option<i32>,
}

impl SectionLayout {
    /// Read the section's stored grid mode and pitch settings.
    ///
    /// Absent operands retain the default disabled mode and unspecified
    /// pitches. Multiple stored values are read in source order.
    ///
    /// # Errors
    /// Returns an error for incorrect operand widths, unknown grid modes or
    /// out-of-range pitch values in an active grid.
    pub fn document_grid(&self) -> Result<BinaryDocumentGrid, WpsError> {
        let operand = |opcode| {
            self.modifiers
                .iter()
                .rev()
                .find(|m| m.opcode == opcode)
                .map(|m| m.operand.as_slice())
        };
        let read_short = |opcode| {
            operand(opcode)
                .map(|bytes| {
                    bytes
                        .try_into()
                        .map(i16::from_le_bytes)
                        .map_err(|_| invalid_operand(opcode))
                })
                .transpose()
        };
        let mode = match read_short(GRID_MODE)?.unwrap_or(0) {
            0 => BinaryGridMode::Disabled,
            1 => BinaryGridMode::CharactersAndLines,
            2 => BinaryGridMode::LinesOnly,
            3 => BinaryGridMode::SnapToCharacters,
            _ => return Err(invalid_operand(GRID_MODE)),
        };
        let line_pitch_twips = read_short(LINE_PITCH)?;
        if mode != BinaryGridMode::Disabled
            && line_pitch_twips.is_some_and(|pitch| !LINE_PITCH_RANGE.contains(&pitch))
        {
            return Err(invalid_operand(LINE_PITCH));
        }
        let character_pitch_delta = operand(CHARACTER_PITCH_DELTA)
            .map(|bytes| {
                bytes
                    .try_into()
                    .map(i32::from_le_bytes)
                    .map_err(|_| invalid_operand(CHARACTER_PITCH_DELTA))
            })
            .transpose()?;
        if matches!(
            mode,
            BinaryGridMode::CharactersAndLines | BinaryGridMode::SnapToCharacters
        ) && character_pitch_delta.is_some_and(|delta| !CHARACTER_DELTA_RANGE.contains(&delta))
        {
            return Err(invalid_operand(CHARACTER_PITCH_DELTA));
        }
        Ok(BinaryDocumentGrid {
            mode,
            line_pitch_twips,
            character_pitch_delta,
        })
    }
}

impl BinaryDocumentGrid {
    /// Active line pitch in EMU, if the section declares one.
    #[must_use]
    pub fn line_pitch_emu(self) -> Option<i64> {
        self.line_pitch_twips
            .filter(|pitch| {
                self.mode != BinaryGridMode::Disabled && LINE_PITCH_RANGE.contains(pitch)
            })
            .map(|pitch| i64::from(pitch) * EMU_PER_TWIP)
    }

    /// Active character pitch using the supplied Normal font pitch in EMU.
    /// The signed grid adjustment is rounded to the nearest EMU.
    #[must_use]
    pub fn character_pitch_emu(self, normal_pitch_emu: i64) -> Option<i64> {
        if normal_pitch_emu <= 0
            || !matches!(
                self.mode,
                BinaryGridMode::CharactersAndLines | BinaryGridMode::SnapToCharacters
            )
        {
            return None;
        }
        let delta = self.character_pitch_delta.unwrap_or_default();
        if !CHARACTER_DELTA_RANGE.contains(&delta) {
            return None;
        }
        let numerator = i64::from(delta) * EMU_PER_TWIP * 20;
        let adjustment =
            (numerator + PITCH_UNITS_PER_POINT / 2 * numerator.signum()) / PITCH_UNITS_PER_POINT;
        normal_pitch_emu
            .checked_add(adjustment)
            .filter(|pitch| *pitch > 0)
    }

    /// Round a measured body line height up to a whole number of grid lines.
    /// Callers supply the effective snap setting for the line, including any
    /// run opt-out or table compatibility rule.
    #[must_use]
    pub fn snap_line_height_emu(self, measured_height: i64, use_grid: bool) -> Option<i64> {
        if measured_height <= 0 {
            return None;
        }
        let Some(pitch) = self.line_pitch_emu().filter(|_| use_grid) else {
            return Some(measured_height);
        };
        measured_height.checked_add((pitch - measured_height % pitch) % pitch)
    }
}

impl BinaryFormatting {
    /// Read whether this paragraph explicitly follows the section's vertical grid.
    ///
    /// `None` means no stored paragraph override; the binary default follows an
    /// active section grid. This does not resolve the character-level grid flag or
    /// table compatibility settings, and does not itself measure or snap a line.
    ///
    /// # Errors
    /// Returns an error when the effective stored Bool8 is malformed.
    pub fn paragraph_grid_override(&self) -> Result<Option<bool>, WpsError> {
        let Some(prop) = self.paragraph.iter().rev().find(|prop| prop.opcode == 0x2447) else {
            return Ok(None);
        };
        match prop.operand.as_slice() {
            [0] => Ok(Some(false)),
            [1] => Ok(Some(true)),
            _ => Err(WpsFormatError::Inconsistent(
                "invalid binary paragraph document-grid Bool8".into(),
            ).into()),
        }
    }
}

impl WpsDocument {
    /// Snap a measured binary line in a zero-based section when applicable.
    ///
    /// Supply the effective line grid setting as `use_grid` and indicate
    /// whether the line is within a table cell. The document compatibility
    /// flag can suppress line-height adjustment in tables only.
    ///
    /// # Errors
    /// Returns an error for an absent section or malformed section or DOP records.
    pub fn snap_binary_grid_line_height_emu(
        &self,
        section: usize,
        measured_height: i64,
        use_grid: bool,
        in_table: bool,
    ) -> Result<Option<i64>, WpsError> {
        let sections = self.layout_sections()?;
        let grid = sections
            .get(section)
            .ok_or_else(|| WpsError::Unsupported(format!("unknown section {section}")))?
            .document_grid()?;
        let suppress_in_table = in_table
            && use_grid
            && grid.line_pitch_emu().is_some()
            && self
                .table_block(31)?
                .is_some_and(dont_adjust_line_height_in_table);
        Ok(grid.snap_line_height_emu(measured_height, use_grid && !suppress_in_table))
    }
}

impl BinaryWriter<'_> {
    /// Set the grid mode of a section with an existing grid mode operand.
    ///
    /// # Errors
    /// Returns an error if the section is missing, the operand cannot be
    /// edited in place, or an active grid has no usable line pitch.
    pub fn set_section_grid_mode(
        &mut self,
        section: usize,
        mode: BinaryGridMode,
    ) -> Result<(), WpsError> {
        if mode != BinaryGridMode::Disabled {
            let sections = self.document().layout_sections()?;
            let grid = sections
                .get(section)
                .ok_or_else(|| WpsError::Write(format!("unknown section {section}")))?
                .document_grid()?;
            if !grid
                .line_pitch_twips
                .is_some_and(|pitch| LINE_PITCH_RANGE.contains(&pitch))
            {
                return Err(WpsError::Write(
                    "active document grid requires a stored line pitch".into(),
                ));
            }
            if matches!(
                mode,
                BinaryGridMode::CharactersAndLines | BinaryGridMode::SnapToCharacters
            ) && grid
                .character_pitch_delta
                .is_some_and(|delta| !CHARACTER_DELTA_RANGE.contains(&delta))
            {
                return Err(WpsError::Write(
                    "invalid stored document grid character pitch".into(),
                ));
            }
        }
        self.replace_section_operand(section, GRID_MODE, &(mode as u16).to_le_bytes())
    }

    /// Set the grid line pitch, in twips, using the existing section operand.
    ///
    /// # Errors
    /// Returns an error if the pitch is outside 1–31680 twips or the operand
    /// cannot be edited in place.
    pub fn set_section_grid_line_pitch(
        &mut self,
        section: usize,
        pitch_twips: i16,
    ) -> Result<(), WpsError> {
        if !LINE_PITCH_RANGE.contains(&pitch_twips) {
            return Err(WpsError::Write("invalid document grid line pitch".into()));
        }
        self.replace_section_operand(section, LINE_PITCH, &pitch_twips.to_le_bytes())
    }

    /// Set the signed grid pitch adjustment in units of 1/4096 of a point.
    ///
    /// # Errors
    /// Returns an error if the adjustment is outside the binary format's
    /// permitted range or the operand cannot be edited in place.
    pub fn set_section_grid_character_pitch_delta(
        &mut self,
        section: usize,
        delta: i32,
    ) -> Result<(), WpsError> {
        if !CHARACTER_DELTA_RANGE.contains(&delta) {
            return Err(WpsError::Write(
                "invalid document grid character pitch".into(),
            ));
        }
        self.replace_section_operand(section, CHARACTER_PITCH_DELTA, &delta.to_le_bytes())
    }
}

fn dont_adjust_line_height_in_table(dop: &[u8]) -> bool {
    dop.get(..DOP_COPTS_END)
        .is_some_and(|data| data[DOP_DONT_ADJUST_LINE_HEIGHT_IN_TABLE] & 0x08 != 0)
}

fn invalid_operand(opcode: u16) -> WpsError {
    WpsFormatError::Inconsistent(format!("invalid document grid operand {opcode:#06x}")).into()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::Sprm;

    #[test]
    fn reads_table_line_height_bit_only_in_complete_copts() {
        let mut dop = [0_u8; DOP_COPTS_END];
        dop[DOP_DONT_ADJUST_LINE_HEIGHT_IN_TABLE - 4] = 0x08;
        dop[DOP_DONT_ADJUST_LINE_HEIGHT_IN_TABLE] = 0xf7; // all other bits set
        assert!(!dont_adjust_line_height_in_table(&dop));
        dop[DOP_DONT_ADJUST_LINE_HEIGHT_IN_TABLE] = 0x08;
        assert!(!dont_adjust_line_height_in_table(&dop[..DOP_COPTS_END - 1]));
        assert!(dont_adjust_line_height_in_table(&dop));
    }

    #[test]
    fn parses_signed_grid_delta_and_snaps_measured_lines() {
        let mut section = SectionLayout {
            cp: 0..1,
            sepx_offset: None,
            modifiers: vec![
                Sprm {
                    opcode: GRID_MODE,
                    operand: vec![3, 0],
                },
                Sprm {
                    opcode: LINE_PITCH,
                    operand: 320_i16.to_le_bytes().to_vec(),
                },
                Sprm {
                    opcode: CHARACTER_PITCH_DELTA,
                    operand: (-6144_i32).to_le_bytes().to_vec(),
                },
                Sprm {
                    opcode: LINE_PITCH,
                    operand: 360_i16.to_le_bytes().to_vec(),
                },
            ],
        };
        let grid = section.document_grid().unwrap();
        assert_eq!(grid.mode, BinaryGridMode::SnapToCharacters);
        assert_eq!(grid.line_pitch_emu(), Some(228_600));
        assert_eq!(grid.character_pitch_emu(139_700), Some(120_650));
        assert_eq!(grid.snap_line_height_emu(228_601, true), Some(457_200));
        assert_eq!(grid.snap_line_height_emu(228_601, false), Some(228_601));
        assert_eq!(grid.snap_line_height_emu(i64::MAX, true), None);
        section.modifiers.pop();
        section.modifiers.push(Sprm {
            opcode: GRID_MODE,
            operand: vec![0, 0],
        });
        let disabled = section.document_grid().unwrap();
        assert_eq!(disabled.line_pitch_twips, Some(320));
        assert_eq!(disabled.line_pitch_emu(), None);
        assert_eq!(disabled.snap_line_height_emu(120_000, true), Some(120_000));
        section.modifiers.push(Sprm {
            opcode: GRID_MODE,
            operand: vec![3],
        });
        assert!(section.document_grid().is_err());
    }
}
