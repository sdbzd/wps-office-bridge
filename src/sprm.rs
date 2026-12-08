//! Decode the `sprm` property modifiers that a CHPX or PAPX carries.
//!
//! A CHPX is a sequence of `sprm` entries: a 16-bit opcode, then an operand
//! whose size is fixed by the opcode's `spra` field (bits 13–15), or one byte
//! of length plus that many bytes when `spra == 6`.
//!
//! The mapping below is **measured**, not guessed: each entry was confirmed by
//! generating a WPS document that carries exactly one attribute and reading
//! its CHPX. The samples are `sprm3_*.wps` and `sprm4_*.wps` in
//! `G:\ai\wps-samples`.
//!
//! The CHPX is a **sequence** of `sprm` entries, so an opcode is only
//! meaningful at the position where the previous entry ended. Reading the
//! bytes as `[opcode][operand]` pairs by eye is wrong: `08 0e 35 08` is
//! `0x080E` (one byte) followed by `0x0835` (one byte), not `0x0835` first.
//!
//! | sample | CHPX | opcodes |
//! |---|---|---|
//! | plain | `08 0b 6f 28` | `0x080B`, `0x286F` |
//! | bold | `08 0e 35 08` | `0x080E`, `0x0835` |
//! | italic | `08 0e 36 08` | `0x080E`, `0x0836` |
//! | underline | `08 0e 3e 2a` | `0x080E`, `0x2A3E` |
//! | strike | `08 11 37 08` | `0x080C`(?), `0x0837` |
//! | colour | `42 2a` / `70 68` | `0x2A42` (indexed), `0x6870` (RGB) |
//! | size | `08 0f 43 4a` | `0x080C`(?), `0x4A43` |
//! | caps | `08 11 6f 28` | `0x080C`(?), `0x286F` |
//! | hidden | `08 0e 3c 08` | `0x080E`, `0x083C` |
//!
//! Only the operations this crate can map to a WordCraft property are
//! decoded; everything else is returned as an opaque `(opcode, operand)` pair
//! so a caller can still see it.

use crate::errors::{WpsError, WpsFormatError};

/// Return only absolute values. Relative toggles require the style cascade.
pub(crate) fn absolute_toggle(operand: &[u8]) -> Option<bool> {
    match operand {
        [0] => Some(false),
        [1] => Some(true),
        _ => None,
    }
}

/// A `sprm` entry: its opcode and its operand bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sprm {
    /// The 16-bit opcode.
    pub opcode: u16,
    /// The operand bytes, as stored.
    pub operand: Vec<u8>,
}

impl Sprm {
    /// The character attributes this opcode sets, when it is one of the
    /// measured ones. A relative visibility operand requires a resolved
    /// style context and is not returned as an absolute flag.
    #[must_use]
    pub fn attribute(&self) -> Option<CharAttr> {
        match self.opcode {
            SPRM_CF_BOLD => Some(CharAttr::Bold(self.operand.first().copied().unwrap_or(0) != 0)),
            SPRM_CF_ITALIC => Some(CharAttr::Italic(self.operand.first().copied().unwrap_or(0) != 0)),
            SPRM_CF_STRIKE => absolute_toggle(&self.operand).map(CharAttr::Strike),
            SPRM_CF_DOUBLE_STRIKE => absolute_toggle(&self.operand).map(CharAttr::DoubleStrike),
            SPRM_CF_HPS => {
                let half = u16::from_le_bytes([self.operand.first().copied().unwrap_or(0), self.operand.get(1).copied().unwrap_or(0)]);
                Some(CharAttr::FontSize(half as f32 / 2.0))
            }
            SPRM_CF_CV | SPRM_CCV => match crate::binary_character_color::decode_character_color(self).ok()? {
                crate::BinaryColorRef::Automatic => Some(CharAttr::AutomaticColor),
                crate::BinaryColorRef::Rgb([r, g, b]) => Some(CharAttr::Color(win32::Color { r, g, b })),
                crate::BinaryColorRef::Other(_) => None,
            },
            crate::binary_highlight::HIGHLIGHT => crate::binary_highlight::decode_highlight(&self.operand)
                .ok()
                .map(CharAttr::Highlight),
            crate::binary_character_shading::LEGACY_SHADING | crate::binary_character_shading::MODERN_SHADING =>
                crate::binary_character_shading::decode_shading(self).ok().map(CharAttr::Shading),
            // `0x286F` is **not** a discriminator: `sprm3_plain.wps` and
            // `sprm4_plain.wps` both carry `6f 28 01`, so WPS writes it as
            // `1` even for plain text. Decoding it as `AllCaps` made every
            // document report all caps, so it is intentionally not decoded.
            //
            // The real discriminator is `0x083A` / `0x083B`, whose operands
            // are swapped between the two samples:
            //
            // | sample | `0x083B` | `0x083A` |
            // |---|---|---|
            // | `sprm4_caps.wps` | `1` | `0` |
            // | `sprm4_smallcaps.wps` | `0` | `1` |
            SPRM_CF_CAPS => None,
            SPRM_CF_CAPS97 => absolute_toggle(&self.operand)
                .map(CharAttr::AllCaps),
            SPRM_CF_SMALL_CAPS => absolute_toggle(&self.operand)
                .map(CharAttr::SmallCaps),
            SPRM_CF_VANISH => absolute_toggle(&self.operand)
                .map(CharAttr::Hidden),
            SPRM_CI_ISS => {
                use crate::BinaryScriptPosition;
                match crate::binary_character_position::script_position(&self.operand).ok()? {
                    BinaryScriptPosition::Normal => Some(CharAttr::NormalScript),
                    BinaryScriptPosition::Superscript => Some(CharAttr::VertAlign(VertAlign::Superscript)),
                    BinaryScriptPosition::Subscript => Some(CharAttr::VertAlign(VertAlign::Subscript)),
                }
            }
            crate::binary_character_position::BASELINE => {
                crate::binary_character_position::baseline(&self.operand)
                    .ok()
                    .map(CharAttr::BaselineHalfPoints)
            }
            crate::binary_character_spacing::TRACKING => {
                crate::binary_character_spacing::tracking(&self.operand).ok().map(CharAttr::TrackingTwips)
            }
            crate::binary_character_spacing::SCALE => {
                crate::binary_character_spacing::scale(&self.operand).ok().map(CharAttr::HorizontalScalePercent)
            }
            crate::binary_character_spacing::KERNING => {
                crate::binary_character_spacing::kerning(&self.operand).ok().map(CharAttr::KerningMinHalfPoints)
            }
            // The font index is the operand of this entry; the first byte is
            // the operand size, the index follows it.
            SPRM_CRG_FTC => {
                let index = self.operand.get(1).copied().unwrap_or(0);
                Some(CharAttr::FontIndex(index as usize))
            }
            // `sprmCRgFtc0`/`CRgFtc1`/`CRgFtc2` (`0x4A4F`/`0x4A50`/`0x4A51`)
            // are the three font slots of a style. LibreOffice maps them to
            // `sprmChr<0x4F/0x50/0x51, 1, operand_2b_2>` (`sprmids.hxx`), so
            // the operand is a plain 2-byte index — **not** the `spra=6`
            // `1+length` shape that `SPRM_CRG_FTC` uses. `Normal`'s `grupe`
            // in `complex2.wps` is `4f 4a 00 00 | 50 4a 01 00 | 51 4a 00 00`,
            // i.e. slot 0 = 0, slot 1 = 1, slot 2 = 0.
            SPRM_CRF_FTC0 | SPRM_CRF_FTC1 | SPRM_CRF_FTC2 => {
                let index = u16::from_le_bytes([
                    self.operand.first().copied().unwrap_or(0),
                    self.operand.get(1).copied().unwrap_or(0),
                ]);
                Some(CharAttr::FontIndex(index as usize))
            }
            // `0x2A3E` `sprmCKul`: the underline kind, not a boolean.
            SPRM_CF_KUL => crate::binary_character_underline::kind(&self.operand)
                .ok()
                .map(|kind| CharAttr::Underline(kind != crate::BinaryUnderlineKind::Cleared)),
            crate::binary_character_underline::COLOR => {
                crate::binary_character_underline::color(&self.operand).ok().map(CharAttr::UnderlineColor)
            }
            // 4-byte offset into the `Data` stream.
            SPRM_CPIC_LOCATION => {
                let v = u32::from_le_bytes([
                    self.operand.first().copied().unwrap_or(0),
                    self.operand.get(1).copied().unwrap_or(0),
                    self.operand.get(2).copied().unwrap_or(0),
                    self.operand.get(3).copied().unwrap_or(0),
                ]);
                Some(CharAttr::PictureLocation(v as usize))
            }
            _ => None,
        }
    }

    /// The paragraph or table attribute this opcode sets, when it is one of
    /// the mapped ones.
    ///
    /// The opcodes come from [`crate::sprm_table`]: each arm matches the
    /// 80-version and the 97/Asian version of the same property, because a WPS
    /// file may write either one.
    #[must_use]
    pub fn paragraph_attribute(&self) -> Option<ParaAttr> {
        let first = self.operand.first().copied().unwrap_or(0);
        let u16_at = |at: usize| {
            u16::from_le_bytes([
                self.operand.get(at).copied().unwrap_or(0),
                self.operand.get(at + 1).copied().unwrap_or(0),
            ])
        };
        // These fields require a complete signed 16-bit operand (MS-DOC §2.6.2).
        let signed_short = || {
            let bytes: [u8; 2] = self.operand.as_slice().try_into().ok()?;
            Some(i32::from(i16::from_le_bytes(bytes)))
        };
        let i32_at = |at: usize| {
            i32::from_le_bytes([
                self.operand.get(at).copied().unwrap_or(0),
                self.operand.get(at + 1).copied().unwrap_or(0),
                self.operand.get(at + 2).copied().unwrap_or(0),
                self.operand.get(at + 3).copied().unwrap_or(0),
            ])
        };
        let u32_at = |at: usize| {
            u32::from_le_bytes([
                self.operand.get(at).copied().unwrap_or(0),
                self.operand.get(at + 1).copied().unwrap_or(0),
                self.operand.get(at + 2).copied().unwrap_or(0),
                self.operand.get(at + 3).copied().unwrap_or(0),
            ])
        };
        match self.opcode {
            // `sprmPDxaLeft` — 80-version `0x840F`, 97/Asian `0x845E`.
            0x840F | 0x845E => Some(ParaAttr::IndentLeft(i16::from_le_bytes([first, self.operand.get(1).copied().unwrap_or(0)]) as i32)),
            // `sprmPDxaRight` — `0x840E` / `0x845D`.
            0x840E | 0x845D => Some(ParaAttr::IndentRight(i16::from_le_bytes([first, self.operand.get(1).copied().unwrap_or(0)]) as i32)),
            // `sprmPDxaLeft1` — `0x8411` / `0x8460`.
            0x8411 | 0x8460 => Some(ParaAttr::IndentFirst(i16::from_le_bytes([first, self.operand.get(1).copied().unwrap_or(0)]) as i32)),
            // `sprmPDyaBefore` — `0xA413`, 2 bytes.
            0xA413 => Some(ParaAttr::SpaceBefore(i16::from_le_bytes([first, self.operand.get(1).copied().unwrap_or(0)]) as i32)),
            // `sprmPDyaAfter` — `0xA414`, 2 bytes.
            0xA414 => Some(ParaAttr::SpaceAfter(i16::from_le_bytes([first, self.operand.get(1).copied().unwrap_or(0)]) as i32)),
            // `sprmPDyaLine` — `0x6412`, 4 bytes: `dyaLine` (i16) then
            // `fMultLinespace` (u16).
            0x6412 => {
                let dya = i16::from_le_bytes([first, self.operand.get(1).copied().unwrap_or(0)]);
                let multiple = u16_at(2) != 0;
                Some(ParaAttr::LineSpacing { dya, multiple })
            }
            // `sprmPJc` — `0x2403` / `0x2461`, 1 byte.
            0x2403 | 0x2461 => Alignment::from_jc(first).map(ParaAttr::Alignment),
            // `sprmPIlvl` — `0x260A`, 1 byte.
            0x260A => Some(ParaAttr::ListLevel(first)),
            // `sprmPIlfo` — `0x460B`, 2 bytes (`ilfo`).
            0x460B => Some(ParaAttr::ListTemplate(u16_at(0))),
            // `sprmPFInTable` — `0x2416`, 1 byte.
            0x2416 => Some(ParaAttr::InTable(first != 0)),
            // `sprmPFTtp` — `0x2417`, 1 byte.
            0x2417 => Some(ParaAttr::TableEnd(first != 0)),
            // `sprmPFKeepFollow` — `0x2406`, 1 byte.
            0x2406 => absolute_toggle(&self.operand).map(ParaAttr::KeepWithNext),
            // `sprmPFPageBreakBefore` — `0x2407`, 1 byte.
            0x2407 => absolute_toggle(&self.operand).map(ParaAttr::PageBreakBefore),
            // `sprmPOutLvl` — `0x2640`, 1 byte.
            0x2640 => Some(ParaAttr::OutlineLevel(first)),
            // `sprmPFWidowControl` — `0x2431`, 1 byte.
            0x2431 => absolute_toggle(&self.operand).map(ParaAttr::WidowControl),
            // `sprmPDxcLeft` — `0x4456`, 2 signed bytes.
            0x4456 => signed_short().map(ParaAttr::IndentLeftChars),
            // `sprmPDxcRight` — `0x4455`, 2 signed bytes.
            0x4455 => signed_short().map(ParaAttr::IndentRightChars),
            // `sprmPDxcLeft1` — `0x4457`, 2 signed bytes.
            0x4457 => signed_short().map(ParaAttr::IndentFirstChars),
            // `sprmPIstd` — `0x4600`, 2 bytes: the paragraph style index.
            0x4600 => Some(ParaAttr::StyleIndex(u16_at(0))),
            // `sprmPIncLvl` — `0x2602`, 1 byte: the outline level increment.
            0x2602 => Some(ParaAttr::OutlineLevelIncrement(first)),
            // `sprmPFKeep` — `0x2405`, 1 byte: keep the lines together.
            0x2405 => absolute_toggle(&self.operand).map(ParaAttr::KeepLines),
            // `sprmPFNoLineNumb` — `0x240C`, 1 byte: suppress the line number.
            0x240C => Some(ParaAttr::NoLineNumber(first != 0)),
            // `sprmPNest` — `0x4610` / `0x465F`, 2 bytes: the right margin.
            0x4610 | 0x465F => Some(ParaAttr::NestRight(i16::from_le_bytes([first, self.operand.get(1).copied().unwrap_or(0)]) as i32)),
            // `sprmPDxaAbs` — `0x8418`, 2 bytes: the frame's horizontal offset.
            0x8418 => Some(ParaAttr::FrameLeft(i16::from_le_bytes([first, self.operand.get(1).copied().unwrap_or(0)]) as i32)),
            // `sprmPDyaAbs` — `0x8419`, 2 bytes: the frame's vertical offset.
            0x8419 => Some(ParaAttr::FrameTop(i16::from_le_bytes([first, self.operand.get(1).copied().unwrap_or(0)]) as i32)),
            // `sprmPDxaWidth` — `0x841A`, 2 bytes: the frame's width.
            0x841A => Some(ParaAttr::FrameWidth(i16::from_le_bytes([first, self.operand.get(1).copied().unwrap_or(0)]) as i32)),
            // `sprmPPc` — `0x261B`, 1 byte: the frame's text wrapping.
            0x261B => Some(ParaAttr::TextWrapping(first)),
            // `sprmPWr` — `0x2423`, 1 byte: the frame's vertical anchor.
            0x2423 => Some(ParaAttr::VerticalAnchor(first)),
            // `sprmPFNoAutoHyph` — `0x242A`, 1 byte.
            0x242A => Some(ParaAttr::NoAutoHyphenation(first != 0)),
            // `sprmPWHeightAbs` — `0x442B`, 2 bytes: the frame's height.
            0x442B => Some(ParaAttr::FrameHeight(i16::from_le_bytes([first, self.operand.get(1).copied().unwrap_or(0)]) as i32)),
            // `sprmPDcs` — `0x442C`, 2 bytes: the drop cap sink.
            0x442C => Some(ParaAttr::DropCapRows(i16::from_le_bytes([first, self.operand.get(1).copied().unwrap_or(0)]) as i32)),
            // Legacy Shd80 and modern SHDOperand have different widths and color encodings.
            0x442D | 0xC64D => match crate::binary_paragraph_shading::decode_shading(self).ok()? {
                crate::BinaryParagraphShading::Legacy(packed) => Some(ParaAttr::Shading(packed)),
                crate::BinaryParagraphShading::Modern(shading) => Some(ParaAttr::ModernShading(shading)),
            },
            // `sprmPDyaFromText` — `0x842E`, 2 bytes: the frame's text distance.
            0x842E => Some(ParaAttr::FrameDistanceTop(i16::from_le_bytes([first, self.operand.get(1).copied().unwrap_or(0)]) as i32)),
            // `sprmPDxaFromText` — `0x842F`, 2 bytes.
            0x842F => Some(ParaAttr::FrameDistanceLeft(i16::from_le_bytes([first, self.operand.get(1).copied().unwrap_or(0)]) as i32)),
            // `sprmPFLocked` — `0x2430`, 1 byte.
            0x2430 => Some(ParaAttr::Locked(first != 0)),
            // `sprmPFKinsoku` — `0x2433`, 1 byte.
            0x2433 => Some(ParaAttr::Kinsoku(first != 0)),
            // `sprmPFWordWrap` — `0x2434`, 1 byte.
            0x2434 => Some(ParaAttr::WordWrap(first != 0)),
            // `sprmPFOverflowPunct` — `0x2435`, 1 byte.
            0x2435 => Some(ParaAttr::OverflowPunct(first != 0)),
            // `sprmPFTopLinePunct` — `0x2436`, 1 byte.
            0x2436 => Some(ParaAttr::TopLinePunct(first != 0)),
            // `sprmPFAutoSpaceDE` — `0x2437`, 1 byte.
            0x2437 => Some(ParaAttr::AutoSpaceDE(first != 0)),
            // `sprmPFAutoSpaceDN` — `0x2438`, 1 byte.
            0x2438 => Some(ParaAttr::AutoSpaceDN(first != 0)),
            // `sprmPWAlignFont` — `0x4439`, 2 bytes.
            0x4439 => Some(ParaAttr::AlignFont(u16_at(0))),
            // `sprmPFrameTextFlow` — `0x443A`, 2 bytes.
            0x443A => Some(ParaAttr::TextFlow(u16_at(0))),
            // `sprmPFBiDi` — `0x2441`, 1 byte.
            0x2441 => Some(ParaAttr::BiDi(first != 0)),
            // `sprmPFNumRMIns` — `0x2443`, 1 byte.
            0x2443 => Some(ParaAttr::NumberRestartInsert(first != 0)),
            // `sprmPHugePapx` refers to a length-prefixed record in the Data stream.
            0x6646 => Some(ParaAttr::HugePapx(i32_at(0))),
            // `sprmPFUsePgsuSettings` — `0x2447`, 1 byte.
            0x2447 => Some(ParaAttr::UsePgsuSettings(first != 0)),
            // `sprmPFAdjustRight` — `0x2448`, 1 byte.
            0x2448 => Some(ParaAttr::AdjustRight(first != 0)),
            // `sprmPItap` — `0x6649`, 4 bytes: the table depth.
            0x6649 => Some(ParaAttr::TableDepth(i32_at(0))),
            // `sprmPDtap` — `0x664A`, 4 bytes: the table depth delta.
            0x664A => Some(ParaAttr::TableDepthDelta(i32_at(0))),
            // `sprmPFInnerTableCell` — `0x244B`, 1 byte.
            0x244B => Some(ParaAttr::InnerTableCell(first != 0)),
            // `sprmPFInnerTtp` — `0x244C`, 1 byte.
            0x244C => Some(ParaAttr::InnerTtp(first != 0)),
            // `sprmPDylBefore` — `0x4458`, 2 signed bytes: line spacing before.
            0x4458 => signed_short().map(ParaAttr::LineSpacingBefore),
            // `sprmPDylAfter` — `0x4459`, 2 signed bytes: line spacing after.
            0x4459 => signed_short().map(ParaAttr::LineSpacingAfter),
            // `sprmPFOpenTch` — `0x245A`, 1 byte.
            0x245A => Some(ParaAttr::OpenTch(first != 0)),
            // `sprmPFDyaBeforeAuto` — `0x245B`, 1 byte.
            0x245B => Some(ParaAttr::SpaceBeforeAuto(first != 0)),
            // `sprmPFDyaAfterAuto` — `0x245C`, 1 byte.
            0x245C => Some(ParaAttr::SpaceAfterAuto(first != 0)),
            // `sprmPFNoAllowOverlap` — `0x2462`, 1 byte.
            0x2462 => Some(ParaAttr::NoAllowOverlap(first != 0)),
            // `sprmPWall` — `0x2664`, 1 byte: all borders.
            0x2664 => Some(ParaAttr::BorderAll(first != 0)),
            // `sprmPIpgp` — `0x6465`, 4 bytes: the paragraph group.
            0x6465 => Some(ParaAttr::ParagraphGroup(i32_at(0))),
            // `sprmPRsid` — `0x6467`, 4 bytes: the revision save id.
            0x6467 => Some(ParaAttr::RevisionSaveId(i32_at(0))),
            // `sprmPFContextualSpacing` — `0x246D`, 1 byte.
            0x246D => Some(ParaAttr::ContextualSpacing(first != 0)),
            // `sprmPFMirrorIndents` — `0x2470`, 1 byte.
            0x2470 => Some(ParaAttr::MirrorIndents(first != 0)),
            // `sprmPTtwo` — `0x2471`, 1 byte: two lines in one.
            0x2471 => Some(ParaAttr::TwoLines(first != 0)),
            // `sprmPCnf` — `0xC666`, 1 byte: the table's cell count.
            //
            // `spra = 6` (3 bytes), so the operand is `[len, value, ...]`
            // and the value is `operand[1]`.
            0xC666 => Some(ParaAttr::TableCellCount(self.operand.get(1).copied().unwrap_or(0))),
            // `sprmPIstdListPermute` — `0xC669`, 1 byte: the list style id.
            0xC669 => Some(ParaAttr::ListStyleId(self.operand.get(1).copied().unwrap_or(0))),
            // `sprmPTableProps` — `0x646B`, 4 bytes: the table properties.
            0x646B => Some(ParaAttr::TableProps(i32_at(0))),
            // `sprmPTIstdInfo` — `0xC66C`, 1 byte: the table style id.
            0xC66C => Some(ParaAttr::TableStyleId(self.operand.get(1).copied().unwrap_or(0))),
            // `sprmPPropRMark` — `0xC66F`, 1 byte: a revision-marked property.
            0xC66F => Some(ParaAttr::PropRMark(self.operand.get(1).copied().unwrap_or(0))),
            // `sprmPIstdPermute` — `0xC601`, variable: the style permutation
            // vector.
            //
            // LibreOffice `sprmids.hxx:381` is `sprmPar<0x01, 1, varlen>`,
            // and `ww8scan.cxx:446` records it as `{3, L_VAR}` in the WW2
            // table. `L_VAR` is `nL = length byte + nLen`, so `nLen = 0` and
            // the operand is `[length, bytes...]`. The vector is the style
            // permutation: the first byte is the count, the rest are the
            // `istd` values that replace the base style's.
            0xC601 => {
                let count = self.operand.first().copied().unwrap_or(0) as usize;
                let mut permuted = Vec::with_capacity(count);
                for index in 0..count {
                    let Some(value) = self.operand.get(1 + index) else {
                        break;
                    };
                    permuted.push(*value);
                }
                Some(ParaAttr::StylePermutation(permuted))
            }
            // Legacy `sprmPBrcTop80` — `0x6424`, 4 bytes: the top border.
            0x6424 => Some(ParaAttr::BorderTop(u32_at(0))),
            // `sprmTShd` — `0xD609`: the cell shading.
            //
            // Measured on `tb3_shdcell.wps`: the file bytes are
            // `09 d6 02 c0 00`, and `parse` keeps the operand as
            // `[2, 192, 0]` — the leading `02` is the operand's own
            // length byte, so the shading is `operand[1] = 192 (0xC0)` and
            // `operand[2] = 0`. `0xC0` is the `ico` (0 = automatic) and
            // the pattern is the colour byte.
            0xD609 => Some(ParaAttr::TableShading {
                ico: self.operand.get(1).copied().unwrap_or(0),
                pat: self.operand.get(2).copied().unwrap_or(0),
            }),
            // `sprmTShd` colour companions — `0xD612` / `0xD670`, 10 bytes.
            0xD612 | 0xD670 => Some(ParaAttr::TableShadingColor(u16_at(3))),
            // `sprmTTableBorders` — `0xD605`, length-prefixed.
            //
            // `operand[0]` is the byte count of the entries that follow;
            // each entry is 4 bytes. `tbl_bw1.wps` has `18 04 01 00 00 ...`
            // (6 entries) and `tb3_plain.wps` has `04 01 00 02 00` (1
            // entry), so the count must come from the operand.
            0xD605 => {
                let len = first as usize;
                let mut borders = Vec::new();
                let mut at = 1;
                while at + 4 <= 1 + len {
                    let Some(entry) = self.operand.get(at..at + 4) else {
                        break;
                    };
                    borders.push(TableBorder {
                        width: entry[0],
                        line_style: entry[1],
                        none: entry[2] != 0,
                        color: entry[3],
                    });
                    at += 4;
                }
                Some(ParaAttr::TableBorders(borders))
            }
            // Legacy `sprmPBrcLeft80` — `0x6425`.
            0x6425 => Some(ParaAttr::BorderLeft(u32_at(0))),
            // Legacy `sprmPBrcBottom80` — `0x6426`.
            0x6426 => Some(ParaAttr::BorderBottom(u32_at(0))),
            // Legacy `sprmPBrcRight80` — `0x6427`.
            0x6427 => Some(ParaAttr::BorderRight(u32_at(0))),
            // Legacy `sprmPBrcBetween80` — `0x6428`.
            0x6428 => Some(ParaAttr::BorderBetween(u32_at(0))),
            // Legacy `sprmPBrcBar80` — `0x6629`.
            0x6629 => Some(ParaAttr::BorderBar(u32_at(0))),
            // Modern BrcOperand has a length prefix plus a full Brc.
            0xC64E..=0xC653 => {
                use crate::binary_paragraph_borders::{border_side, decode_border};
                let crate::BinaryParagraphBorder::Modern(border) = decode_border(self).ok()? else {
                    return None;
                };
                Some(ParaAttr::ModernParagraphBorder {
                    side: border_side(self.opcode)?,
                    border,
                })
            }
            _ => None,
        }
    }
}

/// `sprmCFBold` — see the table above.
pub const SPRM_CF_BOLD: u16 = 0x0835;
/// `sprmCFItalic`.
pub const SPRM_CF_ITALIC: u16 = 0x0836;
/// `sprmCKul` — underline.
pub const SPRM_CF_KUL: u16 = crate::binary_character_underline::KIND;
/// `sprmCFVanish` — hidden text.
///
/// Measured: `sprm4_hidden.wps` has `08 0e 3c 08`, so the CHPX is
/// `0x080E` (1 byte) then `0x083C` (1 byte).
pub const SPRM_CF_VANISH: u16 = 0x083C;

/// `sprmCFStrike` — single strikethrough.
///
/// Measured: `sprm3_strike.wps` has `08 11 37 08`. The `0x11` is the
/// operand of the leading `0x080E`-family entry, so the strike entry is
/// `0x0837`.
pub const SPRM_CF_STRIKE: u16 = 0x0837;
/// `sprmCFDStrike` — double strikethrough, using a ToggleOperand.
pub const SPRM_CF_DOUBLE_STRIKE: u16 = 0x2A53;

/// `sprmCIco` — indexed colour. This constant retains its original name.
pub const SPRM_CF_CV: u16 = 0x2A42;
/// `sprmCCv` — explicit RGB colour with an automatic-colour flag.
pub const SPRM_CCV: u16 = 0x6870;

/// `sprmCHps` — font size in half-points.
///
/// Measured: `sprm3_size.wps` has `08 0f 43 4a`, so the entry is `0x4A43`
/// with a 2-byte operand.
pub const SPRM_CF_HPS: u16 = 0x4A43;
/// `sprmCRgFtc0` — font slot 0, `sprmChr<0x4F, 1, operand_2b_2>`.
pub const SPRM_CRF_FTC0: u16 = 0x4A4F;
/// `sprmCRgFtc1` — font slot 1, `sprmChr<0x50, 1, operand_2b_2>`.
pub const SPRM_CRF_FTC1: u16 = 0x4A50;
/// `sprmCRgFtc2` — font slot 2, `sprmChr<0x51, 1, operand_2b_2>`.
pub const SPRM_CRF_FTC2: u16 = 0x4A51;

/// Historical name retained for `sprmCIdctHint`, not an all-caps property.
///
/// Use [`SPRM_CF_CAPS97`] for all capitals. The hint also appears on plain runs.
pub const SPRM_CF_CAPS: u16 = 0x286F;

/// `sprmCFSmallCaps` — small capitals.
///
/// Measured: small caps is **not** `0x286F`. The two samples differ in the
/// tail of their CHPX, which is the real discriminator:
///
/// | sample | CHPX | `0x083A` | `0x083B` |
/// |---|---|---|---|
/// | `sprm4_caps.wps` | `... 3b 08 01 3a 08 00` | `0` | `1` |
/// | `sprm4_smallcaps.wps` | `... 3b 08 00 3a 08 01` | `1` | `0` |
///
/// The operands are swapped, so `0x083B` is the all-caps flag and `0x083A`
/// is the small-caps flag: `sprm4_caps.wps` has `3b 08 01` (all caps) and
/// `sprm4_smallcaps.wps` has `3b 08 00`. The `0x286F` entry in both is
/// always `1` and is not a discriminator.
pub const SPRM_CF_SMALL_CAPS: u16 = 0x083A;

/// `sprmCFCaps` — the 97-version all-caps flag.
///
/// Measured: `sprm4_caps.wps` carries `3b 08 01` and `sprm4_smallcaps.wps`
/// carries `3b 08 00`. This is the entry that actually distinguishes the two
/// samples; `0x286F` is the same in both.
pub const SPRM_CF_CAPS97: u16 = 0x083B;

/// `sprmCIss` — vertical alignment (superscript or subscript).
///
/// Measured: `sprm4_sup.wps` has `08 0e 48 2a 01` and `sprm4_sub.wps` has
/// `08 0e 48 2a 02`, so the entry is `0x2A48` with a 1-byte operand whose
/// value `1` is superscript and `2` is subscript. The `0x0e` is the operand
/// of the preceding `0x080E` entry, not part of this one.
///
/// The entry is in the **CHPX**, not the PAPX: the two samples differ only
/// in this byte, and the earlier note that it was not in the CHPX was wrong
/// because the CHPX `cb` was being read at the wrong offset, which truncated
/// the run before this entry was reached.
pub const SPRM_CI_ISS: u16 = 0x2A48;

/// `sprmCRgFtc` — the font index into the `SttbfFfn` table.
///
/// Measured in the `WordDocument` stream, not the CHPX: the three samples
/// `sprm5_font_arial`, `sprm5_font_times` and `sprm6_courier` differ at
/// `WordDocument+0xbe9` by `03`, `02`, `03`, and those values are exactly the
/// font table indices of Arial, Times New Roman and Courier New.
///
/// The entry is `17 4f 4a 03 00`: the `0x4f` is the operand of the `0x0817`
/// entry before it, so the `0x4A` is the operand size byte and the `0x03` is
/// the font index.
pub const SPRM_CRG_FTC: u16 = 0x4A17;

/// `sprmCPicLocation` — the offset of the picture's `PICF` in the `Data`
/// stream.
///
/// Measured: `sprm5_pic.wps` (one inline picture, no text) has
/// `18 03 6a 00 00 00 00` in the `WordDocument` stream, so the entry is
/// `0x6A03` and its operand is `0x00000000` — the `Data` stream's first
/// `PICF`, which starts at offset 0.
pub const SPRM_CPIC_LOCATION: u16 = 0x6A03;

/// `sprmCHpsKern` — character spacing, in twips.
///
/// Measured on `sprm7_spacing1.wps` and `sprm7_spacing5.wps`: the
/// `WordDocument` stream differs only at `0xbf1`, where spacing 1 gives
/// `0x14` (20 twips) and spacing 5 gives `0x64` (100 twips). The CHPX
/// carries only the "spacing is set" flag (`0x080F 0x40 0x88`), so the
/// value itself lives in the stream.
pub const SPRM_CHPS_KERN: u16 = 0x080F;

/// `sprmCHpsScale` — character scaling, in percent.
///
/// Measured on `sprm7_scale1_80.wps` and `sprm7_scale1_200.wps`: the
/// `WordDocument` stream differs only at `0xbf1`, where 80% gives `0x50`
/// and 200% gives `0xc8`. The CHPX carries the flag (`0x080F 0x52 0x48`).
pub const SPRM_CHPS_SCALE: u16 = 0x080F;

/// A character attribute a `sprm` can set.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CharAttr {
    /// Bold.
    Bold(bool),
    /// Italic.
    Italic(bool),
    /// Underline.
    Underline(bool),
    /// Stored underline COLORREF, independent of font color.
    UnderlineColor(crate::BinaryColorRef),
    /// Single strikethrough.
    Strike(bool),
    /// Double strikethrough.
    DoubleStrike(bool),
    /// Font size in points.
    FontSize(f32),
    /// Colour, RGB.
    Color(win32::Color),
    /// Explicit reset to the consumer's automatic font color.
    AutomaticColor,
    /// Stored highlight color or explicit clearing of highlighting.
    Highlight(crate::BinaryHighlight),
    /// Stored background shading on the character run.
    Shading(crate::BinaryCharacterShading),
    /// Superscript or subscript.
    VertAlign(VertAlign),
    /// Explicit reset to normal text, independent of a manual baseline shift.
    NormalScript,
    /// Explicit vertical baseline offset in signed half-points.
    BaselineHalfPoints(i16),
    /// Additional horizontal spacing in signed twips.
    TrackingTwips(i16),
    /// Horizontal glyph scaling percentage.
    HorizontalScalePercent(u16),
    /// Minimum font size for kerning in half-points, or zero to disable.
    KerningMinHalfPoints(u16),
    /// All capitals.
    AllCaps(bool),
    /// Small capitals.
    SmallCaps(bool),
    /// Hidden text.
    Hidden(bool),
    /// Index into the `SttbfFfn` table.
    FontIndex(usize),
    /// Offset of the picture's `PICF` in the `Data` stream.
    PictureLocation(usize),
}

/// Vertical alignment of a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VertAlign {
    /// Superscript.
    Superscript,
    /// Subscript.
    Subscript,
}

/// Paragraph alignment, as `sprmPJc` stores it.
///
/// The operand is the `jc` value from `[MS-DOC]` 2.6.7: `0` is left, `1` is
/// centre, `2` is right, `3` is justified. WPS writes the same values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alignment {
    /// Left-aligned.
    Left,
    /// Centred.
    Center,
    /// Right-aligned.
    Right,
    /// Justified.
    Justified,
}

impl Alignment {
    /// Map a `jc` value, returning `None` for the values WPS does not write.
    #[must_use]
    pub fn from_jc(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Left),
            1 => Some(Self::Center),
            2 => Some(Self::Right),
            3 => Some(Self::Justified),
            _ => None,
        }
    }
}

/// A paragraph or table attribute a PAPX `sprm` can set.
///
/// The opcodes are the ones in [`crate::sprm_table`], which lists both the
/// 80-version and the 97/Asian version of the same property. A WPS file may
/// write either, so each arm matches both.
#[derive(Debug, Clone, PartialEq)]
pub enum ParaAttr {
    /// Left indent, in twips (1/1440 inch).
    IndentLeft(i32),
    /// Right indent, in twips.
    IndentRight(i32),
    /// First-line indent, in twips; negative is a hanging indent.
    IndentFirst(i32),
    /// Space before a paragraph, in twips.
    SpaceBefore(i32),
    /// Space after a paragraph, in twips.
    SpaceAfter(i32),
    /// Line spacing, as an `LSPD` (`dyaLine` + `fMultLinespace`).
    LineSpacing {
        /// `dyaLine`: the line spacing, in twips.
        dya: i16,
        /// `fMultLinespace`: when true, `dya` is a multiple of 240.
        multiple: bool,
    },
    /// Paragraph alignment.
    Alignment(Alignment),
    /// List level, 0-based.
    ListLevel(u8),
    /// The list template id (`ilfo`).
    ListTemplate(u16),
    /// Whether the paragraph is inside a table.
    InTable(bool),
    /// Whether the paragraph ends a table row.
    TableEnd(bool),
    /// Whether the paragraph is kept with the next one.
    KeepWithNext(bool),
    /// Whether a page break precedes the paragraph.
    PageBreakBefore(bool),
    /// Paragraph outline level, 0-based.
    OutlineLevel(u8),
    /// Widow/orphan control.
    WidowControl(bool),
    /// Left indent, in hundredths of a character (`sprmPDxcLeft`).
    IndentLeftChars(i32),
    /// Right indent, in hundredths of a character.
    IndentRightChars(i32),
    /// First-line indent, in hundredths of a character.
    IndentFirstChars(i32),
    /// The paragraph style index (`sprmPIstd`).
    StyleIndex(u16),
    /// The outline-level increment (`sprmPIncLvl`).
    OutlineLevelIncrement(u8),
    /// Keep the paragraph's lines together (`sprmPFKeep`).
    KeepLines(bool),
    /// Suppress the line number (`sprmPFNoLineNumb`).
    NoLineNumber(bool),
    /// The right margin, in twips (`sprmPNest`).
    NestRight(i32),
    /// The frame's horizontal offset, in twips (`sprmPDxaAbs`).
    FrameLeft(i32),
    /// The frame's vertical offset, in twips (`sprmPDyaAbs`).
    FrameTop(i32),
    /// The frame's width, in twips (`sprmPDxaWidth`).
    FrameWidth(i32),
    /// The frame's text wrapping (`sprmPPc`).
    TextWrapping(u8),
    /// The frame's vertical anchor (`sprmPWr`).
    VerticalAnchor(u8),
    /// Suppress automatic hyphenation (`sprmPFNoAutoHyph`).
    NoAutoHyphenation(bool),
    /// The frame's height, in twips (`sprmPWHeightAbs`).
    FrameHeight(i32),
    /// The drop cap's sunk rows (`sprmPDcs`).
    DropCapRows(i32),
    /// Packed legacy paragraph shading (`sprmPShd80`).
    Shading(u16),
    /// Modern paragraph shading with full colors and pattern (`sprmPShd`).
    ModernShading(crate::BinaryShading),
    /// The frame's distance from the text, in twips (`sprmPDyaFromText`).
    FrameDistanceTop(i32),
    /// The frame's distance from the text, in twips (`sprmPDxaFromText`).
    FrameDistanceLeft(i32),
    /// The frame is locked (`sprmPFLocked`).
    Locked(bool),
    /// CJK line-breaking rules apply (`sprmPFKinsoku`).
    Kinsoku(bool),
    /// Latin text may wrap (`sprmPFWordWrap`).
    WordWrap(bool),
    /// Punctuation may hang past the margin (`sprmPFOverflowPunct`).
    OverflowPunct(bool),
    /// The first line may hang punctuation (`sprmPFTopLinePunct`).
    TopLinePunct(bool),
    /// Add space between Latin and East Asian text (`sprmPFAutoSpaceDE`).
    AutoSpaceDE(bool),
    /// Add space between East Asian text and digits (`sprmPFAutoSpaceDN`).
    AutoSpaceDN(bool),
    /// The font alignment for the frame (`sprmPWAlignFont`).
    AlignFont(u16),
    /// The frame's text flow (`sprmPFrameTextFlow`).
    TextFlow(u16),
    /// Right-to-left text (`sprmPFBiDi`).
    BiDi(bool),
    /// Insert a numbering restart (`sprmPFNumRMIns`).
    NumberRestartInsert(bool),
    /// An offset in the `Data` stream for an oversized PAPX (`sprmPHugePapx`).
    HugePapx(i32),
    /// Use the page-setup settings (`sprmPFUsePgsuSettings`).
    UsePgsuSettings(bool),
    /// Adjust the right indent (`sprmPFAdjustRight`).
    AdjustRight(bool),
    /// The table depth (`sprmPItap`).
    TableDepth(i32),
    /// The table depth delta (`sprmPDtap`).
    TableDepthDelta(i32),
    /// The paragraph is an inner table cell (`sprmPFInnerTableCell`).
    InnerTableCell(bool),
    /// The paragraph is an inner table row end (`sprmPFInnerTtp`).
    InnerTtp(bool),
    /// Line spacing before, in twips (`sprmPDylBefore`).
    LineSpacingBefore(i32),
    /// Line spacing after, in twips (`sprmPDylAfter`).
    LineSpacingAfter(i32),
    /// The paragraph is open (`sprmPFOpenTch`).
    OpenTch(bool),
    /// Space before is automatic (`sprmPFDyaBeforeAuto`).
    SpaceBeforeAuto(bool),
    /// Space after is automatic (`sprmPFDyaAfterAuto`).
    SpaceAfterAuto(bool),
    /// Frames may not overlap (`sprmPFNoAllowOverlap`).
    NoAllowOverlap(bool),
    /// All four borders are enabled (`sprmPWall`).
    BorderAll(bool),
    /// The paragraph group (`sprmPIpgp`).
    ParagraphGroup(i32),
    /// The revision save id (`sprmPRsid`).
    RevisionSaveId(i32),
    /// Contextual spacing (`sprmPFContextualSpacing`).
    ContextualSpacing(bool),
    /// Indents are mirrored (`sprmPFMirrorIndents`).
    MirrorIndents(bool),
    /// Two lines in one (`sprmPTtwo`).
    TwoLines(bool),
    /// The top border, as the `Brc` operand (`sprmPBrcTop`).
    BorderTop(u32),
    /// The left border, as the `Brc` operand (`sprmPBrcLeft`).
    BorderLeft(u32),
    /// The bottom border, as the `Brc` operand (`sprmPBrcBottom`).
    BorderBottom(u32),
    /// The right border, as the `Brc` operand (`sprmPBrcRight`).
    BorderRight(u32),
    /// The border between paragraphs (`sprmPBrcBetween`).
    BorderBetween(u32),
    /// The frame's border (`sprmPBrcBar`).
    BorderBar(u32),
    /// Modern paragraph border with a complete Brc operand.
    ModernParagraphBorder {
        /// Side of the paragraph box.
        side: crate::BinaryParagraphBorderSide,
        /// Full modern border.
        border: crate::BinaryParagraphBorderStyle,
    },
    /// A table cell's shading (`sprmTShd`, `0xD609`).
    ///
    /// Measured on `tb3_shdcell.wps`, whose run2 PAPX carries
    /// `09 d6 02 c0 00` immediately after the `0xD61A`..`0xD61D` cell
    /// borders and before `0xD605`. The operand is 2 bytes: `c0` is the
    /// `ico` in the low 5 bits plus the `pat` in the high 3, and `00` is the
    /// colour. The real colour lives in the 11-byte companion, see
    /// [`Self::TableShadingColor`].
    TableShading { ico: u8, pat: u8 },
    /// The `COLORREF` companion of [`Self::TableShading`].
    ///
    /// `0xD612` and `0xD670` both carry the same 10-byte operand
    /// `00 00 00 ff ff 00 00 00 00 00`; the colour is the `ff ff` at
    /// `operand[3..5]`. `0xFFFF` is the "automatic" marker.
    TableShadingColor(u16),
    /// The table's six borders (`sprmTTableBorders`, `0xD605`).
    ///
    /// The operand is a **length-prefixed** array: `operand[0]` is the
    /// number of bytes that follow, and each entry is 4 bytes
    /// `width` + `LineStyle` + `fNone` + `color`. The order is
    /// `top, left, bottom, right, insideH, insideV`.
    ///
    /// Measured on `tbl_bw1.wps` (`18 04 01 00 00 04 00 00 00 ...`) and
    /// `tbl_bw3.wps` (`18 04 16 00 00 04 00 00 00 ...`): only the first
    /// entry's `LineStyle` differs, `01` vs `16`. `tb3_plain.wps` carries a
    /// 7-byte form (`04 01 00 02 00`), so the length must be read, not
    /// assumed.
    TableBorders(Vec<TableBorder>),
    /// The table's cell count (`sprmPCnf`, `0xC666`).
    TableCellCount(u8),
    /// The list style id (`sprmPIstdListPermute`, `0xC669`).
    ListStyleId(u8),
    /// The table properties (`sprmPTableProps`, `0x646B`).
    TableProps(i32),
    /// The table style id (`sprmPTIstdInfo`, `0xC66C`).
    TableStyleId(u8),
    /// A revision-marked property (`sprmPPropRMark`, `0xC66F`).
    PropRMark(u8),
    /// The style permutation vector (`sprmPIstdPermute`, `0xC601`).
    ///
    /// The operand is `[count, istd...]`: the `istd` values that replace the
    /// base style's, so a paragraph can be re-styled without rewriting the
    /// whole style sheet.
    StylePermutation(Vec<u8>),
}

/// One table border, as `sprmTTableBorders` writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TableBorder {
    /// Line width in 1/8 pt.
    pub width: u8,
    /// The line style.
    pub line_style: u8,
    /// The border is suppressed.
    pub none: bool,
    /// The border colour.
    pub color: u8,
}

/// Turning a Win32 `COLORREF` into RGB.
// [MS-DOC] Ico palette, in COLORREF byte order. Zero denotes automatic,
// not indexed black; the owning modifier decides what zero means.
pub(crate) fn indexed_color(index: u8) -> Option<win32::Color> {
    const PALETTE: [u32; 16] = [
        0x000000, 0xff0000, 0xffff00, 0x00ff00, 0xff00ff, 0x0000ff, 0x00ffff, 0xffffff,
        0x800000, 0x808000, 0x008000, 0x800080, 0x000080, 0x008080, 0x808080, 0xc0c0c0,
    ];
    let index = usize::from(index.checked_sub(1)?);
    win32::Color::from_win32(*PALETTE.get(index)?)
}

pub mod win32 {
    /// An RGB colour, 0–255 per channel.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Color {
        /// Red.
        pub r: u8,
        /// Green.
        pub g: u8,
        /// Blue.
        pub b: u8,
    }

    impl Color {
        /// A `COLORREF` is `0x00BBGGRR`: the red channel is the lowest byte.
        #[must_use]
        pub fn from_win32(value: u32) -> Option<Self> {
            // `0xFF000000` is the `fAuto` flag: no explicit colour.
            if value & 0xFF00_0000 == 0xFF00_0000 {
                return None;
            }
            Some(Self {
                r: (value & 0xFF) as u8,
                g: ((value >> 8) & 0xFF) as u8,
                b: ((value >> 16) & 0xFF) as u8,
            })
        }
    }
}

/// Size of a `sprm`'s operand, in bytes.
///
/// `spra` is the low 3 bits of `opcode >> 13`; the table is
/// [`crate::sprm_table`]'s, which is the authority extracted from
/// LibreOffice's `sprmids.hxx`.
///
/// Returns `None` for a variable-sized operand (`spra = 6`), where one length
/// byte follows the opcode.
///
/// # The "set" markers
///
/// `0x845D`, `0x845E` and `0x8460` are the 97-version companions of the right,
/// left and first-line indent. They are **not** fixed-size: `sprm8_indleft.wps`
/// ends its record with `5e 84` (no operand), while `complex2.wps` carries
/// `5e 84 90 01` (the 2-byte operand follows). The `spra` table decides, and
/// [`parse`] falls back to a zero-length operand only when the record ends
/// before the operand would.
fn operand_size(opcode: u16) -> Option<usize> {
    // `sprmPItap` (`0x6649`) is `spra = 3`, i.e. a 4-byte operand, and WPS
    // writes it that way. Measured on `tbl_plain.wps` run 2, whose PAPX is
    // `16 24 01 | 17 24 01 | 49 66 01 00 00 00 | 3a 56 ...`: the operand is
    // `01 00 00 00` and the next `sprm` (`0x563A`, `sprmPChgTabs`) starts
    // exactly four bytes later. Reading 2 bytes instead left `00 00` in the
    // stream, which then parsed as `0x0000` and truncated the record.
    //
    // No override is needed: the table answers correctly.
    crate::sprm_table::operand_size(opcode)
}

/// Decode a `grpprl` into its `sprm` entries.
///
/// # Errors
///
/// Returns [`WpsFormatError::Truncated`] when a `sprm` runs past the end of
/// the buffer.
pub fn parse(grpprl: &[u8]) -> Result<Vec<Sprm>, WpsError> {
    let mut out = Vec::new();
    let mut at = 0usize;
    while at + 2 <= grpprl.len() {
        let opcode = u16::from_le_bytes([grpprl[at], grpprl[at + 1]]);
        let size = match operand_size(opcode) {
            Some(size) => size,
            None => variable_size(opcode, &grpprl[at + 2..])
                .ok_or_else(|| WpsFormatError::Truncated("sprm length".into()))?,
        };
        let end = at
            .checked_add(2)
            .and_then(|n| n.checked_add(size))
            .ok_or_else(|| WpsFormatError::Truncated("sprm".into()))?;
        // A record that ends in the middle of a `sprm`'s operand carries that
        // operand **omitted**, not truncated. WPS writes the opcode alone and
        // stops, and the reader is expected to apply the property's default
        // (or the style's value) rather than reject the record.
        //
        // Measured in two places:
        //
        // * the "set" markers: `sprm8_indleft.wps` ends with `5e 84` (no
        //   operand) while `complex2.wps` carries `5e 84 90 01` (the two-byte
        //   operand follows);
        // * `sprm8_spacebefore.wps` and `sprm8_spaceafter.wps` end with a
        //   bare `13 a4` / `14 a4` (`sprmPDyaBefore` / `sprmPDyaAfter`),
        //   whose `spra` is 2 bytes.
        //
        // Rejecting the record made every such sample fail to open, so the
        // short operand is kept as an empty one and the record ends there.
        if end > grpprl.len() {
            out.push(Sprm {
                opcode,
                operand: Vec::new(),
            });
            break;
        }
        out.push(Sprm {
            opcode,
            operand: grpprl[at + 2..end].to_vec(),
        });
        at = end;
    }
    Ok(out)
}

fn variable_size(opcode: u16, bytes: &[u8]) -> Option<usize> {
    match opcode {
        // TDefTable and TDefTable10 store the payload size plus one as u16.
        0xd608 | 0xd606 => Some(1 + u16::from_le_bytes(*bytes.first_chunk::<2>()?) as usize),
        // PChgTabs uses a sentinel followed by count-prefixed tab arrays.
        0xc615 if bytes.first() == Some(&255) => {
            let deleted = *bytes.get(1)? as usize;
            let added = *bytes.get(2 + 4 * deleted)? as usize;
            Some(3 + 4 * deleted + 3 * added)
        }
        _ => Some(1 + *bytes.first()? as usize),
    }
}

/// The character attributes of a CHPX, in the order they appear.
#[must_use]
pub fn char_attributes(chpx: &[u8]) -> Vec<CharAttr> {
    parse(chpx).map(|sprms| sprms.iter().filter_map(Sprm::attribute).collect()).unwrap_or_default()
}

/// The paragraph and table attributes of a PAPX, in the order they appear.
#[must_use]
pub fn paragraph_attributes(papx: &[u8]) -> Vec<ParaAttr> {
    parse(papx)
        .map(|sprms| sprms.iter().filter_map(Sprm::paragraph_attribute).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bold_is_measured() {
        // `35 08 01` — the CHPX of `sprm3_bold.wps` is `35 08 01`: the
        // opcode 0x0835 is little-endian, its operand is 1 (bold on).
        let attrs = char_attributes(&[0x35, 0x08, 0x01]);
        assert!(attrs.contains(&CharAttr::Bold(true)));
    }

    #[test]
    fn bold_off_is_measured() {
        let attrs = char_attributes(&[0x35, 0x08, 0x00]);
        assert!(attrs.contains(&CharAttr::Bold(false)));
    }

    #[test]
    fn font_size_is_half_points() {
        let attrs = char_attributes(&[0x43, 0x4a, 0x28, 0x00]);
        assert!(attrs.contains(&CharAttr::FontSize(20.0)));
    }

    #[test]
    fn color_is_bgr() {
        let expected = CharAttr::Color(win32::Color { r: 255, g: 0, b: 0 });
        assert_eq!(char_attributes(&[0x70, 0x68, 0xff, 0, 0, 0]), [expected]);
        assert_eq!(char_attributes(&[0x42, 0x2a, 6]), [expected]);
    }

    #[test]
    fn table_definition_uses_two_length_bytes() -> Result<(), WpsError> {
        let chain = parse(&[0x08, 0xd6, 4, 0, 1, 2, 3, 0x16, 0x24, 1])?;
        assert_eq!(chain[0].operand, [4, 0, 1, 2, 3]);
        assert_eq!(chain[1].opcode, 0x2416);
        Ok(())
    }

    #[test]
    fn a_record_ending_on_an_opcode_keeps_an_empty_operand() {
        // `0x0835` needs one operand byte and the two below leave it out.
        // WPS writes a record that way, so the entry is kept with the
        // operand omitted rather than rejected: `sprm8_spacebefore.wps`
        // ends with a bare `13 a4` and `sprm8_indleft.wps` with `5e 84`.
        let parsed = parse(&[0x35, 0x08]).unwrap_or_default();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].opcode, 0x0835);
        assert!(parsed[0].operand.is_empty());
    }

    #[test]
    fn unknown_opcodes_are_skipped() {
        let attrs = char_attributes(&[0x00, 0x00, 0x00]);
        assert!(attrs.is_empty());
    }

    #[test]
    fn superscript_is_measured() {
        // `sprm4_sup.wps` CHPX: `08 0e 48 2a 01 ...`.
        let attrs = char_attributes(&[0x48, 0x2a, 0x01]);
        assert!(attrs.contains(&CharAttr::VertAlign(VertAlign::Superscript)));
    }

    #[test]
    fn subscript_is_measured() {
        // `sprm4_sub.wps` CHPX: `08 0e 48 2a 02 ...`.
        let attrs = char_attributes(&[0x48, 0x2a, 0x02]);
        assert!(attrs.contains(&CharAttr::VertAlign(VertAlign::Subscript)));
    }

    #[test]
    fn superscript_and_subscript_are_distinguished() {
        // The two samples differ only in the operand byte, so the decoder
        // must not collapse them.
        let sup = char_attributes(&[0x48, 0x2a, 0x01]);
        let sub = char_attributes(&[0x48, 0x2a, 0x02]);
        assert_ne!(sup, sub);
    }

    #[test]
    fn the_always_on_caps_flag_is_not_a_discriminator() {
        // `sprm3_plain.wps` and `sprm4_plain.wps` both carry `6f 28 01`, so
        // `0x286F` is `1` even for plain text. Decoding it as `AllCaps`
        // reported every document as all caps.
        let attrs = char_attributes(&[0x6f, 0x28, 0x01]);
        assert!(!attrs.contains(&CharAttr::AllCaps(true)));
    }

    #[test]
    fn caps_and_small_caps_are_distinguished() {
        // `sprm4_caps.wps`: `3b 08 01 3a 08 00`; `sprm4_smallcaps.wps`:
        // `3b 08 00 3a 08 01`. The operands are swapped.
        let caps = char_attributes(&[0x3b, 0x08, 0x01, 0x3a, 0x08, 0x00]);
        assert!(caps.contains(&CharAttr::AllCaps(true)));
        assert!(caps.contains(&CharAttr::SmallCaps(false)));

        let small = char_attributes(&[0x3b, 0x08, 0x00, 0x3a, 0x08, 0x01]);
        assert!(small.contains(&CharAttr::AllCaps(false)));
        assert!(small.contains(&CharAttr::SmallCaps(true)));
    }

    #[test]
    fn hidden_is_measured() {
        // Measured: `sprm4_hidden.wps` has `08 0e 3c 08`.
        let attrs = char_attributes(&[0x3c, 0x08, 0x01]);
        assert!(attrs.contains(&CharAttr::Hidden(true)));
    }

    #[test]
    fn vertical_align_zero_explicitly_restores_normal() {
        let attrs = char_attributes(&[0x48, 0x2a, 0x00]);
        assert_eq!(attrs, [CharAttr::NormalScript]);
    }

    #[test]
    fn left_indent_is_read_from_both_versions() {
        // `complex2.wps` writes both versions of the same indent: the 80-version
        // `0x840F` with its 2-byte operand, then the 97-version `0x845E` with
        // the same 2 bytes. Both carry the value.
        let bytes = [0x0f, 0x84, 0x90, 0x01, 0x5e, 0x84, 0x90, 0x01];
        let sprms = parse(&bytes).unwrap_or_default();
        let attrs: Vec<Option<ParaAttr>> = sprms.iter().map(Sprm::paragraph_attribute).collect();
        assert_eq!(
            attrs,
            vec![Some(ParaAttr::IndentLeft(0x190)), Some(ParaAttr::IndentLeft(0x190))]
        );
    }

    #[test]
    fn a_set_marker_at_the_end_of_the_record_has_no_operand() {
        // `sprm8_indleft.wps` ends with a bare `5e 84`: the 2-byte operand would
        // run past the end of the record, so the record has to be read as
        // ending there. `complex2.wps` carries the same marker *with* the
        // operand, which is why the size is not fixed.
        let bytes = [0x0f, 0x84, 0x40, 0x38, 0x5e, 0x84];
        let sprms = parse(&bytes).unwrap_or_default();
        assert_eq!(sprms.len(), 2);
        assert_eq!(sprms[0].opcode, 0x840F);
        assert_eq!(sprms[1].opcode, 0x845E);
        assert!(sprms[1].operand.is_empty());
    }

    #[test]
    fn first_line_indent_keeps_the_negative_sign() {
        // A hanging indent is a negative `dxaLeft1`.
        let bytes = [0x11, 0x84, 0x50, 0xFF];
        let sprms = parse(&bytes).unwrap_or_default();
        let attrs: Vec<Option<ParaAttr>> = sprms.iter().map(Sprm::paragraph_attribute).collect();
        assert_eq!(attrs, vec![Some(ParaAttr::IndentFirst(-0xB0))]);
    }

    #[test]
    fn line_spacing_is_a_four_byte_operand() {
        // `0x6412`: `dyaLine = -560` (0xFDD0), `fMultLinespace = 0`.
        let bytes = [0x12, 0x64, 0xD0, 0xFD, 0x00, 0x00];
        let sprms = parse(&bytes).unwrap_or_default();
        let attrs: Vec<Option<ParaAttr>> = sprms.iter().map(Sprm::paragraph_attribute).collect();
        assert_eq!(
            attrs,
            vec![Some(ParaAttr::LineSpacing { dya: -560, multiple: false })]
        );
    }

    #[test]
    fn alignment_maps_the_jc_value() {
        // `0x2403` is the 80-version of `sprmPJc`; `1` is centred.
        let bytes = [0x03, 0x24, 0x01];
        let sprms = parse(&bytes).unwrap_or_default();
        let attrs: Vec<Option<ParaAttr>> = sprms.iter().map(Sprm::paragraph_attribute).collect();
        assert_eq!(attrs, vec![Some(ParaAttr::Alignment(Alignment::Center))]);
    }

    #[test]
    fn an_unknown_alignment_value_is_dropped() {
        let bytes = [0x03, 0x24, 0x09];
        let sprms = parse(&bytes).unwrap_or_default();
        let attrs: Vec<Option<ParaAttr>> = sprms.iter().map(Sprm::paragraph_attribute).collect();
        assert_eq!(attrs, vec![None]);
    }

    #[test]
    fn table_flags_are_boolean() {
        let bytes = [0x16, 0x24, 0x01, 0x17, 0x24, 0x00];
        let sprms = parse(&bytes).unwrap_or_default();
        let attrs: Vec<Option<ParaAttr>> = sprms.iter().map(Sprm::paragraph_attribute).collect();
        assert_eq!(attrs, vec![Some(ParaAttr::InTable(true)), Some(ParaAttr::TableEnd(false))]);
    }

    #[test]
    fn the_style_permutation_is_length_prefixed() {
        // `0x01 c6` is `sprmPIstdPermute`, `spra = 6` (variable length). The
        // operand is `[count, istd...]`: `03 01 02 03` means three styles,
        // `1`, `2`, `3`. LibreOffice `sprmids.hxx:381` is `varlen` and
        // `ww8scan.cxx:446` records it as `{3, L_VAR}`.
        let bytes = [0x01, 0xc6, 0x03, 0x01, 0x02, 0x03];
        let sprms = parse(&bytes).unwrap_or_default();
        let attrs: Vec<Option<ParaAttr>> = sprms.iter().map(Sprm::paragraph_attribute).collect();
        assert_eq!(attrs, vec![Some(ParaAttr::StylePermutation(vec![1, 2, 3]))]);
    }

    #[test]
    fn a_short_style_permutation_stops_at_the_operand() {
        // The length byte says four and four bytes follow, so the operand is
        // `[04, 07, 08, 09, 0a]`. The count says four, so the vector is
        // `7, 8, 9, 10` — the count and the data agree.
        let bytes = [0x01, 0xc6, 0x04, 0x07, 0x08, 0x09, 0x0a];
        let sprms = parse(&bytes).unwrap_or_default();
        let attrs: Vec<Option<ParaAttr>> = sprms.iter().map(Sprm::paragraph_attribute).collect();
        assert_eq!(attrs, vec![Some(ParaAttr::StylePermutation(vec![7, 8, 9, 10]))]);
    }

    #[test]
    fn a_style_permutation_count_past_the_operand_stops() {
        // The length byte says two, so the operand is `[02, 04, 07]` and the
        // trailing `08` is left over. The count is `02`, so the vector is
        // `04, 07` — the reader must not take the count for the first style.
        let bytes = [0x01, 0xc6, 0x02, 0x04, 0x07, 0x08];
        let sprms = parse(&bytes).unwrap_or_default();
        let attrs: Vec<Option<ParaAttr>> = sprms.iter().map(Sprm::paragraph_attribute).collect();
        assert_eq!(attrs, vec![Some(ParaAttr::StylePermutation(vec![4, 7]))]);
    }
}
